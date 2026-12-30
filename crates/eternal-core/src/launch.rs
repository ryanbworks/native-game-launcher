//! Builds the command line and starts the game.

use crate::account::Identity;
use crate::crash;
use crate::history;
use crate::horizon;
use crate::install::{Logging, Prepared};
use crate::instance::Instance;
use crate::journal;
use crate::log_reader;
use crate::paths::Paths;
use crate::platform::{self, SYSTEM};
use crate::{LAUNCHER_NAME, LAUNCHER_VERSION};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::time::{Instant, SystemTime};

/// Where the game should go by itself after opening.
#[derive(Clone, Debug, PartialEq)]
pub enum Destination {
    World(String),
    Server(String),
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Minimum and maximum, in megabytes.
    pub memory: (u32, u32),
    pub window: (u32, u32),
    pub fullscreen: bool,
    pub destination: Option<Destination>,
    /// From the player, already checked by [`java_arguments`].
    pub java_arguments: Vec<String>,
    /// The system serves the game before the other programs.
    pub ahead: bool,
    /// The game also writes what it only tells developers.
    pub debug: bool,
    /// Written only for a game that was never opened: after that the choice is made in it.
    pub language: Option<&'static str>,
    /// How many logs of this installation stay, with the one of this time.
    pub logs: usize,
}

pub struct Game {
    child: Child,
    pub log: PathBuf,
    folder: PathBuf,
    opened: (SystemTime, Instant),
}

/// How a game ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ending {
    pub ok: bool,
    /// `1`, or `0xC0000005` for the errors of Windows.
    pub code: String,
    /// Why, when the logs tell.
    pub reason: Option<String>,
}

impl Game {
    /// Follows a game that was just opened.
    pub(crate) fn watch(child: Child, log: PathBuf, folder: PathBuf) -> Self {
        Self { child, log, folder, opened: (SystemTime::now(), Instant::now()) }
    }

