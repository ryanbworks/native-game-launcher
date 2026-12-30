//! Horizon: the Minecraft its community rewrote in Rust. It comes with a launcher of its own,
//! which downloads the game, checks its signature, signs in and opens it. Here that launcher
//! is only told what to do, by the commands it offers for that.
//!
//! Everything stays in the folder of the installation, so removing it takes all of it along.
//! Horizon asks for a Microsoft account that owns the game every time, and so nicknames do
//! not work in it.

use crate::download::{self, Download};
use crate::hash::Checksum;
use crate::history;
use crate::http;
use crate::instance::Instance;
use crate::launch::{Destination, Game};
use crate::microsoft::DeviceCode;
use crate::paths::Paths;
use crate::platform::{self, SYSTEM};
use crate::task::Task;
use anyhow::{Context, Result, bail};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

/// The Minecraft it follows.
pub const MINECRAFT: &str = "26.4.1";
pub const SITE: &str = "https://playhorizon.dev";
const RELEASES: &str = "https://api.github.com/repos/horizon-rust/horizon/releases?per_page=30";

/// What the launcher remembers about one Horizon.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// The version that is ready to play.
    pub version: Option<String>,
    /// Who played last.
    pub account: Option<String>,
}

pub struct Horizon {
    program: PathBuf,
    /// Its versions, downloads and accounts.
    home: PathBuf,
    /// Worlds, settings and logs of the game.
    game: PathBuf,
}

#[derive(Deserialize)]
struct Accounts {
    accounts: Vec<Known>,
    owner: bool,
}

#[derive(Deserialize)]
struct Known {
    name: String,
    #[serde(default)]
    selected: bool,
    authentication: Option<Authentication>,
}

#[derive(Deserialize)]
struct Authentication {
    state: String,
}

impl Horizon {
    pub fn of(paths: &Paths, instance: &Instance) -> Self {
        let home = paths.instances().join(&instance.id).join("horizon");
        let program = home.join("programa").join(if cfg!(windows) { "horizon-launcher.exe" } else { "horizon-launcher" });
        Self { program, home, game: instance.game_dir(paths) }
    }

    pub fn status(&self) -> Status {
        std::fs::read(self.home.join("estado.json")).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn remember(&self, status: &Status) -> Result<()> {
        platform::write_atomic(&self.home.join("estado.json"), &serde_json::to_vec_pretty(status)?)
    }

    fn command(&self, ahead: bool) -> Command {
        let mut command = platform::command(&self.program, ahead);
        command.env("HORIZON_LAUNCHER_HOME", self.home.join("dados")).env("HORIZON_HOME", &self.game).stdin(Stdio::null());
        command
    }

    /// Runs one command to the end. `hear` gets each line it writes meanwhile.
    fn run(&self, arguments: &[&str], task: &Task, mut hear: impl FnMut(&str)) -> Result<String> {
        log::debug!(target: "preparo", "Horizon: {}", arguments.join(" "));
        let mut child = self
            .command(false)
            .args(arguments)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("O launcher do Horizon não abriu. O antivírus pode ter bloqueado ele.")?;
        let (lines, inbox) = channel();
        let pipes: [Option<Box<dyn Read + Send>>; 2] =
            [child.stdout.take().map(|pipe| Box::new(pipe) as _), child.stderr.take().map(|pipe| Box::new(pipe) as _)];
        for (index, pipe) in pipes.into_iter().enumerate() {
            let lines = lines.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(pipe?).split(b'\n').map_while(|line| line.ok()) {
                    lines.send((index == 0, String::from_utf8_lossy(&line).trim_end().to_owned())).ok()?;
                }
                Some(())
            });
        }
        drop(lines);
        let (mut answer, mut reason) = (String::new(), None);
        loop {
            match inbox.recv_timeout(Duration::from_millis(200)) {
                Ok((true, line)) => {
                    hear(&line);
                    answer += &line;
                    answer.push('\n');
                }
                Ok((false, line)) => {
                    hear(&line);
                    // Whoever reads the log has no use for the code.
                    if code_in(&line).is_none() {
                        log::debug!(target: "preparo", "Horizon: {line}");
                    }
                    reason = refused(&line).or(reason);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if let Err(stop) = task.check() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(stop);
            }
        }
        let status = child.wait()?;
        if !status.success() {
            bail!("O Horizon não conseguiu: {}", reason.unwrap_or_else(|| format!("{status}")));
        }
        Ok(answer)
    }

