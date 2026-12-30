//! The skin of whoever is playing and the gallery it comes from. The same screen serves both
//! sides of the launcher.

use super::empty;
use crate::app::{App, Dialog, Load, Screen};
use crate::figure::{self, Dressed};
use crate::motion;
use crate::theme;
use crate::widgets::{self, Button, Field, Icon, Look, area, block, block_outline, field, line, paragraph, segments};
use eframe::egui::{Align2, CursorIcon, Key, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use eternal_core::Result;
use eternal_core::account::Account;
use eternal_core::skins::{self, Skin};
use std::f32::consts::TAU;
use std::path::PathBuf;

const SIDE: f32 = 348.0;
const CARD: (f32, f32) = (124.0, 186.0);
const GAP: f32 = 8.0;
const SOURCES: [&str; 4] = ["Suas", "Do grupo", "Compartilhadas", "Populares"];
/// Turned a little, so that the side shows.
const POSE: f32 = -0.45;

/// A skin in the grid and who it came from.
#[derive(Clone)]
struct Item {
    dressed: Dressed,
    author: Option<String>,
}

#[derive(Default)]
pub struct State {
    /// The skins of the player; read when the screen opens for the first time.
    gallery: Option<Vec<Item>>,
    group: Option<Load<Vec<Item>>>,
    /// What the group shared and the well-known ones, in this order.
    shared: Option<Load<(Vec<Item>, Vec<Item>)>>,
    source: usize,
    /// What the account wears; nothing inside means the skin of the game.
    worn: Option<Load<Option<Dressed>>>,
    standard: Option<Dressed>,
    /// The one being looked at; nothing means the one in use.
    chosen: Option<Item>,
    nick: String,
    /// A nickname is being searched.
    searching: bool,
    /// The skin in use is being changed.
    busy: bool,
    confirm: bool,
    /// How much the player turned the figure, and how many times it spun by itself.
    turned: f32,
    spins: f32,
}

impl State {
    pub fn worn(&self) -> Option<&Dressed> {
        self.worn.as_ref()?.ready()?.as_ref()
    }

    fn look_at(&mut self, item: Item) {
        self.chosen = Some(item);
        self.confirm = false;
        self.turned = 0.0;
        self.spins += 1.0;
    }
}

/// Asks again what the account wears.
pub fn refresh(app: &mut App) {
    let state = &mut app.wardrobe;
    (state.worn, state.chosen, state.busy) = (Some(Load::Waiting), None, false);
    let Some(account) = app.account.clone() else {
        state.worn = Some(Load::Ready(None));
        return;
    };
    let paths = app.paths.clone();
    let asked = account.clone();
    app.ask(
        move || skins::current(&paths, &asked),
        move |app, found| {
            // Whoever changed accounts in the meantime does not get the skin of the other.
            if app.account.as_ref() != Some(&account) {
                return;
            }
            if let Err(error) = &found {
                eternal_core::log::warn!(target: "conta", "A skin em uso não veio: {error:#}");
            }
            if let Ok(skin) = &found {
                app.dress(account.key(), skin.clone());
            }
            let ctx = app.ctx.clone();
            app.wardrobe.worn = Some(found.map(|skin| skin.map(|skin| Dressed::new(&ctx, skin))).into());
        },
    );
}

fn dress(app: &App, skins: Vec<Skin>) -> Vec<Item> {
    skins.into_iter().map(|skin| Item { dressed: Dressed::new(&app.ctx, skin), author: None }).collect()
}

fn read_gallery(app: &mut App) {
    app.wardrobe.gallery = Some(dress(app, skins::gallery(&app.paths)));
}

/// Shows a skin that has just entered the gallery.
fn show_kept(app: &mut App, kept: Result<Skin>) {
    match kept {
        Ok(skin) => {
            app.wardrobe.source = 0;
            read_gallery(app);
            let own = app.wardrobe.gallery.iter().flatten().find(|item| item.dressed.skin.same(&skin)).cloned();
            if let Some(item) = own {
                app.wardrobe.look_at(item);
            }
        }
        Err(error) => app.say(format!("{error:#}"), true),
    }
}

fn keep_files(app: &mut App, files: Vec<PathBuf>) {
    for file in files {
        let kept = skins::keep_file(&app.paths, &file);
        show_kept(app, kept);
    }
}

pub fn show(app: &mut App, ui: &mut Ui, page: Rect) {
    if app.screen == Screen::Skins {
        super::minecraft_tabs(app, ui, page, 2);
    }
    if app.wardrobe.gallery.is_none() {
        read_gallery(app);
        app.wardrobe.standard = skins::standard(&app.paths).map(|skin| Dressed::new(&app.ctx, skin));
    }
    let dropped = app.dropped("png");
    keep_files(app, dropped);
    let button = Button::new("Adicionar skin", Look::Plain).icon(Icon::Plus);
    let width = button.width(ui.painter());
    if button.show(ui, area(page.right() - 28.0 - width, page.top() + 12.0, width, 44.0), &theme::accent()) {
        app.pick("Escolher skin", "Skin do Minecraft (PNG)", &["png"], keep_files);
    }
    let side = Rect::from_min_max(pos2(page.right() - SIDE, page.top() + 68.0), page.max);
    let main = Rect::from_min_max(pos2(page.left() + 28.0, side.top()), pos2(side.left() - 24.0, page.bottom()));
    browser(app, ui, main);
    ui.painter().rect_filled(side, 0, theme::panel());
    ui.scope_builder(UiBuilder::new().max_rect(side), |ui| {
        ScrollArea::vertical().id_salt("figure").auto_shrink(false).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(SIDE, side.height().max(410.0)), Sense::hover());
            fitting_room(app, ui, rect);
        });
    });
}

