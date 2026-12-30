use anyhow::{Context, Result, bail};
use serde::de::DeserializeOwned;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Enough for the biggest list of versions; anything longer is not a text we asked for.
const TEXT_LIMIT: u64 = 32 * 1024 * 1024;

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .user_agent(concat!("EternalLauncher/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            .max_idle_connections_per_host(16)
            .build()
            .into()
    })
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn json<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_slice(&self.body).context("O servidor respondeu de um jeito inesperado.")
    }
}

#[derive(Default)]
pub struct Request<'a> {
    pub bearer: Option<&'a str>,
    pub body: Option<(&'a str, &'a [u8])>,
    pub timeout: Option<Duration>,
}

/// Any request. An error means nobody answered; a refusal is a normal [`Response`].
pub fn send(method: &str, url: &str, request: Request) -> Result<Response> {
    let mut builder = ureq::http::Request::builder().method(method).uri(url);
    if let Some(token) = request.bearer {
        builder = builder.header("Authorization", format!("Bearer {token}"));
    }
    if let Some((kind, _)) = request.body {
        builder = builder.header("Content-Type", kind);
    }
    let body = request.body.map_or(&[][..], |(_, bytes)| bytes);
    let agent = agent();
    let message = builder.body(body)?;
    let timeout = request.timeout.unwrap_or(Duration::from_secs(60));
    let configured = agent.configure_request(message).timeout_global(Some(timeout)).build();
    let started = Instant::now();
    // Never the headers nor the bodies: that is where sessions and passwords travel.
    let note = |what: &str| log::warn!(target: "rede", "{method} {url}: {what}, {} ms", started.elapsed().as_millis());
    let answer = agent.run(configured).inspect_err(|error| note(&error.to_string()));
    let mut response = answer.context("Sem resposta do servidor. Confira sua internet.")?;
    let status = response.status().as_u16();
    let body = response.body_mut().with_config().limit(TEXT_LIMIT).read_to_vec().inspect_err(|error| note(&error.to_string()));
    let response = Response { status, body: body.context("A conexão caiu no meio da resposta.")? };
    let size = crate::journal::size(response.body.len() as u64);
    if response.ok() {
        log::debug!(target: "rede", "{method} {url}: {status}, {size}, {} ms", started.elapsed().as_millis());
    } else {
        note(&format!("resposta {status}, {size}"));
    }
    Ok(response)
}

pub fn get(url: &str) -> Result<Vec<u8>> {
    let response = send("GET", url, Request::default())?;
    if !response.ok() {
        bail!("O servidor respondeu com erro {} em {url}", response.status);
    }
    Ok(response.body)
}

pub fn get_json<T: DeserializeOwned>(url: &str) -> Result<T> {
    serde_json::from_slice(&get(url)?).with_context(|| format!("Resposta inesperada de {url}"))
}

pub fn post_json(url: &str, body: &serde_json::Value) -> Result<Response> {
    let bytes = serde_json::to_vec(body)?;
    send("POST", url, Request { body: Some(("application/json", &bytes)), ..Request::default() })
}

/// Encodes one piece of an address: a path segment or a query value.
pub fn encode(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
        out
    })
}

/// A server on this computer that gives the answers a test wrote.
#[cfg(test)]
pub(crate) mod fake {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    pub struct Server {
        pub address: String,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        /// Every request, with headers and body.
        pub fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    pub fn serve(answers: &[(&'static str, u16, &'static str)]) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (asked, answers) = (Arc::new(Mutex::new(Vec::new())), answers.to_vec());
        let notes = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let start = head.len();
                    if reader.read_line(&mut head).unwrap_or(0) == 0 || head[start..].trim().is_empty() {
                        break;
                    }
                    if let Some(size) = head[start..].to_lowercase().strip_prefix("content-length:") {
                        length = size.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                notes.lock().unwrap().push(head + &String::from_utf8_lossy(&body));
                let (_, status, text) = answers.iter().find(|(known, ..)| *known == path).copied().unwrap_or(("", 404, "{}"));
                let answer = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                let _ = reader.get_mut().write_all(answer.as_bytes());
            }
        });
        Server { address, asked }
    }
}
