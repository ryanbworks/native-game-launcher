//! Preparing and opening a game without freezing the window.

use crate::app::{App, Dialog, Event};
use crate::screens::logs;
use eframe::egui::ViewportCommand;
use eternal_core::account::Account;
use eternal_core::horizon::{self, Horizon};
use eternal_core::instance::{Instance, REALMS_ID, now};
use eternal_core::launch::{self, Destination, Ending, Game, Options};
use eternal_core::performance::{self, Profile};
use eternal_core::state::AfterLaunch;
use eternal_core::task::{CANCELLED, Task};
use eternal_core::{Result, install, log, log_reader, realms};
use std::sync::Arc;
use std::time::Duration;

pub struct Play {
    pub instance: String,
    pub task: Arc<Task>,
    /// The game's window is open; before that it is being prepared.
    pub open: bool,
    /// The launcher only stayed because the game needed it.
    pub leave: bool,
}

/// What to do once the player has chosen an account.
#[derive(Clone)]
pub struct Pending {
    pub instance: Instance,
    pub destination: Option<Destination>,
}

fn until_it_closes(game: &mut Game) -> Ending {
    loop {
        if let Some(ending) = game.finished() {
            return ending;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

impl App {
    /// The JOGAR button. Asks who is playing first when that is not known.
    pub fn play(&mut self, instance: Instance, destination: Option<Destination>) {
        if self.play.is_some() {
            return;
        }
        if instance.horizon {
            return self.start_horizon(instance, destination);
        }
        let pending = Pending { instance, destination };
        let realms = pending.instance.id == REALMS_ID;
        match &self.account {
            None => self.dialog = Some(Dialog::account(None, realms, Some(pending))),
            // The server refuses nicknames, so the player hears it here and not after loading.
            Some(account @ Account::Nickname(_)) if realms => {
                self.dialog = Some(Dialog::account(Some(account), true, Some(pending)));
            }
            Some(account) => self.start(account.clone(), pending),
        }
    }

    pub fn start(&mut self, account: Account, pending: Pending) {
        let Pending { mut instance, destination } = pending;
        let task = Arc::new(Task::default());
        self.notice = None;
        self.play = Some(Play { instance: instance.id.clone(), task: task.clone(), open: false, leave: false });
        let settings = self.settings.clone();
        let mut options = Options {
            memory: self.memory_for(&instance),
            window: settings.window,
            fullscreen: instance.fullscreen.unwrap_or(settings.fullscreen),
            destination,
            java_arguments: Vec::new(),
            ahead: settings.ahead,
            debug: settings.game_debug,
            language: settings.language.code(),
            logs: settings.log_sessions as usize,
        };
        let (paths, events, ctx) = (self.paths.clone(), self.events.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let result = (|| -> Result<Ending> {
                for text in [&settings.java_arguments, &instance.java_arguments] {
                    options.java_arguments.extend(launch::java_arguments(text)?);
                }
                let prepared = install::prepare(&paths, &mut instance, false, &task)?;
                let identity = account.identity(&paths, &task)?;
                task.stage("Abrindo o Minecraft");
                let mut game = launch::start(&paths, &instance, &prepared, &identity, &options)?;
                if instance.id != REALMS_ID {
                    instance.last_played = Some(now());
                    instance.save(&paths)?;
                }
                let counts = instance.id == REALMS_ID && matches!(account, Account::Eternal(_));
                let _ = events.send(Event::GameOpened(counts || identity.skin.is_some()));
                ctx.request_repaint();
                let playing = Task::default();
                Ok(std::thread::scope(|scope| {
                    if counts {
                        scope.spawn(|| realms::track_play_time(&identity.name, &playing));
                    }
                    let ending = until_it_closes(&mut game);
                    playing.cancel();
                    ending
                }))
            })();
            if let Err(error) = &result {
                log::error!(target: "jogo", "{} não abriu: {error:#}", instance.name);
            }
            let _ = events.send(Event::GameClosed(result));
            ctx.request_repaint();
        });
    }

    /// Horizon asks for its own account, whoever is playing the other installations.
    fn start_horizon(&mut self, mut instance: Instance, destination: Option<Destination>) {
        let task = Arc::new(Task::default());
        self.notice = None;
        self.play = Some(Play { instance: instance.id.clone(), task: task.clone(), open: false, leave: false });
        let options = horizon::Options {
            ahead: self.settings.ahead,
            language: self.settings.language.code(),
            logs: self.settings.log_sessions as usize,
        };
        let (paths, events, ctx) = (self.paths.clone(), self.events.clone(), self.ctx.clone());
        let tell = move |event| {
            let _ = events.send(event);
            ctx.request_repaint();
        };
        std::thread::spawn(move || {
            let result = (|| -> Result<Ending> {
                log_reader::announce(&instance);
                let horizon = Horizon::of(&paths, &instance);
                let player = horizon.prepare(&task, |code| tell(Event::HorizonCode(code)))?;
                task.stage("Abrindo o Horizon");
                let mut game = horizon.start(&paths, &instance, &player, destination.as_ref(), &options)?;
                instance.last_played = Some(now());
                instance.save(&paths)?;
                tell(Event::GameOpened(false));
                Ok(until_it_closes(&mut game))
            })();
            if let Err(error) = &result {
                log::error!(target: "jogo", "{} não abriu: {error:#}", instance.name);
            }
            tell(Event::GameClosed(result));
        });
    }

    fn update_horizon(&mut self, instance: Instance, task: Arc<Task>) {
        let paths = self.paths.clone();
        self.ask(
            move || {
                let horizon = Horizon::of(&paths, &instance);
                let before = horizon.status().version;
                horizon.update(&task).map(|after| after.is_some() && after != before)
            },
            |app, result| {
                let news = result.as_ref().ok().copied();
                app.game_closed(result.map(|_| Ending { ok: true, ..Ending::default() }));
                app.detail.horizon = None;
                match news {
                    Some(true) => app.say("Horizon atualizado.", false),
                    Some(false) => app.say("O Horizon já está na última versão.", false),
                    None => {}
                }
            },
        );
    }

    /// Hashes every file again and downloads the damaged ones, without opening the game.
    /// Horizon checks its own files, so there it looks for a newer version.
    pub fn repair(&mut self, mut instance: Instance) {
        if self.play.is_some() {
            return;
        }
        let task = Arc::new(Task::default());
        self.notice = None;
        self.play = Some(Play { instance: instance.id.clone(), task: task.clone(), open: false, leave: false });
        if instance.horizon {
            return self.update_horizon(instance, task);
        }
        let paths = self.paths.clone();
        self.run(move || Event::Repaired(install::prepare(&paths, &mut instance, true, &task).map(|_| ())));
    }

    pub fn memory_for(&self, instance: &Instance) -> (u32, u32) {
        match instance.memory {
            Some(maximum) => (maximum.min(2048), maximum),
            None if instance.id == REALMS_ID => self.profile.unwrap_or(Profile::Balanced).memory(self.physical_memory),
            None if self.settings.memory.is_some() => {
                let maximum = self.settings.memory.unwrap_or_default();
                (maximum.min(2048), maximum)
            }
            None => performance::automatic(instance.loader.is_some() || instance.boost.is_some(), self.physical_memory),
        }
    }

    /// `needed` while the game asks for the skin or the play time is being counted.
    pub fn game_opened(&mut self, needed: bool) {
        let after = self.settings.after_launch;
        if let Some(play) = &mut self.play {
            play.open = true;
            play.leave = after == AfterLaunch::Close;
        }
        self.reload_instances();
        logs::follow(self);
        match after {
            AfterLaunch::Close if !needed => self.ctx.send_viewport_cmd(ViewportCommand::Close),
            AfterLaunch::Close | AfterLaunch::Hide => self.ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            AfterLaunch::Stay => {}
        }
    }

    pub fn game_closed(&mut self, result: Result<Ending>) {
        let Some(play) = self.play.take() else { return };
        self.code = None;
        if play.open && play.leave && result.as_ref().is_ok_and(|ending| ending.ok) {
            return self.ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if play.open && self.settings.after_launch != AfterLaunch::Stay {
            self.ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            self.ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        self.reload_instances();
        logs::follow(self);
        if play.open {
            self.refresh_server();
        }
        match result {
            Ok(ending) if !ending.ok => {
                let code = format!("O Minecraft fechou com erro ({}).", ending.code);
                let text = ending.reason.map_or(code.clone(), |reason| format!("{code} {reason}"));
                self.say_with_log(text, play.instance);
            }
            Ok(_) => {}
            Err(error) => {
                let cancelled = error.to_string() == CANCELLED;
                self.say(format!("{error:#}"), !cancelled);
            }
        }
    }
}