/// Where the skins come from, the search by nickname and the grid.
fn browser(app: &mut App, ui: &mut Ui, rect: Rect) {
    let accent = theme::accent();
    let sources = widgets::segments_width(ui.painter(), &SOURCES);
    if let Some(source) = segments(ui, rect.min, 0.0, &SOURCES, app.wardrobe.source, &accent) {
        app.wardrobe.source = source;
    }
    // Narrow windows put the search below.
    let beside = rect.width() - sources >= 232.0;
    let (input, top) = if beside {
        (area(rect.left() + sources + 8.0, rect.top(), rect.width() - sources - 8.0, 44.0), rect.top() + 56.0)
    } else {
        (area(rect.left(), rect.top() + 52.0, rect.width(), 44.0), rect.top() + 108.0)
    };
    let hint = if app.wardrobe.searching { "Procurando" } else { "Copiar de um nick" };
    let options = Field { label: "Buscar skin pelo nick", hint, icon: Some(Icon::Search), ..Field::default() };
    let typed = field(ui, input, &mut app.wardrobe.nick, options, &accent);
    if typed.lost_focus()
        && ui.input(|input| input.key_pressed(Key::Enter))
        && !app.wardrobe.nick.trim().is_empty()
        && !app.wardrobe.searching
    {
        app.wardrobe.searching = true;
        let nick = std::mem::take(&mut app.wardrobe.nick);
        app.ask(
            move || skins::find(&nick),
            |app, found| {
                app.wardrobe.searching = false;
                match found {
                    Ok(skin) => {
                        let author = Some(skin.name.clone());
                        let item = Item { dressed: Dressed::new(&app.ctx, skin), author };
                        app.wardrobe.look_at(item);
                    }
                    Err(error) => app.say(format!("{error:#}"), true),
                }
            },
        );
    }

    let body = Rect::from_min_max(pos2(rect.left(), top), rect.max);
    let list: Vec<Item> = match app.wardrobe.source {
        0 => app.wardrobe.gallery.clone().unwrap_or_default(),
        1 => {
            if app.wardrobe.group.is_none() {
                ask_group(app);
            }
            match app.wardrobe.group.as_ref() {
                Some(Load::Ready(list)) => list.clone(),
                Some(Load::Failed(error)) => return empty(ui, body, "As skins do grupo não carregaram", error),
                _ => return empty(ui, body, "Buscando as skins do grupo", ""),
            }
        }
        source => {
            if app.wardrobe.shared.is_none() {
                ask_shared(app);
            }
            match app.wardrobe.shared.as_ref() {
                Some(Load::Ready((shared, known))) => if source == 2 { shared } else { known }.clone(),
                Some(Load::Failed(error)) => return empty(ui, body, "A galeria do grupo não carregou", error),
                _ => return empty(ui, body, "Buscando as skins", ""),
            }
        }
    };
    if list.is_empty() {
        let (title, text) = match app.wardrobe.source {
            0 => ("Sua galeria está vazia", "Arraste um PNG para cá, use Adicionar skin ou copie de um nick."),
            1 => ("Ninguém do grupo tem skin ainda", "Quem usa a Conta Eternal aparece aqui."),
            _ => ("Nenhuma skin por aqui ainda", ""),
        };
        return empty(ui, body, title, text);
    }
    grid(app, ui, body, &list);
}

