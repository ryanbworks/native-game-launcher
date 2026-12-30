//! Shows the skin of a nickname in the game. The game only asks a server for skins, so while
//! it is open the launcher answers as one, on this computer alone, through the same agent
//! that connects a Conta Eternal. Questions about anybody else go on to Mojang.

use crate::http::{self, Request};
use crate::skins::Skin;
use crate::{LAUNCHER_NAME, LAUNCHER_VERSION};
use anyhow::{Context, Result};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use rsa::pkcs8::{EncodePublicKey, LineEnding};
use rsa::{Pkcs1v15Sign, RsaPrivateKey};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Answers until it is dropped.
pub struct LocalSkin {
    address: SocketAddr,
    closed: Arc<AtomicBool>,
}

impl Drop for LocalSkin {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        // Wakes up whoever is waiting for the next connection.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
    }
}

struct Answers {
    name: String,
    uuid: String,
    /// What the game reads first: who this server is and how to check its signature.
    about: String,
    profile: String,
    texture: String,
    png: Arc<[u8]>,
}

impl LocalSkin {
    pub fn start(name: &str, uuid: &str, skin: &Skin) -> Result<Self> {
        let started = Instant::now();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("Não deu para preparar a sua skin.")?;
        let address = listener.local_addr()?;
        // Made for this session only; the game refuses skins without a signature.
        let key = RsaPrivateKey::new(&mut rand_core::OsRng, 2048)?;
        let texture = skin.fingerprint();
        let mut picture = json!({"url": format!("http://{address}/textures/{texture}")});
        if skin.slim {
            picture["metadata"] = json!({"model": "slim"});
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let textures = json!({"timestamp": now, "profileId": uuid, "profileName": name, "textures": {"SKIN": picture}});
        let value = BASE64_STANDARD.encode(textures.to_string());
        let signature = key.sign(Pkcs1v15Sign::new::<Sha1>(), &Sha1::digest(value.as_bytes()))?;
        let property = json!({"name": "textures", "value": value, "signature": BASE64_STANDARD.encode(signature)});
        let about = json!({
            "meta": {"serverName": LAUNCHER_NAME, "implementationName": LAUNCHER_NAME, "implementationVersion": LAUNCHER_VERSION,
                     "feature.non_email_login": true},
            "skinDomains": ["127.0.0.1"],
            "signaturePublickey": key.to_public_key().to_public_key_pem(LineEnding::LF)?,
        });
        let answers = Arc::new(Answers {
            name: name.to_owned(),
            uuid: uuid.to_owned(),
            about: about.to_string(),
            profile: json!({"id": uuid, "name": name, "properties": [property]}).to_string(),
            texture,
            png: skin.png.clone(),
        });
        let closed = Arc::new(AtomicBool::new(false));
        let stop = closed.clone();
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let answers = answers.clone();
                std::thread::spawn(move || {
                    if let Err(error) = answers.serve(connection) {
                        log::debug!(target: "conta", "Servidor da skin: {error:#}");
                    }
                });
            }
        });
        log::info!(target: "conta", "{skin:?} pronta em http://{address}, em {} ms", started.elapsed().as_millis());
        Ok(Self { address, closed })
    }

    pub fn address(&self) -> String {
        format!("http://{}", self.address)
    }
}

const JSON: &str = "application/json; charset=utf-8";

