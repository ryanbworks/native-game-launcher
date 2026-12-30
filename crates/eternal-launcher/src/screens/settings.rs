//! Preferences of the whole launcher, the space it takes and its logs.

use super::{hairline, logs};
use crate::app::{App, Load, Screen};
use crate::theme;
use crate::widgets::{self, Button, Field, Icon, Look, area, field, line, segments, switch};
use eframe::egui::{Align2, Rect, Ui, pos2, vec2};
use eternal_core::journal;
use eternal_core::launch::java_arguments;
use eternal_core::state::{AfterLaunch, Language, StartOn, parse_window};
use eternal_core::storage::{self, Usage};
use eternal_core::{LAUNCHER_VERSION, platform};

const TABS: [&str; 5] = ["Geral", "Jogo", "Avançado", "Armazenamento", "Registros"];
pub const STORAGE: usize = 3;
pub const LOGS: usize = 4;

const SIZES: [(u32, u32); 4] = [(854, 480), (1280, 720), (1600, 900), (1920, 1080)];
const SCALES: [u32; 4] = [90, 100, 110, 125];
const DOWNLOADS: [u32; 4] = [4, 8, 16, 32];
const ROW: f32 = 68.0;

pub fn show(app: &mut App, ui: &mut Ui, page: Rect, tab: usize) {
    if let Some(index) = widgets::tabs(ui, page.min + vec2(16.0, 12.0), &TABS, tab, &theme::accent()) {
        app.screen = Screen::Settings(index);
    }
    if tab == LOGS {
        return logs::show(app, ui, Rect::from_min_max(pos2(page.left(), page.top() + 68.0), page.max));
    }
    let content = super::content(page);
    let mut rows = Rows { next: area(content.left(), content.top(), content.width().min(880.0), ROW) };
    match tab {
        0 => general(app, ui, &mut rows),
        1 => game(app, ui, &mut rows),
        2 => advanced(app, ui, &mut rows),
        _ => space(app, ui, &mut rows),
    }
}

/// One preference below the other.
struct Rows {
    next: Rect,
}

impl Rows {
    /// The next row, with its text on the left and `room` free on the right.
    fn row(&mut self, ui: &Ui, title: &str, detail: &str, room: f32) -> Rect {
        let rect = self.next;
        self.next = rect.translate(vec2(0.0, rect.height()));
        let at = |down: f32| pos2(rect.left(), rect.center().y + down);
        let width = rect.width() - room - 28.0;
        line(ui.painter(), at(-10.0), Align2::LEFT_CENTER, title, theme::semibold(15.5), theme::TEXT, width);
        line(ui.painter(), at(11.0), Align2::LEFT_CENTER, detail, theme::body(13.5), theme::soft(), width);
        hairline(ui, rect);
        rect
    }

    fn switch(&mut self, ui: &Ui, title: &str, detail: &str, value: &mut bool) {
        let rect = self.row(ui, title, detail, 46.0);
        if switch(ui, pos2(rect.right() - 23.0, rect.center().y), *value, title, &theme::accent()) {
            *value ^= true;
        }
    }

    /// Options side by side, with `after` free on their right; returns the one clicked.
    fn options(
        &mut self,
        ui: &Ui,
        title: &str,
        detail: &str,
        labels: &[impl AsRef<str>],
        selected: Option<usize>,
        after: f32,
    ) -> Option<usize> {
        let width = widgets::segments_width(ui.painter(), labels);
        let rect = self.row(ui, title, detail, width + after);
        let at = pos2(rect.right() - width - after, rect.center().y - 22.0);
        segments(ui, at, 0.0, labels, selected.unwrap_or(usize::MAX), &theme::accent())
    }

    fn choose<T: Copy + PartialEq>(&mut self, ui: &Ui, title: &str, detail: &str, options: &[(T, &str)], value: &mut T) {
        let labels: Vec<_> = options.iter().map(|(_, label)| *label).collect();
        let selected = options.iter().position(|(option, _)| option == value);
        if let Some(index) = self.options(ui, title, detail, &labels, selected, 0.0) {
            *value = options[index].0;
        }
    }
}

