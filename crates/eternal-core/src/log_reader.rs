//! Reads the logs for the launcher's own screen: the launcher's, the game's and the
//! installers'. A log can still be growing while it is read.

use crate::history::{self, End, Opened};
use crate::instance::Instance;
use crate::journal::{self, LEVELS};
use crate::paths::Paths;
use crate::platform::{self, Moment};
use anyhow::{Context, Result};
use log::Level;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Only the end of a huge log is read: that is where the problem is.
const TAIL: u64 = 4 * 1024 * 1024;
/// More than this and the oldest entries leave the memory.
const ENTRIES: usize = 60_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// `03:10:22.145`, or empty when the program did not say.
    pub time: String,
    pub level: Level,
    /// The part of the program that wrote it.
    pub area: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Launcher,
    Game,
    Installers,
}

impl Source {
    pub const ALL: [Self; 3] = [Self::Launcher, Self::Game, Self::Installers];
    pub fn name(self) -> &'static str {
        match self {
            Self::Launcher => "Launcher",
            Self::Game => "Jogo",
            Self::Installers => "Instaladores",
        }
    }
}

/// A log that can be opened, with what tells it apart from the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub file: PathBuf,
    pub title: String,
    pub detail: String,
    pub when: Moment,
    /// The installation whose game wrote it.
    pub instance: Option<String>,
    /// How the game ended, when the log tells.
    pub end: Option<End>,
}

/// The logs of one kind, the most recent first.
pub fn find(paths: &Paths, source: Source, instances: &[Instance]) -> Vec<Found> {
    let mut found: Vec<_> = match source {
        Source::Launcher => {
            let current = journal::current();
            let describe = |file: PathBuf| {
                let name = file.file_stem().unwrap_or_default().to_string_lossy();
                let when = Moment::from_file_name(name.trim_start_matches("launcher-")).unwrap_or_default();
                let title =
                    if current.as_ref() == Some(&file) { "Esta sessão".to_owned() } else { format!("Sessão das {}", when.clock()) };
                Found { title, detail: played_in(&file), when, instance: None, end: None, file }
            };
            journal::sessions(&paths.logs()).into_iter().map(describe).collect()
        }
        Source::Game => {
            let describe = |instance: &Instance, file: PathBuf| {
                let Opened { file, name, version, about, player, when, end } = history::read(&file, instance);
                // Most names already have the version in them.
                let parts = [if name.contains(&version) { String::new() } else { version }, about, player];
                let detail = parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
                Found { file, title: name, detail, when, instance: Some(instance.id.clone()), end }
            };
            let files = |instance| history::files(paths, instance).into_iter().map(move |file| describe(instance, file));
            instances.iter().flat_map(files).collect()
        }
        Source::Installers => [("Forge e NeoForge", "loader-installer.log"), ("OptiFine", "optifine.log")]
            .into_iter()
            .filter_map(|(name, file)| {
                let file = paths.logs().join(file);
                let when = platform::local_time(file.metadata().ok()?.modified().ok()?);
                Some(Found { file, title: name.to_owned(), detail: "Última instalação".to_owned(), when, instance: None, end: None })
            })
            .collect(),
    };
    found.sort_by_key(|found| std::cmp::Reverse(found.when.file_name()));
    found
}

const ANNOUNCE: &str = "Preparando ";

/// Marks in the launcher's log where one game begins, for whoever reads it later.
pub fn announce(instance: &Instance) {
    log::info!(target: "preparo", "{ANNOUNCE}{}: Minecraft {}, {}", instance.name, instance.version, instance.description());
}

/// The game that begins at this entry: `Skyblock 1.8.9`.
pub fn announced(area: &str, text: &str) -> Option<String> {
    let (name, rest) = text.strip_prefix(ANNOUNCE).filter(|_| area == "preparo")?.rsplit_once(": Minecraft ")?;
    let version = rest.split(',').next().unwrap_or_default();
    Some(if name.contains(version) { name.to_owned() } else { format!("{name} {version}") })
}

