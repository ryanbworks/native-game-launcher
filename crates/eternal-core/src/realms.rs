//! The group's server: modpack, news, ranking and play time.

use crate::account::valid_nickname;
use crate::download::{Download, download_all};
use crate::hash::Checksum;
use crate::http;
use crate::instance::{Instance, Mod};
use crate::paths::{Paths, join_safe};
use crate::platform;
use crate::server_list;
use crate::task::Task;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

const SITE: &str = "https://eternal.ryanbarreto.dev";
pub const ADDRESS: &str = "mc-eternal.ryanbarreto.dev";
const RETIRED_DOMAIN: &str = "aplot.cloud";
/// Mods the launcher put there. Any other jar belongs to the player and is never removed.
const MANAGED: &str = ".eternal-managed-mods";

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub files: Vec<ManifestFile>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct ManifestFile {
    pub path: String,
    pub sha256: String,
    pub size: Option<u64>,
    pub url: Option<String>,
}

impl Manifest {
    pub fn mod_count(&self) -> usize {
        self.files.iter().filter(|file| managed_name(&file.path).is_some()).count()
    }
}

pub fn manifest() -> Result<Manifest> {
    http::get_json(&format!("{SITE}/manifest.json"))
}

/// `mods/Name.jar` gives `name.jar`; anything else is not a mod.
fn managed_name(path: &str) -> Option<String> {
    let name = path.strip_prefix("mods/")?.to_lowercase();
    (!name.contains('/') && name.ends_with(".jar")).then_some(name)
}

/// The mods the player put there, which the launcher never touches. The server's list is
/// asked too, because the first download may not have finished.
pub fn own_mods(paths: &Paths, manifest: Option<&Manifest>) -> Vec<Mod> {
    let record = std::fs::read_to_string(paths.realms_game().join("mods").join(MANAGED)).unwrap_or_default();
    let mut managed: BTreeSet<_> = record.lines().map(str::to_lowercase).collect();
    managed.extend(manifest.into_iter().flat_map(|manifest| &manifest.files).filter_map(|file| managed_name(&file.path)));
    let mut mods = Instance::realms().mods(paths);
    mods.retain(|entry| !managed.contains(&entry.file.to_lowercase()));
    mods
}

/// Brings mods and settings to what the server has. With the server off, whatever was
/// installed before is used.
pub fn sync(game: &Path, repair: bool, task: &Task) -> Result<()> {
    task.stage("Sincronizando os mods do servidor");
    let _ = server_list::ensure(game, "Eternal Realms", ADDRESS, RETIRED_DOMAIN);
    let manifest = match manifest() {
        Ok(manifest) => manifest,
        Err(error) if game.join("mods").join(MANAGED).is_file() => {
            log::warn!(target: "mods", "O servidor não respondeu; ficam os mods que já estavam aqui: {error:#}");
            return Ok(());
        }
        Err(error) => return Err(error.context("O servidor do Eternal Realms não respondeu, e os mods ainda não foram baixados.")),
    };
    let mut downloads = Vec::new();
    let mut expected = BTreeSet::new();
    for file in &manifest.files {
        if file.sha256.len() != 64 || !file.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            bail!("A lista de mods do servidor está quebrada.");
        }
        let encoded: Vec<_> = file.path.split('/').map(http::encode).collect();
        let url = file.url.clone().filter(|url| !url.is_empty()).unwrap_or_else(|| format!("{SITE}/{}", encoded.join("/")));
        let mut download = Download::new(url, join_safe(game, &file.path)?);
        download.checksum = Some(Checksum::Sha256(file.sha256.to_lowercase()));
        download.size = file.size;
        downloads.push(download);
        expected.extend(managed_name(&file.path));
    }
    download_all(downloads, &[], repair, task)?;
    remove_obsolete(&game.join("mods"), &expected)
}