    fn ask<T: DeserializeOwned>(&self, arguments: &[&str], task: &Task) -> Result<T> {
        let answer = self.run(&[&["--json"], arguments].concat(), task, |_| {})?;
        serde_json::from_str(&answer).context("O Horizon mudou o jeito de responder. Atualize o Eternal Launcher.")
    }

    /// Everything before the game opens. `show` gets the code the player types in the browser,
    /// and nothing once it is not needed anymore. Returns who is going to play.
    pub fn prepare(&self, task: &Task, show: impl Fn(Option<DeviceCode>)) -> Result<String> {
        #[derive(Deserialize)]
        struct Versions {
            selected: Option<String>,
        }
        #[derive(Deserialize)]
        struct Installed {
            installed: String,
        }
        self.ensure_program(task)?;
        task.stage("Conferindo a sua conta no Horizon");
        let account = self.sign_in(task, show)?;
        task.stage("Conferindo o Horizon");
        let version = match self.ask::<Versions>(&["versions", "--installed"], task)?.selected {
            Some(version) => version,
            None => {
                task.stage("Baixando o Horizon");
                self.ask::<Installed>(&["install", "latest"], task)?.installed
            }
        };
        if self.status().version.as_ref() != Some(&version) {
            self.make_ready(&version, task)?;
        }
        self.remember(&Status { version: Some(version), account: Some(account.clone()) })?;
        Ok(account)
    }

    /// Horizon has none of Mojang's files: it takes them from the original game.
    fn make_ready(&self, version: &str, task: &Task) -> Result<()> {
        task.stage("Preparando o Horizon. Na primeira vez, leva alguns minutos");
        self.run(&["prepare", "--download", "--version", version], task, |_| {}).map(drop)
    }

    fn sign_in(&self, task: &Task, show: impl Fn(Option<DeviceCode>)) -> Result<String> {
        let mut known: Accounts = self.ask(&["account", "list"], task)?;
        let current = |known: &Accounts| known.accounts.iter().position(|account| account.selected);
        let expired = current(&known)
            .and_then(|index| known.accounts[index].authentication.as_ref())
            .is_some_and(|authentication| authentication.state == "sign_in_required");
        if !known.owner || expired {
            task.stage("Esperando você entrar pelo navegador");
            let result = self.run(&["account", "sign-in"], task, |line| {
                if let Some(code) = code_in(line) {
                    show(Some(code));
                }
            });
            show(None);
            result?;
            known = self.ask(&["account", "list"], task)?;
            if !known.owner {
                bail!("Essa conta Microsoft não tem o Minecraft: Java Edition, e o Horizon só abre para quem comprou o jogo.");
            }
        }
        let index = current(&known).unwrap_or(0);
        known.accounts.into_iter().nth(index).map(|account| account.name).context("O Horizon não disse de quem é a conta.")
    }

    /// Its launcher, from the page of the project. The rest it downloads and checks by itself.
    fn ensure_program(&self, task: &Task) -> Result<()> {
        #[derive(Deserialize)]
        struct Release {
            tag_name: String,
            assets: Vec<Asset>,
        }
        #[derive(Deserialize)]
        struct Asset {
            name: String,
            size: u64,
            digest: Option<String>,
            browser_download_url: String,
        }
        if self.program.is_file() {
            return Ok(());
        }
        if !cfg!(windows) {
            bail!("Por enquanto o Horizon só abre por aqui no Windows.");
        }
        task.stage("Baixando o launcher do Horizon");
        let name = format!("horizon-launcher-windows-{}.zip", if SYSTEM.arch == "arm64" { "arm64" } else { "x64" });
        let releases: Vec<Release> = http::get_json(RELEASES)?;
        let asset = releases
            .into_iter()
            .filter(|release| release.tag_name.starts_with("launcher@"))
            .find_map(|release| release.assets.into_iter().find(|asset| asset.name == name))
            .context("O Horizon não tem uma versão para este computador agora.")?;
        let checksum =
            asset.digest.as_deref().and_then(|digest| digest.strip_prefix("sha256:")).context("O Horizon veio sem conferência.")?;
        let archive = self.home.join("horizon-launcher.zip");
        let file = Download {
            checksum: Some(Checksum::Sha256(checksum.to_owned())),
            size: Some(asset.size),
            ..Download::new(asset.browser_download_url, archive.clone())
        };
        download::download_all(vec![file], &[], true, task)?;
        let folder = self.program.parent().context("Pasta sem nome.")?;
        download::extract(&archive, folder, |name| name == "horizon-launcher.exe")?;
        let _ = std::fs::remove_file(archive);
        if !self.program.is_file() {
            bail!("O arquivo do Horizon veio diferente do esperado. Atualize o Eternal Launcher.");
        }
        Ok(())
    }