fn ask_group(app: &mut App) {
    // The names come with the ranking.
    let names: Vec<_> = match &app.ranking {
        Load::Ready(list) => list.iter().take(60).map(|player| player.name.clone()).collect(),
        Load::Failed(error) => {
            app.wardrobe.group = Some(Load::Failed(error.clone()));
            return;
        }
        Load::Waiting => return,
    };
    app.wardrobe.group = Some(Load::Waiting);
    let paths = app.paths.clone();
    app.ask(
        move || skins::of_group(&paths, &names),
        |app, found| {
            let named = |mut item: Item| {
                item.author = Some(item.dressed.skin.name.clone());
                item
            };
            app.wardrobe.group = Some(found.map(|list| dress(app, list).into_iter().map(named).collect()).into());
        },
    );
}

fn ask_shared(app: &mut App) {
    app.wardrobe.shared = Some(Load::Waiting);
    let paths = app.paths.clone();
    app.ask(
        move || skins::shared(&paths),
        |app, found| {
            let ctx = app.ctx.clone();
            let ready = found.map(|list| {
                let items = list.into_iter().map(|shared| Item { dressed: Dressed::new(&ctx, shared.skin), author: shared.author });
                items.partition(|item| item.author.is_some())
            });
            app.wardrobe.shared = Some(ready.into());
        },
    );
}

fn grid(app: &mut App, ui: &mut Ui, rect: Rect, list: &[Item]) {
    let accent = theme::accent();
    let room = rect.width() - 12.0;
    let columns = (((room + GAP) / (CARD.0 + GAP)) as usize).max(1);
    let width = (room - GAP * (columns as f32 - 1.0)) / columns as f32;
    let mut clicked = None;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll = ScrollArea::vertical().id_salt(("skins", app.wardrobe.source)).auto_shrink(false).min_scrolled_height(0.0);
        scroll.show_rows(ui, CARD.1 + GAP, list.len().div_ceil(columns), |ui, rows| {
            for row in rows {
                let (line_rect, _) = ui.allocate_exact_size(vec2(room, CARD.1 + GAP), Sense::hover());
                for (column, item) in list.iter().skip(row * columns).take(columns).enumerate() {
                    let card = area(line_rect.left() + column as f32 * (width + GAP), line_rect.top(), width, CARD.1);
                    let index = row * columns + column;
                    let skin = &item.dressed.skin;
                    let response = ui.interact(card, ui.scope_id().with(("skin", app.wardrobe.source, index)), Sense::click());
                    let worn = app.wardrobe.worn().is_some_and(|worn| worn.skin.same(skin));
                    let on = app.wardrobe.chosen.as_ref().is_some_and(|chosen| chosen.dressed.skin.same(skin));
                    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, format!("Skin {}", skin.name)));
                    let lit = motion::hover(&response);
                    let chosen = motion::toggle(ui.ctx(), response.id.with("on"), on, 0.16);
                    block(ui.painter(), card, 1, theme::sunken().lerp_to_gamma(theme::hover(), lit.max(chosen)));
                    if chosen > 0.0 {
                        block_outline(ui.painter(), card, 1, 2.0, accent.base.gamma_multiply(chosen));
                    } else if response.has_focus() {
                        block_outline(ui.painter(), card, 1, 2.0, accent.light);
                    }
                    let body = Rect::from_min_max(card.min + vec2(12.0, 12.0), card.max - vec2(12.0, 40.0));
                    // Under the pointer it turns to face the player.
                    figure::body(ui.painter(), body, &item.dressed, POSE * (1.0 - lit));
                    let name = pos2(card.center().x, card.bottom() - 20.0);
                    line(ui.painter(), name, Align2::CENTER_CENTER, &skin.name, theme::semibold(13.5), theme::TEXT, width - 16.0);
                    if worn {
                        let corner = area(card.right() - 28.0, card.top() + 6.0, 22.0, 22.0);
                        block(ui.painter(), corner, 1, accent.base);
                        widgets::icon(ui.painter(), corner.center(), 14.0, Icon::Check, accent.ink);
                    }
                    if response.clicked() {
                        clicked = Some(item.clone());
                    }
                }
            }
        });
    });
    if let Some(item) = clicked {
        app.wardrobe.look_at(item);
    }
}