fn remove_obsolete(mods: &Path, expected: &BTreeSet<String>) -> Result<()> {
    if !mods.is_dir() {
        return Ok(());
    }
    if mods.symlink_metadata()?.file_type().is_symlink() {
        bail!("A pasta de mods é um atalho para outro lugar.");
    }
    let record = mods.join(MANAGED);
    let previous = std::fs::read_to_string(&record).unwrap_or_default();
    let previous: BTreeSet<_> = previous.lines().map(str::to_lowercase).collect();
    for entry in std::fs::read_dir(mods)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if entry.file_type()?.is_file() && previous.contains(&name) && !expected.contains(&name) {
            log::info!(target: "mods", "O servidor não usa mais {name}");
            std::fs::remove_file(entry.path()).context("Feche o jogo para atualizar os mods.")?;
        }
    }
    let list: String = expected.iter().map(|name| format!("{name}\n")).collect();
    platform::write_atomic(&record, list.as_bytes())
}

#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub title: String,
    pub body: String,
    pub date: String,
    pub url: Option<String>,
}

pub fn news() -> Result<Vec<News>> {
    let document: Value = http::get_json(&format!("{SITE}/launcher/news.json"))?;
    Ok(parse_news(&document))
}

fn parse_news(document: &Value) -> Vec<News> {
    let text = |item: &Value, key: &str, limit: usize| -> String {
        item[key].as_str().unwrap_or_default().chars().filter(|c| !c.is_control() || *c == '\n').take(limit).collect()
    };
    document["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| News {
            title: text(item, "title", 90),
            body: text(item, "body", 600),
            date: friendly_date(&text(item, "date", 10)),
            url: Some(text(item, "url", 300)).filter(|url| url.starts_with("https://")),
        })
        .filter(|item| !item.title.is_empty())
        .take(20)
        .collect()
}

