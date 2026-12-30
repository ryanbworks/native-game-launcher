//! What the launcher, the game and the installers wrote, as it happens.

use super::empty;
use crate::app::App;
use crate::motion;
use crate::theme;
use crate::widgets::{self, Button, Field, Icon, Look, area, block, field, icon_button, line, paragraph, segments, switch};
use eframe::egui::{Align2, Color32, Id, Label, Popup, Rect, RichText, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use eternal_core::history;
use eternal_core::instance::Instance;
use eternal_core::journal::{self, Detail};
use eternal_core::log::Level;
use eternal_core::log_reader::{self, Entry, Found, Source, Tail};
use eternal_core::platform;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SIDE: f32 = 300.0;
const ROW: f32 = 24.0;
const EVERY: Duration = Duration::from_millis(500);
const SESSIONS: [u32; 3] = [5, 10, 30];
/// What each filter lets through.
const FILTERS: [(&str, Level); 3] = [("Tudo", Level::Trace), ("Avisos", Level::Warn), ("Erros", Level::Error)];

pub struct State {
    source: Source,
    found: Vec<Found>,
    tail: Option<Tail>,
    read: Option<Instant>,
    query: String,
    filter: usize,
    /// The entries that pass the filter, and what they were chosen from.
    shown: Vec<usize>,
    chosen_from: Option<(u64, String, usize)>,
    /// The entry open below the list. A copy, because the oldest ones leave the memory.
    selected: Option<(usize, Entry)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            source: Source::Launcher,
            found: Vec::new(),
            tail: None,
            read: None,
            query: String::new(),
            filter: 0,
            shown: Vec::new(),
            chosen_from: None,
            selected: None,
        }
    }
}

impl State {
    fn open(&mut self, file: Option<PathBuf>) {
        if self.tail.as_ref().map(|tail| &tail.file) != file.as_ref() {
            self.tail = file.map(|file| Tail::open(&file));
            (self.selected, self.chosen_from) = (None, None);
        }
    }

    fn choose(&mut self) {
        let Some(tail) = &self.tail else { return self.shown.clear() };
        let from = (tail.version, self.query.clone(), self.filter);
        if self.chosen_from.as_ref() == Some(&from) {
            return;
        }
        let (query, least) = (self.query.trim().to_lowercase(), FILTERS[self.filter].1);
        let passes = |entry: &Entry| {
            entry.level <= least && (query.is_empty() || entry.area.contains(&query) || entry.text.to_lowercase().contains(&query))
        };
        self.shown = (0..tail.entries.len()).filter(|index| passes(&tail.entries[*index])).collect();
        self.chosen_from = Some(from);
    }
}

/// Every place with a game that can have a log.
fn games(app: &App) -> Vec<Instance> {
    app.instances.iter().cloned().chain([Instance::realms()]).collect()
}

/// Looks for the logs again and opens `wanted`, the one already open or the most recent.
fn look(app: &App, state: &mut State, wanted: Option<PathBuf>) {
    state.found = log_reader::find(&app.paths, state.source, &games(app));
    let current = wanted.or(state.tail.as_ref().map(|tail| tail.file.clone()));
    let kept = current.filter(|file| state.found.iter().any(|found| found.file == *file));
    state.open(kept.or_else(|| state.found.first().map(|found| found.file.clone())));
}

pub fn refresh(app: &mut App) {
    let mut state = std::mem::take(&mut app.logs);
    look(app, &mut state, None);
    app.logs = state;
}

/// A game opened or closed: its log enters the list, and whoever was reading the last one goes
/// on to it.
pub fn follow(app: &mut App) {
    let mut state = std::mem::take(&mut app.logs);
    let reading = state.tail.as_ref().map(|tail| &tail.file);
    let last = state.found.first().map(|found| &found.file);
    if state.source == Source::Game && reading == last {
        state.tail = None;
    }
    look(app, &mut state, None);
    app.logs = state;
}

/// Opens the last thing that went wrong, for the preview.
pub fn open_last_error(app: &mut App) {
    let entries = app.logs.tail.as_ref().map(|tail| &tail.entries);
    let found = entries.and_then(|entries| entries.iter().enumerate().rev().find(|(_, entry)| entry.level == Level::Error));
    app.logs.selected = found.map(|(index, entry)| (index, entry.clone()));
}

