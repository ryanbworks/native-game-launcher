//! Mods and settings of one installation.

use super::{about_boost, empty, hairline, minecraft_tabs, mods_name};
use crate::app::{App, Event, Load, Screen};
use crate::motion;
use crate::theme;
use crate::widgets::{
    self, Button, Field, Icon, Look, area, block_outline, choice, field, icon_button, line, paragraph, picture, segments, shade,
};
use eframe::egui::{Align2, Color32, Key, Rect, Role, ScrollArea, Sense, Slider, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use eternal_core::boost::{self, BoostKind};
use eternal_core::horizon::Horizon;
use eternal_core::instance::{Instance, Mod, valid_name};
use eternal_core::launch::java_arguments;
use eternal_core::modrinth;
use eternal_core::task::Task;
use eternal_core::versions::Version;
use std::path::PathBuf;

const ROW: f32 = 52.0;
const SIDE: f32 = 348.0;
/// The least height for the adjustments, with the last two buttons side by side.
const COMPACT: f32 = 344.0;

pub fn show(app: &mut App, ui: &mut Ui, page: Rect, id: &str) {
    minecraft_tabs(app, ui, page, 0);
    let Some(instance) = app.instances.iter().find(|instance| instance.id == id).cloned() else {
        app.screen = Screen::Home;
        return;
    };
    let top = if page.height() < 560.0 { 88.0 } else { 132.0 };
    let banner = area(page.left(), page.top() + 68.0, page.width(), top);
    header(app, ui, banner, &instance);
    let side = Rect::from_min_max(pos2(page.right() - SIDE, banner.bottom()), page.max);
    let main = Rect::from_min_max(banner.left_bottom(), side.left_bottom()).shrink2(vec2(28.0, 0.0));
    let dropped = app.dropped("jar");
    if instance.loader.is_some() {
        add_files(app, &instance, dropped);
    }
    if !app.detail.searching {
        let labels = ["Mods", "Ajustes"];
        if let Some(index) = segments(ui, main.min + vec2(0.0, 16.0), 0.0, &labels, usize::from(app.detail.about), &theme::accent()) {
            app.detail.about = index == 1;
        }
    }
    if app.detail.about {
        about(app, ui, main, &instance);
    } else if instance.loader.is_none() {
        let (title, text) = match &instance.boost {
            _ if instance.horizon => ("O Horizon tem os próprios mods", "Eles ficam no launcher dele, que abre pelo botão ao lado."),
            Some(_) => ("O OptiFine roda sozinho aqui", "Para juntar outros mods, crie uma instalação com Forge."),
            None => ("Esta instalação não tem mods", "Crie outra com Fabric, Forge, NeoForge ou Quilt para usar mods."),
        };
        empty(ui, main, title, text);
    } else if app.detail.searching {
        search(app, ui, main, &instance);
    } else {
        mods(app, ui, main, &instance);
    }
    ui.painter().rect_filled(side, 0, theme::panel());
    ui.scope_builder(UiBuilder::new().max_rect(side), |ui| {
        ScrollArea::vertical().id_salt("adjustments").auto_shrink(false).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(side.width(), side.height().max(COMPACT)), Sense::hover());
            adjustments(app, ui, rect, instance);
        });
    });
}

fn header(app: &mut App, ui: &mut Ui, rect: Rect, instance: &Instance) {
    let accent = theme::accent();
    picture(ui.painter(), rect, 0, app.art.cover(&instance.cover), vec2(0.5, 0.42), Color32::from_gray(215), 1.0);
    // Dark on the left, where the name is.
    shade(ui.painter(), rect, 0, &app.art.side_shade, theme::base());
    if icon_button(ui, area(rect.left() + 18.0, rect.center().y - 22.0, 44.0, 44.0), Icon::Left, 20.0, "Voltar", &accent) {
        app.screen = Screen::Home;
    }
    let button = Button::new("Abrir pasta", Look::Plain).icon(Icon::Folder);
    let width = button.width(ui.painter());
    if button.show(ui, area(rect.right() - 28.0 - width, rect.center().y - 22.0, width, 44.0), &accent) {
        app.open_folder(instance);
    }
    let at = |down: f32| pos2(rect.left() + 76.0, rect.center().y + down);
    let room = rect.width() - 280.0;
    line(ui.painter(), at(-12.0), Align2::LEFT_CENTER, &instance.name, theme::display(29.0), theme::TEXT, room);
    let mut runs = format!("{}, {}", instance.version, instance.description());
    if let Some((loader, number)) = instance.loader.as_ref().and_then(|loader| Some((loader.kind.name(), loader.version.as_deref()?))) {
        runs = runs.replacen(loader, &format!("{loader} {number}"), 1);
    }
    line(ui.painter(), at(22.0), Align2::LEFT_CENTER, &runs, theme::body(14.5), theme::bright(), room);
}