/// The games opened during one session of the launcher, in a sentence.
fn played_in(file: &Path) -> String {
    let text = last_part(file).unwrap_or_default();
    let mut games: Vec<String> = Vec::new();
    for entry in text.lines().filter(|line| line.contains("] [preparo] Preparando ")).filter_map(own) {
        games.extend(announced(&entry.area, &entry.text).filter(|game| !games.contains(game)));
    }
    if games.is_empty() {
        // How it was written before.
        for entry in text.lines().filter(|line| line.contains("] [jogo] Abrindo ")).filter_map(own) {
            let name = entry.text.trim_start_matches("Abrindo ").split(": ").next().unwrap_or_default().to_owned();
            if !games.contains(&name) {
                games.push(name);
            }
        }
    }
    match games.as_slice() {
        [] => "Nenhum jogo aberto".to_owned(),
        [one] => format!("Abriu {one}"),
        [one, other] => format!("Abriu {one} e {other}"),
        [one, other, rest @ ..] => format!("Abriu {one}, {other} e mais {}", rest.len()),
    }
}

/// Follows one file, reading only what was added since the last time.
pub struct Tail {
    pub file: PathBuf,
    pub entries: Vec<Entry>,
    /// Goes up every time `entries` changes.
    pub version: u64,
    offset: u64,
    /// The end of the file while its last line is not finished.
    rest: Vec<u8>,
    parser: Parser,
}

impl Tail {
    pub fn open(file: &Path) -> Self {
        let mut tail =
            Self { file: file.to_owned(), entries: Vec::new(), version: 0, offset: 0, rest: Vec::new(), parser: Parser::default() };
        tail.refresh();
        tail
    }

    /// Reads what is new. The game starts its file over every time it opens.
    pub fn refresh(&mut self) {
        let Ok(mut file) = std::fs::File::open(&self.file) else { return };
        let Ok(length) = file.metadata().map(|meta| meta.len()) else { return };
        if length == self.offset {
            return;
        }
        if length < self.offset {
            *self = Self { version: self.version + 1, ..Self::empty(&self.file) };
        }
        let mut skipped = false;
        if length - self.offset > TAIL {
            self.offset = length - TAIL;
            skipped = true;
        }
        let mut bytes = std::mem::take(&mut self.rest);
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let Ok(read) = file.take(TAIL).read_to_end(&mut bytes) else { return };
        self.offset += read as u64;
        let end = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        self.rest = bytes.split_off(end);
        for line in bytes.split(|byte| *byte == b'\n').skip(usize::from(skipped)) {
            self.parser.feed(&decode(line), &mut self.entries);
        }
        if self.entries.len() > ENTRIES {
            self.entries.drain(..self.entries.len() - ENTRIES * 3 / 4);
        }
        self.version += 1;
    }

    fn empty(file: &Path) -> Self {
        Self { file: file.to_owned(), entries: Vec::new(), version: 0, offset: 0, rest: Vec::new(), parser: Parser::default() }
    }
}

/// Old versions of Java write in the system's own alphabet instead of UTF-8.
fn decode(line: &[u8]) -> String {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    match std::str::from_utf8(line) {
        Ok(text) => text.to_owned(),
        Err(_) => line.iter().map(|byte| *byte as char).collect(),
    }
}

/// Understands three ways of writing: the launcher's, the XML of Mojang's log settings and the
/// `[hour] [thread/LEVEL]` of everything else.
#[derive(Default)]
struct Parser {
    /// The XML entry being read.
    event: Option<Entry>,
    /// Inside a text that takes more than one line.
    open: bool,
}

const END: &str = "]]>";