fn general(app: &mut App, ui: &mut Ui, rows: &mut Rows) {
    let settings = &mut app.settings;
    let after = [(AfterLaunch::Hide, "Esconder"), (AfterLaunch::Close, "Fechar"), (AfterLaunch::Stay, "Continuar aberto")];
    let detail = match settings.after_launch {
        AfterLaunch::Hide => "O launcher volta quando o jogo fecha.",
        AfterLaunch::Close => "Ele só se esconde quando precisa contar seu tempo ou mostrar sua skin.",
        AfterLaunch::Stay => "O launcher fica onde está.",
    };
    rows.choose(ui, "Ao abrir o jogo", detail, &after, &mut settings.after_launch);
    let sides = [(StartOn::Last, "Onde parei"), (StartOn::Minecraft, "Minecraft"), (StartOn::Realms, "Eternal Realms")];
    rows.choose(ui, "Começar em", "O lado que aparece quando o launcher abre.", &sides, &mut settings.start_on);
    let labels = SCALES.map(|scale| format!("{scale}%"));
    let selected = SCALES.iter().position(|scale| *scale == settings.scale);
    let detail = "Textos e botões do launcher. Diminui sozinho se não couber na tela.";
    if let Some(index) = rows.options(ui, "Tamanho da interface", detail, &labels, selected, 0.0) {
        settings.scale = SCALES[index];
    }
    rows.switch(ui, "Animações do launcher", "Desligue se preferir tudo parado.", &mut settings.animations);
    let folder = app.paths.data.display().to_string();
    let button = Button::new("Abrir pasta", Look::Plain).icon(Icon::Folder);
    let width = button.width(ui.painter());
    let rect = rows.row(ui, "Pasta do launcher", &folder, width);
    if button.show(ui, area(rect.right() - width, rect.center().y - 22.0, width, 44.0), &theme::accent()) {
        app.report(platform::open_external(app.paths.data.as_os_str()));
    }
    let about = format!("Eternal Launcher {LAUNCHER_VERSION}. Projeto independente, sem ligação com a Mojang ou a Microsoft.");
    ui.painter().text(rect.left_bottom() + vec2(0.0, 26.0), Align2::LEFT_CENTER, about, theme::body(13.0), theme::faint());
}

fn game(app: &mut App, ui: &mut Ui, rows: &mut Rows) {
    const FIELD: f32 = 124.0;
    let settings = &mut app.settings;
    rows.switch(ui, "Abrir em tela cheia", "Cada instalação pode ter a sua escolha, em Mods e ajustes.", &mut settings.fullscreen);
    let labels = SIZES.map(|(width, height)| format!("{width} × {height}"));
    let selected = SIZES.iter().position(|size| *size == settings.window);
    let top = rows.next;
    if let Some(index) = rows.options(ui, "Janela do jogo", "Fora da tela cheia.", &labels, selected, FIELD + 8.0) {
        settings.window = SIZES[index];
        app.window_draft = None;
    }
    let mut text = app.window_draft.clone().unwrap_or_else(|| format!("{} × {}", settings.window.0, settings.window.1));
    let options = Field { label: "Outro tamanho de janela", hint: "1366 × 768", wrong: parse_window(&text).is_none(), ..Field::default() };
    let input = field(ui, area(top.right() - FIELD, top.center().y - 22.0, FIELD, 44.0), &mut text, options, &theme::accent());
    if input.changed() {
        settings.window = parse_window(&text).unwrap_or(settings.window);
        app.window_draft = Some(text);
    } else if !input.has_focus() {
        app.window_draft = None;
    }
    let room = app.physical_memory * 3 / 4;
    let mut amounts = vec![(None, "Automática".to_owned())];
    amounts.extend([4, 6, 8, 12, 16].into_iter().filter(|gb| gb * 1024 <= room).map(|gb| (Some(gb as u32 * 1024), format!("{gb} GB"))));
    let amounts: Vec<_> = amounts.iter().map(|(value, label)| (*value, label.as_str())).collect();
    rows.choose(ui, "Memória do jogo", "Para instalações sem ajuste próprio.", &amounts, &mut settings.memory);
    let languages = [(Language::Portuguese, "Português"), (Language::English, "Inglês"), (Language::Game, "O jogo decide")];
    rows.choose(ui, "Idioma do jogo", "Só na primeira vez que uma instalação abre.", &languages, &mut settings.language);
}

fn advanced(app: &mut App, ui: &mut Ui, rows: &mut Rows) {
    let settings = &mut app.settings;
    rows.next.set_height(104.0);
    let rect = rows.next;
    rows.next = rect.translate(vec2(0.0, rect.height()));
    rows.next.set_height(ROW);
    let title = "Argumentos do Java";
    ui.painter().text(rect.left_top() + vec2(0.0, 18.0), Align2::LEFT_CENTER, title, theme::semibold(15.5), theme::TEXT);
    let wrong = java_arguments(&settings.java_arguments).err().map(|error| error.to_string());
    let detail = wrong.as_deref().unwrap_or("Valem para todas as instalações. Deixe vazio se não souber o que colocar.");
    let color = if wrong.is_some() { theme::RED } else { theme::soft() };
    let at = rect.right_top() + vec2(0.0, 18.0);
    line(ui.painter(), at, Align2::RIGHT_CENTER, detail, theme::body(13.5), color, rect.width() - 180.0);
    let input = area(rect.left(), rect.top() + 38.0, rect.width(), 46.0);
    let options = Field { label: title, hint: "-XX:+UseZGC", wrong: wrong.is_some(), ..Field::default() };
    field(ui, input, &mut settings.java_arguments, options, &theme::accent());
    hairline(ui, rect);
    if cfg!(windows) {
        let detail = "O Windows atende o jogo antes dos outros programas. Pode atrapalhar uma gravação.";
        rows.switch(ui, "Dar prioridade ao jogo", detail, &mut settings.ahead);
    }
    let labels = DOWNLOADS.map(|count| count.to_string());
    let selected = DOWNLOADS.iter().position(|count| *count == settings.downloads);
    let detail = "Diminua se a internet da casa ficar lenta enquanto o jogo baixa.";
    if let Some(index) = rows.options(ui, "Downloads ao mesmo tempo", detail, &labels, selected, 0.0) {
        settings.downloads = DOWNLOADS[index];
    }
}

