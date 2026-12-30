//! `state.json` (what the launcher remembers) and `settings.json` (preferences), in the
//! same format as previous versions.

use crate::journal::Detail;
use crate::paths::Paths;
use crate::platform;
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};
use std::fs::File;

const FILE: &str = "state.json";

/// The value under `key`, or nothing when it was never written.
pub fn read(paths: &Paths, key: &str) -> Option<Value> {
    load(paths, FILE).ok()?.remove(key)
}

/// Replaces one key and keeps every other. A lock file makes other launchers wait, and the
/// file is replaced in one step, so nothing is lost if the computer turns off mid-write.
pub fn write(paths: &Paths, key: &str, value: Value) -> Result<()> {
    update(paths, FILE, [(key, value)])
}

fn update<'a>(paths: &Paths, name: &str, values: impl IntoIterator<Item = (&'a str, Value)>) -> Result<()> {
    std::fs::create_dir_all(paths.cache())?;
    let lock = File::create(paths.cache().join("state.lock"))?;
    lock.lock()?;
    let mut object = load(paths, name)?;
    object.extend(values.into_iter().map(|(key, value)| (key.to_owned(), value)));
    platform::write_atomic(&paths.data.join(name), &serde_json::to_vec_pretty(&object)?)
}

/// A file that exists but cannot be read is an error: writing over it would lose it.
fn load(paths: &Paths, name: &str) -> Result<Map<String, Value>> {
    let bytes = match std::fs::read(paths.data.join(name)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error.into()),
    };
    match serde_json::from_slice(&bytes).with_context(|| format!("{name} não pôde ser lido."))? {
        Value::Object(object) => Ok(object),
        _ => bail!("{name} não pôde ser lido."),
    }
}

/// What the launcher does when the game opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterLaunch {
    Hide,
    Close,
    Stay,
}

/// The side the launcher opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartOn {
    Last,
    Minecraft,
    Realms,
}

/// The language a game that was never opened starts in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Portuguese,
    English,
    /// The game decides.
    Game,
}

impl Language {
    /// As old versions write it; the new ones convert it by themselves.
    pub fn code(self) -> Option<&'static str> {
        match self {
            Self::Portuguese => Some("pt_BR"),
            Self::English => Some("en_US"),
            Self::Game => None,
        }
    }
}

/// Preferences of the whole launcher.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub after_launch: AfterLaunch,
    pub start_on: StartOn,
    /// Movement in the launcher's own interface.
    pub animations: bool,
    /// Size of the launcher's interface, in percent.
    pub scale: u32,
    pub fullscreen: bool,
    pub window: (u32, u32),
    /// Megabytes for installations without a choice of their own; nothing is automatic.
    pub memory: Option<u32>,
    pub language: Language,
    pub java_arguments: String,
    /// The system serves the game before the other programs.
    pub ahead: bool,
    /// Files downloaded at the same time.
    pub downloads: u32,
    pub log_detail: Detail,
    /// How many sessions of the launcher keep their log.
    pub log_sessions: u32,
    /// The game also writes what it only tells developers.
    pub game_debug: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            after_launch: AfterLaunch::Hide,
            start_on: StartOn::Last,
            animations: true,
            scale: 100,
            fullscreen: false,
            window: (1280, 720),
            memory: None,
            language: Language::Portuguese,
            java_arguments: String::new(),
            ahead: false,
            downloads: 16,
            log_detail: Detail::Everything,
            log_sessions: 10,
            game_debug: false,
        }
    }
}

const STARTS: [(StartOn, &str); 3] = [(StartOn::Last, "last"), (StartOn::Minecraft, "minecraft"), (StartOn::Realms, "realms")];
const LANGUAGES: [(Language, &str); 3] = [(Language::Portuguese, "pt_BR"), (Language::English, "en_US"), (Language::Game, "game")];

/// The sizes the previous launcher accepts too: outside of them, it would refuse the file.
pub const WINDOW: ((u32, u32), (u32, u32)) = ((640, 360), (7680, 4320));

/// `1600x900`, `1600 × 900` or `1600 900`.
pub fn parse_window(text: &str) -> Option<(u32, u32)> {
    let numbers: Vec<u32> =
        text.split(|c: char| !c.is_ascii_digit()).filter(|part| !part.is_empty()).map(|part| part.parse().ok()).collect::<Option<_>>()?;
    let [width, height] = numbers[..] else { return None };
    let ((least_width, least_height), (most_width, most_height)) = WINDOW;
    ((least_width..=most_width).contains(&width) && (least_height..=most_height).contains(&height)).then_some((width, height))
}

