//! Microsoft sign-in with a code typed in the browser. The launcher never sees the password.
//! Afterwards, Microsoft's own renewal token keeps the account signed in.

use crate::account::MicrosoftSession;
use crate::http::{self, Request, Response};
use crate::instance::now;
use crate::journal;
use crate::task::Task;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const CLIENT_ID: &str = "0e262947-bda1-46dc-b648-e1dae22f854e";
const SCOPE: &str = "XboxLive.signin offline_access";
/// Minecraft's session lasts a day. One with less than this left is renewed before playing,
/// so it does not end in the middle of the game.
const MARGIN: u64 = 6 * 3600;

#[derive(Clone, Debug)]
pub struct DeviceCode {
    pub address: String,
    pub code: String,
}

struct Servers {
    login: String,
    xbox: String,
    xsts: String,
    minecraft: String,
}

impl Default for Servers {
    fn default() -> Self {
        Self {
            login: "https://login.microsoftonline.com/consumers/oauth2/v2.0".to_owned(),
            xbox: "https://user.auth.xboxlive.com".to_owned(),
            xsts: "https://xsts.auth.xboxlive.com".to_owned(),
            minecraft: "https://api.minecraftservices.com".to_owned(),
        }
    }
}

/// The server answered no, so trying again later would not help.
#[derive(Debug)]
struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Refused {}

fn client_id() -> String {
    std::env::var("ETERNAL_LAUNCHER_MICROSOFT_CLIENT_ID")
        .ok()
        .filter(|id| (2..128).contains(&id.len()))
        .unwrap_or_else(|| CLIENT_ID.to_owned())
}

fn form(url: &str, fields: &[(&str, &str)]) -> Result<Response> {
    let body: Vec<_> = fields.iter().map(|(key, value)| format!("{key}={}", http::encode(value))).collect();
    let body = body.join("&");
    let request = Request { body: Some(("application/x-www-form-urlencoded", body.as_bytes())), ..Request::default() };
    http::send("POST", url, request)
}

fn text(value: &Value, key: &str) -> Result<String> {
    value[key].as_str().map(str::to_owned).context("A Microsoft respondeu de um jeito inesperado.")
}

/// The server is off or asking for calm, which says nothing about the account.
fn passing(status: u16) -> bool {
    status == 429 || status >= 500
}

fn step(name: &str, response: Response) -> Result<Value> {
    if response.ok() {
        return response.json();
    }
    if response.status == 403 && String::from_utf8_lossy(&response.body).contains("Invalid app registration") {
        bail!(Refused("A Microsoft ainda não liberou o Eternal Launcher para contas originais. Use Nickname ou Conta Eternal.".to_owned()));
    }
    let problem = format!("Não deu para {name} (erro {}).", response.status);
    if passing(response.status) { bail!(problem) } else { bail!(Refused(problem)) }
}

/// Runs the whole sign-in; `show` receives the code the player types in the browser.
pub fn sign_in(task: &Task, show: impl FnOnce(DeviceCode)) -> Result<MicrosoftSession> {
    let (servers, id) = (Servers::default(), client_id());
    let device = step("pedir o código de login", form(&format!("{}/devicecode", servers.login), &[("client_id", &id), ("scope", SCOPE)])?)?;
    let device_code = text(&device, "device_code")?;
    show(DeviceCode { address: text(&device, "verification_uri")?, code: text(&device, "user_code")? });

    let deadline = Instant::now() + Duration::from_secs(device["expires_in"].as_u64().unwrap_or(900));
    let mut interval = device["interval"].as_u64().unwrap_or(5).max(1);
    loop {
        for _ in 0..interval * 4 {
            task.check()?;
            std::thread::sleep(Duration::from_millis(250));
        }
        if Instant::now() > deadline {
            bail!("O código expirou. Tente de novo.");
        }
        let response = form(
            &format!("{}/token", servers.login),
            &[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("client_id", &id), ("device_code", &device_code)],
        )?;
        let answer: Value = response.json()?;
        if response.ok() {
            return enter(&servers, &id, &answer);
        }
        match answer["error"].as_str().unwrap_or_default() {
            "authorization_pending" => {}
            "slow_down" => interval += 5,
            "access_denied" | "authorization_declined" => bail!("Login cancelado."),
            _ => bail!("A Microsoft recusou o login. Tente de novo."),
        }
    }
}