impl Parser {
    fn feed(&mut self, line: &str, entries: &mut Vec<Entry>) {
        if let Some(event) = &mut self.event {
            if self.open {
                event.text.push('\n');
                self.open = !push_text(event, line);
                return;
            }
            let start = line.trim_start();
            if let Some((_, text)) = start.split_once("<![CDATA[").filter(|(tag, _)| tag.starts_with("<log4j:")) {
                if !event.text.is_empty() {
                    event.text.push('\n');
                }
                self.open = !push_text(event, text);
            } else if start.starts_with("</log4j:Event>") {
                entries.extend(self.event.take());
            }
            return;
        }
        if line.trim_start().starts_with("<log4j:Event ") {
            self.event = Some(event(line));
            return;
        }
        if line.trim().is_empty() {
            return;
        }
        if let Some(entry) = own(line).or_else(|| bracketed(line)) {
            entries.push(entry);
            return;
        }
        // What comes pushed to the right belongs to the entry above.
        let continues = line.starts_with([' ', '\t']) || line.starts_with("Caused by:");
        // Java writes what went wrong on a line of its own, after the message that announces it.
        let thrown = is_thrown(line);
        match entries.last_mut().filter(|last| continues || thrown && !last.time.is_empty() && last.level <= Level::Warn) {
            Some(last) => {
                last.text.push('\n');
                last.text += line.strip_prefix("    ").unwrap_or(line);
            }
            None => {
                let bad = thrown || line.starts_with("Exception") || line.starts_with("Error") || line.contains("Exception:");
                let level = if bad { Level::Error } else { Level::Info };
                entries.push(Entry { time: String::new(), level, area: String::new(), text: line.to_owned() });
            }
        }
    }
}

/// `java.lang.OutOfMemoryError: Java heap space` and the like.
fn is_thrown(line: &str) -> bool {
    let name = line.split([':', ' ']).next().unwrap_or_default();
    name.contains('.') && ["Exception", "Error", "Throwable"].iter().any(|end| name.ends_with(end))
}

/// Adds to the entry up to where the text ends; whether it ended.
fn push_text(entry: &mut Entry, text: &str) -> bool {
    let (text, ended) = text.split_once(END).map_or((text, false), |(text, _)| (text, true));
    entry.text += text;
    ended
}

fn event(line: &str) -> Entry {
    let value = |name: &str| {
        let after = line.split_once(&format!("{name}=\""))?.1;
        after.split_once('"').map(|(value, _)| value)
    };
    let time = value("timestamp").and_then(|text| text.parse().ok()).map(|milliseconds| {
        let moment = platform::local_time(UNIX_EPOCH + Duration::from_millis(milliseconds));
        moment.to_string().split_once(' ').map(|(_, time)| time.to_owned()).unwrap_or_default()
    });
    // `net.minecraft.client.main.Main` is long and its end says enough.
    let area = value("logger").unwrap_or_default();
    let area = area.rsplit(['.', '/']).find(|part| !part.is_empty()).unwrap_or(area);
    Entry { time: time.unwrap_or_default(), level: value("level").map_or(Level::Info, level), area: area.to_owned(), text: String::new() }
}

fn level(name: &str) -> Level {
    match name {
        "FATAL" | "ERROR" | "SEVERE" => Level::Error,
        "WARN" | "WARNING" => Level::Warn,
        "DEBUG" => Level::Debug,
        "TRACE" => Level::Trace,
        _ => LEVELS.iter().find(|(_, own)| *own == name).map_or(Level::Info, |(level, _)| *level),
    }
}

/// `2026-12-29 03:10:22.145 [INFO] [rede] texto`.
fn own(line: &str) -> Option<Entry> {
    let (day, rest) = line.split_once(' ')?;
    if day.len() != 10 || !day.starts_with(|first: char| first.is_ascii_digit()) {
        return None;
    }
    let (time, rest) = rest.split_once(" [")?;
    let (level_name, rest) = rest.split_once("] [")?;
    let (area, text) = rest.split_once("] ")?;
    Some(Entry { time: time.to_owned(), level: level(level_name), area: area.to_owned(), text: text.to_owned() })
}

/// `[03:10:22] [main/INFO] [area]: texto`, with or without the area, and with a date in Forge.
fn bracketed(line: &str) -> Option<Entry> {
    let (time, rest) = line.strip_prefix('[')?.split_once("] [")?;
    let (thread, rest) = rest.split_once(']')?;
    let level_name = thread.rsplit_once('/')?.1;
    let time = time.rsplit(' ').next().unwrap_or(time);
    if !time.starts_with(|first: char| first.is_ascii_digit()) {
        return None;
    }
    let rest = rest.trim_start();
    let (area, text) = match rest.strip_prefix('[').and_then(|rest| rest.split_once("]")) {
        Some((area, text)) => (area, text),
        None => ("", rest),
    };
    let area = area.trim_end_matches('/').rsplit(['.', '/']).next().unwrap_or_default();
    let text = text.strip_prefix(':').unwrap_or(text).trim_start();
    Some(Entry { time: time.to_owned(), level: level(level_name), area: area.to_owned(), text: text.to_owned() })
}