impl Settings {
    pub fn load(paths: &Paths) -> Self {
        let object = load(paths, "settings.json").unwrap_or_default();
        let default = Self::default();
        let flag = |key: &str, other: bool| object.get(key).and_then(Value::as_bool).unwrap_or(other);
        let text = |key: &str| object.get(key).and_then(Value::as_str).unwrap_or_default();
        let number = |key: &str, least: u32, most: u32| {
            let value = object.get(key).and_then(Value::as_u64)?;
            (u64::from(least)..=u64::from(most)).contains(&value).then_some(value as u32)
        };
        let ((least_width, least_height), (most_width, most_height)) = WINDOW;
        Self {
            after_launch: match (flag("minimizeOnLaunch", true), flag("closeOnLaunch", false)) {
                (_, true) => AfterLaunch::Close,
                (true, _) => AfterLaunch::Hide,
                (false, _) => AfterLaunch::Stay,
            },
            start_on: STARTS.iter().find(|(_, id)| *id == text("startOn")).map_or(default.start_on, |(start, _)| *start),
            animations: flag("animations", default.animations),
            scale: number("interfaceScale", 80, 200).unwrap_or(default.scale),
            fullscreen: flag("fullscreen", default.fullscreen),
            window: (
                number("windowWidth", least_width, most_width).unwrap_or(default.window.0),
                number("windowHeight", least_height, most_height).unwrap_or(default.window.1),
            ),
            memory: number("defaultMemory", 1024, 65536),
            language: LANGUAGES.iter().find(|(_, id)| *id == text("gameLanguage")).map_or(default.language, |(language, _)| *language),
            java_arguments: text("javaArguments").to_owned(),
            ahead: flag("gameAhead", default.ahead),
            downloads: number("parallelDownloads", 1, 64).unwrap_or(default.downloads),
            log_detail: Detail::ALL.into_iter().find(|detail| detail.id() == text("logDetail")).unwrap_or(default.log_detail),
            log_sessions: number("logSessions", 1, 100).unwrap_or(default.log_sessions),
            game_debug: flag("gameDebugLog", default.game_debug),
        }
    }

    /// Every preference under the name it has in the file.
    pub fn values(&self) -> Vec<(&'static str, Value)> {
        let id = |list: &[(StartOn, &'static str)]| list.iter().find(|(start, _)| *start == self.start_on).map(|(_, id)| *id);
        vec![
            ("minimizeOnLaunch", (self.after_launch != AfterLaunch::Stay).into()),
            ("closeOnLaunch", (self.after_launch == AfterLaunch::Close).into()),
            ("startOn", id(&STARTS).into()),
            ("animations", self.animations.into()),
            ("interfaceScale", self.scale.into()),
            ("fullscreen", self.fullscreen.into()),
            ("windowWidth", self.window.0.into()),
            ("windowHeight", self.window.1.into()),
            ("defaultMemory", self.memory.into()),
            ("gameLanguage", LANGUAGES.iter().find(|(language, _)| *language == self.language).map(|(_, id)| *id).into()),
            ("javaArguments", self.java_arguments.as_str().into()),
            ("gameAhead", self.ahead.into()),
            ("parallelDownloads", self.downloads.into()),
            ("logDetail", self.log_detail.id().into()),
            ("logSessions", self.log_sessions.into()),
            ("gameDebugLog", self.game_debug.into()),
        ]
    }

    /// Writes what is different from `before`.
    pub fn save(&self, paths: &Paths, before: &Self) -> Result<()> {
        let changed: Vec<_> = self.values().into_iter().zip(before.values()).filter(|(new, old)| new != old).collect();
        for ((key, new), (_, old)) in &changed {
            log::info!(target: "config", "{key}: {old} → {new}");
        }
        if changed.is_empty() { Ok(()) } else { update(paths, "settings.json", changed.into_iter().map(|(new, _)| new)) }
    }
}

#[cfg(test)]
pub(crate) fn scratch(name: &str) -> Paths {
    let data = std::env::temp_dir().join(format!("eternal-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    Paths { data }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_key_never_disturbs_another() {
        let paths = scratch("state");
        write(&paths, "nickname", "Steve".into()).unwrap();
        write(&paths, "playtime", serde_json::json!({"totalSeconds": 5})).unwrap();
        write(&paths, "nickname", "Alex".into()).unwrap();
        assert_eq!(read(&paths, "nickname").unwrap(), "Alex");
        assert_eq!(read(&paths, "playtime").unwrap()["totalSeconds"], 5);
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn settings_come_back_as_they_were() {
        let paths = scratch("settings");
        assert_eq!(Settings::load(&paths), Settings::default());
        // Written by the previous launcher, which has other fields.
        std::fs::write(paths.data.join("settings.json"), r#"{"schemaVersion": 1, "minimizeOnLaunch": false, "windowWidth": 100}"#).unwrap();
        let old = Settings::load(&paths);
        assert_eq!((old.after_launch, old.window), (AfterLaunch::Stay, (1280, 720)));
        let new = Settings {
            after_launch: AfterLaunch::Close,
            start_on: StartOn::Realms,
            animations: false,
            scale: 125,
            fullscreen: true,
            window: (1600, 900),
            memory: Some(8192),
            language: Language::Game,
            java_arguments: "-Dx=\"a b\"".into(),
            ahead: true,
            downloads: 4,
            log_detail: Detail::Normal,
            log_sessions: 30,
            game_debug: true,
        };
        new.save(&paths, &old).unwrap();
        assert_eq!(Settings::load(&paths), new);
        let file = std::fs::read_to_string(paths.data.join("settings.json")).unwrap();
        assert!(file.contains("schemaVersion"), "{file}");
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn window_sizes_are_typed_in_many_ways() {
        for text in ["1600x900", "1600 × 900", " 1600 900 ", "1600 por 900"] {
            assert_eq!(parse_window(text), Some((1600, 900)), "{text}");
        }
        for text in ["", "1600", "100x100", "1600x900x2", "99999999999x900"] {
            assert_eq!(parse_window(text), None, "{text}");
        }
    }

    #[test]
    fn a_broken_file_is_kept() {
        let paths = scratch("broken");
        std::fs::write(paths.data.join(FILE), "{quebrado").unwrap();
        assert!(write(&paths, "nickname", "Steve".into()).is_err());
        assert_eq!(std::fs::read_to_string(paths.data.join(FILE)).unwrap(), "{quebrado");
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
