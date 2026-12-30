//! What the launcher knows, the work it does in the background and the frame around
//! every screen: title bar, rail and dock.

use crate::art::Art;
use crate::figure::{self, Dressed};
use crate::motion::{self, Entrance};
use crate::pictures::Pictures;
use crate::play::{Pending, Play};
use crate::screens::{
    account, captures, home, instance, logs, realms as realms_screen, settings, skins, switcher, versions as versions_screen,
};
use crate::theme::{self, Accent};
use crate::widgets::{self, Button, Icon, Look, area, block, icon_button, line};
use eframe::egui::{
    self, Align2, Color32, Context, CursorIcon, Id, Rect, ResizeDirection, Role, Sense, Ui, UiBuilder, Vec2, ViewportCommand, WidgetInfo,
    emath::TSTransform, pos2, vec2,
};
use eternal_core::account::Account;
use eternal_core::boost::BoostKind;
use eternal_core::horizon::Status;
use eternal_core::instance::{Instance, Mod, REALMS_ID, World, now};
use eternal_core::launch::Ending;
use eternal_core::microsoft::DeviceCode;
use eternal_core::modrinth::Project;
use eternal_core::paths::Paths;
use eternal_core::performance::Profile;
use eternal_core::realms::{Manifest, News, Player, Seen};
use eternal_core::state::{self, Settings, StartOn};
use eternal_core::storage::Usage;
use eternal_core::task::Task;
use eternal_core::versions::{Kind, LoaderKind, Version};
use eternal_core::{Result, accounts, download, journal, platform, realms, versions};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Something asked over the network.
pub enum Load<T> {
    Waiting,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        if let Self::Ready(value) = self { Some(value) } else { None }
    }
}

impl<T> From<Result<T>> for Load<T> {
    fn from(result: Result<T>) -> Self {
        result.map_or_else(|error| Self::Failed(format!("{error:#}")), Self::Ready)
    }
}

pub enum Event {
    Versions(Result<Vec<Version>>),
    News(Result<Vec<News>>),
    Ranking(Result<Vec<Player>>),
    Manifest(Result<Manifest>),
    DeviceCode(DeviceCode),
    HorizonCode(Option<DeviceCode>),
    SignedIn(Result<Account>),
    ModsFound(String, Result<Vec<Project>>),
    ModInstalled(String, Result<Vec<String>>),
    /// Whether the launcher has something to do while the game is open.
    GameOpened(bool),
    GameClosed(Result<Ending>),
    Repaired(Result<()>),
    /// The end of something started with `App::ask`.
    Then(Box<dyn FnOnce(&mut App) + Send>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Home,
    Versions,
    /// Mods and settings of one installation.
    Instance(String),
    Realms(usize),
    /// The gallery on the Minecraft side; Eternal Realms has it in one of its tabs.
    Skins,
    Settings(usize),
}

impl Screen {
    /// The side of the launcher, how deep inside it and the position among its neighbors.
    /// Says from where the screen comes in.
    fn place(&self) -> (u8, u8, usize) {
        match self {
            Self::Home => (0, 0, 0),
            Self::Versions => (0, 0, 1),
            Self::Instance(_) => (0, 1, 0),
            Self::Realms(tab) => (1, 0, *tab),
            Self::Skins => (0, 0, 2),
            Self::Settings(tab) => (2, 0, *tab),
        }
    }
}

/// The form on the right of the versions screen.
pub struct Browse {
    pub kind: Kind,
    pub search: String,
    pub version: String,
    pub loader: Option<LoaderKind>,
    pub boost: Option<BoostKind>,
    pub name: String,
    /// The player typed a name, so choosing another version keeps it.
    pub named: bool,
    pub cover: usize,
}

/// The state of an installation's own screen.
#[derive(Default)]
pub struct Detail {
    pub searching: bool,
    pub query: String,
    pub found: Option<Load<Vec<Project>>>,
    pub installing: Option<String>,
    pub installed: Vec<String>,
    /// The mod or installation whose removal is waiting for a second click.
    pub confirm: Option<String>,
    /// The name and the pictures instead of the mods.
    pub about: bool,
    /// What is being typed there.
    pub name: Option<String>,
    pub java: Option<String>,
    /// What is known about this Horizon, once it was read.
    pub horizon: Option<Status>,
}

pub struct Dialog {
    /// 0 is Nickname, 1 is Conta Eternal and 2 is Conta Microsoft.
    pub kind: usize,
    pub nick: String,
    pub password: String,
    pub creating: bool,
    /// Signing in even though there is a Conta Eternal to choose.
    pub another: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub code: Option<DeviceCode>,
    pub task: Arc<Task>,
    pub realms: bool,
    pub pending: Option<Pending>,
}

impl Dialog {
    pub fn account(current: Option<&Account>, realms: bool, pending: Option<Pending>) -> Self {
        let kind = match current {
            _ if realms => 1,
            Some(Account::Eternal(_)) => 1,
            Some(Account::Microsoft(_)) => 2,
            _ => 0,
        };
        Self {
            kind,
            nick: current.map(|account| account.name().to_owned()).unwrap_or_default(),
            password: String::new(),
            creating: false,
            another: false,
            busy: false,
            error: None,
            code: None,
            task: Arc::default(),
            realms,
            pending,
        }
    }
}

/// A message above the dock. Bad news stays until the player closes it.
#[derive(Clone)]
pub struct Notice {
    pub text: String,
    pub bad: bool,
    since: Instant,
    /// The game whose log explains it.
    log: Option<String>,
}

/// The mods of an installation and when the folder was read.
type ModList = (Instant, Rc<Vec<Mod>>);

pub struct Recent {
    pub instance: Instance,
    pub world: World,
}

pub struct App {
    pub paths: Paths,
    pub ctx: Context,
    pub art: Art,
    pub screen: Screen,
    /// The one in use.
    pub account: Option<Account>,
    /// Every one kept on this computer, in the order they were added.
    pub accounts: Vec<Account>,
    /// The one whose removal is waiting for a second click.
    pub leaving: Option<String>,
    /// What each account was last seen wearing.
    looks: HashMap<String, Dressed>,
    pub dialog: Option<Dialog>,
    /// What the player types in the browser to sign in to Horizon.
    pub code: Option<DeviceCode>,
    pub settings: Settings,
    /// What is on disk, to know when to save.
    saved: Settings,
    /// What is being typed for the size of the game's window.
    pub window_draft: Option<String>,
    pub usage: Option<Load<Usage>>,
    pub logs: logs::State,
    /// The logs are being put in one file.
    pub packing: bool,
    pub pictures: Pictures,
    pub wardrobe: skins::State,
    pub album: captures::State,
    /// The faces of the group, by nickname in small letters.
    pub faces: HashMap<String, Dressed>,
    /// When each one was last on the server, by nickname in small letters. Nothing inside for
    /// who never was; missing while the server was not asked.
    pub seen: HashMap<String, Option<Seen>>,
    /// Opens over this window, once it exists.
    pub picker: rfd::FileDialog,
    pub profile: Option<Profile>,
    pub physical_memory: u64,
    pub instances: Vec<Instance>,
    pub selected: usize,
    pub recents: Vec<Recent>,
    pub versions: Load<Vec<Version>>,
    pub browse: Browse,
    pub detail: Detail,
    pub news: Load<Vec<News>>,
    pub ranking: Load<Vec<Player>>,
    pub manifest: Load<Manifest>,
    pub play: Option<Play>,
    pub notice: Option<Notice>,
    /// The last notice, still on the screen while it goes away.
    going: Option<Notice>,
    /// The screen on display, where it came from and how long it has been there.
    shown: Screen,
    came_from: Vec2,
    pub entrance: Entrance,
    pub dialog_entrance: Entrance,
    /// The Eternal Realms side is on; the settings belong to whichever side they were opened from.
    on_realms: bool,
    /// The side the library's own colors were last set for.
    styled: f32,
    /// The scale of the interface on the last frame.
    scaled: f32,
    /// Reading folders on every frame would make movement stutter, so lists live a little.
    mods: RefCell<HashMap<String, ModList>>,
    pub events: Sender<Event>,
    inbox: Receiver<Event>,
}

/// Which side was open when the launcher closed.
const LAST_SIDE: &str = "lastSide";
/// The least the window can be; everything fits in it.
pub const SMALLEST: Vec2 = vec2(1040.0, 640.0);
const TITLE: f32 = 44.0;
const RAIL: f32 = 92.0;
const DOCK: f32 = 96.0;

impl App {
    pub fn new(ctx: &Context, paths: Paths) -> Self {
        let mut app = Self::offline(ctx, paths);
        app.reload_instances();
        app.refresh_versions();
        app.refresh_server();
        app.refresh_skin();
        let realms = match app.settings.start_on {
            StartOn::Last => state::read(&app.paths, LAST_SIDE).is_some_and(|side| side == "realms"),
            StartOn::Minecraft => false,
            StartOn::Realms => true,
        };
        if realms {
            app.screen = Screen::Realms(0);
            // Already there when the window opens, instead of arriving.
            (app.shown, app.on_realms) = (app.screen.clone(), true);
        }
        app
    }