/// Everything someone needs to help, in one file that is easy to send: the logs of the
/// launcher, of the installers and of the game, and its last crash. Sessions, passwords and
/// the name of the player's folder do not go.
/// `read` is the log of the game to send; without it, the last one goes.
pub fn pack(paths: &Paths, instance: Option<&Instance>, read: Option<&Path>) -> Result<PathBuf> {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for (index, file) in journal::sessions(&paths.logs()).into_iter().take(2).enumerate() {
        files.push((if index == 0 { "launcher.log" } else { "launcher-anterior.log" }.to_owned(), file));
    }
    for name in ["loader-installer.log", "optifine.log"] {
        files.push((name.to_owned(), paths.logs().join(name)));
    }
    files.push(("configuracoes.json".to_owned(), paths.data.join("settings.json")));
    if let Some(instance) = instance {
        let game = instance.game_dir(paths);
        files.push(("jogo/console.log".to_owned(), read.map_or_else(|| history::newest(paths, instance), Path::to_owned)));
        files.push(("jogo/latest.log".to_owned(), game.join("logs").join("latest.log")));
        files.push(("jogo/opcoes.txt".to_owned(), game.join("options.txt")));
        if let Some(report) = crate::crash::newest_report(&game, UNIX_EPOCH) {
            files.push((format!("jogo/{}", report.file_name().unwrap_or_default().to_string_lossy()), report));
        }
    }
    let stamp = platform::local_time(SystemTime::now()).file_name();
    let target = paths.logs().join(format!("registros-{stamp}.zip"));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&target).context("Não deu para criar o arquivo.")?);
    let options = zip::write::SimpleFileOptions::default();
    let mut add = |name: &str, text: &str| -> Result<()> {
        zip.start_file(name, options)?;
        Ok(zip.write_all(journal::share(text).as_bytes())?)
    };
    let mut about = journal::introduce(paths);
    if let Some(instance) = instance {
        about += &format!("\n\nInstalação: {}, {}, {}", instance.name, instance.version, instance.description());
        for entry in instance.mods(paths) {
            about += &format!("\n  {}{}", entry.file, if entry.enabled { "" } else { " (desligado)" });
        }
    }
    add("computador.txt", &about)?;
    for (name, file) in files {
        if let Ok(text) = last_part(&file) {
            add(&name, &text)?;
        }
    }
    zip.finish()?;
    log::info!(target: "launcher", "Registros reunidos em {}", target.display());
    Ok(target)
}