/// From Microsoft's answer to a session in the game.
fn enter(servers: &Servers, id: &str, answer: &Value) -> Result<MicrosoftSession> {
    let token = text(answer, "access_token")?;
    let refresh_token = answer["refresh_token"].as_str().unwrap_or_default().to_owned();
    journal::hide(&token);
    journal::hide(&refresh_token);
    let xbox = step(
        "entrar no Xbox Live",
        http::post_json(
            &format!("{}/user/authenticate", servers.xbox),
            &json!({"Properties": {"AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("d={token}")},
                    "RelyingParty": "http://auth.xboxlive.com", "TokenType": "JWT"}),
        )?,
    )?;
    let xsts = step(
        "autorizar o Xbox",
        http::post_json(
            &format!("{}/xsts/authorize", servers.xsts),
            &json!({"Properties": {"SandboxId": "RETAIL", "UserTokens": [text(&xbox, "Token")?]},
                    "RelyingParty": "rp://api.minecraftservices.com/", "TokenType": "JWT"}),
        )?,
    )?;
    let user_hash = text(&xsts["DisplayClaims"]["xui"][0], "uhs")?;
    let minecraft = step(
        "entrar no Minecraft",
        http::post_json(
            &format!("{}/authentication/login_with_xbox", servers.minecraft),
            &json!({"identityToken": format!("XBL3.0 x={user_hash};{}", text(&xsts, "Token")?)}),
        )?,
    )?;
    let access_token = text(&minecraft, "access_token")?;
    journal::hide(&access_token);
    let request = Request { bearer: Some(&access_token), ..Request::default() };
    let profile = http::send("GET", &format!("{}/minecraft/profile", servers.minecraft), request)?;
    if profile.status == 404 {
        bail!(Refused("Esta conta não tem o Minecraft: Java Edition.".to_owned()));
    }
    let profile = step("ler o seu perfil no Minecraft", profile)?;
    Ok(MicrosoftSession {
        name: text(&profile, "name")?,
        uuid: text(&profile, "id")?,
        access_token,
        client_id: id.to_owned(),
        refresh_token,
        expires: now() + minecraft["expires_in"].as_u64().unwrap_or(86_400),
    })
}

/// The same account with a session that lasts. Nothing when Microsoft does not answer, which
/// must not keep anybody from their own worlds.
pub(crate) fn renew(session: &MicrosoftSession) -> Result<Option<MicrosoftSession>> {
    renew_with(&Servers::default(), session)
}

fn renew_with(servers: &Servers, session: &MicrosoftSession) -> Result<Option<MicrosoftSession>> {
    const EXPIRED: &str = "Sua sessão expirou. Entre de novo na Conta Microsoft.";
    if !session.access_token.is_empty() && session.expires > now() + MARGIN {
        return Ok(Some(session.clone()));
    }
    if session.refresh_token.is_empty() {
        bail!(EXPIRED);
    }
    let fields =
        [("grant_type", "refresh_token"), ("client_id", &session.client_id), ("refresh_token", &session.refresh_token), ("scope", SCOPE)];
    let Ok(response) = form(&format!("{}/token", servers.login), &fields) else { return Ok(None) };
    if passing(response.status) {
        return Ok(None);
    }
    if !response.ok() {
        bail!(EXPIRED);
    }
    match enter(servers, &session.client_id, &response.json()?) {
        Ok(mut renewed) => {
            if renewed.refresh_token.is_empty() {
                renewed.refresh_token.clone_from(&session.refresh_token);
            }
            Ok(Some(renewed))
        }
        Err(error) if error.is::<Refused>() => Err(error),
        Err(error) => {
            log::warn!(target: "conta", "A sessão da Microsoft não foi renovada: {error:#}");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::fake;

    fn session(expires: u64) -> MicrosoftSession {
        MicrosoftSession {
            name: "Antigo".into(),
            uuid: "0123456789abcdef0123456789abcdef".into(),
            access_token: "sessao-velha-1".into(),
            client_id: "aplicativo".into(),
            refresh_token: "renovar-velho-1".into(),
            expires,
        }
    }

    fn at(address: &str) -> Servers {
        Servers { login: address.into(), xbox: address.into(), xsts: address.into(), minecraft: address.into() }
    }

    const STEPS: [(&str, u16, &str); 5] = [
        ("/token", 200, r#"{"access_token": "da-microsoft-1", "refresh_token": "renovar-novo-1"}"#),
        ("/user/authenticate", 200, r#"{"Token": "do-xbox"}"#),
        ("/xsts/authorize", 200, r#"{"Token": "do-xsts", "DisplayClaims": {"xui": [{"uhs": "77"}]}}"#),
        ("/authentication/login_with_xbox", 200, r#"{"access_token": "sessao-nova-1", "expires_in": 86400}"#),
        ("/minecraft/profile", 200, r#"{"id": "0123456789abcdef0123456789abcdef", "name": "NomeNovo"}"#),
    ];

    #[test]
    fn a_session_that_lasts_is_left_alone() {
        // Nobody answers at this address, so asking would fail.
        let good = session(now() + 20 * 3600);
        assert_eq!(renew_with(&at("http://127.0.0.1:9"), &good).unwrap(), Some(good));
    }

    #[test]
    fn an_old_session_is_renewed_without_the_player() {
        let server = fake::serve(&STEPS);
        let renewed = renew_with(&at(&server.address), &session(now() + 60)).unwrap().unwrap();
        assert_eq!(
            (renewed.name.as_str(), renewed.access_token.as_str(), renewed.refresh_token.as_str()),
            ("NomeNovo", "sessao-nova-1", "renovar-novo-1")
        );
        assert!(renewed.expires > now() + 80_000);
        let asked = server.asked();
        assert!(asked[0].contains("grant_type=refresh_token&client_id=aplicativo&refresh_token=renovar-velho-1"), "{}", asked[0]);
        assert!(asked[3].contains("XBL3.0 x=77;do-xsts"), "{}", asked[3]);
        assert!(asked[4].to_lowercase().contains("authorization: bearer sessao-nova-1"), "{}", asked[4]);
    }

    #[test]
    fn a_server_that_is_off_is_not_the_players_fault() {
        assert_eq!(renew_with(&at("http://127.0.0.1:9"), &session(0)).unwrap(), None);
        let mut steps = STEPS;
        steps[3] = ("/authentication/login_with_xbox", 503, "");
        let server = fake::serve(&steps);
        assert_eq!(renew_with(&at(&server.address), &session(0)).unwrap(), None);
    }

    #[test]
    fn a_refusal_asks_to_sign_in_again() {
        let server = fake::serve(&[("/token", 400, r#"{"error": "invalid_grant"}"#)]);
        assert!(renew_with(&at(&server.address), &session(0)).unwrap_err().to_string().contains("Entre de novo"));
        let mut steps = STEPS;
        steps[4] = ("/minecraft/profile", 404, "{}");
        let server = fake::serve(&steps);
        assert!(renew_with(&at(&server.address), &session(0)).unwrap_err().to_string().contains("não tem o Minecraft"));
        assert!(renew_with(&at(""), &MicrosoftSession { refresh_token: String::new(), ..session(0) }).is_err());
    }
}
