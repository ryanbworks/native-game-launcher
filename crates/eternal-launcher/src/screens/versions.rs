//! Every version of Minecraft and the form that turns one into an installation.

use super::{about_boost, empty, hairline, minecraft_tabs, mods_name};
use crate::app::{App, Browse, Load, Screen};
use crate::motion;
use crate::theme;
use crate::widgets::{
    self, Button, Field, Icon, Look, area, block, block_outline, choice, field, icon_button, line, paragraph, picture, shade,
};
use eframe::egui::{
    Align2, Color32, Id, Popup, PopupCloseBehavior, Rect, RectAlign, Response, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
};
use eternal_core::boost::BoostKind;
use eternal_core::horizon;
use eternal_core::instance::Instance;
use eternal_core::platform;
use eternal_core::realms::friendly_date;
use eternal_core::versions::{Kind, LoaderKind, Version};

const KINDS: [(Kind, &str); 4] =
    [(Kind::Release, "Lançamentos"), (Kind::Snapshot, "Snapshots"), (Kind::OldBeta, "Beta"), (Kind::OldAlpha, "Alpha")];
/// Horizon in the list, where the others have the number of the version.
pub const HORIZON: &str = "horizon";
const ROW: f32 = 48.0;
const FORM: f32 = 384.0;
const MARGIN: f32 = 24.0;
/// Playing and removing, at the end of a row.
const ACTIONS: f32 = 140.0;

/// What was asked for in the list.
enum Act {
    Choose(String),
    Play(Instance),
    /// Removing waits for a second click.
    Ask(String),
    Discard(Instance),
    /// The list with the question was closed.
    Forget,
}

pub fn show(app: &mut App, ui: &mut Ui, page: Rect) {
    let accent = theme::accent();
    minecraft_tabs(app, ui, page, 1);
    let form = Rect::from_min_max(pos2(page.right() - FORM, page.top()), page.max);
    let left = Rect::from_min_max(super::content(page).min, pos2(form.left() - MARGIN, page.bottom()));

    let search = area(left.right() - 236.0, page.top() + 12.0, 236.0, 44.0);
    let options = Field { label: "Buscar versão", hint: "Buscar, ex.: 1.12", icon: Some(Icon::Search), ..Field::default() };
    field(ui, search, &mut app.browse.search, options, &accent);

    let list_rect = Rect::from_min_max(pos2(left.left(), left.top() + 56.0), left.max);
    let mut act = None;
    let mut retry = false;
    match &app.versions {
        Load::Waiting => empty(ui, list_rect, "Buscando as versões", "A lista vem direto da Mojang."),
        Load::Failed(error) => {
            empty(ui, list_rect, "A lista não carregou", error);
            let button = area(list_rect.center().x - 90.0, list_rect.center().y + 38.0, 180.0, 44.0);
            retry = Button::new("Tentar de novo", Look::Plain).show(ui, button, &accent);
        }
        Load::Ready(all) => {
            let query = app.browse.search.trim().to_lowercase();
            let matches: Vec<&Version> = all.iter().filter(|version| version.id.to_lowercase().contains(&query)).collect();
            let labels = KINDS.map(|(kind, name)| format!("{name}  {}", matches.iter().filter(|version| version.kind == kind).count()));
            let selected = KINDS.iter().position(|(kind, _)| *kind == app.browse.kind).unwrap_or(0);
            if let Some(index) = widgets::segments(ui, left.min, left.width(), &labels, selected, &accent) {
                app.browse.kind = KINDS[index].0;
            }
            let shown = matches.into_iter().filter(|version| version.kind == app.browse.kind).map(|version| Entry {
                id: &version.id,
                name: &version.id,
                date: friendly_date(&version.date),
                about: runs(version),
            });
            // Horizon has no place among the numbers, so it comes before them.
            let first = Entry {
                id: HORIZON,
                name: "Horizon",
                date: "feito em Rust".to_owned(),
                about: format!("O Minecraft {} refeito, sem Java", horizon::MINECRAFT),
            };
            let words = format!("horizon minecraft {} rust", horizon::MINECRAFT);
            let first = (app.browse.kind == Kind::Release && words.contains(&query)).then_some(first);
            let shown: Vec<Entry> = first.into_iter().chain(shown).collect();
            if shown.is_empty() {
                empty(ui, list_rect, "Nenhuma versão encontrada", "Tente outro número ou outra aba.");
            }
            ui.scope_builder(UiBuilder::new().max_rect(list_rect), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical().id_salt(app.browse.kind).auto_shrink(false).show_rows(ui, ROW, shown.len(), |ui, range| {
                    for entry in &shown[range] {
                        act = row(app, ui, entry).or(act.take());
                    }
                });
            });
        }
    }
    if retry {
        app.refresh_versions();
    }
    if let Some(act) = act {
        app.detail.confirm = None;
        match act {
            Act::Choose(id) => app.choose(&id),
            Act::Play(instance) => {
                // The bar below shows how it goes, so it has to be about this one.
                app.selected = app.instances.iter().position(|other| other.id == instance.id).unwrap_or(app.selected);
                app.play(instance, None);
            }
            Act::Ask(id) => app.detail.confirm = Some(id),
            Act::Discard(instance) => drop(app.discard(&instance)),
            Act::Forget => {}
        }
    }
    show_form(app, ui, form);
}