/// Adds up the folders again, in the background.
pub fn measure(app: &mut App) {
    if app.usage.is_none() {
        app.usage = Some(Load::Waiting);
    }
    let paths = app.paths.clone();
    app.ask(move || storage::measure(&paths), |app, usage| app.usage = Some(Load::Ready(usage)));
}

fn space(app: &mut App, ui: &mut Ui, rows: &mut Rows) {
    let accent = theme::accent();
    let usage = app.usage.as_ref().and_then(Load::ready).copied();
    let size = |bytes: fn(&Usage) -> u64| usage.as_ref().map_or("…".to_owned(), |usage| journal::size(bytes(usage)));
    let top = rows.next;
    let total = size(Usage::total);
    let text = ui.painter().text(top.left_top() + vec2(0.0, 22.0), Align2::LEFT_CENTER, total, theme::display(24.0), theme::TEXT);
    let free = if usage.is_some() {
        format!("usados pelo launcher. Livres no disco: {}", size(|usage| usage.free))
    } else {
        "somando as pastas".into()
    };
    ui.painter().text(pos2(text.right() + 12.0, top.top() + 25.0), Align2::LEFT_CENTER, free, theme::body(14.0), theme::soft());
    rows.next = area(top.left(), top.top() + 48.0, top.width(), 52.0);
    let playing = app.play.is_some();
    let mut clean: Option<fn(&eternal_core::paths::Paths) -> eternal_core::Result<()>> = None;
    type Part = (&'static str, &'static str, fn(&Usage) -> u64);
    let parts: [Part; 7] = [
        ("Versões do jogo", "Usadas por todas as instalações", |usage| usage.shared),
        ("Suas instalações", "Mundos, mods e ajustes", |usage| usage.instances),
        ("Eternal Realms", "Os mods do servidor e os seus", |usage| usage.realms),
        ("Java", "Cada época do jogo pede um", |usage| usage.java),
        ("Registros", "O que aconteceu nas últimas vezes", |usage| usage.logs),
        ("Arquivos temporários", "Instaladores que já fizeram seu trabalho", |usage| usage.temporary),
        ("Lixeira do launcher", "Instalações removidas, com os mundos dentro", |usage| usage.trash),
    ];
    for (index, (title, detail, bytes)) in parts.into_iter().enumerate() {
        let rect = rows.next;
        rows.next = rect.translate(vec2(0.0, rect.height()));
        let y = rect.center().y;
        line(ui.painter(), pos2(rect.left(), y), Align2::LEFT_CENTER, title, theme::semibold(15.0), theme::TEXT, 190.0);
        line(
            ui.painter(),
            pos2(rect.left() + 200.0, y),
            Align2::LEFT_CENTER,
            detail,
            theme::body(13.5),
            theme::soft(),
            rect.width() - 480.0,
        );
        ui.painter().text(pos2(rect.right() - 160.0, y), Align2::RIGHT_CENTER, size(bytes), theme::semibold(14.5), theme::bright());
        hairline(ui, rect);
        if index < 5 {
            continue;
        }
        let has = usage.as_ref().is_some_and(|usage| bytes(usage) > 0) && !playing;
        let asking = app.detail.confirm.as_deref() == Some(title);
        let (label, look) = match (asking, index) {
            (true, _) => ("Apagar mesmo?", Look::Danger),
            (_, 5) => ("Limpar", Look::Plain),
            _ => ("Esvaziar", Look::Plain),
        };
        let button = area(rect.right() - 140.0, y - 20.0, 140.0, 40.0);
        if Button::new(label, look).enabled(has).show(ui, button, &accent) {
            if asking {
                app.detail.confirm = None;
                clean = Some(if index == 5 { storage::clear_temporary } else { storage::empty_trash });
            } else {
                app.detail.confirm = Some(title.to_owned());
            }
        }
    }
    if let Some(clean) = clean {
        let paths = app.paths.clone();
        app.ask(
            move || clean(&paths),
            |app, result| {
                app.report(result);
                measure(app);
            },
        );
    }
}
