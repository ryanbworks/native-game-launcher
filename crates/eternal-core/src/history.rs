//! One log for each time a game was opened, so that one never erases the other. The first
//! lines say which game it was, who played and when; the last one says how it ended.

use crate::instance::Instance;
use crate::journal;
use crate::paths::Paths;
use crate::platform::{self, Moment};
use anyhow::{Context, Result};
use log::Level;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const START: &str = "launcher-console-";
/// The only file there was before each time had its own.
const SINGLE: &str = "launcher-console.log";

/// One time a game was open.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub file: PathBuf,
    /// The installation, as it was called then.
    pub name: String,
    pub version: String,
    /// `Fabric com Sodium`.
    pub about: String,
    pub player: String,
    pub when: Moment,
    /// Nothing while the game is open, or when the launcher closed before it.
    pub end: Option<End>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct End {
    pub ok: bool,
    /// `32 min`.
    pub lasted: String,
}

fn folder(paths: &Paths, instance: &Instance) -> PathBuf {
    instance.game_dir(paths).join("logs")
}

/// The logs of an installation, the newest first.
pub fn files(paths: &Paths, instance: &Instance) -> Vec<PathBuf> {
    let folder = folder(paths, instance);
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|file| moment(file).is_some())
        .collect();
    files.sort_by(|one, other| other.cmp(one));
    files.extend(Some(folder.join(SINGLE)).filter(|file| file.is_file()));
    files
}

/// The last one, or where there would be one.
pub fn newest(paths: &Paths, instance: &Instance) -> PathBuf {
    files(paths, instance).into_iter().next().unwrap_or_else(|| folder(paths, instance).join(SINGLE))
}

fn moment(file: &Path) -> Option<Moment> {
    Moment::from_file_name(file.file_stem()?.to_str()?.strip_prefix(START)?)
}

/// Opens a new log for a game that is about to start and keeps `keep` of them, this one
/// included.
pub fn create(paths: &Paths, instance: &Instance, player: &str, keep: usize) -> Result<(PathBuf, File)> {
    let folder = folder(paths, instance);
    std::fs::create_dir_all(&folder)?;
    for old in files(paths, instance).into_iter().skip(keep.saturating_sub(1)) {
        let _ = std::fs::remove_file(old);
    }
    let now = platform::local_time(SystemTime::now());
    let name = now.file_name();
    let (path, mut file) = (1..100)
        .find_map(|count| {
            let path = folder.join(if count == 1 { format!("{START}{name}.log") } else { format!("{START}{name}-{count}.log") });
            Some((path.clone(), File::create_new(path).ok()?))
        })
        .context("Não deu para gravar o registro do jogo.")?;
    let about = format!("{}\nMinecraft {}\n{}\n{player}", instance.name, instance.version, instance.description());
    file.write_all(journal::line(now, Level::Info, "launcher", &about).as_bytes())?;
    Ok((path, file))
}

/// Writes how the game ended.
pub fn close(file: &Path, ok: bool, lasted: &str, why: &str) {
    let (level, text) = if ok {
        (Level::Info, format!("Fechou normalmente depois de {lasted}"))
    } else {
        (Level::Error, format!("Fechou com erro depois de {lasted}, {why}"))
    };
    let line = journal::line(platform::local_time(SystemTime::now()), level, "launcher", &text);
    // The game may have stopped in the middle of a line.
    let written = OpenOptions::new().append(true).open(file).and_then(|mut file| file.write_all(format!("\n{line}").as_bytes()));
    if let Err(error) = written {
        log::warn!(target: "jogo", "O fim do jogo não foi para {}: {error}", file.display());
    }
}

/// What a log says about itself. The old ones say nothing, so the installation answers.
pub fn read(file: &Path, instance: &Instance) -> Opened {
    let head = part(file, SeekFrom::Start(0));
    let mut head = head.lines();
    let named = moment(file).and_then(|_| head.next()?.split_once("] [launcher] ").map(|(_, name)| name.to_owned()));
    let known = named.is_some();
    let mut next = || if known { head.next().unwrap_or_default().trim().to_owned() } else { String::new() };
    let (version, about, player) = (next(), next(), next());
    let when = moment(file).or_else(|| Some(platform::local_time(file.metadata().ok()?.modified().ok()?)));
    let tail = part(file, SeekFrom::End(-4096));
    let end = tail.lines().rev().find_map(|line| {
        let (_, text) = line.split_once("] [launcher] Fechou ")?;
        let (how, rest) = text.split_once(" depois de ")?;
        Some(End { ok: how == "normalmente", lasted: rest.split(',').next().unwrap_or_default().to_owned() })
    });
    Opened {
        file: file.to_owned(),
        name: named.unwrap_or_else(|| instance.name.clone()),
        version: if known { version.trim_start_matches("Minecraft ").to_owned() } else { instance.version.clone() },
        about: if known { about } else { instance.description() },
        player,
        when: when.unwrap_or_default(),
        end,
    }
}

/// 4 KB from the beginning or from the end.
fn part(file: &Path, from: SeekFrom) -> String {
    let mut bytes = Vec::new();
    if let Ok(mut file) = File::open(file) {
        // A file smaller than that is read whole.
        if file.seek(from).is_err() {
            let _ = file.rewind();
        }
        let _ = file.take(4096).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scratch;

    #[test]
    fn each_time_has_its_own_log() {
        let paths = scratch("history");
        let mut instance = Instance::create(&paths, "Skyblock", "1.8.9", None, None, "").unwrap();
        let single = folder(&paths, &instance).join(SINGLE);
        std::fs::create_dir_all(single.parent().unwrap()).unwrap();
        std::fs::write(&single, "[21:04:10] [main/INFO]: Setting user: Steve\n").unwrap();
        assert_eq!(newest(&paths, &instance), single);

        let (first, mut file) = create(&paths, &instance, "Alex", 10).unwrap();
        file.write_all(b"[21:04:10] [main/INFO]: Oi").unwrap();
        let open = read(&first, &instance);
        assert_eq!((open.name.as_str(), open.version.as_str(), open.about.as_str()), ("Skyblock", "1.8.9", "Sem mods"));
        assert_eq!((open.player.as_str(), open.end), ("Alex", None));
        assert_eq!(open.when.day_name(), "Hoje");
        close(&first, false, "3 min", "código 1. Faltou memória para o jogo.");

        // The installation changed since then, and its old logs still say what it was.
        instance.name = "Outro nome".into();
        let (second, _) = create(&paths, &instance, "Alex", 10).unwrap();
        close(&second, true, "1 h 2 min", "");
        assert_eq!(read(&first, &instance).name, "Skyblock");
        assert_eq!(read(&first, &instance).end, Some(End { ok: false, lasted: "3 min".into() }));
        assert_eq!(read(&second, &instance).end, Some(End { ok: true, lasted: "1 h 2 min".into() }));
        assert_eq!(read(&single, &instance).name, "Outro nome", "o antigo não diz nada sobre si");
        assert_eq!(files(&paths, &instance).len(), 3);
        create(&paths, &instance, "Alex", 2).unwrap();
        assert_eq!(files(&paths, &instance).len(), 2);
        assert!(!single.exists(), "o mais velho sai primeiro");
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