/// Opens the log of one installation, or the launcher's own.
pub fn open(app: &mut App, instance: Option<&str>) {
    let mut state = State { source: if instance.is_some() { Source::Game } else { Source::Launcher }, ..State::default() };
    let file = instance.and_then(|id| games(app).into_iter().find(|game| game.id == id)).map(|game| history::newest(&app.paths, &game));
    look(app, &mut state, file);
    app.logs = state;
}

pub fn show(app: &mut App, ui: &mut Ui, page: Rect) {
    let mut state = std::mem::take(&mut app.logs);
    if state.read.is_none_or(|read| read.elapsed() >= EVERY) {
        if state.found.is_empty() {
            look(app, &mut state, None);
        } else if let Some(tail) = &mut state.tail {
            tail.refresh();
        }
        state.read = Some(Instant::now());
    }
    ui.ctx().request_repaint_after(EVERY);
    let side = Rect::from_min_max(pos2(page.right() - SIDE, page.top()), page.max);
    let main = Rect::from_min_max(pos2(page.left() + 28.0, page.top()), pos2(side.left() - 24.0, page.bottom() - 8.0));
    viewer(app, ui, main, &mut state);
    ui.painter().rect_filled(side, 0, theme::panel());
    ui.scope_builder(UiBuilder::new().max_rect(side), |ui| {
        ScrollArea::vertical().id_salt("log-options").auto_shrink(false).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(SIDE, side.height().max(432.0)), Sense::hover());
            options(app, ui, rect, &state);
        });
    });
    app.logs = state;
}

fn viewer(app: &App, ui: &mut Ui, rect: Rect, state: &mut State) {
    let accent = theme::accent();
    let labels = Source::ALL.map(Source::name);
    let sources = widgets::segments_width(ui.painter(), &labels);
    let selected = Source::ALL.iter().position(|source| *source == state.source).unwrap_or(0);
    if let Some(index) = segments(ui, rect.min, 0.0, &labels, selected, &accent) {
        *state = State { source: Source::ALL[index], ..State::default() };
        look(app, state, None);
    }
    picker(app, ui, area(rect.left() + sources + 8.0, rect.top(), rect.width() - sources - 8.0, 44.0), state);

    let labels = FILTERS.map(|(name, _)| name);
    let filters = widgets::segments_width(ui.painter(), &labels);
    let row = rect.top() + 52.0;
    let input = area(rect.left(), row, rect.width() - filters - 8.0, 44.0);
    let options = Field { label: "Procurar no registro", hint: "Procurar", icon: Some(Icon::Search), ..Field::default() };
    field(ui, input, &mut state.query, options, &accent);
    if let Some(index) = segments(ui, pos2(rect.right() - filters, row), 0.0, &labels, state.filter, &accent) {
        state.filter = index;
    }
    state.choose();

    let below = if state.selected.is_some() { (rect.height() * 0.36).clamp(120.0, 260.0) } else { 0.0 };
    let list = Rect::from_min_max(pos2(rect.left(), row + 56.0), pos2(rect.right(), rect.bottom() - below));
    entries(ui, list, state);
    let selected = state.selected.as_ref().map(|(_, entry)| entry.clone());
    if let Some(entry) = selected
        && whole(ui, Rect::from_min_max(pos2(rect.left(), list.bottom() + 8.0), rect.max), &entry)
    {
        state.selected = None;
    }
}

/// The list of logs.
pub fn popup() -> Id {
    Id::unique("log-list")
}

/// How a game ended, when there is something to say.
fn ending(app: &App, found: &Found, all: &[Found]) -> Option<(String, Color32)> {
    if let Some(end) = &found.end {
        return Some(if end.ok { (end.lasted.clone(), theme::soft()) } else { (format!("Erro após {}", end.lasted), theme::RED) });
    }
    let playing = app.play.as_ref().is_some_and(|play| play.open && Some(&play.instance) == found.instance.as_ref());
    let last = all.iter().find(|other| other.instance == found.instance) == Some(found);
    (playing && last).then(|| ("Aberto agora".to_owned(), theme::GREEN))
}