    /// Nothing while the game is open; then how it closed.
    pub fn finished(&mut self) -> Option<Ending> {
        let status = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => Some(status),
            Err(_) => None,
        };
        let code = status.and_then(|status| status.code()).map_or("desconhecido".to_owned(), |code| {
            if (-1..=0xFFFF).contains(&code) { code.to_string() } else { format!("0x{code:08X}") }
        });
        let open = self.opened.1.elapsed().as_secs();
        let lasted = if open < 60 { format!("{open} s") } else { crate::realms::friendly_duration(open) };
        if status.is_some_and(|status| status.success()) {
            log::info!(target: "jogo", "O jogo fechou normalmente depois de {lasted}");
            history::close(&self.log, true, &lasted, "");
            return Some(Ending { ok: true, code, reason: None });
        }
        let (reason, report) = crash::examine(&self.folder, &self.log, self.opened.0);
        let reason = reason.or_else(|| horizon::refusal(&log_reader::last_part(&self.log).ok()?));
        log::error!(target: "jogo", "O jogo fechou com erro depois de {lasted}, código {code}. Motivo: {}", reason.as_deref().unwrap_or("não deu para saber"));
        let last = |text: String, count: usize| {
            let lines: Vec<_> = text.lines().filter(|line| !line.trim().is_empty()).collect();
            lines[lines.len().saturating_sub(count)..].join("\n")
        };
        if let Ok(text) = log_reader::last_part(&self.log) {
            log::error!(target: "jogo", "Fim do que o jogo escreveu:\n{}", last(text, 60));
        }
        if let Some(report) = report {
            let text = log_reader::last_part(&report).unwrap_or_default();
            let first: Vec<_> = text.lines().take(80).collect();
            log::error!(target: "jogo", "Relatório em {}:\n{}", report.display(), first.join("\n"));
        }
        history::close(&self.log, false, &lasted, &format!("código {code}. {}", reason.as_deref().unwrap_or("O motivo não apareceu.")));
        Some(Ending { ok: false, code, reason })
    }
    pub fn id(&self) -> u32 {
        self.child.id()
    }
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Separates what the player typed, keeping together what is between quotes. Refuses what
/// would make Java start something else.
pub fn java_arguments(text: &str) -> Result<Vec<String>> {
    let (mut list, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for character in text.chars() {
        match character {
            '"' => (quoted, any) = (!quoted, true),
            space if space.is_whitespace() && !quoted => {
                if any {
                    list.push(std::mem::take(&mut word));
                }
                any = false;
            }
            other => {
                word.push(other);
                any = true;
            }
        }
    }
    if quoted {
        bail!("Falta fechar as aspas nos argumentos do Java.");
    }
    if any {
        list.push(word);
    }
    for argument in &list {
        if !argument.starts_with('-') {
            bail!("Cada argumento do Java começa com um traço. Confira \"{argument}\".");
        }
        if ["-cp", "-classpath", "--class-path", "-jar", "-m", "--module", "-version", "--version", "-help"].contains(&argument.as_str()) {
            bail!("O launcher já cuida de {argument}. Tire este argumento.");
        }
    }
    Ok(list)
}

const G1: [&str; 9] = [
    "-XX:+UseG1GC",
    "-XX:+ParallelRefProcEnabled",
    "-XX:MaxGCPauseMillis=200",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+DisableExplicitGC",
    "-XX:G1NewSizePercent=30",
    "-XX:G1MaxNewSizePercent=40",
    "-XX:G1HeapRegionSize=8M",
    "-XX:G1ReservePercent=20",
];

pub fn arguments(paths: &Paths, instance: &Instance, prepared: &Prepared, identity: &Identity, options: &Options) -> Result<Vec<String>> {
    let profile = &prepared.profile;
    let text = |path: &std::path::Path| path.to_string_lossy().into_owned();
    let game_dir = text(&instance.game_dir(paths));
    let mut features = vec!["has_custom_resolution"];
    let quick = options.destination.as_ref().filter(|_| profile.supports_quick_play());
    match quick {
        Some(Destination::World(_)) => features.push("is_quick_play_singleplayer"),
        Some(Destination::Server(_)) => features.push("is_quick_play_multiplayer"),
        None => {}
    }
    let place = match &options.destination {
        Some(Destination::World(name) | Destination::Server(name)) => name.as_str(),
        None => "",
    };
    let classpath: Vec<_> = prepared.classpath.iter().map(|path| text(path)).collect();
    let classpath = classpath.join(SYSTEM.path_separator);
    let (natives, assets, libraries) = (text(&prepared.natives), text(&paths.assets()), text(&paths.libraries()));
    let legacy_assets = prepared.legacy_assets.as_deref().map_or_else(|| assets.clone(), text);
    let (width, height) = (options.window.0.to_string(), options.window.1.to_string());
    let session = format!("token:{}:{}", identity.access_token, identity.uuid);
    let values: [(&str, &str); 28] = [
        ("natives_directory", &natives),
        ("launcher_name", LAUNCHER_NAME),
        ("launcher_version", LAUNCHER_VERSION),
        ("classpath", &classpath),
        ("classpath_separator", SYSTEM.path_separator),
        ("library_directory", &libraries),
        ("version_name", &profile.id),
        ("version_type", profile.kind()),
        ("game_directory", &game_dir),
        ("assets_root", &assets),
        ("game_assets", &legacy_assets),
        ("assets_index_name", profile.assets_id()),
        ("auth_player_name", &identity.name),
        ("auth_uuid", &identity.uuid),
        ("auth_access_token", &identity.access_token),
        ("auth_session", &session),
        ("clientid", &identity.client_id),
        ("auth_xuid", ""),
        ("user_type", identity.user_type),
        ("user_properties", "{}"),
        ("profile_properties", "{}"),
        ("resolution_width", &width),
        ("resolution_height", &height),
        ("quickPlayPath", "quickPlay/java.json"),
        ("quickPlaySingleplayer", place),
        ("quickPlayMultiplayer", place),
        ("quickPlayRealms", ""),
        ("primary_jar", ""),
    ];

    let own = profile.jvm_arguments();
    let mut list = Vec::new();
    // authlib-injector must load before anything else in the virtual machine.
    list.extend(identity.java_agent.as_ref().map(|agent| format!("-javaagent:{agent}")));
    list.push(format!("-Xms{}M", options.memory.0));
    list.push(format!("-Xmx{}M", options.memory.1));
    let collector = |argument: &String| argument.starts_with("-XX:+Use") && argument.ends_with("GC");
    if !own.iter().chain(&options.java_arguments).any(collector) {
        list.extend(G1.map(String::from));
    }
    // Java 8 introduces itself in a way Cloudflare refuses, and the account server is behind it.
    list.push(format!("-Dhttp.agent={LAUNCHER_NAME}/{LAUNCHER_VERSION}"));
    list.extend(prepared.logging.as_ref().map(|logging| logging.argument.clone()));
    // Two collectors at once stop Java, and the player's choice is worth more.
    let chosen = options.java_arguments.iter().any(collector);
    list.extend(own.into_iter().filter(|argument| !(chosen && collector(argument))));
    list.extend(options.java_arguments.iter().cloned());
    list.push(profile.main_class()?.to_owned());
    list.extend(profile.game_arguments(&features));
    if options.fullscreen {
        list.push("--fullscreen".to_owned());
    }
    if let (Some(Destination::Server(address)), None) = (&options.destination, quick) {
        let (host, port) = address.rsplit_once(':').unwrap_or((address, "25565"));
        list.extend(["--server", host, "--port", port].map(String::from));
    }
    Ok(list.iter().map(|argument| substitute(argument, &values)).collect())
}

fn substitute(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else { break };
        let name = &rest[start + 2..start + length];
        out += &rest[..start];
        match values.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => out += value,
            None => out += &rest[start..=start + length],
        }
        rest = &rest[start + length + 1..];
    }
    out + rest
}