/// The list of the installations of one version.
pub fn popup(version: &str) -> Id {
    Id::unique(("installations", version))
}

/// A row of the list.
struct Entry<'a> {
    id: &'a str,
    name: &'a str,
    date: String,
    about: String,
}

/// What a version runs besides the original game.
fn runs(version: &Version) -> String {
    let loaders = version.loaders.iter().map(|loader| loader.kind.name());
    loaders.chain(version.optifine.as_ref().map(|_| "OptiFine")).collect::<Vec<_>>().join(", ")
}

fn row(app: &App, ui: &mut Ui, entry: &Entry) -> Option<Act> {
    let accent = theme::accent();
    let on = entry.id == app.browse.version;
    let same = |instance: &&Instance| if instance.horizon { entry.id == HORIZON } else { instance.version == entry.id };
    let installed: Vec<_> = app.instances.iter().filter(same).collect();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, format!("Minecraft {}", entry.name)));
    let lit = motion::hover(&response);
    if on || lit > 0.0 {
        ui.painter().rect_filled(rect, 0, if on { accent.soft } else { theme::hover().gamma_multiply(lit) });
    }
    hairline(ui, rect);
    if response.has_focus() {
        block_outline(ui.painter(), rect, 0, 2.0, accent.light);
    }
    let at = |x: f32| pos2(rect.left() + x, rect.center().y);
    let name = if on { accent.light } else { theme::TEXT };
    line(ui.painter(), at(16.0), Align2::LEFT_CENTER, entry.name, theme::bold(16.0), name, 170.0);
    let date = if on { theme::TEXT } else { theme::soft() };
    line(ui.painter(), at(200.0), Align2::LEFT_CENTER, &entry.date, theme::body(13.5), date, 110.0);
    // What runs in it also appears in the form, so a narrow list goes without.
    if rect.width() > 640.0 {
        let room = rect.width() - 324.0 - ACTIONS - 16.0;
        line(ui.painter(), at(316.0), Align2::LEFT_CENTER, &entry.about, theme::body(13.5), date, room);
    }
    let end = area(rect.right() - ACTIONS - 6.0, rect.center().y - 18.0, ACTIONS, 36.0);
    let act = match installed.as_slice() {
        [] => None,
        [instance] => actions(app, ui, end, instance),
        several => {
            let text = format!("{} instalações", several.len());
            let button = quick(ui, end, Icon::Down, &text, &format!("{text} do Minecraft {}", entry.name), true);
            installations(app, &button, entry.id, several)
        }
    };
    act.or_else(|| response.clicked().then(|| Act::Choose(entry.id.to_owned())))
}