    /// Everything read from disk and nothing from the network.
    pub fn offline(ctx: &Context, paths: Paths) -> Self {
        ctx.set_fonts(theme::fonts());
        ctx.set_theme(egui::Theme::Dark);
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        let (events, inbox) = channel();
        let settings = Settings::load(&paths);
        let (accounts, account) = accounts::load(&paths);
        Self {
            art: Art::load(ctx),
            ctx: ctx.clone(),
            screen: Screen::Home,
            account,
            accounts,
            leaving: None,
            looks: HashMap::new(),
            dialog: None,
            code: None,
            saved: settings.clone(),
            settings,
            window_draft: None,
            usage: None,
            logs: logs::State::default(),
            packing: false,
            pictures: Pictures::new(ctx),
            wardrobe: skins::State::default(),
            album: captures::State::default(),
            faces: HashMap::new(),
            seen: HashMap::new(),
            picker: rfd::FileDialog::new(),
            profile: Profile::load(&paths),
            physical_memory: platform::physical_memory_mb(),
            instances: Vec::new(),
            selected: 0,
            recents: Vec::new(),
            versions: Load::Waiting,
            browse: Browse {
                kind: Kind::Release,
                search: String::new(),
                version: String::new(),
                loader: None,
                boost: None,
                name: String::new(),
                named: false,
                cover: 0,
            },
            detail: Detail::default(),
            news: Load::Waiting,
            ranking: Load::Waiting,
            manifest: Load::Waiting,
            play: None,
            notice: None,
            going: None,
            shown: Screen::Home,
            came_from: Vec2::ZERO,
            entrance: Entrance::default(),
            dialog_entrance: Entrance::default(),
            on_realms: false,
            styled: -1.0,
            scaled: 1.0,
            mods: RefCell::default(),
            paths,
            events,
            inbox,
        }
    }

    /// Runs `work` in the background and handles what it returns on a later frame.
    pub fn run(&self, work: impl FnOnce() -> Event + Send + 'static) {
        let (events, ctx) = (self.events.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = events.send(work());
            ctx.request_repaint();
        });
    }

