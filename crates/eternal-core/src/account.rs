//! Who is playing: a typed nickname, a Conta Eternal (Drasl) or a Microsoft account.

use crate::accounts;
use crate::download::{Download, download_all};
use crate::hash::{self, Checksum};
use crate::http::{self, Request, Response};
use crate::local_skin::LocalSkin;
use crate::microsoft;
use crate::paths::Paths;
use crate::platform;
use crate::skins;
use crate::task::Task;
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;

const ACCOUNTS_URL: &str = "https://accounts-eternal.ryanbarreto.dev";
const INJECTOR_SHA256: &str = "9c7f4343e6c82034958ffb48c14a2cb0c85928be7283103ce17da00c6d5a7b10";
const INJECTOR_URLS: [&str; 2] = [
    "https://authlib-injector.yushi.moe/artifact/56/authlib-injector-1.2.8.jar",
    "https://github.com/yushijinhun/authlib-injector/releases/download/v1.2.8/authlib-injector-1.2.8.jar",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Account {
    /// No sign-in, for own worlds, the local network and servers with `online-mode=false`.
    Nickname(String),
    Eternal(EternalSession),
    Microsoft(MicrosoftSession),
}

#[derive(Clone, PartialEq)]
pub struct EternalSession {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub client_token: String,
}

#[derive(Clone, PartialEq)]
pub struct MicrosoftSession {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub client_id: String,
    /// Gets a new `access_token` without asking the player.
    pub refresh_token: String,
    /// When `access_token` stops working, in seconds since 1970.
    pub expires: u64,
}

// Tokens never reach a log by accident.
impl std::fmt::Debug for EternalSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EternalSession({})", self.name)
    }
}
impl std::fmt::Debug for MicrosoftSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MicrosoftSession({})", self.name)
    }
}

/// What the game receives about the player.
pub struct Identity {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub client_id: String,
    pub user_type: &'static str,
    /// The `-javaagent:` value that points the game at the group's account server.
    pub java_agent: Option<String>,
    /// Shows the skin of a nickname. The game asks for it for as long as it is open.
    pub skin: Option<LocalSkin>,
}

impl Account {
    pub fn name(&self) -> &str {
        match self {
            Self::Nickname(name) => name,
            Self::Eternal(session) => &session.name,
            Self::Microsoft(session) => &session.name,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Nickname(_) => "Nickname",
            Self::Eternal(_) => "Conta Eternal",
            Self::Microsoft(_) => "Conta Microsoft",
        }
    }

    /// Tells accounts apart. A nickname is the player itself: `steve` and `Steve` have
    /// different inventories.
    pub fn key(&self) -> String {
        match self {
            Self::Nickname(name) => key("nickname", name),
            Self::Eternal(session) => key("eternal", &session.uuid),
            Self::Microsoft(session) => key("microsoft", &session.uuid),
        }
    }

    /// The account with a session that works, kept for the next time. Nothing when the server
    /// that would confirm it does not answer.
    pub(crate) fn renewed(&self, paths: &Paths) -> Result<Option<Self>> {
        let newest = accounts::newest(paths, self);
        let renewed = match &newest {
            Self::Nickname(_) => return Ok(Some(newest)),
            Self::Eternal(session) => confirm(session)?.map(Self::Eternal),
            Self::Microsoft(session) => microsoft::renew(session)?.map(Self::Microsoft),
        };
        if let Some(account) = renewed.as_ref().filter(|account| **account != newest) {
            log::info!(target: "conta", "Sessão renovada: {} ({})", account.name(), account.kind());
            // The game can open all the same; it only asks to sign in again another day.
            if let Err(error) = accounts::renew(paths, account) {
                log::warn!(target: "conta", "A sessão renovada não foi guardada: {error:#}");
            }
        }
        Ok(renewed)
    }