fn mods(app: &mut App, ui: &mut Ui, rect: Rect, instance: &Instance) {
    let accent = theme::accent();
    let list = app.mods_of(instance);
    let left = rect.left() + widgets::segments_width(ui.painter(), &["Mods", "Ajustes"]);
    let on = list.iter().filter(|entry| entry.enabled).count();
    let summary = if list.is_empty() { String::new() } else { format!("{on} ligados de {}", list.len()) };
    ui.painter().text(pos2(left + 14.0, rect.top() + 38.0), Align2::LEFT_CENTER, summary, theme::body(13.5), theme::soft());
    let button = Button::new("Modrinth", Look::Plain).icon(Icon::Search);
    let width = button.width(ui.painter());
    let search = area(rect.right() - width, rect.top() + 16.0, width, 44.0);
    let add = area(search.left() - 52.0, search.top(), 44.0, 44.0);
    if icon_button(ui, add, Icon::Plus, 20.0, "Adicionar mod do computador", &accent) {
        let instance = instance.clone();
        app.pick("Adicionar mod", "Mods do Minecraft (.jar)", &["jar"], move |app, files| add_files(app, &instance, files));
    }
    if button.show(ui, search, &accent) {
        app.detail.searching = true;
        start_search(app, instance);
    }
    let body = Rect::from_min_max(pos2(rect.left(), rect.top() + 74.0), rect.max);
    if list.is_empty() {
        let waiting = instance.boost.as_ref().map(|boost| format!("O {} entra quando você clicar em JOGAR.", boost.name()));
        let text = waiting.as_deref().unwrap_or("Busque no Modrinth ou arraste arquivos .jar para cá.");
        empty(ui, body, "Nenhum mod instalado", text);
        return;
    }
    mod_list(app, ui, body, instance, &list);
}

/// Copies mods from the computer to the installation.
pub fn add_files(app: &mut App, instance: &Instance, files: Vec<PathBuf>) {
    let mut last = None;
    for file in files {
        match instance.add_mod(&app.paths, &file) {
            Ok(name) => last = Some(name),
            Err(error) => app.say(format!("{error:#}"), true),
        }
    }
    app.forget_mods();
    if let Some(name) = last {
        app.say(format!("{name} adicionado. Vale a partir do próximo JOGAR."), false);
    }
}

/// Mods with a switch to turn each one off and on, and a way to remove it.
pub fn mod_list(app: &mut App, ui: &mut Ui, body: Rect, instance: &Instance, list: &[Mod]) {
    let accent = theme::accent();
    let playing = app.play.as_ref().is_some_and(|play| play.instance == instance.id);
    let mut change = None;
    ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("mods").auto_shrink(false).show_rows(ui, ROW, list.len(), |ui, range| {
            for entry in &list[range] {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let y = row.center().y;
                let name = entry.file.trim_end_matches(".jar");
                let color = if entry.enabled { theme::TEXT } else { theme::faint() };
                line(ui.painter(), pos2(row.left(), y), Align2::LEFT_CENTER, name, theme::semibold(14.5), color, row.width() - 200.0);
                if widgets::switch(ui, pos2(row.right() - 134.0, y), entry.enabled, name, &accent) {
                    change = Some((entry.clone(), false));
                }
                let label = format!("Remover {name}");
                if app.detail.confirm.as_deref() == Some(&entry.file) {
                    let button = area(row.right() - 100.0, y - 20.0, 92.0, 40.0);
                    if Button::new("Remover", Look::Danger).show(ui, button, &accent) {
                        change = Some((entry.clone(), true));
                    }
                } else if icon_button(ui, area(row.right() - 76.0, y - 22.0, 44.0, 44.0), Icon::Trash, 18.0, &label, &accent) {
                    app.detail.confirm = Some(entry.file.clone());
                }
                hairline(ui, row);
            }
        });
    });
    if let Some((entry, remove)) = change {
        app.detail.confirm = None;
        if playing {
            app.say("Feche o jogo antes de mudar os mods.", true);
        } else {
            let result = if remove { instance.remove_mod(&app.paths, &entry) } else { instance.toggle_mod(&app.paths, &entry) };
            app.forget_mods();
            app.report(result);
        }
    }
}