/// The figure, large, and what can be done with it.
fn fitting_room(app: &mut App, ui: &mut Ui, rect: Rect) {
    let accent = theme::accent();
    let (left, width) = (rect.left() + 24.0, rect.width() - 48.0);
    let row = |up: f32, height: f32| area(left, rect.bottom() - up, width, height);
    let state = &app.wardrobe;
    let worn = state.worn().cloned();
    let item = state.chosen.clone().or_else(|| {
        let own = worn.as_ref().map(|worn| state.gallery.iter().flatten().find(|item| item.dressed.skin.same(&worn.skin)).cloned());
        own.map(|own| own.unwrap_or_else(|| Item { dressed: worn.clone().unwrap(), author: None }))
    });
    let shown = item.as_ref().map(|item| &item.dressed).or(state.standard.as_ref()).cloned();

    let stage = Rect::from_min_max(pos2(left, rect.top() + 16.0), pos2(left + width, rect.bottom() - 226.0));
    let drag = ui.interact(stage, ui.scope_id().with("turn"), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
    app.wardrobe.turned += drag.drag_delta().x * 0.012;
    let spins = motion::follow(ui.ctx(), ui.scope_id().with("spin"), app.wardrobe.spins * TAU, 0.6);
    match &shown {
        Some(dressed) => figure::body(ui.painter(), stage, dressed, POSE + app.wardrobe.turned + spins),
        None => figure::silhouette(ui.painter(), stage, theme::divider()),
    }

    let in_use = match (&item, &worn) {
        (Some(item), Some(worn)) => item.dressed.skin.same(&worn.skin) && item.dressed.skin.slim == worn.skin.slim,
        (None, None) => true,
        _ => false,
    };
    let name = item.as_ref().map_or("Skin padrão", |item| item.dressed.skin.name.as_str());
    line(ui.painter(), row(206.0, 0.0).left_top(), Align2::LEFT_CENTER, name, theme::display(19.0), theme::TEXT, width);
    let waiting = matches!(state_of(app), Some(Load::Waiting));
    let about = match (&app.account, &item) {
        _ if waiting => "Vendo qual skin você usa".to_owned(),
        (Some(Account::Nickname(name)), _) if in_use => format!("Em uso com o nick {name}"),
        (Some(account), _) if in_use => format!("Em uso na {}", account.kind()),
        (_, Some(Item { author: Some(author), .. })) if author != name => format!("De {author}"),
        (_, Some(item)) if item.dressed.skin.file.is_some() => "Na sua galeria".to_owned(),
        (_, Some(_)) => "Ainda não está na sua galeria".to_owned(),
        _ => "A que o jogo escolhe".to_owned(),
    };
    line(ui.painter(), row(182.0, 0.0).left_top(), Align2::LEFT_CENTER, &about, theme::body(13.5), theme::soft(), width);

    if let Some(item) = &item {
        let selected = usize::from(item.dressed.skin.slim);
        if let Some(index) = segments(ui, row(164.0, 44.0).min, width, &["Braços clássicos", "Finos"], selected, &accent) {
            change_arms(app, item, index == 1);
        }
    }

    let main = row(110.0, 50.0);
    let bottom = row(50.0, 0.0).top();
    match &app.account {
        None => {
            if Button::new("Entrar para usar", Look::Primary).show(ui, main, &accent) {
                app.dialog = Some(Dialog::account(None, false, None));
            }
        }
        Some(_) if in_use => {
            let ready = worn.is_some() && !app.wardrobe.busy;
            if Button::new("Voltar à skin padrão", Look::Plain).enabled(ready).show(ui, main, &accent) {
                wear(app, None);
            }
        }
        Some(_) => {
            let label = if app.wardrobe.busy { "Trocando" } else { "Usar esta skin" };
            if Button::new(label, Look::Primary).enabled(!app.wardrobe.busy).show(ui, main, &accent) {
                wear(app, item.as_ref().map(|item| item.dressed.skin.clone()));
            }
        }
    }

    // What a nickname cannot do is said here, and not discovered by the player in the game.
    let note = match &app.account {
        Some(Account::Nickname(_)) => "Só você vê a sua skin.",
        Some(_) => "Os outros veem quando você entrar de novo.",
        None => "",
    };
    let Some(item) = item else {
        paragraph(ui.painter(), pos2(left, bottom), note, theme::body(13.0), theme::soft(), width, 2);
        return;
    };
    let kept = item.dressed.skin.file.is_some();
    let label = match (kept, app.wardrobe.confirm) {
        (false, _) => "Guardar na galeria",
        (_, true) => "Remover mesmo?",
        _ => "Remover",
    };
    let look = if kept && app.wardrobe.confirm { Look::Danger } else { Look::Plain };
    let button = Button::new(label, look).icon(if kept { Icon::Trash } else { Icon::Plus });
    let button_width = button.width(ui.painter());
    let clicked = button.show(ui, area(left + width - button_width, bottom - 2.0, button_width, 40.0), &accent);
    paragraph(
        ui.painter(),
        pos2(left, bottom + if note.len() > 30 { 0.0 } else { 9.0 }),
        note,
        theme::body(13.0),
        theme::soft(),
        width - button_width - 12.0,
        2,
    );
    if clicked && !kept {
        let skin = skins::keep(&app.paths, &item.dressed.skin);
        show_kept(app, skin);
    } else if clicked && !app.wardrobe.confirm {
        app.wardrobe.confirm = true;
    } else if clicked {
        let removed = skins::discard(&app.paths, &item.dressed.skin);
        app.report(removed);
        app.wardrobe.confirm = false;
        app.wardrobe.chosen = None;
        read_gallery(app);
        if matches!(app.account, Some(Account::Nickname(_))) {
            // The nickname may have been wearing it.
            refresh(app);
        }
    }
}

fn state_of(app: &App) -> Option<&Load<Option<Dressed>>> {
    app.wardrobe.worn.as_ref()
}

fn change_arms(app: &mut App, item: &Item, slim: bool) {
    let saved = skins::set_arms(&app.paths, &item.dressed.skin, slim);
    app.report(saved);
    let mut item = item.clone();
    item.dressed.skin.slim = slim;
    for own in app.wardrobe.gallery.iter_mut().flatten().filter(|own| own.dressed.skin.file == item.dressed.skin.file) {
        own.dressed.skin.slim = slim;
    }
    app.wardrobe.chosen = Some(item);
}

/// Puts on a skin, or takes off the one in use.
fn wear(app: &mut App, skin: Option<Skin>) {
    let Some(account) = app.account.clone() else { return };
    app.wardrobe.busy = true;
    let (paths, wearer) = (app.paths.clone(), account.clone());
    app.ask(
        move || match &skin {
            Some(skin) => skins::wear(&paths, &wearer, skin).map(Some),
            None => skins::take_off(&paths, &wearer).map(|()| None),
        },
        move |app, result| {
            app.wardrobe.busy = false;
            let worn = match result {
                Ok(worn) if app.account.as_ref() == Some(&account) => worn,
                Ok(_) => return,
                Err(error) => return app.say(format!("{error:#}"), true),
            };
            // The server takes a while to answer with the new one, and it is already here.
            app.dress(account.key(), worn.clone());
            app.wardrobe.chosen = None;
            app.wardrobe.worn = Some(Load::Ready(worn.map(|skin| Dressed::new(&app.ctx, skin))));
            read_gallery(app);
        },
    );
}