/// More than one installation of the same version: which of them?
fn installations(app: &App, button: &Response, version: &str, several: &[&Instance]) -> Option<Act> {
    let mut act = None;
    let opened = Popup::menu(button)
        .id(popup(version))
        .align(RectAlign::BOTTOM_END)
        .gap(4.0)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(392.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().max_height(5.0 * 56.0).show(ui, |ui| {
                for instance in several {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
                    hairline(ui, rect);
                    let thumb = area(rect.left() + 8.0, rect.center().y - 20.0, 40.0, 40.0);
                    picture(ui.painter(), thumb, 1, app.art.cover(&instance.cover), vec2(0.5, 0.6), Color32::WHITE, 1.0);
                    let (left, width) = (thumb.right() + 12.0, rect.width() - 72.0 - ACTIONS);
                    let at = |y: f32| pos2(left, rect.center().y + y);
                    line(ui.painter(), at(-9.0), Align2::LEFT_CENTER, &instance.name, theme::bold(15.0), theme::TEXT, width);
                    let about = instance.description();
                    line(ui.painter(), at(10.0), Align2::LEFT_CENTER, &about, theme::body(13.0), theme::soft(), width);
                    let end = area(rect.right() - ACTIONS - 4.0, rect.center().y - 18.0, ACTIONS, 36.0);
                    act = actions(app, ui, end, instance).or(act.take());
                }
            });
            if matches!(act, Some(Act::Play(_))) {
                ui.close();
            }
        });
    let asking = app.detail.confirm.as_ref().is_some_and(|id| several.iter().any(|instance| instance.id == *id));
    act.or_else(|| (opened.is_none() && asking).then_some(Act::Forget))
}

/// Plays or removes an installation without leaving the list.
fn actions(app: &App, ui: &Ui, rect: Rect, instance: &Instance) -> Option<Act> {
    let name = &instance.name;
    if app.detail.confirm.as_ref() == Some(&instance.id) {
        let sure =
            Button::new("Remover?", Look::Danger).show(ui, area(rect.right() - 108.0, rect.top(), 108.0, rect.height()), &theme::accent());
        return sure.then(|| Act::Discard(instance.clone()));
    }
    // One game at a time, and the files of the one in use stay where they are.
    let used = app.play.as_ref().filter(|play| play.instance == instance.id);
    let text = match used {
        Some(play) if play.open => "Aberto",
        Some(_) => "Abrindo",
        None => "Jogar",
    };
    let button = area(rect.left(), rect.top(), rect.width() - 44.0, rect.height());
    let play = quick(ui, button, Icon::Play, text, &format!("{text}: {name}"), app.play.is_none());
    if play.on_hover_text(format!("{name}, {}", instance.description())).clicked() {
        return Some(Act::Play(instance.clone()));
    }
    let trash = area(rect.right() - 38.0, rect.top(), 38.0, rect.height());
    let clicked = used.is_none() && icon_button(ui, trash, Icon::Trash, 17.0, &format!("Remover {name}"), &theme::accent());
    clicked.then(|| Act::Ask(instance.id.clone()))
}