/// A copy of the game's log settings that lets everything through, and what points at it.
fn debug_arguments(logging: &Logging) -> Result<Vec<String>> {
    let settings = std::fs::read_to_string(&logging.file)?;
    let detailed = logging.file.with_extension("detalhado.xml");
    platform::write_atomic(&detailed, settings.replace("<Root level=\"info\">", "<Root level=\"debug\">").as_bytes())?;
    let argument = logging.argument.replace(&*logging.file.to_string_lossy(), &detailed.to_string_lossy());
    // Forge, NeoForge and Fabric each have their own switch besides.
    Ok([argument, "-Dforge.logging.console.level=debug".to_owned(), "-Dfabric.log.level=debug".to_owned()].into())
}

pub fn start(paths: &Paths, instance: &Instance, prepared: &Prepared, identity: &Identity, options: &Options) -> Result<Game> {
    let game_dir = instance.game_dir(paths);
    journal::hide(&identity.access_token);
    let mut options = options.clone();
    if let Some(logging) = prepared.logging.as_ref().filter(|_| options.debug) {
        // After the game's own, so these win.
        match debug_arguments(logging) {
            Ok(mut arguments) => options.java_arguments.append(&mut arguments),
            Err(error) => log::warn!(target: "jogo", "Sem o registro detalhado do jogo: {error:#}"),
        }
    }
    let mut list = arguments(paths, instance, prepared, identity, &options)?;
    std::fs::create_dir_all(game_dir.join("logs"))?;
    let settings = game_dir.join("options.txt");
    if let Some(language) = options.language.filter(|_| !settings.exists()) {
        platform::write_atomic(&settings, format!("lang:{language}\n").as_bytes())?;
    }
    let (log, output) = history::create(paths, instance, &identity.name, options.logs)?;
    note(paths, instance, prepared, &options, &list);
    let mut command = platform::command(&prepared.java, options.ahead);
    // Windows refuses command lines over 32 KB; the class path is what makes them long.
    if cfg!(windows)
        && list.iter().map(|argument| argument.len() + 3).sum::<usize>() > 30_000
        && let Some(position) = list.iter().position(|argument| argument == "-cp")
    {
        command.env("CLASSPATH", list.remove(position + 1));
        list.remove(position);
    }
    let child = command
        .args(&list)
        .current_dir(&game_dir)
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output)
        .spawn()
        .context("Não deu para abrir o Java.")?;
    let game = Game::watch(child, log, game_dir);
    log::info!(target: "jogo", "O jogo abriu, processo {}. Ele escreve em {}", game.id(), game.log.display());
    Ok(game)
}

