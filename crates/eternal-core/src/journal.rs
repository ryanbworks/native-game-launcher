//! The launcher's own log: one file per session, with what is needed to understand what went
//! wrong on someone else's computer.
//!
//! Every part of the launcher writes through the `log` crate and uses one of [`AREAS`] as the
//! target. The network never writes bodies nor headers, and [`mask`] takes out any secret
//! that still arrives here.

use crate::paths::Paths;
use crate::platform::{self, Moment};
use anyhow::{Context, Result};
use log::{Level, LevelFilter, Log, Metadata, Record};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// What the launcher itself writes about. Anything else comes from a library, and only its
/// complaints are kept.
pub const AREAS: [&str; 9] = ["launcher", "config", "conta", "rede", "arquivos", "preparo", "mods", "jogo", "tela"];

/// Past this size only problems are written, so a loop never fills the disk.
const LIMIT: u64 = 32 * 1024 * 1024;

/// How much is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    Normal,
    Detailed,
    Everything,
}

impl Detail {
    pub const ALL: [Self; 3] = [Self::Normal, Self::Detailed, Self::Everything];

    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Detailed => "Detalhado",
            Self::Everything => "Tudo",
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Detailed => "detalhado",
            Self::Everything => "tudo",
        }
    }
    fn filter(self) -> LevelFilter {
        match self {
            Self::Normal => LevelFilter::Info,
            Self::Detailed => LevelFilter::Debug,
            Self::Everything => LevelFilter::Trace,
        }
    }
}

/// The names of the levels, as written in the file.
pub const LEVELS: [(Level, &str); 5] =
    [(Level::Error, "ERRO"), (Level::Warn, "AVISO"), (Level::Info, "INFO"), (Level::Debug, "DETALHE"), (Level::Trace, "MINUCIA")];

pub fn level_name(level: Level) -> &'static str {
    LEVELS.iter().find(|(other, _)| *other == level).map_or("INFO", |(_, name)| name)
}

struct Session {
    file: File,
    path: PathBuf,
    written: u64,
}

struct Journal {
    session: Mutex<Option<Session>>,
}

static JOURNAL: Journal = Journal { session: Mutex::new(None) };
static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());

impl Log for Journal {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= Level::Warn || AREAS.contains(&metadata.target())
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let area = record.target().split("::").next().unwrap_or_default();
        let text = line(platform::local_time(SystemTime::now()), record.level(), area, &record.args().to_string());
        let Ok(mut session) = self.session.lock() else { return };
        let Some(session) = session.as_mut().filter(|session| session.written < LIMIT || record.level() <= Level::Warn) else { return };
        session.written += text.len() as u64;
        // There is nobody to tell when the log itself cannot be written.
        let _ = session.file.write_all(text.as_bytes());
        if session.written >= LIMIT && record.level() > Level::Warn {
            let _ = session.file.write_all("    O registro ficou grande demais. Daqui em diante, só avisos e erros.\n".as_bytes());
        }
    }

    fn flush(&self) {}
}

/// One entry of the file. The lines after the first one are pushed to the right, which is how
/// they are told apart from the next entry.
pub(crate) fn line(when: Moment, level: Level, area: &str, text: &str) -> String {
    let text = mask(text.trim_end()).replace("\r\n", "\n").replace('\n', "\n    ");
    format!("{when} [{}] [{area}] {text}\n", level_name(level))
}

/// Opens the file of this session and keeps `sessions` of them, this one included.
pub fn start(paths: &Paths, detail: Detail, sessions: usize) -> Result<PathBuf> {
    let folder = paths.logs();
    std::fs::create_dir_all(&folder).context("Não deu para criar a pasta de registros.")?;
    prune(&folder, sessions.saturating_sub(1));
    let name = platform::local_time(SystemTime::now()).file_name();
    let (path, file) = (1..100)
        .find_map(|count| {
            let path = folder.join(if count == 1 { format!("launcher-{name}.log") } else { format!("launcher-{name}-{count}.log") });
            Some((path.clone(), File::create_new(path).ok()?))
        })
        .context("Não deu para criar o registro.")?;
    *JOURNAL.session.lock().unwrap_or_else(|broken| broken.into_inner()) = Some(Session { file, path: path.clone(), written: 0 });
    if log::set_logger(&JOURNAL).is_ok() {
        note_panics();
    }
    set_detail(detail);
    Ok(path)
}

pub fn set_detail(detail: Detail) {
    log::set_max_level(detail.filter());
}

/// The file being written, or nothing when there is no log in this session.
pub fn current() -> Option<PathBuf> {
    JOURNAL.session.lock().ok()?.as_ref().map(|session| session.path.clone())
}

/// The launcher closes at once when something breaks inside it; the reason is written first.
fn note_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let thread = std::thread::current();
        log::error!(target: "launcher", "O launcher quebrou na parte {:?}: {panic}", thread.name().unwrap_or("sem nome"));
        usual(panic);
    }));
}

/// The files of every session, the newest first.
pub fn sessions(folder: &Path) -> Vec<PathBuf> {
    // Only names in the exact shape written here: other launchers may keep files in this folder.
    let ours = |name: &str| {
        let date = name.strip_prefix("launcher-").and_then(|rest| rest.strip_suffix(".log"))?;
        let shape = |(index, byte): (usize, u8)| if [4, 7, 10, 13, 16, 19].contains(&index) { byte == b'-' } else { byte.is_ascii_digit() };
        (date.len() >= 19 && date.bytes().enumerate().all(shape)).then_some(())
    };
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().and_then(|name| name.to_str()).and_then(ours).is_some())
        .collect();
    files.sort_by(|one, other| other.cmp(one));
    files
}

fn prune(folder: &Path, keep: usize) {
    for old in sessions(folder).into_iter().skip(keep) {
        let _ = std::fs::remove_file(old);
    }
}