/// A light button for a row of the list: it only gets its color under the mouse.
fn quick(ui: &Ui, rect: Rect, icon: Icon, text: &str, label: &str, enabled: bool) -> Response {
    let accent = theme::accent();
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, ui.scope_id().with(("quick", label)), sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let lit = if enabled { motion::hover(&response) } else { 0.0 };
    let rect = rect.translate(vec2(0.0, 2.0 * motion::press(&response)));
    block(ui.painter(), rect, 1, accent.base.gamma_multiply(lit));
    if response.has_focus() {
        block_outline(ui.painter(), rect, 1, 2.0, accent.light);
    }
    let color = if enabled { theme::GREEN.lerp_to_gamma(accent.ink, lit) } else { theme::faint() };
    widgets::icon(ui.painter(), pos2(rect.left() + 17.0, rect.center().y), 14.0, icon, color);
    line(
        ui.painter(),
        pos2(rect.left() + 31.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme::semibold(14.0),
        color,
        rect.width() - 34.0,
    );
    response
}

fn show_form(app: &mut App, ui: &mut Ui, form: Rect) {
    ui.painter().rect_filled(form, 0, theme::panel());
    let version = app.versions.ready().and_then(|all| all.iter().find(|version| version.id == app.browse.version)).cloned();
    if version.is_none() && app.browse.version != HORIZON {
        empty(ui, form, "Nova instalação", "Escolha uma versão na lista.");
        return;
    }
    let button = area(form.left() + MARGIN, form.bottom() - 76.0, form.width() - 2.0 * MARGIN, 56.0);
    let above = Rect::from_min_max(form.min, pos2(form.right(), button.top() - 8.0));
    ui.scope_builder(UiBuilder::new().max_rect(above), |ui| {
        ScrollArea::vertical().id_salt("form").auto_shrink(false).show(ui, |ui| {
            // The picture gives up its height first; then the form scrolls.
            let banner = (above.height() - FIELDS).clamp(60.0, 200.0);
            let (rect, _) = ui.allocate_exact_size(vec2(above.width(), banner + FIELDS), Sense::hover());
            fields(app, ui, rect, banner, version.as_ref());
        });
    });
    if Button::new("Criar instalação", Look::Primary).show(ui, button, &theme::accent()) {
        let cover = app.art.scenes[app.browse.cover].id;
        let created = match &version {
            Some(version) => {
                let (loader, boost) = version.pair(app.browse.loader, app.browse.boost);
                Instance::create(&app.paths, &app.browse.name, &version.id, loader, boost, cover)
            }
            None => Instance::create_horizon(&app.paths, &app.browse.name, cover),
        };
        match created {
            Ok(instance) => {
                app.browse.named = false;
                app.choose(&app.browse.version.clone());
                app.reload_instances();
                app.selected = app.instances.iter().position(|other| other.id == instance.id).unwrap_or(0);
                app.screen = Screen::Home;
                app.say(format!("{} está na estante. Os arquivos baixam quando você clicar em JOGAR.", instance.name), false);
            }
            Err(error) => app.say(format!("{error:#}"), true),
        }
    }
}

/// Height of everything below the picture.
const FIELDS: f32 = 348.0;

fn fields(app: &mut App, ui: &mut Ui, form: Rect, banner: f32, version: Option<&Version>) {
    let accent = theme::accent();
    let left = form.left() + MARGIN;
    let width = form.width() - 2.0 * MARGIN;
    let mut top = form.top() + banner;
    let label = |ui: &Ui, y: f32, text: &str| {
        ui.painter().text(pos2(left, y), Align2::LEFT_TOP, text, theme::semibold(13.5), theme::soft());
    };

    let banner = Rect::from_min_size(form.min, vec2(form.width(), banner));
    let scene = &app.art.scenes[app.browse.cover].texture;
    picture(ui.painter(), banner, 0, scene, vec2(0.5, 0.45), Color32::WHITE, 1.0);
    shade(ui.painter(), banner, 0, &app.art.shade, theme::panel());
    let title = version.map_or("Horizon", |version| version.id.as_str());
    line(ui.painter(), pos2(left, banner.bottom() - 6.0), Align2::LEFT_BOTTOM, title, theme::display(30.0), theme::TEXT, width);

    top += 6.0;
    let chosen = app.art.scenes[app.browse.cover].id;
    if let Some(cover) = super::instance::scenes(app, ui, area(left, top, width, 30.0), chosen) {
        app.browse.cover = app.art.scenes.iter().position(|scene| scene.id == cover).unwrap_or(0);
    }

    top += 42.0;
    label(ui, top, "Nome");
    let options = Field { label: "Nome da instalação", hint: "Ex.: Sobrevivência", ..Field::default() };
    if field(ui, area(left, top + 20.0, width, 42.0), &mut app.browse.name, options, &accent).changed() {
        app.browse.named = !app.browse.name.trim().is_empty();
    }

    top += 74.0;
    let Some(version) = version else { return about_horizon(app, ui, area(left, top, width, 210.0)) };
    label(ui, top, "Mods");
    let third = (width - 12.0) / 3.0;
    let cell = |row: usize, column: usize, y: f32| area(left + column as f32 * (third + 6.0), y + row as f32 * 46.0, third, 40.0);
    if choice(ui, cell(0, 0, top + 20.0), "Sem mods", "", app.browse.loader.is_none(), true, &accent) {
        choose_loader(&mut app.browse, version, None);
    }
    for (index, kind) in LoaderKind::ALL.into_iter().enumerate() {
        let available = version.loaders.iter().any(|loader| loader.kind == kind);
        let rect = cell((index + 1) / 3, (index + 1) % 3, top + 20.0);
        if choice(ui, rect, kind.name(), "", app.browse.loader == Some(kind), available, &accent) {
            choose_loader(&mut app.browse, version, Some(kind));
        }
    }
    let (loader, _) = version.pair(app.browse.loader, app.browse.boost);
    let detail = match loader.map(|loader| loader.version.unwrap_or_default()) {
        Some(number) if number.contains('-') => format!("{number}\nversão beta"),
        Some(number) => number,
        None => String::new(),
    };
    let rect = cell(1, 2, top + 20.0).translate(vec2(6.0, 0.0));
    let galley = ui.painter().layout(detail, theme::body(13.0), theme::soft(), rect.width());
    ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, theme::soft());

    top += 120.0;
    label(ui, top, "Otimização");
    let browse = &mut app.browse;
    let options = [
        (None, "Nenhuma", true),
        (Some(BoostKind::OptiFine), "OptiFine", version.optifine.is_some()),
        (Some(BoostKind::Mods), mods_name(version, browse.loader), !version.fast_mods.is_empty()),
    ];
    for (index, (kind, name, available)) in options.into_iter().enumerate() {
        if choice(ui, cell(0, index, top + 20.0), name, "", browse.boost == kind, available, &accent) {
            choose_boost(browse, version, kind);
        }
    }
    let about = about_boost(version, browse.loader, browse.boost);
    paragraph(ui.painter(), pos2(left, top + 67.0), &about, theme::body(13.0), theme::soft(), width, 2);
}