/// Which session or game is being read, and since when.
fn picker(app: &App, ui: &mut Ui, rect: Rect, state: &mut State) {
    let current = state.tail.as_ref().and_then(|tail| state.found.iter().find(|found| found.file == tail.file));
    let name = current.map_or("Nenhum registro", |found| found.title.as_str());
    let when = current.map(|found| found.when.friendly()).unwrap_or_default();
    let response = ui.interact(rect, ui.scope_id().with("log-picker"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("Registro aberto: {name}, {when}")));
    let lit = motion::hover(&response).max(f32::from(u8::from(response.has_focus())));
    block(ui.painter(), rect, 1, theme::sunken().lerp_to_gamma(theme::hover(), lit));
    let write = |up: f32, text: &str, font, color| {
        line(ui.painter(), rect.left_center() + vec2(14.0, up), Align2::LEFT_CENTER, text, font, color, rect.width() - 50.0);
    };
    write(if current.is_some() { -8.5 } else { 0.0 }, name, theme::semibold(14.5), theme::TEXT);
    if let Some(found) = current {
        let text = if found.detail.is_empty() { when } else { format!("{when}  ·  {}", found.detail) };
        write(9.5, &text, theme::body(12.5), theme::soft());
    }
    widgets::icon(ui.painter(), pos2(rect.right() - 20.0, rect.center().y), 16.0, Icon::Down, theme::faint());
    let mut chosen = None;
    Popup::menu(&response).id(popup()).show(|ui| {
        let width = (rect.width() - 12.0).max(360.0);
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
            let mut day = String::new();
            for found in &state.found {
                let this = found.when.day_name();
                if this != day {
                    let (rect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                    let at = rect.left_center() + vec2(12.0, 2.0);
                    ui.painter().text(at, Align2::LEFT_CENTER, &this, theme::bold(13.0), theme::soft());
                    day = this;
                }
                let on = state.tail.as_ref().is_some_and(|tail| tail.file == found.file);
                if choice(ui, width, found, ending(app, found, &state.found), on) {
                    chosen = Some(found.file.clone());
                }
            }
        });
    });
    if chosen.is_some() {
        state.open(chosen);
        Popup::close_all(ui.ctx());
    }
}

/// One log of the list: which game, when and how it ended.
fn choice(ui: &mut Ui, width: f32, found: &Found, end: Option<(String, Color32)>, on: bool) -> bool {
    let (row, response) = ui.allocate_exact_size(vec2(width, 50.0), Sense::click());
    let ended = end.as_ref().map(|(text, _)| format!(", {text}")).unwrap_or_default();
    let label = format!("{}, {}, {}{ended}", found.title, found.when.friendly(), found.detail);
    response.widget_info(|| WidgetInfo::selected(Role::MenuItem, true, on, &label));
    let lit = motion::hover(&response).max(f32::from(u8::from(response.has_focus())));
    let resting = if on { theme::accent().soft } else { Color32::TRANSPARENT };
    block(ui.painter(), row, 1, resting.lerp_to_gamma(theme::hover(), lit));
    let write = |right: bool, up: f32, text: &str, font, color, room: f32| {
        let (at, align) = if right {
            (row.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER)
        } else {
            (row.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER)
        };
        line(ui.painter(), at + vec2(0.0, up), align, text, font, color, room).width()
    };
    let clock = write(true, -9.0, &found.when.clock(), theme::semibold(13.5), theme::TEXT, 60.0);
    write(false, -9.0, &found.title, theme::semibold(14.5), theme::TEXT, width - clock - 40.0);
    let (end, color) = end.unwrap_or_default();
    let ended = write(true, 10.0, &end, theme::body(12.5), color, 150.0);
    write(false, 10.0, &found.detail, theme::body(12.5), theme::soft(), width - ended - 40.0);
    response.clicked()
}

