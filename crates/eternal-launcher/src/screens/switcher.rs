//! The accounts of this computer, above the name of whoever is playing: a click changes who
//! it is.

use super::hairline;
use crate::app::{App, Dialog};
use crate::motion;
use crate::theme::{self, Accent};
use crate::widgets::{self, Button, Icon, Look, area, block, block_outline, icon_button, line};
use eframe::egui::{Align2, Id, Popup, PopupCloseBehavior, Rect, RectAlign, Response, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use eternal_core::account::Account;
use eternal_core::skins;

pub const ROW: f32 = 60.0;
const WIDTH: f32 = 336.0;
/// Six accounts would not fit over the dock of the smallest window.
const VISIBLE: f32 = 5.0;

pub fn id() -> Id {
    Id::unique("accounts")
}

pub fn show(app: &mut App, button: &Response) {
    if button.clicked() {
        refresh_faces(app);
    }
    let accent = app.accent();
    let opened =
        Popup::menu(button).id(id()).align(RectAlign::TOP_START).gap(10.0).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(
            |ui| {
                ui.set_width(WIDTH);
                ui.spacing_mut().item_spacing.y = 0.0;
                let accounts = app.accounts.clone();
                let height = (accounts.len() as f32).min(VISIBLE) * ROW;
                ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
                    for account in &accounts {
                        entry(app, ui, account, &accent);
                    }
                });
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
                let add = Button::new("Adicionar conta", Look::Plain).icon(Icon::Plus);
                if add.show(ui, Rect::from_min_max(rect.min + vec2(0.0, 8.0), rect.max), &accent) {
                    app.dialog = Some(Dialog::account(None, false, None));
                    ui.close();
                }
            },
        );
    if opened.is_none() {
        app.leaving = None;
    }
}

fn entry(app: &mut App, ui: &mut Ui, account: &Account, accent: &Accent) {
    let key = account.key();
    let current = app.account.as_ref().is_some_and(|current| current.key() == key);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let asking = app.leaving.as_ref() == Some(&key);
    let room = if asking { 124.0 } else { 84.0 };
    let response = row(app, ui, rect, account, current, room, accent);
    if asking {
        // The session ends too, so a second click is asked for, as everywhere else.
        let label = if matches!(account, Account::Nickname(_)) { "Remover?" } else { "Sair dela?" };
        if Button::new(label, Look::Danger).show(ui, area(rect.right() - 116.0, rect.center().y - 20.0, 108.0, 40.0), accent) {
            app.leaving = None;
            app.forget_account(account);
            if app.accounts.is_empty() {
                ui.close();
            }
            return;
        }
    } else {
        if current {
            widgets::icon(ui.painter(), pos2(rect.right() - 64.0, rect.center().y), 18.0, Icon::Check, accent.light);
        }
        let label = format!("Remover {}, {}", account.name(), account.kind());
        if icon_button(ui, area(rect.right() - 48.0, rect.center().y - 20.0, 40.0, 40.0), Icon::Trash, 17.0, &label, accent) {
            app.leaving = Some(key);
            return;
        }
    }
    if response.clicked() {
        if !current {
            app.switch_to(account);
        }
        ui.close();
    }
}

/// An account in a list, leaving `room` free on the right.
pub fn row(app: &App, ui: &Ui, rect: Rect, account: &Account, current: bool, room: f32, accent: &Accent) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(("account", account.key())), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, current, format!("{}, {}", account.name(), account.kind())));
    let lit = motion::toggle(ui.ctx(), response.id.with("on"), current, 0.16);
    let fill = theme::hover().gamma_multiply(motion::hover(&response)).lerp_to_gamma(accent.soft, lit);
    block(ui.painter(), rect, 1, fill);
    if response.has_focus() {
        block_outline(ui.painter(), rect, 1, 2.0, accent.light);
    } else if lit == 0.0 {
        hairline(ui, rect);
    }
    app.face_of(ui.painter(), area(rect.left() + 10.0, rect.center().y - 20.0, 40.0, 40.0), account);
    let (left, width) = (rect.left() + 62.0, rect.width() - 62.0 - room);
    let color = theme::soft().lerp_to_gamma(theme::TEXT, lit);
    line(ui.painter(), pos2(left, rect.center().y - 10.0), Align2::LEFT_CENTER, account.name(), theme::bold(15.5), theme::TEXT, width);
    line(ui.painter(), pos2(left, rect.center().y + 10.0), Align2::LEFT_CENTER, account.kind(), theme::body(13.0), color, width);
    response
}

/// Finds out what the accounts that are not in use wear, to tell them apart by the face.
pub fn refresh_faces(app: &App) {
    let current = app.account.as_ref().map(Account::key);
    for account in app.accounts.iter().filter(|account| Some(account.key()) != current) {
        let (paths, key, account) = (app.paths.clone(), account.key(), account.clone());
        app.ask(
            move || skins::current(&paths, &account),
            move |app, found| {
                if let Ok(skin) = found {
                    app.dress(key, skin);
                }
            },
        );
    }
}