    /// Brings the newest Horizon and its launcher. Returns the version that stayed.
    pub fn update(&self, task: &Task) -> Result<Option<String>> {
        #[derive(Deserialize)]
        struct Versions {
            selected: Option<String>,
        }
        self.ensure_program(task)?;
        task.stage("Procurando atualizações do Horizon");
        self.run(&["update"], task, |_| {})?;
        let version = self.ask::<Versions>(&["versions", "--installed"], task)?.selected;
        let status = self.status();
        // Before the first time there is no account, and without one it does not get ready.
        if let Some(version) = version.as_deref().filter(|version| status.account.is_some() && status.version.as_deref() != Some(version)) {
            self.make_ready(version, task)?;
            self.remember(&Status { version: Some(version.to_owned()), ..status })?;
        }
        Ok(version)
    }

    /// Opens Horizon's own window, with its mods, accounts and settings.
    pub fn open_window(&self) -> Result<()> {
        self.command(false).spawn().map(drop).context("O launcher do Horizon não abriu.")
    }

    pub fn is_here(&self) -> bool {
        self.program.is_file()
    }

    /// Opens the game after [`Horizon::prepare`].
    pub fn start(
        &self,
        paths: &Paths,
        instance: &Instance,
        player: &str,
        destination: Option<&Destination>,
        options: &Options,
    ) -> Result<Game> {
        let settings = self.game.join("options.txt");
        if let Some(language) = options.language.filter(|_| !settings.exists()) {
            platform::write_atomic(&settings, format!("lang:{}\n", language.to_lowercase()).as_bytes())?;
        }
        let (log, output) = history::create(paths, instance, player, options.logs)?;
        let mut command = self.command(options.ahead);
        command.arg("play");
        match destination {
            Some(Destination::World(folder)) => drop(command.args(["--world", folder])),
            Some(Destination::Server(address)) => drop(command.args(["--server", address])),
            None => {}
        }
        let child = command.stdout(output.try_clone()?).stderr(output).spawn().context("O Horizon não abriu.")?;
        let game = Game::watch(child, log, self.game.clone());
        log::info!(target: "jogo", "O Horizon abriu, processo {}. Ele escreve em {}", game.id(), game.log.display());
        Ok(game)
    }
}

pub struct Options {
    pub ahead: bool,
    pub language: Option<&'static str>,
    pub logs: usize,
}

/// `To sign in, open https://… in a browser and enter the code ABCD1234`.
fn code_in(line: &str) -> Option<DeviceCode> {
    let address = line.split_whitespace().find(|word| word.starts_with("https://"))?;
    let code = line.rsplit_once(" code ")?.1.trim();
    let valid = (4..=16).contains(&code.len()) && code.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    valid.then(|| DeviceCode { address: address.to_owned(), code: code.to_owned() })
}

/// The way its launcher says that it did not do something.
fn refused(line: &str) -> Option<String> {
    line.strip_prefix("error: ").map(str::to_owned)
}