fn entries(ui: &mut Ui, rect: Rect, state: &mut State) {
    block(ui.painter(), rect, 1, theme::sunken());
    let Some(tail) = state.tail.as_ref() else {
        let text = match state.source {
            Source::Launcher => "O registro desta sessão não pôde ser criado.",
            Source::Game => "Ele aparece depois que você abre um jogo.",
            Source::Installers => "Ele aparece quando o Forge ou o OptiFine é instalado.",
        };
        return empty(ui, rect, "Ainda não há registro aqui", text);
    };
    if state.shown.is_empty() {
        let (title, text) = if state.query.is_empty() && state.filter == 0 {
            ("Nada escrito ainda", "")
        } else {
            ("Nada encontrado", "Mude a busca ou volte para Tudo.")
        };
        return empty(ui, rect, title, text);
    }
    let mut clicked = None;
    let inside = rect.shrink2(vec2(2.0, 6.0));
    ui.scope_builder(UiBuilder::new().max_rect(inside), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        // New lines push the old ones up, unless the player went up to read something.
        let list = ScrollArea::vertical().id_salt(("log", &tail.file)).auto_shrink(false).stick_to_bottom(true).min_scrolled_height(0.0);
        list.show_rows(ui, ROW, state.shown.len(), |ui, range| {
            for index in &state.shown[range] {
                let entry = &tail.entries[*index];
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let on = state.selected.as_ref().is_some_and(|(selected, copy)| selected == index && copy == entry);
                response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, first_line(entry)));
                if on {
                    ui.painter().rect_filled(row, 0, theme::accent().soft);
                } else if response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(row, 0, theme::hover());
                }
                let y = row.center().y;
                if let Some(game) = log_reader::announced(&entry.area, &entry.text).filter(|_| state.source == Source::Launcher) {
                    // Where one game ends and the next begins.
                    let at = pos2(row.left() + 12.0, y);
                    let name = line(ui.painter(), at, Align2::LEFT_CENTER, &game, theme::bold(14.0), theme::TEXT, row.width() - 120.0);
                    let time = entry.time.get(..5).unwrap_or(&entry.time);
                    let end = pos2(row.right() - 16.0, y);
                    let time = ui.painter().text(end, Align2::RIGHT_CENTER, time, theme::body(12.5), theme::soft());
                    ui.painter().hline(name.right() + 12.0..=time.left() - 12.0, y, (1.0, theme::outline()));
                    if response.clicked() {
                        clicked = Some((*index, entry.clone()));
                    }
                    continue;
                }
                let write = |x: f32, text: &str, font, color, width| {
                    line(ui.painter(), pos2(row.left() + x, y), Align2::LEFT_CENTER, text, font, color, width)
                };
                write(12.0, &entry.time, theme::body(12.5), theme::faint(), 78.0);
                write(96.0, &entry.area, theme::body(12.5), theme::soft(), 84.0);
                let mut left = 188.0;
                let color = match entry.level {
                    Level::Error => Some(theme::RED),
                    Level::Warn => Some(theme::AMBER),
                    _ => None,
                };
                if let Some(color) = color {
                    let name = write(left, journal::level_name(entry.level), theme::bold(12.5), color, 60.0);
                    left = name.right() - row.left() + 8.0;
                }
                let color = if entry.level > Level::Info { theme::soft() } else { theme::TEXT };
                write(left, &first_line(entry), theme::body(13.5), color, row.width() - left - 16.0);
                if response.clicked() {
                    clicked = Some((*index, entry.clone()));
                }
            }
        });
    });
    if let Some(clicked) = clicked {
        // The same one again closes it.
        state.selected = if state.selected.as_ref() == Some(&clicked) { None } else { Some(clicked) };
    }
}

/// The part that fits a row, telling when there is more.
fn first_line(entry: &Entry) -> String {
    let mut lines = entry.text.lines();
    let first: String = lines.next().unwrap_or_default().chars().take(400).collect();
    match lines.count() {
        0 => first,
        1 => format!("{first}  (+1 linha)"),
        count => format!("{first}  (+{count} linhas)"),
    }
}

/// A whole entry, to read and to copy. Returns whether it was closed.
fn whole(ui: &mut Ui, rect: Rect, entry: &Entry) -> bool {
    let accent = theme::accent();
    block(ui.painter(), rect, 1, theme::panel());
    let head = [entry.time.as_str(), &entry.area, journal::level_name(entry.level)];
    let head = head.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  ·  ");
    let at = rect.left_top() + vec2(16.0, 22.0);
    line(ui.painter(), at, Align2::LEFT_CENTER, &head, theme::semibold(13.0), theme::soft(), rect.width() - 130.0);
    if icon_button(ui, area(rect.right() - 88.0, rect.top(), 44.0, 44.0), Icon::Copy, 16.0, "Copiar esta parte", &accent) {
        ui.ctx().copy_text(journal::share(&entry.text));
    }
    let close = icon_button(ui, area(rect.right() - 46.0, rect.top(), 44.0, 44.0), Icon::Close, 13.0, "Fechar esta parte", &accent);
    let inside = Rect::from_min_max(pos2(rect.left() + 16.0, rect.top() + 42.0), rect.max - vec2(6.0, 8.0));
    ui.scope_builder(UiBuilder::new().max_rect(inside), |ui| {
        ScrollArea::vertical().id_salt("log-entry").auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
            let text: String = entry.text.chars().take(60_000).collect();
            ui.add(Label::new(RichText::new(text).font(theme::body(13.5)).color(theme::TEXT)).selectable(true).wrap());
        });
    });
    close
}