/// `2026-11-04` as `4 nov 2026`.
pub fn friendly_date(iso: &str) -> String {
    const MONTHS: [&str; 12] = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
    let mut parts = iso.split('-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else { return iso.to_owned() };
    match month.parse::<usize>().ok().and_then(|month| MONTHS.get(month.wrapping_sub(1))) {
        Some(month) => format!("{} {month} {year}", day.trim_start_matches('0')),
        None => iso.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Player {
    pub rank: u32,
    pub name: String,
    pub total_seconds: u64,
    /// In seconds since 1970; missing from servers older than this launcher.
    #[serde(default)]
    pub last_played: Option<u64>,
    #[serde(default)]
    pub online: bool,
}

pub fn ranking() -> Result<Vec<Player>> {
    #[derive(Deserialize)]
    struct Ranking {
        players: Vec<Player>,
    }
    let ranking: Ranking = http::get_json(&format!("{SITE}/api/playtime/leaderboard?limit=200"))?;
    // Anything but a valid nickname is not drawn, whatever the server sent.
    Ok(ranking.players.into_iter().filter(|player| valid_nickname(&player.name)).collect())
}

/// Somebody's time on the server.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seen {
    /// In seconds since 1970; the server writes it while the game is open.
    pub last_played: u64,
    pub total_seconds: u64,
}

impl Seen {
    /// `ontem, 21:14`, or nothing for who never played.
    pub fn when(&self) -> Option<String> {
        let when = UNIX_EPOCH.checked_add(Duration::from_secs(self.last_played)).filter(|_| self.last_played > 0)?;
        Some(platform::local_time(when).friendly())
    }
}

/// When one player was last on the server; nothing for who never was. The ranking already
/// says it about everybody in it, so this is only for the player's own name outside of it.
pub fn last_seen(name: &str) -> Result<Option<Seen>> {
    #[derive(Deserialize)]
    struct Answer {
        you: Option<Seen>,
    }
    if !valid_nickname(name) {
        return Ok(None);
    }
    Ok(http::get_json::<Answer>(&format!("{SITE}/api/playtime/leaderboard?limit=1&player={name}"))?.you)
}

pub fn friendly_duration(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// Runs while the game is open. The launcher only says "still playing"; the server is the
/// one that measures the time.
pub fn track_play_time(name: &str, playing: &Task) {
    let call = |path: &str, body: Value| -> Option<Value> {
        let response = http::post_json(&format!("{SITE}/api/playtime/{path}"), &body).ok()?;
        response.ok().then(|| response.json().ok())?
    };
    let wait = |seconds: u64| {
        for _ in 0..seconds * 2 {
            if playing.is_cancelled() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    };
    let mut token = None;
    let mut interval = 60;
    while !playing.is_cancelled() {
        if let Some(current) = &token {
            // Expired or replaced: the next turn opens another session.
            if call("session/heartbeat", json!({"token": current})).is_none() {
                token = None;
            }
        } else if let Some(answer) = call("session/start", json!({"nickname": name})) {
            token = answer["token"].as_str().map(str::to_owned);
            interval = answer["heartbeatSeconds"].as_u64().unwrap_or(60).clamp(15, 300);
        }
        wait(interval);
    }
    if let Some(token) = token {
        let body = json!({"token": token}).to_string();
        let request = http::Request {
            body: Some(("application/json", body.as_bytes())),
            timeout: Some(Duration::from_secs(2)),
            ..http::Request::default()
        };
        let _ = http::send("POST", &format!("{SITE}/api/playtime/session/end"), request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scratch;

    #[test]
    fn only_mods_from_the_server_are_removed() {
        let paths = scratch("realms");
        let mods = paths.data.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        for name in ["Velho.jar", "novo.jar", "meu-minimapa.jar"] {
            std::fs::write(mods.join(name), "x").unwrap();
        }
        std::fs::write(mods.join(MANAGED), "velho.jar\nnovo.jar\n").unwrap();
        remove_obsolete(&mods, &["novo.jar".to_owned()].into()).unwrap();
        assert!(!mods.join("Velho.jar").exists());
        assert!(mods.join("novo.jar").exists() && mods.join("meu-minimapa.jar").exists());
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn the_players_mods_are_told_apart() {
        let paths = scratch("own-mods");
        let mods = paths.realms_game().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        for name in ["Create.jar", "novo.jar", "minimapa.jar", "zoom.jar.disabled"] {
            std::fs::write(mods.join(name), "x").unwrap();
        }
        std::fs::write(mods.join(MANAGED), "create.jar\n").unwrap();
        let file = ManifestFile { path: "mods/Novo.jar".into(), sha256: String::new(), size: None, url: None };
        let own = own_mods(&paths, Some(&Manifest { files: vec![file] }));
        let own: Vec<_> = own.iter().map(|entry| (entry.file.as_str(), entry.enabled)).collect();
        assert_eq!(own, [("minimapa.jar", true), ("zoom.jar", false)]);
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn the_ranking_of_an_older_server_is_read_too() {
        let old: Player = serde_json::from_value(json!({"rank": 1, "name": "Alex", "totalSeconds": 60, "online": true})).unwrap();
        assert_eq!((old.last_played, old.online), (None, true));
        let new: Player = serde_json::from_value(json!({"rank": 1, "name": "Alex", "totalSeconds": 60, "lastPlayed": 90})).unwrap();
        assert_eq!(new.last_played, Some(90));
    }

    #[test]
    fn news_are_cleaned() {
        let news = parse_news(&json!({"items": [
            {"title": "Oi\u{7}", "date": "2026-11-04", "body": "a\nb", "url": "javascript:alert(1)"},
            {"title": "", "body": "sem título"}]}));
        assert_eq!(news, [News { title: "Oi".into(), body: "a\nb".into(), date: "4 nov 2026".into(), url: None }]);
    }

    #[test]
    fn durations_read_like_people_say() {
        assert_eq!(friendly_duration(59), "0 min");
        assert_eq!(friendly_duration(3600), "1 h");
        assert_eq!(friendly_duration(668_443), "185 h 40 min");
    }
}