    /// Ends the session on the server, when it answers. The other accounts go on.
    pub fn revoke(&self) {
        let Self::Eternal(session) = self else { return };
        let body = json!({"accessToken": session.access_token, "clientToken": session.client_token}).to_string();
        let request =
            Request { body: Some(("application/json", body.as_bytes())), timeout: Some(Duration::from_secs(5)), ..Request::default() };
        let _ = http::send("POST", &format!("{}/authlib-injector/authserver/invalidate", base_url()), request);
    }

    /// Gets the account ready for the game: checks the session and fetches the agent of a
    /// Conta Eternal. With the account server off, the player still gets in under the same
    /// name and UUID, so worlds carry over.
    pub fn identity(&self, paths: &Paths, task: &Task) -> Result<Identity> {
        log::info!(target: "conta", "Entrando como {} ({})", self.name(), self.kind());
        match self {
            Self::Nickname(name) => {
                let mut identity = offline_identity(name)?;
                if let Some(skin) = skins::of_nickname(paths, name) {
                    task.stage("Preparando a sua skin");
                    // The skin is not worth leaving the player without the game.
                    let shown = injector(paths, task).and_then(|jar| Ok((jar, LocalSkin::start(name, &identity.uuid, &skin)?)));
                    match shown {
                        Ok((jar, server)) => {
                            identity.java_agent = Some(format!("{}={}", jar.display(), server.address()));
                            identity.skin = Some(server);
                        }
                        Err(_) if task.is_cancelled() => task.check()?,
                        Err(error) => log::warn!(target: "conta", "O jogo abre sem a sua skin: {error:#}"),
                    }
                }
                Ok(identity)
            }
            Self::Microsoft(session) => {
                task.stage("Conferindo a Conta Microsoft");
                let session = match self.renewed(paths)? {
                    Some(Self::Microsoft(session)) => session,
                    _ => {
                        log::warn!(target: "conta", "A Microsoft não respondeu. O jogo abre, mas pode não entrar em servidores.");
                        session.clone()
                    }
                };
                Ok(Identity {
                    name: session.name,
                    uuid: session.uuid,
                    access_token: session.access_token,
                    client_id: session.client_id,
                    user_type: "msa",
                    java_agent: None,
                    skin: None,
                })
            }
            Self::Eternal(session) => {
                task.stage("Conferindo a Conta Eternal");
                let Some(Self::Eternal(session)) = self.renewed(paths)? else {
                    log::warn!(target: "conta", "O servidor de contas não respondeu. O jogo abre sem a sessão.");
                    return offline_identity(&session.name);
                };
                let jar = injector(paths, task)?;
                Ok(Identity {
                    name: session.name,
                    uuid: session.uuid,
                    access_token: session.access_token,
                    client_id: String::new(),
                    user_type: "mojang",
                    java_agent: Some(format!("{}={}/authlib-injector", jar.display(), base_url())),
                    skin: None,
                })
            }
        }
    }
}

pub(crate) fn key(kind: &str, who: &str) -> String {
    format!("{kind}:{who}")
}

fn offline_identity(name: &str) -> Result<Identity> {
    if !valid_nickname(name) {
        bail!("Use de 3 a 16 letras, números ou _ no nick.");
    }
    Ok(Identity {
        name: name.to_owned(),
        uuid: offline_uuid(name),
        access_token: "0".to_owned(),
        client_id: String::new(),
        user_type: "legacy",
        java_agent: None,
        skin: None,
    })
}