/// Everything about how the game is being opened.
fn note(paths: &Paths, instance: &Instance, prepared: &Prepared, options: &Options, list: &[String]) {
    let (least, most) = options.memory;
    let version = prepared.java.ancestors().nth(2).and_then(|folder| std::fs::read_to_string(folder.join("release")).ok());
    let version = version.as_deref().and_then(|text| text.lines().find_map(|line| line.strip_prefix("JAVA_VERSION=")));
    log::info!(
        target: "jogo",
        "Abrindo {}: {}, {}\nPasta: {}\nJava: {} em {}\nMemória: {least} a {most} MB\nTela: {}\nDepois de abrir: {}",
        instance.name,
        prepared.profile.id,
        instance.description(),
        instance.game_dir(paths).display(),
        version.unwrap_or("desconhecido").trim_matches('"'),
        prepared.java.display(),
        if options.fullscreen { "cheia".to_owned() } else { format!("{} × {}", options.window.0, options.window.1) },
        match &options.destination {
            Some(Destination::World(folder)) => format!("entra no mundo {folder}"),
            Some(Destination::Server(address)) => format!("entra no servidor {address}"),
            None => "fica no menu".to_owned(),
        },
    );
    let mods = instance.mods(paths);
    if !mods.is_empty() {
        let folder = instance.game_dir(paths).join("mods");
        let row = |entry: &crate::instance::Mod| {
            let size = folder.join(&entry.file).metadata().map(|meta| journal::size(meta.len()));
            format!("{} ({})", entry.file, size.unwrap_or("desligado".to_owned()))
        };
        let count = if mods.len() == 1 { "1 mod".to_owned() } else { format!("{} mods", mods.len()) };
        log::info!(target: "mods", "{count} na pasta:\n{}", mods.iter().map(row).collect::<Vec<_>>().join("\n"));
    }
    log::debug!(target: "jogo", "Argumentos:\n{}", list.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_from_the_player() {
        let ok = java_arguments("  -Dx=1 \"-Dpasta=C:/Meus Jogos\" -Dy=\"a b\"  ").unwrap();
        assert_eq!(ok, ["-Dx=1", "-Dpasta=C:/Meus Jogos", "-Dy=a b"]);
        assert!(java_arguments("").unwrap().is_empty());
        for bad in ["Xmx4G", "-Dx=\"a", "-jar outro.jar", "-Dx=1 net.Main"] {
            assert!(java_arguments(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_detailed_log_of_the_game() {
        let folder = crate::state::scratch("debug-log").data;
        let file = folder.join("client-1.12.xml");
        std::fs::write(&file, "<Loggers><Root level=\"info\"></Root></Loggers>").unwrap();
        let logging = Logging { argument: format!("-Dlog4j.configurationFile={}", file.display()), file };
        let list = debug_arguments(&logging).unwrap();
        let made = list[0].strip_prefix("-Dlog4j.configurationFile=").unwrap();
        assert!(std::fs::read_to_string(made).unwrap().contains("level=\"debug\""));
        assert!(std::fs::read_to_string(&logging.file).unwrap().contains("level=\"info\""), "o original fica como está");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn placeholders_are_replaced_once() {
        let values = [("name", "${other}"), ("other", "x")];
        assert_eq!(substitute("a ${name} ${other} ${unknown} ${", &values), "a ${other} x ${unknown} ${");
    }
}