/// What to know before choosing it, in the place of the mods.
fn about_horizon(app: &mut App, ui: &mut Ui, rect: Rect) {
    let write =
        |y: f32, text: &str, color| paragraph(ui.painter(), pos2(rect.left(), y), text, theme::body(13.5), color, rect.width(), 4).bottom();
    let game = format!(
        "O Minecraft {} refeito do zero em Rust pela comunidade. Abre os mundos e entra nos servidores do jogo original.",
        horizon::MINECRAFT
    );
    let y = write(rect.top(), &game, theme::bright());
    let y = write(y + 10.0, "Só abre com uma conta Microsoft que comprou o Java Edition. Nickname não funciona nele.", theme::AMBER);
    let y = write(y + 10.0, "Na primeira vez ele baixa e prepara os arquivos, e isso leva alguns minutos.", theme::soft());
    let site = Button::new("Site do Horizon", Look::Plain);
    let width = site.width(ui.painter());
    if site.show(ui, area(rect.left(), y + 14.0, width, 40.0), &theme::accent()) {
        app.report(platform::open_external(horizon::SITE.as_ref()));
    }
}

/// Another loader keeps the optimization only if it also works there.
fn choose_loader(browse: &mut Browse, version: &Version, loader: Option<LoaderKind>) {
    browse.loader = loader;
    browse.boost = browse.boost.filter(|boost| version.boosts(loader).contains(boost));
}

/// Choosing an optimization brings along what it needs: OptiFine goes back to the original
/// game when it does not work with the loader, and the modern mods bring Fabric.
fn choose_boost(browse: &mut Browse, version: &Version, boost: Option<BoostKind>) {
    browse.boost = boost;
    let Some(boost) = boost.filter(|boost| !version.boosts(browse.loader).contains(boost)) else { return };
    browse.loader = match boost {
        BoostKind::OptiFine => None,
        BoostKind::Mods => version.fast_mods.first().map(|(kind, _)| *kind),
    };
}