pub fn valid_nickname(name: &str) -> bool {
    (3..=16).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// The UUID a server with `online-mode=false` gives to this name. The game must use the
/// same one, or the player would find an empty inventory in their own worlds.
pub fn offline_uuid(name: &str) -> String {
    let mut digest = hash::md5(format!("OfflinePlayer:{name}").as_bytes());
    digest[6] = (digest[6] & 0x0F) | 0x30;
    digest[8] = (digest[8] & 0x3F) | 0x80;
    hash::hex(&digest)
}

// ---- Conta Eternal ---------------------------------------------------------------------

/// The account server, or `ETERNAL_ACCOUNTS_URL` when set (local tests).
pub fn base_url() -> String {
    std::env::var("ETERNAL_ACCOUNTS_URL")
        .ok()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| ACCOUNTS_URL.to_owned())
        .trim_end_matches('/')
        .to_owned()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Authentication {
    access_token: String,
    client_token: Option<String>,
    selected_profile: Option<Profile>,
}
#[derive(Deserialize)]
struct Profile {
    id: String,
    name: String,
}

fn parse_authentication(response: &Response, client_token: &str) -> Result<EternalSession> {
    let answer: Authentication = response.json()?;
    crate::journal::hide(&answer.access_token);
    let profile = answer.selected_profile.context("Esta conta ainda não tem um jogador. Crie um no site de contas.")?;
    let uuid = profile.id.replace('-', "").to_ascii_lowercase();
    if uuid.len() != 32 || !uuid.bytes().all(|byte| byte.is_ascii_hexdigit()) || !valid_nickname(&profile.name) {
        bail!("O servidor de contas respondeu de um jeito inesperado.");
    }
    Ok(EternalSession {
        name: profile.name,
        uuid,
        access_token: answer.access_token,
        client_token: answer.client_token.unwrap_or_else(|| client_token.to_owned()),
    })
}

fn auth_error(status: u16) -> anyhow::Error {
    match status {
        401 | 403 => anyhow!("Usuário ou senha incorretos."),
        429 => anyhow!("Muitas tentativas. Espere um pouco e tente de novo."),
        _ => anyhow!("O servidor de contas respondeu com erro {status}. Tente mais tarde."),
    }
}

fn auth(path: &str, body: &serde_json::Value) -> Result<Response> {
    http::post_json(&format!("{}/authlib-injector/authserver/{path}", base_url()), body)
}

/// Signs in. The password is only used here and is never saved.
pub fn sign_in(name: &str, password: &str) -> Result<EternalSession> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| anyhow!("O sistema não gerou um número aleatório."))?;
    let client_token = hash::hex(&random);
    let response = auth(
        "authenticate",
        &json!({"agent": {"name": "Minecraft", "version": 1}, "username": name, "password": password,
                "clientToken": client_token, "requestUser": true}),
    )?;
    if !response.ok() {
        return Err(auth_error(response.status));
    }
    parse_authentication(&response, &client_token)
}

/// Creates an account with a player of the same name.
pub fn register(name: &str, password: &str) -> Result<()> {
    if !valid_nickname(name) {
        bail!("Use de 3 a 16 letras, números ou _ no nick.");
    }
    let response = http::post_json(
        &format!("{}/drasl/api/v3/users", base_url()),
        &json!({"username": name, "password": password, "playerName": name}),
    )?;
    if response.ok() {
        return Ok(());
    }
    if response.status == 429 {
        return Err(auth_error(429));
    }
    let answer: serde_json::Value = response.json().unwrap_or_default();
    bail!(translate(answer["message"].as_str().unwrap_or_default()))
}

/// Drasl's English messages in a player's words.
fn translate(message: &str) -> &'static str {
    let has = |part: &str| message.contains(part);
    if has("username is taken") || has("player name is taken") {
        "Esse nick já tem conta. Se é seu, use Entrar."
    } else if has("Invalid password") && (has("longer") || has("short")) {
        "A senha precisa ter pelo menos 8 caracteres."
    } else if has("Invalid password") {
        "Essa senha não pode ser usada. Tente outra."
    } else if has("Invalid username") || has("Invalid player name") {
        "Use de 3 a 16 letras, números ou _ no nick."
    } else if has("registration") || has("not allowed") {
        "O cadastro está fechado no momento."
    } else {
        "O servidor de contas recusou o pedido. Tente de novo."
    }
}