/// The whole file, or its last megabytes.
pub(crate) fn last_part(file: &Path) -> Result<String> {
    let mut file = std::fs::File::open(file)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(4 * TAIL)))?;
    let mut bytes = Vec::new();
    file.take(4 * TAIL).read_to_end(&mut bytes)?;
    Ok(bytes.split(|byte| *byte == b'\n').map(decode).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::scratch;

    fn read(text: &str) -> Vec<Entry> {
        let (mut parser, mut entries) = (Parser::default(), Vec::new());
        text.lines().for_each(|line| parser.feed(line, &mut entries));
        entries
    }

    #[test]
    fn understands_the_game() {
        let entries = read(concat!(
            "  <log4j:Event logger=\"net.minecraft.client.Main\" timestamp=\"1798523354284\" level=\"WARN\" thread=\"main\">\n",
            "    <log4j:Message><![CDATA[Loading 2 mods:\n\t- sodium\n]]></log4j:Message>\n",
            "    <log4j:Throwable><![CDATA[java.lang.Error: x\n\tat a.b]]></log4j:Throwable>\n",
            "  </log4j:Event>\n",
            "[03:31:14] [Client thread/INFO]: Setting user: Steve\n",
            "[29dez.2026 03:31:15.120] [main/FATAL] [net.minecraftforge.fml.loading.moddiscovery/LOADING]: Falhou\n",
            "java.lang.Error: x\n\tat a.b\nCaused by: y\n\nOptiFine ClassTransformer\n",
        ));
        assert_eq!(entries.len(), 4, "{entries:#?}");
        assert_eq!((entries[0].level, entries[0].area.as_str()), (Level::Warn, "Main"));
        assert_eq!(entries[0].text, "Loading 2 mods:\n\t- sodium\n\njava.lang.Error: x\n\tat a.b");
        assert!(entries[0].time.ends_with(".284") && entries[0].time.len() == 12, "{}", entries[0].time);
        assert_eq!((entries[1].time.as_str(), entries[1].text.as_str()), ("03:31:14", "Setting user: Steve"));
        assert_eq!((entries[2].level, entries[2].time.as_str()), (Level::Error, "03:31:15.120"));
        assert_eq!(entries[2].text, "Falhou\njava.lang.Error: x\n\tat a.b\nCaused by: y");
        assert_eq!(entries[3].text, "OptiFine ClassTransformer");
        let alone = read("[03:31:14] [main/INFO]: Tudo bem\njava.io.IOException: x\n\tat a.b\n");
        assert_eq!((alone.len(), alone[1].level), (2, Level::Error), "não foi a mensagem de cima que falhou");
    }

    #[test]
    fn follows_a_file_that_grows_and_starts_over() {
        let folder = scratch("tail").data;
        let file = folder.join("jogo.log");
        std::fs::write(&file, "2026-12-29 03:10:22.145 [ERRO] [rede] Caiu\n    porque sim\n2026-12-29 03:10:23.000 [INF").unwrap();
        let mut tail = Tail::open(&file);
        assert_eq!(tail.entries.len(), 1);
        assert_eq!((tail.entries[0].level, tail.entries[0].text.as_str()), (Level::Error, "Caiu\nporque sim"));
        let version = tail.version;
        tail.refresh();
        assert_eq!(tail.version, version, "nada mudou");
        std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"O] [tela] In\xEDcio\n").unwrap();
        tail.refresh();
        assert_eq!((tail.entries.len(), tail.entries[1].area.as_str(), tail.entries[1].text.as_str()), (2, "tela", "Início"));
        std::fs::write(&file, "de novo\n").unwrap();
        tail.refresh();
        assert_eq!((tail.entries.len(), tail.entries[0].text.as_str()), (1, "de novo"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_games_of_a_session_are_listed() {
        let folder = scratch("played").data;
        let file = folder.join("launcher.log");
        let line = |area: &str, text: &str| format!("2026-12-30 14:05:33.123 [INFO] [{area}] {text}\n");
        let say = |text: &str| {
            std::fs::write(&file, text).unwrap();
            played_in(&file)
        };
        assert_eq!(say(&line("launcher", "Oi")), "Nenhum jogo aberto");
        assert_eq!(say(&line("jogo", "Abrindo Casa: 1.8.9, Sem mods")), "Abriu Casa");
        let sky = line("preparo", "Preparando Skyblock: Minecraft 1.8.9, OptiFine") + &line("jogo", "Abrindo Skyblock: 1.8.9, OptiFine");
        let plain = line("preparo", "Preparando Minecraft 26.2: Minecraft 26.2, Sem mods");
        assert_eq!(say(&(sky.clone() + &plain + &sky)), "Abriu Skyblock 1.8.9 e Minecraft 26.2");
        let third = line("preparo", "Preparando Eternal Realms: Minecraft 1.20.1, Forge");
        assert_eq!(say(&(sky + &plain + &third)), "Abriu Skyblock 1.8.9, Minecraft 26.2 e mais 1");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_is_sent_has_no_secrets() {
        let paths = scratch("pack");
        let instance = Instance::create(&paths, "Teste", "1.8.9", None, None, "").unwrap();
        let log = history::newest(&paths, &instance);
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, "(Session ID is token:abcdef0123456789:5627dd98)\n").unwrap();
        std::fs::create_dir_all(paths.logs()).unwrap();
        let file = pack(&paths, Some(&instance), None).unwrap();
        let text = crate::download::read_entry(&file, "jogo/console.log").unwrap().unwrap();
        assert_eq!(String::from_utf8(text).unwrap().trim(), "(Session ID is token:<oculto>:5627dd98)");
        let about = crate::download::read_entry(&file, "computador.txt").unwrap().unwrap();
        assert!(String::from_utf8(about).unwrap().contains("Instalação: Teste, 1.8.9, Sem mods"));
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