/// From now on, this never appears in the log nor in what is prepared for sending.
pub fn hide(secret: &str) {
    // The "0" of an offline account is no secret, and hiding it would erase every zero.
    if secret.len() >= 12
        && let Ok(mut secrets) = SECRETS.lock()
        && !secrets.iter().any(|known| known == secret)
    {
        secrets.push(secret.to_owned());
    }
}

const HIDDEN: &str = "<oculto>";

/// Takes out sessions and passwords: the known ones and whatever looks like one, because old
/// versions of the game write the session in their own log.
pub fn mask(text: &str) -> String {
    let mut text = text.to_owned();
    if let Ok(secrets) = SECRETS.lock() {
        for secret in secrets.iter().filter(|secret| text.contains(secret.as_str())).collect::<Vec<_>>() {
            text = text.replace(secret, HIDDEN);
        }
    }
    let word = |byte: u8| byte.is_ascii_alphanumeric() || b"._-+/=".contains(&byte);
    for (marker, least) in [("token:", 12), ("accessToken", 12), ("eyJ", 40)] {
        let mut from = 0;
        while let Some(found) = text[from..].find(marker) {
            // The marker of a JWT is its own beginning; the others come before the secret.
            let after = from + found + if marker == "eyJ" { 0 } else { marker.len() };
            let start = after + text[after..].bytes().take_while(|byte| b" ,:=\"'[".contains(byte)).count();
            let end = start + text[start..].bytes().take_while(|byte| word(*byte)).count();
            from = end.max(from + found + marker.len());
            if end - start >= least {
                text.replace_range(start..end, HIDDEN);
                from = start + HIDDEN.len();
            }
        }
    }
    text
}

/// [`mask`] and, besides, the name of the player's own folder on the computer. For what leaves
/// this computer.
pub fn share(text: &str) -> String {
    let mut text = mask(text);
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    if home.len() > 3 {
        let short = if cfg!(windows) { "%USERPROFILE%" } else { "~" };
        for shape in [home.replace('\\', "\\\\"), home.replace('\\', "/"), home] {
            text = text.replace(&shape, short);
        }
    }
    text
}

/// What is known about the computer and the launcher, written when it opens.
pub fn introduce(paths: &Paths) -> String {
    let mut text = format!("Eternal Launcher {}", crate::LAUNCHER_VERSION);
    let program = std::env::current_exe().map(|path| path.display().to_string()).unwrap_or_default();
    let build = if cfg!(debug_assertions) { "de desenvolvimento" } else { "final" };
    let mut facts = vec![("Compilação", build.to_owned()), ("Programa", program), ("Dados", paths.data.display().to_string())];
    facts.extend(platform::describe(&paths.data));
    for (name, value) in facts {
        let _ = write!(text, "\n{name}: {value}");
    }
    text
}

/// A size the way people say it.
pub fn size(bytes: u64) -> String {
    let (value, unit) = match bytes {
        0..1024 => return format!("{bytes} B"),
        1024..1_048_576 => (bytes as f64 / 1024.0, "KB"),
        1_048_576..1_073_741_824 => (bytes as f64 / 1_048_576.0, "MB"),
        _ => (bytes as f64 / 1_073_741_824.0, "GB"),
    };
    format!("{value:.1} {unit}").replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scratch;

    #[test]
    fn secrets_never_reach_the_file() {
        hide("chave-muito-secreta");
        let jwt = format!("eyJ{}", "a1B2.".repeat(20));
        for (before, after) in [
            ("x chave-muito-secreta y".to_owned(), "x <oculto> y"),
            ("(Session ID is token:abcdef0123456789:5627dd98)".to_owned(), "(Session ID is token:<oculto>:5627dd98)"),
            ("--accessToken, abcdef0123456789, --version".to_owned(), "--accessToken, <oculto>, --version"),
            ("{\"accessToken\":\"abcdef0123456789\"}".to_owned(), "{\"accessToken\":\"<oculto>\"}"),
            (format!("achei {jwt} aqui"), "achei <oculto> aqui"),
            // The offline session is always 0 and tells which account was in use.
            ("(Session ID is token:0:5627dd98)".to_owned(), "(Session ID is token:0:5627dd98)"),
            ("token: accessToken".to_owned(), "token: accessToken"),
            ("coração eyJ não".to_owned(), "coração eyJ não"),
        ] {
            assert_eq!(mask(&before), after);
        }
        hide("0");
        assert_eq!(mask("10 de 100"), "10 de 100");
    }

    #[test]
    fn the_home_folder_does_not_leave_the_computer() {
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        for text in [format!("{home}/x"), home.replace('\\', "/"), home.replace('\\', "\\\\")] {
            assert!(!share(&text).contains(&home) && share(&text).len() < text.len() + 8, "{}", share(&text));
        }
    }

    #[test]
    fn old_sessions_go_away_and_other_files_stay() {
        let folder = scratch("journal").logs();
        std::fs::create_dir_all(&folder).unwrap();
        let days = ["launcher-2026-12-27-10-00-00.log", "launcher-2026-12-28-10-00-00.log", "launcher-2026-12-28-10-00-00-2.log"];
        for name in days.iter().chain(&["launcher.log", "launcher-antigo.log", "loader-installer.log"]) {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        prune(&folder, 1);
        assert_eq!(sessions(&folder).len(), 1);
        assert!(!folder.join(days[0]).exists());
        assert!(folder.join("launcher.log").exists() && folder.join("launcher-antigo.log").exists());
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn sizes_read_like_people_say() {
        assert_eq!([size(12), size(1536), size(5 << 20), size(3 << 30)], ["12 B", "1,5 KB", "5,0 MB", "3,0 GB"]);
    }
}