pub fn start_search(app: &mut App, instance: &Instance) {
    app.detail.found = Some(Load::Waiting);
    let (instance, query) = (instance.clone(), app.detail.query.clone());
    app.run(move || {
        let found = modrinth::search(&instance, &query);
        Event::ModsFound(query, found)
    });
}

pub fn search(app: &mut App, ui: &mut Ui, rect: Rect, instance: &Instance) {
    let accent = theme::accent();
    if icon_button(ui, area(rect.left() - 12.0, rect.top() + 16.0, 44.0, 44.0), Icon::Left, 20.0, "Voltar para os mods", &accent) {
        app.detail.searching = false;
        app.detail.query.clear();
        return;
    }
    let input = area(rect.left() + 40.0, rect.top() + 16.0, rect.width() - 40.0 - 108.0, 44.0);
    let options = Field { label: "Buscar mod no Modrinth", hint: "Nome do mod", icon: Some(Icon::Search), ..Field::default() };
    let typed = field(ui, input, &mut app.detail.query, options, &accent);
    let enter = typed.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    if Button::new("Buscar", Look::Plain).show(ui, area(rect.right() - 98.0, rect.top() + 16.0, 98.0, 44.0), &accent) || enter {
        start_search(app, instance);
    }
    let body = Rect::from_min_max(pos2(rect.left(), rect.top() + 74.0), rect.max);
    let found = match &app.detail.found {
        Some(Load::Ready(found)) if found.is_empty() => {
            return empty(ui, body, "Nenhum mod encontrado", "Tente outro nome. A busca só mostra mods feitos para esta versão.");
        }
        Some(Load::Ready(found)) => found,
        Some(Load::Failed(error)) => return empty(ui, body, "A busca não funcionou", error),
        _ => return empty(ui, body, "Buscando", "Só aparecem mods que funcionam nesta versão."),
    };
    let mut install = None;
    ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("modrinth").auto_shrink(false).show_rows(ui, 66.0, found.len(), |ui, range| {
            for project in &found[range] {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::hover());
                let y = row.center().y;
                let at = |down: f32| pos2(row.left(), y + down);
                let room = row.width() - 150.0;
                line(ui.painter(), at(-11.0), Align2::LEFT_CENTER, &project.title, theme::bold(15.0), theme::TEXT, room);
                line(ui.painter(), at(11.0), Align2::LEFT_CENTER, &project.description, theme::body(13.0), theme::soft(), room);
                let button = area(row.right() - 126.0, y - 20.0, 112.0, 40.0);
                if app.detail.installed.contains(&project.project_id) {
                    let text = ui.painter().text(button.center(), Align2::CENTER_CENTER, "Instalado", theme::semibold(14.0), theme::GREEN);
                    widgets::icon(ui.painter(), pos2(text.left() - 12.0, y), 15.0, Icon::Check, theme::GREEN);
                } else {
                    let busy = app.detail.installing.as_ref() == Some(&project.project_id);
                    let label = if busy { "Instalando" } else { "Instalar" };
                    if Button::new(label, Look::Plain).enabled(app.detail.installing.is_none()).show(ui, button, &accent) {
                        install = Some(project.project_id.clone());
                    }
                }
                hairline(ui, row);
            }
        });
    });
    if let Some(project) = install {
        app.detail.installing = Some(project.clone());
        let (paths, instance) = (app.paths.clone(), instance.clone());
        app.run(move || {
            let result = modrinth::install(&paths, &instance, &project, &Task::default());
            Event::ModInstalled(project, result)
        });
    }
}