fn options(app: &mut App, ui: &mut Ui, rect: Rect, state: &State) {
    let accent = theme::accent();
    let (left, width) = (rect.left() + 24.0, rect.width() - 48.0);
    let mut y = rect.top() + 22.0;
    let heading = |ui: &Ui, y: f32, text: &str| {
        ui.painter().text(pos2(left, y), Align2::LEFT_CENTER, text, theme::semibold(14.5), theme::TEXT);
    };
    heading(ui, y, "Quanto anotar");
    let labels = Detail::ALL.map(Detail::name);
    let selected = Detail::ALL.iter().position(|detail| *detail == app.settings.log_detail).unwrap_or(0);
    if let Some(index) = segments(ui, pos2(left, y + 18.0), width, &labels, selected, &accent) {
        app.settings.log_detail = Detail::ALL[index];
    }
    let about = match app.settings.log_detail {
        Detail::Normal => "O principal de cada etapa e todos os problemas.",
        Detail::Detailed => "Também cada pedido à internet e quanto tempo levou.",
        Detail::Everything => "Também cada arquivo, um por um.",
    };
    paragraph(ui.painter(), pos2(left, y + 70.0), about, theme::body(13.0), theme::soft(), width, 2);

    y += 128.0;
    heading(ui, y, "Jogo detalhado");
    if switch(ui, pos2(rect.right() - 47.0, y), app.settings.game_debug, "Registro detalhado do jogo", &accent) {
        app.settings.game_debug ^= true;
    }
    let about = "Para descobrir qual mod dá problema. Deixa o jogo mais lento.";
    paragraph(ui.painter(), pos2(left, y + 16.0), about, theme::body(13.0), theme::soft(), width, 2);

    y += 72.0;
    heading(ui, y, "Sessões guardadas");
    let labels = SESSIONS.map(|count| count.to_string());
    let selected = SESSIONS.iter().position(|count| *count == app.settings.log_sessions).unwrap_or(usize::MAX);
    if let Some(index) = segments(ui, pos2(left, y + 18.0), width, &labels, selected, &accent) {
        app.settings.log_sessions = SESSIONS[index];
    }
    let about = "Do launcher e de cada Minecraft.";
    paragraph(ui.painter(), pos2(left, y + 70.0), about, theme::body(13.0), theme::soft(), width, 1);

    let bottom = rect.bottom() - 16.0;
    let half = (width - 8.0) / 2.0;
    let small = |index: f32| area(left + index * (half + 8.0), bottom - 100.0, half, 44.0);
    if Button::new("Copiar", Look::Plain).icon(Icon::Copy).enabled(!state.shown.is_empty()).show(ui, small(0.0), &accent)
        && let Some(tail) = &state.tail
    {
        // The end is what matters, and chats refuse more than this anyway.
        let last = &state.shown[state.shown.len().saturating_sub(2000)..];
        let row = |index: &usize| {
            let entry = &tail.entries[*index];
            format!("{} [{}] [{}] {}", entry.time, journal::level_name(entry.level), entry.area, entry.text)
        };
        ui.ctx().copy_text(journal::share(&last.iter().map(row).collect::<Vec<_>>().join("\n")));
        app.say("Registro copiado, sem senhas nem sessões.", false);
    }
    if Button::new("Abrir pasta", Look::Plain).icon(Icon::Folder).show(ui, small(1.0), &accent) {
        let opened = match &state.tail {
            Some(tail) => platform::reveal(&tail.file),
            None => platform::open_external(app.paths.data.as_os_str()),
        };
        app.report(opened);
    }
    let label = if app.packing { "Juntando" } else { "Salvar para enviar" };
    if Button::new(label, Look::Primary).enabled(!app.packing).show(ui, area(left, bottom - 48.0, width, 48.0), &accent) {
        app.packing = true;
        // The game being read goes along, or the last one played.
        let read =
            state.tail.as_ref().and_then(|tail| state.found.iter().find(|found| found.file == tail.file && found.instance.is_some()));
        let of = read.and_then(|found| games(app).into_iter().find(|game| Some(&game.id) == found.instance.as_ref()));
        let file = read.map(|found| found.file.clone());
        let game = of.or_else(|| app.current()).or_else(|| Some(Instance::realms()));
        let paths = app.paths.clone();
        app.ask(
            move || log_reader::pack(&paths, game.as_ref(), file.as_deref()).and_then(|file| platform::reveal(&file).map(|()| file)),
            |app, result| {
                app.packing = false;
                match result {
                    Ok(file) => {
                        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        app.say(format!("{name} está pronto para enviar, sem senhas nem sessões."), false);
                    }
                    Err(error) => app.say(format!("{error:#}"), true),
                }
            },
        );
    }
}