/// Confirms the token still works, refreshing it once when it expired. Nothing when the
/// server is off.
fn confirm(session: &EternalSession) -> Result<Option<EternalSession>> {
    let tokens = json!({"accessToken": session.access_token, "clientToken": session.client_token});
    match auth("validate", &tokens) {
        Ok(response) if response.ok() => return Ok(Some(session.clone())),
        Ok(response) if response.status < 500 => {}
        _ => return Ok(None),
    }
    let mut request = tokens;
    request["requestUser"] = true.into();
    match auth("refresh", &request) {
        Ok(response) if response.ok() => parse_authentication(&response, &session.client_token).map(Some),
        Ok(response) if response.status < 500 => bail!("Sua sessão expirou. Entre de novo na Conta Eternal."),
        _ => Ok(None),
    }
}

pub(crate) fn session_file(paths: &Paths) -> PathBuf {
    paths.account().join("account.dat")
}

/// Four lines, as in previous versions: name, UUID, client token and the sealed access token.
pub(crate) fn load_session(paths: &Paths) -> Option<EternalSession> {
    let text = std::fs::read_to_string(session_file(paths)).ok()?;
    let mut lines = text.lines();
    let (name, uuid, client_token) = (lines.next()?, lines.next()?, lines.next()?);
    let access_token = platform::unseal(&BASE64_STANDARD.decode(lines.next()?).ok()?).ok()?;
    let access_token = String::from_utf8(access_token).ok()?;
    crate::journal::hide(&access_token);
    (valid_nickname(name) && uuid.len() == 32).then_some(EternalSession {
        name: name.to_owned(),
        uuid: uuid.to_owned(),
        client_token: client_token.to_owned(),
        access_token,
    })
}

pub(crate) fn save_session(paths: &Paths, session: &EternalSession) -> Result<()> {
    let sealed = BASE64_STANDARD.encode(platform::seal(session.access_token.as_bytes())?);
    let text = format!("{}\n{}\n{}\n{sealed}\n", session.name, session.uuid, session.client_token);
    platform::write_private(&session_file(paths), text.as_bytes())
}

/// The pinned authlib-injector, checked every time: it runs inside the game.
fn injector(paths: &Paths, task: &Task) -> Result<PathBuf> {
    let destination = paths.cache().join("authlib-injector").join("authlib-injector-1.2.8.jar");
    let mut download = Download::new(INJECTOR_URLS[0], destination.clone());
    download.urls.push(INJECTOR_URLS[1].to_owned());
    download.checksum = Some(Checksum::Sha256(INJECTOR_SHA256.to_owned()));
    download_all(vec![download], &[], true, task).context("Não deu para preparar o login da Conta Eternal.")?;
    Ok(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nickname_rules() {
        for good in ["abc", "Steve_1", "A234567890123456"] {
            assert!(valid_nickname(good), "{good}");
        }
        for bad in ["", "ab", "A2345678901234567", "com espaço", "joão", "a-b", "nick\n"] {
            assert!(!valid_nickname(bad), "{bad}");
        }
    }

    #[test]
    fn nickname_uuid_is_the_one_servers_calculate() {
        // UUID.nameUUIDFromBytes("OfflinePlayer:Notch") in Java.
        assert_eq!(offline_uuid("Notch"), "b50ad385829d3141a2167e7d7539ba7f");
        assert_ne!(offline_uuid("notch"), offline_uuid("Notch"));
    }

    #[test]
    fn session_survives_and_hides_the_token() {
        let paths = crate::state::scratch("session");
        let session = EternalSession {
            name: "Steve".into(),
            uuid: offline_uuid("Steve"),
            access_token: "segredo-123".into(),
            client_token: "cliente".into(),
        };
        save_session(&paths, &session).unwrap();
        assert_eq!(load_session(&paths), Some(session.clone()));
        assert!(!std::fs::read_to_string(session_file(&paths)).unwrap().contains("segredo-123"));
        assert!(!format!("{session:?}").contains("segredo-123"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(session_file(&paths).metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