/// What the installation is called, how it looks and what only it does.
fn about(app: &mut App, ui: &mut Ui, rect: Rect, instance: &Instance) {
    let accent = theme::accent();
    let mut changed = instance.clone();
    let width = (rect.width() - 8.0).min(620.0);
    let body = Rect::from_min_max(pos2(rect.left(), rect.top() + 76.0), rect.max);
    ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
        ScrollArea::vertical().id_salt("about").auto_shrink(false).show(ui, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(rect.width() - 8.0, 342.0), Sense::hover());
            let left = all.left();
            let label = |ui: &Ui, y: f32, text: &str| {
                ui.painter().text(pos2(left, all.top() + y), Align2::LEFT_CENTER, text, theme::semibold(14.5), theme::TEXT)
            };
            label(ui, 8.0, "Nome");
            let draft = app.detail.name.get_or_insert_with(|| instance.name.clone());
            let wrong = valid_name(draft).is_err();
            let options = Field { label: "Nome da instalação", wrong, ..Field::default() };
            let typed = field(ui, area(left, all.top() + 24.0, width, 44.0), draft, options, &accent);
            if typed.lost_focus() && !wrong {
                changed.name = draft.trim().to_owned();
            }
            label(ui, 96.0, "Cenário");
            let row = area(left, all.top() + 112.0, width, 44.0);
            if let Some(cover) = scenes(app, ui, row, &instance.cover) {
                changed.cover = cover.to_owned();
            }
            if instance.horizon {
                return;
            }
            label(ui, 184.0, "Tela do jogo");
            let labels = ["Como no launcher", "Tela cheia", "Janela"];
            let selected = match instance.fullscreen {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            };
            if let Some(index) = segments(ui, pos2(left, all.top() + 200.0), 0.0, &labels, selected, &accent) {
                changed.fullscreen = [None, Some(true), Some(false)][index];
            }
            label(ui, 272.0, "Argumentos do Java");
            let draft = app.detail.java.get_or_insert_with(|| instance.java_arguments.clone());
            let wrong = java_arguments(draft).err().map(|error| error.to_string());
            if let Some(wrong) = &wrong {
                let at = pos2(left + width, all.top() + 272.0);
                line(ui.painter(), at, Align2::RIGHT_CENTER, wrong, theme::body(13.0), theme::RED, width - 170.0);
            }
            let options = Field {
                label: "Argumentos do Java desta instalação",
                hint: "Só para esta instalação",
                wrong: wrong.is_some(),
                ..Field::default()
            };
            let typed = field(ui, area(left, all.top() + 288.0, width, 44.0), draft, options, &accent);
            if typed.lost_focus() && wrong.is_none() {
                changed.java_arguments = draft.trim().to_owned();
            }
        });
    });
    if changed != *instance {
        update(app, &changed);
    }
}

/// The pictures of the shelf, side by side. Returns the one clicked.
pub fn scenes(app: &App, ui: &Ui, row: Rect, chosen: &str) -> Option<&'static str> {
    let accent = theme::accent();
    let count = app.art.scenes.len() as f32;
    let size = (row.width() - 6.0 * (count - 1.0)) / count;
    let mut clicked = None;
    for (index, scene) in app.art.scenes.iter().enumerate() {
        let rect = area(row.left() + index as f32 * (size + 6.0), row.top(), size, row.height());
        let on = scene.id == chosen;
        let response = ui.interact(rect, ui.scope_id().with(("cover", scene.id)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, format!("Cenário {}", scene.name)));
        let lit = motion::toggle(ui.ctx(), response.id.with("on"), on, 0.16);
        let tint = Color32::from_gray(150).lerp_to_gamma(Color32::WHITE, lit.max(motion::hover(&response)));
        picture(ui.painter(), rect, 1, &scene.texture, vec2(0.5, 0.5), tint, 1.0);
        if on || response.has_focus() {
            block_outline(ui.painter(), rect, 1, 2.0, if on { accent.base.gamma_multiply(lit) } else { theme::TEXT });
        }
        if response.on_hover_text(scene.name).clicked() {
            clicked = Some(scene.id);
        }
    }
    clicked
}