impl Answers {
    fn serve(&self, mut connection: TcpStream) -> Result<()> {
        connection.set_read_timeout(Some(Duration::from_secs(10)))?;
        connection.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut reader = BufReader::new((&connection).take(256 * 1024));
        let mut first = String::new();
        reader.read_line(&mut first)?;
        let mut length = 0;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")) {
                length = value.trim().parse().with_context(|| format!("{name} inválido"))?;
            }
        }
        let mut body = vec![0; usize::min(length, 64 * 1024)];
        reader.read_exact(&mut body)?;
        let mut parts = first.split_whitespace();
        let (method, target) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let (status, kind, answer) = self.answer(method, target, &body);
        // The address can carry the session, so only the path is written.
        let path = target.split('?').next().unwrap_or_default();
        log::debug!(target: "conta", "O jogo pediu {method} {path}: {status}, {} bytes", answer.len());
        let head = format!("HTTP/1.1 {status} -\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
        connection.write_all(head.as_bytes())?;
        // An answer without content cannot have a body.
        if status != 204 && method != "HEAD" {
            connection.write_all(&answer)?;
        }
        Ok(connection.flush()?)
    }

    fn answer(&self, method: &str, target: &str, body: &[u8]) -> (u16, &'static str, Vec<u8>) {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let nothing = || (204, JSON, Vec::new());
        match (method, path) {
            ("GET" | "HEAD", "/") => (200, JSON, self.about.clone().into_bytes()),
            ("POST", "/api/profiles/minecraft") => {
                let names: Vec<String> = serde_json::from_slice(body).unwrap_or_default();
                let (own, others): (Vec<_>, Vec<_>) = names.into_iter().partition(|name| name.eq_ignore_ascii_case(&self.name));
                let mut found = if others.is_empty() {
                    Vec::new()
                } else {
                    let answer = http::post_json("https://api.mojang.com/profiles/minecraft", &json!(others));
                    answer.ok().filter(http::Response::ok).and_then(|answer| answer.json::<Vec<Value>>().ok()).unwrap_or_default()
                };
                if !own.is_empty() {
                    found.push(json!({"id": self.uuid, "name": self.name}));
                }
                (200, JSON, Value::from(found).to_string().into_bytes())
            }
            ("GET", _) if path.starts_with("/textures/") => {
                if path.ends_with(&self.texture) {
                    (200, "image/png", self.png.to_vec())
                } else {
                    (404, JSON, b"{}".to_vec())
                }
            }
            ("GET", _) => {
                let session = "/sessionserver/session/minecraft/";
                let Some(asked) = path.strip_prefix(session) else { return (404, JSON, b"{}".to_vec()) };
                if asked.strip_prefix("profile/").is_some_and(|id| id.replace('-', "").eq_ignore_ascii_case(&self.uuid)) {
                    return (200, JSON, self.profile.clone().into_bytes());
                }
                let simple = |c: char| c.is_ascii_alphanumeric() || "/-_=&?%.".contains(c);
                if !asked.chars().chain(query.chars()).all(simple) {
                    return (400, JSON, b"{}".to_vec());
                }
                let mark = if query.is_empty() { "" } else { "?" };
                let address = format!("https://sessionserver.mojang.com/session/minecraft/{asked}{mark}{query}");
                match http::send("GET", &address, Request { timeout: Some(Duration::from_secs(8)), ..Request::default() }) {
                    Ok(answer) if answer.ok() && !answer.body.is_empty() => (200, JSON, answer.body),
                    _ => nothing(),
                }
            }
            // The game says it entered a server; a nickname has nothing to prove.
            ("POST", _) if path.starts_with("/sessionserver/") => nothing(),
            _ => (404, JSON, b"{}".to_vec()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::pkcs8::DecodePublicKey;

    #[test]
    fn the_game_gets_a_signed_skin() {
        let skin = Skin { slim: true, ..Skin::read("Teste", crate::skins::tests::painted(64, [9, 80, 200], |_, _| false)).unwrap() };
        let uuid = crate::account::offline_uuid("Steve");
        let server = LocalSkin::start("Steve", &uuid, &skin).unwrap();
        let base = server.address();
        let about: Value = http::get_json(&base).unwrap();
        let key = rsa::RsaPublicKey::from_public_key_pem(about["signaturePublickey"].as_str().unwrap()).unwrap();

        let profile: Value = http::get_json(&format!("{base}/sessionserver/session/minecraft/profile/{uuid}?unsigned=false")).unwrap();
        let property = &profile["properties"][0];
        let value = property["value"].as_str().unwrap();
        let signature = BASE64_STANDARD.decode(property["signature"].as_str().unwrap()).unwrap();
        key.verify(Pkcs1v15Sign::new::<Sha1>(), &Sha1::digest(value.as_bytes()), &signature).unwrap();
        let textures: Value = serde_json::from_slice(&BASE64_STANDARD.decode(value).unwrap()).unwrap();
        assert_eq!(textures["textures"]["SKIN"]["metadata"]["model"], "slim");
        let picture = http::get(textures["textures"]["SKIN"]["url"].as_str().unwrap()).unwrap();
        assert_eq!(crate::hash::sha256(&picture), skin.fingerprint());

        let found = http::post_json(&format!("{base}/api/profiles/minecraft"), &json!(["steve"])).unwrap();
        assert_eq!(found.json::<Value>().unwrap()[0]["id"], uuid.as_str());
        let joined = http::post_json(&format!("{base}/sessionserver/session/minecraft/join"), &json!({})).unwrap();
        assert_eq!(joined.status, 204);
        assert_eq!(http::send("GET", &format!("{base}/textures/outra"), Request::default()).unwrap().status, 404);

        drop(server);
        std::thread::sleep(Duration::from_millis(100));
        assert!(http::get(&base).is_err(), "continua respondendo depois de fechado");
    }
}