/// Why Horizon did not open the game, when that is what happened.
pub(crate) fn refusal(console: &str) -> Option<String> {
    console.lines().rev().take(20).find_map(refused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log_reader;
    use crate::state::scratch;
    use std::cell::RefCell;
    use std::path::Path;

    /// A program that answers like Horizon's launcher and writes down what it was asked.
    fn fake(folder: &Path) -> PathBuf {
        let list = |owner: bool| {
            let account = r#"{"name":"Alex","uuid":"u","selected":true,"authentication":{"state":"ready","expires_at":null,"message":""}}"#;
            format!(r#"{{"accounts":[{}],"sign_in_configured":true,"owner":{owner}}}"#, if owner { account } else { "" })
        };
        let answers = [
            ("--json account list", vec![("dono", list(true)), ("", list(false))]),
            (
                "--json versions --installed",
                vec![
                    ("jogo", r#"{"installed":["nightly-1"],"selected":"nightly-1"}"#.to_owned()),
                    ("", r#"{"installed":[],"selected":null}"#.to_owned()),
                ],
            ),
            ("--json install latest", vec![("", r#"{"installed":"nightly-1","prepared":false}"#.to_owned())]),
        ];
        std::fs::create_dir_all(folder).unwrap();
        for (index, (_, options)) in answers.iter().enumerate() {
            for (when, text) in options {
                std::fs::write(folder.join(format!("{index}{when}.json")), text).unwrap();
            }
        }
        let code = "To sign in, open https://www.microsoft.com/link in a browser and enter the code ABCD1234";
        let refuses = "error: No Microsoft account signed in.";
        #[cfg(windows)]
        {
            let script = format!(
                "@echo off\r\ncd /d \"%~dp0\"\r\necho %*>>pedidos.txt\r\n\
                 if \"%*\"==\"--json account list\" if exist dono (type 0dono.json) else (type 0.json)\r\n\
                 if \"%*\"==\"--json versions --installed\" if exist jogo (type 1jogo.json) else (type 1.json)\r\n\
                 if \"%*\"==\"--json install latest\" (echo x>jogo& type 2.json)\r\n\
                 if \"%*\"==\"account sign-in\" (echo {code}>&2& echo x>dono)\r\n\
                 if \"%1\"==\"play\" (echo {refuses}>&2& exit 1)\r\nexit 0\r\n"
            );
            std::fs::write(folder.join("falso.cmd"), script).unwrap();
            folder.join("falso.cmd")
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let script = format!(
                "#!/bin/sh\ncd \"$(dirname \"$0\")\"\necho \"$*\" >> pedidos.txt\ncase \"$*\" in\n\
                 \"--json account list\") if [ -e dono ]; then cat 0dono.json; else cat 0.json; fi;;\n\
                 \"--json versions --installed\") if [ -e jogo ]; then cat 1jogo.json; else cat 1.json; fi;;\n\
                 \"--json install latest\") touch jogo; cat 2.json;;\n\
                 \"account sign-in\") echo \"{code}\" >&2; touch dono;;\n\
                 play*) echo \"{refuses}\" >&2; exit 1;;\nesac\n"
            );
            let file = folder.join("falso.sh");
            std::fs::write(&file, script).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file
        }
    }

    #[test]
    fn signs_in_installs_and_opens() {
        let paths = scratch("horizon");
        let instance = Instance::create_horizon(&paths, "Rust", "campina").unwrap();
        let mut horizon = Horizon::of(&paths, &instance);
        let folder = horizon.home.join("programa");
        horizon.program = fake(&folder);
        let task = Task::default();
        let codes = RefCell::new(Vec::new());
        let show = |code: Option<DeviceCode>| codes.borrow_mut().push(code.map(|code| code.code));
        assert_eq!(horizon.prepare(&task, show).unwrap(), "Alex");
        assert_eq!(*codes.borrow(), [Some("ABCD1234".to_owned()), None], "o código aparece e depois some");
        assert_eq!(horizon.status(), Status { version: Some("nightly-1".into()), account: Some("Alex".into()) });
        let asked =
            || std::fs::read_to_string(folder.join("pedidos.txt")).unwrap().lines().map(|line| line.trim().to_owned()).collect::<Vec<_>>();
        assert_eq!(asked().last().unwrap(), "prepare --download --version nightly-1");

        // The second time everything is there already.
        let before = asked().len();
        horizon.prepare(&task, show).unwrap();
        assert_eq!(asked()[before..], ["--json account list", "--json versions --installed"]);

        let options = Options { ahead: false, language: Some("pt_BR"), logs: 10 };
        let world = Destination::World("Vila".into());
        let mut game = horizon.start(&paths, &instance, "Alex", Some(&world), &options).unwrap();
        let ending = (0..200).find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            game.finished()
        });
        let ending = ending.unwrap();
        assert_eq!((ending.ok, ending.reason.as_deref()), (false, Some("No Microsoft account signed in.")));
        assert_eq!(asked().last().unwrap(), "play --world Vila");
        assert_eq!(std::fs::read_to_string(horizon.game.join("options.txt")).unwrap(), "lang:pt_br\n");
        let found = log_reader::find(&paths, log_reader::Source::Game, &[instance]);
        assert_eq!((found[0].title.as_str(), found[0].detail.as_str()), ("Rust", "26.4.1, Horizon em Rust, Alex"));

        task.cancel();
        assert!(horizon.prepare(&task, show).is_err(), "cancelado");
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn only_the_line_with_the_code_is_a_code() {
        let code = code_in("To sign in, open https://www.microsoft.com/link in a browser and enter the code ABCD1234").unwrap();
        assert_eq!((code.address.as_str(), code.code.as_str()), ("https://www.microsoft.com/link", "ABCD1234"));
        assert!(code_in("Downloading https://x.dev/a").is_none());
        assert!(code_in("see https://x.dev for the error code and what it means").is_none());
        assert_eq!(refusal("a\nerror: Sem conta\nb\n").as_deref(), Some("Sem conta"));
    }
}