fn adjustments(app: &mut App, ui: &mut Ui, rect: Rect, mut instance: Instance) {
    let accent = theme::accent();
    let (left, right) = (rect.left() + 24.0, rect.right() - 24.0);
    let width = right - left;
    let idle = app.play.is_none();
    let heading = |ui: &Ui, y: f32, text: &str| {
        ui.painter().text(pos2(left, y), Align2::LEFT_CENTER, text, theme::semibold(14.5), theme::TEXT);
    };

    let mut y = rect.top() + 32.0;
    if instance.horizon {
        let status = app.detail.horizon.get_or_insert_with(|| Horizon::of(&app.paths, &instance).status()).clone();
        for (title, known, unknown) in [
            ("Versão", &status.version, "Baixa quando você clicar em JOGAR."),
            ("Conta", &status.account, "Entra quando você clicar em JOGAR."),
        ] {
            heading(ui, y, title);
            let text = known.as_deref().unwrap_or(unknown);
            line(ui.painter(), pos2(left, y + 22.0), Align2::LEFT_CENTER, text, theme::body(14.0), theme::soft(), width);
            y += 62.0;
        }
        let ready = idle && status.version.is_some();
        let button = |index: f32| area(left, rect.bottom() - 68.0 - index * 52.0, width, 44.0);
        if Button::new("Abrir o launcher do Horizon", Look::Plain).icon(Icon::Gear).enabled(ready).show(ui, button(2.0), &accent) {
            app.report(Horizon::of(&app.paths, &instance).open_window());
        }
        if Button::new("Procurar atualização", Look::Plain).icon(Icon::Wrench).enabled(ready).show(ui, button(1.0), &accent) {
            app.repair(instance.clone());
        }
        return remove(app, ui, button(0.0), &instance, "Remover instalação");
    }
    heading(ui, y, "Otimização");
    let version = app.versions.ready().and_then(|all| all.iter().find(|version| version.id == instance.version)).cloned();
    y += 20.0;
    if let Some(boost) = boosts(ui, area(left, y, width, 40.0), &instance, version.as_ref(), idle) {
        change_boost(app, &mut instance, version.as_ref(), boost);
    }
    let about = match (&version, &instance.boost) {
        (None, _) => "Para trocar, o launcher precisa da lista de versões, que ainda não carregou.".to_owned(),
        (Some(_), Some(boost)) if boost.files.is_empty() && instance.loader.is_some() => {
            format!("O {} baixa quando você clicar em JOGAR.", boost.name())
        }
        (Some(version), current) => {
            about_boost(version, instance.loader.as_ref().map(|loader| loader.kind), current.as_ref().map(|boost| boost.kind))
        }
    };
    paragraph(ui.painter(), pos2(left, y + 50.0), &about, theme::body(13.0), theme::soft(), width, 2);

    y += 94.0;
    ui.painter().hline(left..=right, y, (1.0, theme::divider()));
    y += 28.0;
    let memory = app.memory_for(&instance).1;
    heading(ui, y, "Memória");
    let amount = format!("{} GB", f64::from(memory) / 1024.0).replace('.', ",");
    ui.painter().text(pos2(right, y), Align2::RIGHT_CENTER, amount, theme::display(18.0), accent.light);
    // Never more than three quarters of the computer, or everything else would stop.
    let limit = ((app.physical_memory * 3 / 4) as u32 / 512 * 512).clamp(2048, 32768);
    let mut chosen = memory.min(limit);
    ui.scope_builder(UiBuilder::new().max_rect(area(left, y + 18.0, width, 28.0)), |ui| {
        ui.spacing_mut().slider_width = width;
        ui.visuals_mut().selection.bg_fill = accent.base;
        let widgets = &mut ui.visuals_mut().widgets;
        for (state, color) in
            [(&mut widgets.inactive, accent.light), (&mut widgets.hovered, theme::TEXT), (&mut widgets.active, theme::TEXT)]
        {
            state.bg_fill = theme::divider();
            state.fg_stroke = Stroke::new(5.0, color);
        }
        let slider = ui.add(Slider::new(&mut chosen, 1024..=limit).step_by(512.0).show_value(false).trailing_fill(true));
        slider.widget_info(|| eframe::egui::WidgetInfo::slider(true, f64::from(chosen), "Memória em megabytes"));
        if slider.changed() {
            instance.memory = Some(chosen);
            update(app, &instance);
        }
    });
    y += 68.0;
    let automatic = instance.memory.is_none();
    ui.painter().text(pos2(left, y), Align2::LEFT_CENTER, "Memória automática", theme::body(14.5), theme::bright());
    if widgets::switch(ui, pos2(right - 23.0, y), automatic, "Memória automática", &accent) {
        instance.memory = automatic.then_some(memory);
        update(app, &instance);
    }

    let stacked = rect.height() >= 420.0;
    let half = (width - 8.0) / 2.0;
    let last = area(left, rect.bottom() - if stacked { 68.0 } else { 58.0 }, width, 44.0);
    let (repair, last) = if stacked {
        (last.translate(vec2(0.0, -56.0)), last)
    } else {
        (area(left, last.top(), half, 44.0), area(right - half, last.top(), half, 44.0))
    };
    if Button::new(if stacked { "Reparar arquivos" } else { "Reparar" }, Look::Plain)
        .icon(Icon::Wrench)
        .enabled(idle)
        .show(ui, repair, &accent)
    {
        app.repair(instance.clone());
    }
    remove(app, ui, last, &instance, if stacked { "Remover instalação" } else { "Remover" });
}