    /// The same, with what to do with the answer written next to the question.
    pub fn ask<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
        self.run(move || {
            let answer = work();
            Event::Then(Box::new(move |app| then(app, answer)))
        });
    }

    /// Lets the player choose files with one of these endings.
    pub fn pick(&self, title: &str, kind: &str, endings: &[&str], then: impl FnOnce(&mut App, Vec<std::path::PathBuf>) + Send + 'static) {
        let dialog = self.picker.clone().set_title(title).add_filter(kind, endings);
        self.ask(move || dialog.pick_files().unwrap_or_default(), then);
    }

    /// Files let go over the window, when they have one of these endings.
    pub fn dropped(&self, ending: &str) -> Vec<std::path::PathBuf> {
        let files = self.ctx.input(|input| input.raw.dropped_files.clone());
        let fits = |file: &std::path::PathBuf| file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case(ending));
        files.iter().map(|file| file.path().to_owned()).filter(fits).collect()
    }

    /// Finds out what the account wears.
    pub fn refresh_skin(&mut self) {
        skins::refresh(self);
    }

    /// The real face of somebody, or an invented one while it is not known.
    pub fn face(&self, painter: &egui::Painter, rect: Rect, name: &str) {
        let own = self.account.as_ref().is_some_and(|account| account.name().eq_ignore_ascii_case(name));
        match &self.account {
            Some(account) if own => self.face_of(painter, rect, account),
            _ => self.some_face(painter, rect, name, None),
        }
    }

    /// The same for one of the player's accounts: two of them can have the same name.
    pub fn face_of(&self, painter: &egui::Painter, rect: Rect, account: &Account) {
        self.some_face(painter, rect, account.name(), self.looks.get(&account.key()));
    }

    fn some_face(&self, painter: &egui::Painter, rect: Rect, name: &str, known: Option<&Dressed>) {
        match known.or_else(|| self.faces.get(&name.to_lowercase())) {
            Some(dressed) => figure::face(painter, rect, &dressed.texture),
            None => widgets::face(painter, rect, name),
        }
    }

    /// Remembers what an account wears; nothing means the skin of the game.
    pub fn dress(&mut self, key: String, skin: Option<eternal_core::skins::Skin>) {
        match skin {
            Some(skin) if self.looks.get(&key).is_some_and(|known| known.skin.same(&skin)) => {}
            Some(skin) => drop(self.looks.insert(key, Dressed::new(&self.ctx, skin))),
            None => drop(self.looks.remove(&key)),
        }
    }

    pub fn refresh_versions(&mut self) {
        self.versions = Load::Waiting;
        let paths = self.paths.clone();
        self.run(move || Event::Versions(versions::load(&paths)));
    }

    pub fn refresh_server(&mut self) {
        self.run(|| Event::News(realms::news()));
        self.run(|| Event::Ranking(realms::ranking()));
        self.run(|| Event::Manifest(realms::manifest()));
    }

    /// Keeps when each player was last on the server. The ranking says it about everybody in
    /// it; only the player's own name may need a question of its own.
    pub fn ask_last_seen(&mut self) {
        if let Some(name) = self.unseen() {
            let asked = name.clone();
            self.ask(
                move || realms::last_seen(&asked),
                // Without an answer the line is not drawn; the log already has the request.
                move |app, answer| {
                    if let Ok(seen) = answer {
                        app.seen.insert(name.to_lowercase(), seen);
                    }
                },
            );
        }
    }

    /// Reads the ranking, and returns the player's name when it does not answer about them.
    pub fn unseen(&mut self) -> Option<String> {
        let players = self.ranking.ready()?;
        for player in players {
            if let Some(last_played) = player.last_played {
                self.seen.insert(player.name.to_lowercase(), Some(Seen { last_played, total_seconds: player.total_seconds }));
            }
        }
        let own = self.account.as_ref()?.name();
        let listed = players.iter().find(|player| player.name.eq_ignore_ascii_case(own));
        if listed.is_some_and(|player| player.online || player.last_played.is_some()) {
            return None;
        }
        let total = listed.map(|player| player.total_seconds);
        let known = self.seen.get(&own.to_lowercase());
        let old = known.is_none_or(|seen| total.is_some() && seen.map(|seen| seen.total_seconds) != total);
        old.then(|| own.to_owned())
    }

    /// The mods of an installation, read again every two seconds or after `forget_mods`.
    pub fn mods_of(&self, instance: &Instance) -> Rc<Vec<Mod>> {
        let mut saved = self.mods.borrow_mut();
        match saved.get(&instance.id) {
            Some((when, mods)) if when.elapsed() < Duration::from_secs(2) => mods.clone(),
            _ => {
                let mods = Rc::new(instance.mods(&self.paths));
                saved.insert(instance.id.clone(), (Instant::now(), mods.clone()));
                mods
            }
        }
    }

    /// The mods the player put in Eternal Realms, read as often as the others.
    pub fn own_mods(&self) -> Rc<Vec<Mod>> {
        let mut saved = self.mods.borrow_mut();
        match saved.get(REALMS_ID) {
            Some((when, mods)) if when.elapsed() < Duration::from_secs(2) => mods.clone(),
            _ => {
                let mods = Rc::new(realms::own_mods(&self.paths, self.manifest.ready()));
                saved.insert(REALMS_ID.to_owned(), (Instant::now(), mods.clone()));
                mods
            }
        }
    }

    pub fn forget_mods(&self) {
        self.mods.borrow_mut().clear();
    }

    pub fn reload_instances(&mut self) {
        self.forget_mods();
        let current = self.instances.get(self.selected).map(|instance| instance.id.clone());
        self.instances = Instance::list(&self.paths);
        self.selected = current.and_then(|id| self.instances.iter().position(|instance| instance.id == id)).unwrap_or(0);
        let mut recents: Vec<_> = self
            .instances
            .iter()
            .flat_map(|instance| instance.worlds(&self.paths).into_iter().map(|world| Recent { instance: instance.clone(), world }))
            .collect();
        recents.sort_by_key(|recent| std::cmp::Reverse(recent.world.played));
        recents.truncate(3);
        self.recents = recents;
    }

    pub fn say(&mut self, text: impl Into<String>, bad: bool) {
        self.notice = Some(Notice { text: text.into(), bad, since: Instant::now(), log: None });
    }

    /// Bad news about a game, with the way to its log.
    pub fn say_with_log(&mut self, text: impl Into<String>, instance: String) {
        self.notice = Some(Notice { text: text.into(), bad: true, since: Instant::now(), log: Some(instance) });
    }

    pub fn open_log(&mut self, instance: Option<&str>) {
        logs::open(self, instance);
        self.screen = Screen::Settings(settings::LOGS);
    }

    /// Tells the player when something small did not work.
    pub fn report(&mut self, result: Result<()>) {
        if let Err(error) = result {
            self.say(format!("{error:#}"), true);
        }
    }

    /// Changes who is playing. A new account enters the list.
    pub fn use_account(&mut self, account: Account) {
        let chosen = accounts::choose(&self.paths, &account);
        self.report(chosen);
        self.accounts = accounts::load(&self.paths).0;
        self.account = Some(account.clone());
        self.ask_last_seen();
        self.refresh_skin();
        if let Some(pending) = self.dialog.take().and_then(|dialog| dialog.pending) {
            self.start(account, pending);
        }
    }

    /// Changes to an account of the list, with the session it has now.
    pub fn switch_to(&mut self, account: &Account) {
        self.use_account(accounts::newest(&self.paths, account));
    }

    /// Takes an account out of this computer and ends its session.
    pub fn forget_account(&mut self, account: &Account) {
        match accounts::forget(&self.paths, account) {
            Ok(last) => drop(std::thread::spawn(move || last.revoke())),
            Err(error) => return self.say(format!("{error:#}"), true),
        }
        self.looks.remove(&account.key());
        let (accounts, current) = accounts::load(&self.paths);
        self.accounts = accounts;
        if self.account.as_ref().is_some_and(|old| old.key() == account.key()) {
            self.account = current;
            self.refresh_skin();
        }
    }

    /// Chooses a version on the versions screen.
    pub fn choose(&mut self, id: &str) {
        self.browse.version = id.to_owned();
        (self.browse.loader, self.browse.boost) = (None, None);
        if !self.browse.named {
            self.browse.name = if id == versions_screen::HORIZON { "Minecraft em Rust".to_owned() } else { format!("Minecraft {id}") };
        }
    }

    fn receive(&mut self, event: Event) {
        match event {
            Event::Versions(result) => {
                self.versions = result.into();
                let newest = self
                    .versions
                    .ready()
                    .and_then(|list| list.iter().find(|version| version.kind == Kind::Release))
                    .map(|version| version.id.clone());
                if let Some(newest) = newest {
                    if self.browse.version.is_empty() {
                        self.choose(&newest);
                    }
                    self.first_instance(&newest);
                }
            }
            Event::News(result) => self.news = result.into(),
            Event::Ranking(result) => {
                self.ranking = result.into();
                self.ask_last_seen();
                let names: Vec<_> = self.ranking.ready().into_iter().flatten().take(40).map(|player| player.name.clone()).collect();
                if !names.is_empty() {
                    let paths = self.paths.clone();
                    self.ask(
                        move || eternal_core::skins::of_group(&paths, &names),
                        |app, found| {
                            let ctx = app.ctx.clone();
                            let dress = |skin: eternal_core::skins::Skin| (skin.name.to_lowercase(), Dressed::new(&ctx, skin));
                            app.faces = found.unwrap_or_default().into_iter().map(dress).collect();
                        },
                    );
                }
            }
            Event::Manifest(result) => self.manifest = result.into(),
            Event::DeviceCode(code) => {
                if let Some(dialog) = &mut self.dialog {
                    let _ = platform::open_external(code.address.as_ref());
                    dialog.code = Some(code);
                }
            }
            Event::HorizonCode(code) => {
                // The game that asked may have been cancelled meanwhile.
                self.code = code.filter(|_| self.play.is_some());
                if let Some(code) = &self.code {
                    let _ = platform::open_external(code.address.as_ref());
                }
            }
            Event::SignedIn(Ok(account)) if self.dialog.is_some() => self.use_account(account),
            Event::SignedIn(Ok(_)) => {}
            Event::SignedIn(Err(error)) => {
                if let Some(dialog) = &mut self.dialog {
                    (dialog.busy, dialog.code, dialog.error) = (false, None, Some(format!("{error:#}")));
                }
            }
            Event::ModsFound(query, result) => {
                if query == self.detail.query {
                    self.detail.found = Some(result.into());
                }
            }
            Event::ModInstalled(project, result) => {
                self.detail.installing = None;
                self.forget_mods();
                match result {
                    Ok(_) => self.detail.installed.push(project),
                    Err(error) => self.say(format!("{error:#}"), true),
                }
            }
            Event::GameOpened(needed) => self.game_opened(needed),
            Event::GameClosed(result) => self.game_closed(result),
            Event::Repaired(result) => {
                let ok = result.is_ok();
                self.game_closed(result.map(|()| Ending { ok: true, ..Ending::default() }));
                if ok {
                    self.say("Arquivos conferidos. Está tudo certo.", false);
                }
            }
            Event::Then(then) => then(self),
        }
    }

    /// The first time, the shelf already has the newest version, ready to play.
    fn first_instance(&mut self, newest: &str) {
        const KEY: &str = "firstInstance";
        if !self.instances.is_empty() || state::read(&self.paths, KEY).is_some() {
            return;
        }
        let created = Instance::create(&self.paths, "Última versão", newest, None, None, "campina")
            .and_then(|_| state::write(&self.paths, KEY, true.into()));
        self.report(created);
        self.reload_instances();
    }

    pub fn accent(&self) -> Accent {
        theme::accent()
    }

    /// The installation the dock talks about.
    pub fn current(&self) -> Option<Instance> {
        match &self.screen {
            Screen::Realms(_) => Some(Instance::realms()),
            Screen::Settings(_) if self.on_realms => Some(Instance::realms()),
            Screen::Instance(id) => self.instances.iter().find(|instance| instance.id == *id).cloned(),
            _ => self.instances.get(self.selected).cloned(),
        }
    }

    /// How much is left of the arrival from the other side, from 1 to 0.
    pub fn crossing(&mut self) -> f32 {
        if self.came_from == Vec2::ZERO { 1.0 - self.entrance.progress(&self.ctx, 0.7) } else { 0.0 }
    }

    /// Notices that the screen or the side changed and moves what has to move.
    fn animate(&mut self) {
        motion::set_reduced(&self.ctx, !self.settings.animations || platform::wants_less_motion());
        if !matches!(self.screen, Screen::Settings(_)) {
            self.on_realms = matches!(self.screen, Screen::Realms(_));
        }
        let side = motion::toggle(&self.ctx, Id::unique("side"), self.on_realms, 0.45);
        theme::set_side(side);
        if side != self.styled {
            self.styled = side;
            self.ctx.all_styles_mut(theme::style);
        }
        if self.screen != self.shown {
            match self.screen {
                Screen::Settings(settings::STORAGE) => settings::measure(self),
                Screen::Settings(settings::LOGS) => logs::refresh(self),
                _ => {}
            }
            self.detail.confirm = None;
            let ((old_side, old_depth, old_tab), (side, depth, tab)) = (self.shown.place(), self.screen.place());
            // Neighbors come from the side they are on; inner screens come from the right and
            // leave to it. Crossing to the other side is told by the colors.
            self.came_from = match (side == old_side, depth.cmp(&old_depth), tab.cmp(&old_tab)) {
                (false, ..) => Vec2::ZERO,
                (true, std::cmp::Ordering::Greater, _) | (true, std::cmp::Ordering::Equal, std::cmp::Ordering::Greater) => vec2(20.0, 0.0),
                _ => vec2(-20.0, 0.0),
            };
            self.shown = self.screen.clone();
            self.entrance.restart();
        }
        if self.dialog.is_none() && self.code.is_none() {
            self.dialog_entrance.restart();
        }
    }

    /// Makes the interface larger or smaller, never more than the monitor can show.
    fn rescale(&mut self, window: Vec2) {
        let now = self.ctx.zoom_factor();
        // On the first frame of a new scale, the sizes are still divided by the old one.
        if std::mem::replace(&mut self.scaled, now) != now {
            return self.ctx.request_repaint();
        }
        // Sizes come already divided by the scale in use.
        let monitor = self.ctx.input(|input| input.viewport().monitor_size).filter(|size| size.x > 0.0).map(|size| size * now);
        let largest = monitor.map_or(f32::INFINITY, |size| (size.x / SMALLEST.x).min(size.y / SMALLEST.y));
        let wanted = (self.settings.scale as f32 / 100.0).min(largest);
        if (wanted - now).abs() < 0.005 {
            return;
        }
        self.ctx.set_zoom_factor(wanted);
        let maximized = self.ctx.input(|input| input.viewport().maximized.unwrap_or(false));
        // The window grows with what is inside it. The system reads these sizes in the scale
        // still in use.
        let ratio = wanted / now;
        self.ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(SMALLEST * ratio));
        if !maximized {
            let room = monitor.map_or(Vec2::INFINITY, |size| size / now);
            self.ctx.send_viewport_cmd(ViewportCommand::InnerSize((window * ratio).min(room)));
        }
    }

    /// Writes the settings that changed and puts them to work.
    pub fn save_settings(&mut self) {
        if self.settings == self.saved {
            return;
        }
        let saved = self.settings.save(&self.paths, &self.saved);
        journal::set_detail(self.settings.log_detail);
        download::set_workers(self.settings.downloads);
        self.saved = self.settings.clone();
        self.report(saved);
    }

    /// What the other threads finished.
    fn hear(&mut self) {
        while let Ok(event) = self.inbox.try_recv() {
            self.receive(event);
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.pictures.update();
        self.hear();
        if self.play.as_ref().is_some_and(|play| !play.open) {
            self.ctx.request_repaint_after(Duration::from_millis(100));
        }
        // What is being typed is saved when it is finished.
        if !self.ctx.egui_wants_keyboard_input() {
            self.save_settings();
        }
        self.animate();
        let window = ui.max_rect();
        self.rescale(window.size());
        ui.painter().rect_filled(window, 0, theme::ground());
        let body = Rect::from_min_max(pos2(window.left(), window.top() + TITLE), window.max);
        let page = Rect::from_min_max(pos2(body.left() + RAIL, body.top()), pos2(body.right(), body.bottom() - DOCK));
        let mut builder = UiBuilder::new().max_rect(body);
        let asking = self.dialog.is_some() || self.code.is_some();
        if asking {
            builder = builder.disabled();
        }
        let arrived = self.entrance.progress(&self.ctx, 0.24);
        ui.scope_builder(builder, |ui| {
            ui.scope(|ui| {
                ui.set_clip_rect(page);
                ui.set_opacity(0.1 + 0.9 * arrived);
                let place = TSTransform::from_translation(self.came_from * (1.0 - arrived));
                ui.with_visual_transform(place, |ui| match self.screen.clone() {
                    Screen::Home => home::show(self, ui, page),
                    Screen::Versions => versions_screen::show(self, ui, page),
                    Screen::Instance(id) => instance::show(self, ui, page, &id),
                    Screen::Realms(tab) => realms_screen::show(self, ui, page, tab),
                    Screen::Skins => skins::show(self, ui, page),
                    Screen::Settings(tab) => settings::show(self, ui, page, tab),
                });
            });
            self.rail(ui, body);
            self.dock(ui, Rect::from_min_max(pos2(page.left(), page.bottom()), body.max));
        });
        let dark = motion::toggle(&self.ctx, Id::unique("dialog"), asking, 0.18);
        if dark > 0.0 {
            ui.painter().rect_filled(window, 0, theme::base().gamma_multiply(0.82 * dark));
        }
        if asking {
            let arrived = self.dialog_entrance.progress(&self.ctx, 0.22);
            ui.scope(|ui| {
                ui.set_opacity(arrived);
                let place = TSTransform::from_translation(vec2(0.0, 16.0 * (1.0 - arrived)));
                ui.with_visual_transform(place, |ui| {
                    if self.code.is_some() { account::horizon(self, ui, page) } else { account::show(self, ui, page) }
                });
            });
        }
        self.title_bar(ui, window);
    }

    fn title_bar(&mut self, ui: &mut Ui, window: Rect) {
        let bar = Rect::from_min_size(window.min, vec2(window.width(), TITLE));
        ui.painter().rect_filled(bar, 0, theme::base());
        let drag = ui.interact(bar, ui.scope_id().with("title"), Sense::click_and_drag());
        let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        let painter = ui.painter();
        let emblem = area(bar.left() + 32.0, bar.top() + 8.0, 28.0, 28.0);
        widgets::picture(painter, emblem, 0, &self.art.emblem, vec2(0.5, 0.5), Color32::WHITE, 1.0);
        let name = pos2(bar.left() + RAIL + 28.0, bar.center().y);
        painter.text(name, Align2::LEFT_CENTER, "Eternal Launcher", theme::semibold(14.5), theme::soft());
        let button = |from_right: f32| area(bar.right() - from_right, bar.top(), 46.0, TITLE);
        let accent = self.accent();
        if icon_button(ui, button(46.0), Icon::Close, 14.0, "Fechar", &accent) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        if icon_button(ui, button(92.0), Icon::Maximize, 14.0, if maximized { "Restaurar" } else { "Maximizar" }, &accent) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        if icon_button(ui, button(138.0), Icon::Minimize, 14.0, "Minimizar", &accent) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if !maximized {
            resize_edges(ui, window);
        }
    }

    fn rail(&mut self, ui: &mut Ui, body: Rect) {
        let rail = Rect::from_min_size(body.min, vec2(RAIL, body.height()));
        ui.painter().rect_filled(rail, 0, theme::base());
        let on_realms = self.on_realms;
        let online = self.manifest.ready().is_some();
        let tile = |top: f32, label: &str, lines: &[&str], on: bool, accent: &Accent, portal: bool| -> bool {
            let hit = area(rail.left(), rail.top() + top, RAIL, 72.0 + 16.0 * lines.len() as f32);
            let response = ui.interact(hit, ui.scope_id().with(("space", label)), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, label));
            let chosen = motion::toggle(ui.ctx(), response.id.with("on"), on, 0.2);
            let lit = chosen.max(motion::hover(&response));
            let sink = vec2(0.0, 2.0 * motion::press(&response));
            let picture = area(rail.left() + 16.0, rail.top() + top, 60.0, 60.0).translate(sink);
            let painter = ui.painter();
            if portal {
                let tint = Color32::from_gray(150).lerp_to_gamma(Color32::WHITE, lit);
                widgets::picture(painter, picture, 2, &self.art.portal, vec2(0.5, 0.5), tint, 1.0 + 0.12 * lit);
            } else {
                widgets::grass_block(painter, picture);
                widgets::block(painter, picture, 2, theme::base().gamma_multiply(0.42 * (1.0 - lit)));
            }
            if portal && online {
                let corner = picture.right_bottom() - vec2(5.0, 5.0);
                block(painter, Rect::from_center_size(corner, Vec2::splat(16.0)), 0, theme::base());
                block(painter, Rect::from_center_size(corner, Vec2::splat(10.0)), 0, theme::GREEN);
            }
            if chosen > 0.0 {
                widgets::block_outline(painter, picture.expand(5.0), 2, 3.0, accent.base.gamma_multiply(chosen));
            }
            if response.has_focus() {
                widgets::block_outline(painter, picture.expand(9.0), 2, 2.0, theme::TEXT);
            }
            for (index, text) in lines.iter().enumerate() {
                let at = pos2(rail.center().x, picture.bottom() + 18.0 + 15.0 * index as f32) - sink;
                painter.text(at, Align2::CENTER_CENTER, text, theme::semibold(12.5), theme::soft().lerp_to_gamma(theme::TEXT, lit));
            }
            response.clicked()
        };
        let minecraft = tile(24.0, "Minecraft", &["Minecraft"], !on_realms, &theme::MINECRAFT, false);
        let realms = tile(136.0, "Eternal Realms", &["Eternal", "Realms"], on_realms, &theme::REALMS, true);
        if minecraft {
            self.screen = Screen::Home;
        }
        if realms && !matches!(self.screen, Screen::Realms(_)) {
            self.screen = Screen::Realms(0);
        }
        let accent = self.accent();
        if icon_button(ui, area(rail.left() + 22.0, rail.bottom() - 116.0, 48.0, 48.0), Icon::Gear, 22.0, "Configurações", &accent) {
            self.screen = Screen::Settings(0);
        }
        if icon_button(ui, area(rail.left() + 22.0, rail.bottom() - 64.0, 48.0, 48.0), Icon::Help, 22.0, "Ajuda", &accent) {
            let guide = "https://github.com/ryanbworks/native-game-launcher/blob/master/docs/USER_GUIDE.md";
            self.report(platform::open_external(guide.as_ref()));
        }
    }

    fn dock(&mut self, ui: &mut Ui, dock: Rect) {
        let accent = self.accent();
        ui.painter().rect_filled(dock, 0, theme::base());
        let middle = dock.center().y;

        // Who is playing.
        // On the Eternal Realms side, narrow windows take a little from both ends to make room
        // for the performance choice.
        let spare = ((dock.width() - 948.0) / 240.0).clamp(0.0, 1.0).max(1.0 - self.styled);
        let button = area(dock.left() + 20.0, middle - 32.0, 176.0 + 44.0 * spare, 64.0);
        let name = self.account.as_ref().map_or("Entrar", Account::name).to_owned();
        let kind = self.account.as_ref().map_or("Sem conta", Account::kind);
        let response = ui.interact(button, ui.scope_id().with("account"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Trocar de conta. {name}, {kind}")));
        let lit = motion::hover(&response).max(f32::from(u8::from(response.has_focus())));
        block(ui.painter(), button, 1, theme::hover().gamma_multiply(lit));
        let face = area(button.left() + 8.0, middle - 24.0, 48.0, 48.0);
        match &self.account {
            Some(account) => self.face_of(ui.painter(), face, account),
            None => widgets::face(ui.painter(), face, ""),
        }
        let text = button.width() - 100.0;
        let left = button.left() + 68.0;
        line(ui.painter(), pos2(left, middle - 10.0), Align2::LEFT_CENTER, &name, theme::bold(16.0), theme::TEXT, text);
        line(ui.painter(), pos2(left, middle + 11.0), Align2::LEFT_CENTER, kind, theme::body(13.0), theme::soft(), text);
        widgets::icon(ui.painter(), pos2(button.right() - 18.0, middle), 16.0, Icon::Down, theme::faint());
        if !self.accounts.is_empty() {
            switcher::show(self, &response);
        } else if response.clicked() {
            self.dialog = Some(Dialog::account(None, matches!(self.screen, Screen::Realms(_)), None));
        }

        // The key on the right.
        let current = self.current();
        let busy = self.play.as_ref().map(|play| (play.instance.clone(), play.open, play.task.clone()));
        let play_width = 160.0 + 40.0 * spare;
        let play_rect = area(dock.right() - 80.0 - play_width, middle - 31.0, play_width, 62.0);
        let more_rect = area(dock.right() - 76.0, middle - 31.0, 48.0, 62.0);
        let label = match &busy {
            None => "JOGAR",
            Some((_, true, _)) => "JOGO ABERTO",
            Some((_, false, _)) => "CANCELAR",
        };
        let enabled = match &busy {
            None => current.is_some(),
            Some((_, open, task)) => !open && !task.is_cancelled(),
        };
        let look = if busy.is_some() { Look::Plain } else { Look::Primary };
        let mut play = Button::new(label, look).id("play").enabled(enabled);
        if busy.is_none() {
            play = play.icon(Icon::Play);
        }
        if play.show(ui, play_rect, &accent) {
            match (&busy, current.clone()) {
                (Some((_, _, task)), _) => task.cancel(),
                (None, Some(instance)) => self.play(instance, None),
                _ => {}
            }
        }
        let more = Button::new("", look).id("more").icon(Icon::Down).enabled(current.is_some()).response(ui, more_rect, &accent);
        more.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Mais opções"));
        egui::Popup::menu(&more).align(egui::RectAlign::TOP_END).show(|ui| {
            ui.set_min_width(210.0);
            let Some(instance) = &current else { return };
            if ui.button("Abrir a pasta do jogo").clicked() {
                self.open_folder(instance);
            }
            let repair = if instance.horizon { "Procurar atualização" } else { "Conferir e reparar arquivos" };
            if ui.add_enabled(busy.is_none(), egui::Button::new(repair)).clicked() {
                self.repair(instance.clone());
            }
            if ui.button("Ver o registro do jogo").clicked() {
                self.open_log(Some(&instance.id));
            }
            if instance.id != REALMS_ID && ui.button("Mods e ajustes").clicked() {
                self.open_instance(&instance.id);
            }
        });

        // How heavy the group's modpack should be. The player's own installations have their
        // own mods and settings for that.
        let mut free = play_rect.left() - 28.0;
        if matches!(self.screen, Screen::Realms(_)) {
            let labels = Profile::ALL.map(Profile::name);
            let width = widgets::segments_width(ui.painter(), &labels);
            let left = free - width;
            let selected = Profile::ALL.iter().position(|profile| *profile == self.profile.unwrap_or(Profile::Balanced)).unwrap_or(1);
            if let Some(index) = widgets::segments(ui, pos2(left, middle - 22.0), 0.0, &labels, selected, &accent) {
                let profile = Profile::ALL[index];
                self.profile = Some(profile);
                self.report(profile.save(&self.paths));
                self.report(profile.apply(&self.paths.realms_game(), true));
            }
            free = left - 24.0;
            if dock.width() > 1100.0 {
                let caption = pos2(left - 14.0, middle);
                let caption = ui.painter().text(caption, Align2::RIGHT_CENTER, "Desempenho", theme::body(13.5), theme::soft());
                free = caption.left() - 24.0;
            }
        }

        // What JOGAR will open, or what is happening now.
        let text = Rect::from_min_max(pos2(button.right() + 28.0, middle - 30.0), pos2(free, middle + 30.0));
        let opening = busy.as_ref().and_then(|(id, ..)| {
            if id == REALMS_ID { Some(Instance::realms()) } else { self.instances.iter().find(|instance| instance.id == *id).cloned() }
        });
        let shown = opening.or(current);
        let title = shown.as_ref().map_or("Nenhuma instalação", |instance| instance.name.as_str());
        let working = busy.as_ref().filter(|(_, open, _)| !open).map(|(.., task)| task);
        let progress = working.map(|task| task.progress()).unwrap_or_default();
        let status = match &busy {
            Some((_, true, _)) => "O Minecraft está aberto".to_owned(),
            Some((.., task)) if task.is_cancelled() => "Cancelando".to_owned(),
            Some(_) => progress.label.clone(),
            None => shown
                .as_ref()
                .map_or("Crie uma em Versões".to_owned(), |instance| format!("{}, {}", instance.version, instance.description())),
        };
        // The two lines make room for the bar.
        let open = motion::toggle(ui.ctx(), Id::unique("working"), working.is_some(), 0.2);
        let (above, below) = (middle - 11.0 - 13.0 * open, middle + 12.0 + 12.0 * open);
        let percent =
            progress.fraction.filter(|_| working.is_some()).map(|fraction| format!("{:.0}%", fraction * 100.0)).unwrap_or_default();
        let number = ui.painter().text(pos2(text.right(), above), Align2::RIGHT_CENTER, &percent, theme::bold(15.0), accent.light);
        let width = text.width() - number.width() - 12.0;
        line(ui.painter(), pos2(text.left(), above), Align2::LEFT_CENTER, title, theme::bold(17.0), theme::TEXT, width);
        line(ui.painter(), pos2(text.left(), below), Align2::LEFT_CENTER, &status, theme::body(13.5), theme::soft(), text.width());
        if open > 0.0 {
            ui.scope(|ui| {
                ui.set_opacity(open);
                let bar = area(text.left(), middle - 6.0, text.width(), 12.0);
                let id = Id::unique(("progress", &progress.label));
                widgets::experience(ui, id, bar, progress.fraction.filter(|_| working.is_some()), &accent);
            });
        }
        self.show_notice(ui, dock);
    }

    fn show_notice(&mut self, ui: &mut Ui, dock: Rect) {
        const GOOD_NEWS: Duration = Duration::from_secs(8);
        self.notice.take_if(|notice| !notice.bad && notice.since.elapsed() >= GOOD_NEWS);
        if let Some(notice) = &self.notice {
            self.going = Some(notice.clone());
            if !notice.bad {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
        }
        let shown = motion::toggle(ui.ctx(), Id::unique("notice"), self.notice.is_some(), 0.2);
        if shown == 0.0 {
            self.going = None;
        }
        let Some(Notice { text, bad, log, .. }) = &self.going else { return };
        // The buttons of a screen are at the end of its right side, the widest of them on the
        // versions screen. A notice stays away from there.
        const SIDE: f32 = 384.0;
        let left = dock.left() + 28.0;
        let width = (dock.width() - 28.0 - SIDE - 20.0).min(720.0);
        let explain = log.as_ref().map(|_| Button::new("Ver registro", Look::Plain).id("notice-log"));
        let room = explain.as_ref().map_or(0.0, |button| button.width(ui.painter()) + 12.0);
        let galley = ui.painter().layout(text.clone(), theme::semibold(14.5), theme::TEXT, width - 96.0 - room);
        let height = (galley.size().y + 28.0).max(if explain.is_some() { 64.0 } else { 52.0 });
        let rect = area(left, dock.top() - height - 16.0 + 14.0 * (1.0 - shown), width, height);
        let (mut close, mut open) = (false, false);
        ui.scope(|ui| {
            ui.set_opacity(shown);
            block(ui.painter(), rect, 1, if *bad { Color32::from_rgb(0x4A, 0x20, 0x1C) } else { theme::key() });
            let (which, color) = if *bad { (Icon::Alert, theme::RED) } else { (Icon::Check, theme::GREEN) };
            widgets::icon(ui.painter(), pos2(rect.left() + 26.0, rect.center().y), 18.0, which, color);
            ui.painter().galley(pos2(rect.left() + 46.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT);
            let button = area(rect.right() - 48.0, rect.center().y - 22.0, 44.0, 44.0);
            close = self.notice.is_some() && icon_button(ui, button, Icon::Close, 14.0, "Fechar aviso", &theme::accent());
            if let Some(explain) = explain.filter(|_| self.notice.is_some()) {
                let at = area(button.left() - room + 6.0, rect.center().y - 20.0, room - 12.0, 40.0);
                open = explain.show(ui, at, &theme::accent());
            }
        });
        let log = log.clone().filter(|_| open);
        if close || open {
            self.notice = None;
        }
        if let Some(instance) = log {
            self.open_log(Some(&instance));
        }
    }

    pub fn open_folder(&mut self, instance: &Instance) {
        let folder = instance.game_dir(&self.paths);
        let opened = std::fs::create_dir_all(&folder).map_err(Into::into).and_then(|()| platform::open_external(folder.as_os_str()));
        self.report(opened);
    }

    /// Takes an installation off the shelf. Returns whether it left.
    pub fn discard(&mut self, instance: &Instance) -> bool {
        let worlds = !instance.worlds(&self.paths).is_empty();
        match instance.discard(&self.paths) {
            Ok(folder) => {
                self.reload_instances();
                let kept = if worlds { format!(" Os mundos ficaram guardados em {}", folder.display()) } else { String::new() };
                self.say(format!("{} saiu da estante.{kept}", instance.name), false);
                true
            }
            Err(error) => {
                self.say(format!("{error:#}"), true);
                false
            }
        }
    }

    pub fn open_instance(&mut self, id: &str) {
        self.detail = Detail::default();
        self.forget_mods();
        self.screen = Screen::Instance(id.to_owned());
    }
}

/// The window has no system frame, so its edges are handled here.
fn resize_edges(ui: &Ui, window: Rect) {
    use ResizeDirection as To;
    let edge = 5.0;
    let (l, t, r, b) = (window.left(), window.top(), window.right(), window.bottom());
    let zones = [
        (area(l, t, window.width(), edge), To::North, CursorIcon::ResizeNorth),
        (area(l, b - edge, window.width(), edge), To::South, CursorIcon::ResizeSouth),
        (area(l, t, edge, window.height()), To::West, CursorIcon::ResizeWest),
        (area(r - edge, t, edge, window.height()), To::East, CursorIcon::ResizeEast),
        (area(l, t, 12.0, 12.0), To::NorthWest, CursorIcon::ResizeNorthWest),
        (area(r - 12.0, t, 12.0, 12.0), To::NorthEast, CursorIcon::ResizeNorthEast),
        (area(l, b - 12.0, 12.0, 12.0), To::SouthWest, CursorIcon::ResizeSouthWest),
        (area(r - 12.0, b - 12.0, 12.0, 12.0), To::SouthEast, CursorIcon::ResizeSouthEast),
    ];
    for (index, (zone, direction, cursor)) in zones.into_iter().enumerate() {
        let response = ui.interact(zone, ui.scope_id().with(("edge", index)), Sense::drag()).on_hover_cursor(cursor);
        if response.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

/// How long ago something happened, the way people say it.
pub fn ago(when: u64) -> String {
    let elapsed = now().saturating_sub(when);
    match (elapsed / 3600, elapsed / 86_400) {
        (0, _) => "agora há pouco".to_owned(),
        (hours, 0) => format!("há {hours} h"),
        (_, 1) => "ontem".to_owned(),
        (_, days @ 2..=59) => format!("há {days} dias"),
        (_, days) => format!("há {} meses", days / 30),
    }
}

impl eframe::App for App {
    /// Also runs while the window is minimized, when nothing is drawn: the end of the game
    /// has to bring the launcher back or close it.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.hear();
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.picker = rfd::FileDialog::new().set_parent(frame);
        self.show(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_settings();
        let side = if self.on_realms { "realms" } else { "minecraft" };
        if let Err(error) = state::write(&self.paths, LAST_SIDE, side.into()) {
            eternal_core::log::warn!(target: "config", "{error:#}");
        }
        eternal_core::log::info!(target: "launcher", "Launcher fechado");
    }
}