/// Takes the installation off the shelf after a second click.
fn remove(app: &mut App, ui: &Ui, rect: Rect, instance: &Instance, label: &str) {
    let confirming = app.detail.confirm.as_deref() == Some("");
    let button = Button::new(if confirming { "Remover mesmo?" } else { label }, Look::Danger).id("remove").icon(Icon::Trash);
    if !button.enabled(app.play.is_none()).show(ui, rect, &theme::accent()) {
        return;
    }
    if !confirming {
        app.detail.confirm = Some(String::new());
    } else if app.discard(instance) {
        app.screen = Screen::Home;
    }
}

/// The three choices of optimization. Returns the one clicked.
fn boosts(ui: &Ui, row: Rect, instance: &Instance, version: Option<&Version>, idle: bool) -> Option<Option<BoostKind>> {
    let current = instance.boost.as_ref().map(|boost| boost.kind);
    let loader = instance.loader.as_ref().map(|loader| loader.kind);
    let works = version.map(|version| version.boosts(loader)).unwrap_or_default();
    let mods = match (&instance.boost, version) {
        (Some(boost), _) if boost.kind == BoostKind::Mods => boost.name(),
        (_, Some(version)) => mods_name(version, loader),
        _ => "Sodium",
    };
    let third = (row.width() - 12.0) / 3.0;
    let mut clicked = None;
    for (index, (kind, name)) in
        [(None, "Nenhuma"), (Some(BoostKind::OptiFine), "OptiFine"), (Some(BoostKind::Mods), mods)].into_iter().enumerate()
    {
        let rect = area(row.left() + index as f32 * (third + 6.0), row.top(), third, row.height());
        let available = idle && version.is_some() && kind.is_none_or(|kind| works.contains(&kind));
        let on = current == kind;
        if choice(ui, rect, name, "", on, available || on, &theme::accent()) && !on && available {
            clicked = Some(kind);
        }
    }
    clicked
}

fn change_boost(app: &mut App, instance: &mut Instance, version: Option<&Version>, kind: Option<BoostKind>) {
    let Some(version) = version else { return };
    let (loader, chosen) = version.pair(instance.loader.as_ref().map(|loader| loader.kind), kind);
    // OptiFine asks for one version of Forge; going back to none keeps the one that is there.
    if chosen.is_some() {
        instance.loader = loader;
    }
    let changed = boost::change(&app.paths, instance, chosen);
    app.report(changed);
    app.reload_instances();
}

fn update(app: &mut App, instance: &Instance) {
    let saved = instance.save(&app.paths);
    app.report(saved);
    if let Some(own) = app.instances.iter_mut().find(|other| other.id == instance.id) {
        *own = instance.clone();
    }
}
