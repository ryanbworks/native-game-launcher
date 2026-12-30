//! "Quem vai jogar?": nickname, Conta Eternal or Conta Microsoft.

use super::switcher;
use crate::app::{App, Dialog, Event};
use crate::motion;
use crate::theme::{self, Accent};
use crate::widgets::{self, Button, Field, Icon, Look, area, block, block_outline, field, icon_button, line, paragraph};
use eframe::egui::{Align2, Key, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use eternal_core::account::{self, Account, valid_nickname};
use eternal_core::microsoft::{self, DeviceCode};
use eternal_core::platform;
use std::sync::Arc;

const KINDS: [(&str, &str); 3] =
    [("Nickname", "Escolha um nick e jogue"), ("Conta Eternal", "Para o Eternal Realms"), ("Conta Microsoft", "Para quem comprou o jogo")];

pub fn show(app: &mut App, ui: &mut Ui, page: Rect) {
    let accent = &app.accent();
    let rect = Rect::from_center_size(page.center(), vec2(820.0, 496.0));
    // A click outside closes it, like Esc and the button.
    let outside = ui.interact(ui.max_rect(), ui.scope_id().with("outside"), Sense::click());
    ui.interact(rect, ui.scope_id().with("dialog"), Sense::click());
    block(ui.painter(), rect, 3, theme::panel());
    let side = area(rect.left(), rect.top(), 292.0, rect.height());
    let painter = ui.painter().with_clip_rect(side);
    block(&painter, rect, 3, theme::base());
    block_outline(ui.painter(), rect.expand(1.0), 3, 1.0, theme::outline());
    let adding = !app.accounts.is_empty() && app.dialog.as_ref().is_some_and(|dialog| dialog.pending.is_none());
    ui.painter().text(
        pos2(side.left() + 28.0, side.top() + 43.0),
        Align2::LEFT_CENTER,
        if adding { "Adicionar conta" } else { "Quem vai jogar?" },
        theme::display(19.0),
        theme::TEXT,
    );

    let close = icon_button(ui, area(rect.right() - 56.0, rect.top() + 12.0, 44.0, 44.0), Icon::Close, 15.0, "Fechar", accent);
    if close || outside.clicked() || ui.input(|input| input.key_pressed(Key::Escape)) {
        if let Some(dialog) = app.dialog.take() {
            dialog.task.cancel();
        }
        return;
    }
    let Some(mut dialog) = app.dialog.take() else { return };
    for (index, (name, detail)) in KINDS.iter().enumerate() {
        let row = area(side.left(), side.top() + 80.0 + index as f32 * 72.0, side.width(), 72.0);
        let response = ui.interact(row, ui.scope_id().with(("kind", index)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, dialog.kind == index, *name));
        let on = dialog.kind == index;
        let lit = motion::toggle(ui.ctx(), response.id.with("on"), on, 0.16);
        let fill = theme::hover().gamma_multiply(motion::hover(&response)).lerp_to_gamma(accent.soft, lit);
        ui.painter().rect_filled(row, 0, fill);
        if response.has_focus() {
            block_outline(ui.painter(), row, 0, 2.0, accent.light);
        }
        let color = theme::TEXT.lerp_to_gamma(accent.light, lit);
        ui.painter().text(row.left_center() + vec2(28.0, -11.0), Align2::LEFT_CENTER, name, theme::bold(15.5), color);
        let color = theme::soft().lerp_to_gamma(theme::TEXT, lit);
        ui.painter().text(row.left_center() + vec2(28.0, 11.0), Align2::LEFT_CENTER, detail, theme::body(13.0), color);
        if response.clicked() && !on {
            dialog.task.cancel();
            dialog.task = Arc::default();
            (dialog.kind, dialog.busy, dialog.error, dialog.code) = (index, false, None, None);
            (dialog.creating, dialog.another) = (false, false);
        }
    }
    let form = Rect::from_min_max(pos2(side.right() + 32.0, rect.top() + 32.0), rect.max - vec2(32.0, 32.0));
    let chosen = match dialog.kind {
        0 => nickname(app, ui, form, &mut dialog, accent),
        1 if dialog.pending.is_some() && !dialog.another && app.accounts.iter().any(is_eternal) => {
            known(app, ui, form, &mut dialog, accent)
        }
        1 => {
            eternal(app, ui, form, &mut dialog, accent);
            None
        }
        _ => {
            original(app, ui, form, &mut dialog, accent);
            None
        }
    };
    let play_anyway = dialog.realms && dialog.kind == 1 && dialog.pending.is_some() && anyway(app, ui, form, accent);
    app.dialog = Some(dialog);
    if let Some(account) = chosen {
        // One from the list may have had its session renewed since it was read.
        app.switch_to(&account);
    } else if play_anyway && let Some(account) = app.account.clone() {
        app.use_account(account);
    }
}

fn nickname(app: &App, ui: &mut Ui, form: Rect, dialog: &mut Dialog, accent: &Accent) -> Option<Account> {
    let shown = if dialog.nick.is_empty() { "Seu nick" } else { &dialog.nick };
    app.face(ui.painter(), area(form.left(), form.top(), 72.0, 72.0), &dialog.nick);
    line(
        ui.painter(),
        pos2(form.left() + 90.0, form.top() + 25.0),
        Align2::LEFT_CENTER,
        shown,
        theme::display(20.0),
        theme::TEXT,
        form.width() - 130.0,
    );
    ui.painter().text(
        pos2(form.left() + 90.0, form.top() + 54.0),
        Align2::LEFT_CENTER,
        "É assim que você aparece no jogo",
        theme::body(14.0),
        theme::soft(),
    );

    ui.painter().text(pos2(form.left(), form.top() + 96.0), Align2::LEFT_TOP, "Seu nick", theme::semibold(13.0), theme::soft());
    let valid = valid_nickname(&dialog.nick);
    let wrong = !valid && dialog.nick.len() > 2;
    let input = field(
        ui,
        area(form.left(), form.top() + 118.0, form.width(), 50.0),
        &mut dialog.nick,
        Field { label: "Seu nick", hint: "Ex.: Steve", wrong, ..Field::default() },
        accent,
    );
    dialog.nick = dialog.nick.trim().chars().take(16).collect();
    let rule = if wrong { "Use só letras sem acento, números ou _" } else { "De 3 a 16 letras, números ou _" };
    ui.painter().text(
        pos2(form.left(), form.top() + 186.0),
        Align2::LEFT_CENTER,
        rule,
        theme::body(13.0),
        if wrong { theme::RED } else { theme::faint() },
    );
    for (index, (which, color, text)) in [
        (Icon::Check, theme::GREEN, "Seus mundos, rede local e servidores com online-mode=false"),
        (Icon::Close, theme::faint(), "Servidores que conferem a conta, como o Eternal Realms"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = form.top() + 226.0 + index as f32 * 30.0;
        widgets::icon(ui.painter(), pos2(form.left() + 9.0, y), 17.0, which, color);
        line(ui.painter(), pos2(form.left() + 28.0, y), Align2::LEFT_CENTER, text, theme::body(14.0), theme::bright(), form.width() - 28.0);
    }
    let enter = input.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let label = if dialog.pending.is_some() { "Jogar com este nick" } else { "Usar este nick" };
    let button = area(form.left(), form.bottom() - 54.0, form.width(), 54.0);
    let clicked = Button::new(label, Look::Primary).enabled(valid).response(ui, button, accent).clicked();
    (valid && (clicked || enter)).then(|| Account::Nickname(dialog.nick.clone()))
}

fn is_eternal(account: &Account) -> bool {
    matches!(account, Account::Eternal(_))
}

/// The server needs a Conta Eternal and there is one here, so nobody has to type it again.
fn known(app: &App, ui: &mut Ui, form: Rect, dialog: &mut Dialog, accent: &Accent) -> Option<Account> {
    ui.painter().text(form.left_top() + vec2(0.0, 14.0), Align2::LEFT_CENTER, "Conta Eternal", theme::display(20.0), theme::TEXT);
    let about = "O Eternal Realms não aceita nickname. Escolha com qual conta entrar.";
    paragraph(ui.painter(), form.left_top() + vec2(0.0, 36.0), about, theme::body(14.0), theme::soft(), form.width(), 2);
    let list = Rect::from_min_max(form.min + vec2(0.0, 84.0), pos2(form.right(), form.bottom() - 124.0));
    let mut chosen = None;
    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for account in app.accounts.iter().filter(|account| is_eternal(account)) {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), switcher::ROW), Sense::hover());
                if switcher::row(app, ui, rect, account, false, 40.0, accent).clicked() {
                    chosen = Some(account.clone());
                }
                widgets::icon(ui.painter(), pos2(rect.right() - 22.0, rect.center().y), 17.0, Icon::Right, theme::soft());
            }
        });
    });
    let button = area(form.left(), form.bottom() - 54.0, form.width(), 54.0);
    if Button::new("Entrar com outra conta", Look::Plain).show(ui, button, accent) {
        dialog.another = true;
    }
    chosen
}

fn eternal(app: &mut App, ui: &mut Ui, form: Rect, dialog: &mut Dialog, accent: &Accent) {
    let title = if dialog.creating { "Criar Conta Eternal" } else { "Conta Eternal" };
    ui.painter().text(form.left_top() + vec2(0.0, 14.0), Align2::LEFT_CENTER, title, theme::display(20.0), theme::TEXT);
    let about = if dialog.creating {
        "O nick e a senha valem no launcher e no servidor. A senha precisa ter pelo menos 8 caracteres."
    } else {
        "Entra no Eternal Realms e guarda sua skin e seu progresso. Também joga em todas as versões."
    };
    paragraph(ui.painter(), form.left_top() + vec2(0.0, 36.0), about, theme::body(14.0), theme::soft(), form.width(), 3);
    let label = |ui: &Ui, y: f32, text: &str| {
        ui.painter().text(pos2(form.left(), form.top() + y), Align2::LEFT_TOP, text, theme::semibold(13.0), theme::soft())
    };
    label(ui, 92.0, "Nick");
    field(
        ui,
        area(form.left(), form.top() + 114.0, form.width(), 50.0),
        &mut dialog.nick,
        Field { label: "Nick da Conta Eternal", ..Field::default() },
        accent,
    );
    label(ui, 180.0, "Senha");
    let password = field(
        ui,
        area(form.left(), form.top() + 202.0, form.width(), 50.0),
        &mut dialog.password,
        Field { label: "Senha", password: true, ..Field::default() },
        accent,
    );
    if let Some(error) = &dialog.error {
        paragraph(ui.painter(), form.left_top() + vec2(0.0, 264.0), error, theme::body(13.5), theme::RED, form.width(), 3);
    }
    let ready = !dialog.busy && valid_nickname(&dialog.nick) && !dialog.password.is_empty();
    let enter = password.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let y = form.bottom() - 54.0;
    let main = match (dialog.busy, dialog.creating) {
        (true, _) => "Entrando",
        (_, true) => "Criar e entrar",
        _ => "Entrar",
    };
    let other = if dialog.creating { "Já tenho conta" } else { "Criar conta" };
    let go =
        Button::new(main, Look::Primary).enabled(ready).response(ui, area(form.left(), y, form.width() - 160.0, 54.0), accent).clicked();
    if Button::new(other, Look::Plain).enabled(!dialog.busy).response(ui, area(form.right() - 150.0, y, 150.0, 54.0), accent).clicked() {
        dialog.creating ^= true;
        dialog.error = None;
    }
    if ready && (go || enter) {
        (dialog.busy, dialog.error) = (true, None);
        let (nick, password, creating) = (dialog.nick.clone(), std::mem::take(&mut dialog.password), dialog.creating);
        app.run(move || {
            let created = if creating { account::register(&nick, &password) } else { Ok(()) };
            Event::SignedIn(created.and_then(|()| account::sign_in(&nick, &password)).map(Account::Eternal))
        });
    }
}

/// The server asks for a Conta Eternal, but the modpack also opens alone.
fn anyway(app: &App, ui: &Ui, form: Rect, accent: &Accent) -> bool {
    let Some(Account::Nickname(name)) = &app.account else { return false };
    let label = format!("Abrir só os mods como {name}");
    let button = Button::new(&label, Look::Plain);
    button.show(ui, area(form.left(), form.bottom() - 108.0, form.width(), 44.0), accent)
}

/// The code to type in the browser, with a way to copy it and the address of the page.
fn show_code(ui: &mut Ui, rect: Rect, code: &DeviceCode, accent: &Accent) {
    let shown = area(rect.left(), rect.top(), rect.width(), 76.0);
    ui.painter().rect_filled(shown, 0, theme::sunken());
    ui.painter().text(shown.center(), Align2::CENTER_CENTER, &code.code, theme::display(30.0), accent.light);
    let copy = area(rect.left(), rect.top() + 90.0, rect.width(), 44.0);
    if Button::new("Copiar código", Look::Plain).icon(Icon::Copy).show(ui, copy, accent) {
        ui.ctx().copy_text(code.code.clone());
    }
    let address = pos2(rect.left(), rect.top() + 158.0);
    line(ui.painter(), address, Align2::LEFT_CENTER, &code.address, theme::body(13.0), theme::soft(), rect.width());
}

/// Horizon signs in by itself, and only the code passes through here.
pub fn horizon(app: &mut App, ui: &mut Ui, page: Rect) {
    let accent = &app.accent();
    let Some(code) = app.code.clone() else { return };
    let rect = Rect::from_center_size(page.center(), vec2(480.0, 432.0));
    block(ui.painter(), rect, 3, theme::panel());
    block_outline(ui.painter(), rect.expand(1.0), 3, 1.0, theme::outline());
    let form = rect.shrink(32.0);
    ui.painter().text(form.left_top() + vec2(0.0, 12.0), Align2::LEFT_CENTER, "Entrar no Horizon", theme::display(20.0), theme::TEXT);
    let about = "Entre com a conta Microsoft que comprou o Java Edition. O navegador abriu uma página que pede este código:";
    paragraph(ui.painter(), form.left_top() + vec2(0.0, 36.0), about, theme::body(14.0), theme::soft(), form.width(), 3);
    show_code(ui, area(form.left(), form.top() + 92.0, form.width(), 170.0), &code, accent);
    let open = area(form.left(), form.bottom() - 54.0, form.width(), 54.0);
    if Button::new("Abrir a página de novo", Look::Primary).show(ui, open, accent) {
        app.report(platform::open_external(code.address.as_ref()));
    }
    // Coming back from the browser is a click anywhere, so outside does not close it.
    let close = icon_button(ui, area(rect.right() - 56.0, rect.top() + 12.0, 44.0, 44.0), Icon::Close, 15.0, "Cancelar", accent);
    if close || ui.input(|input| input.key_pressed(Key::Escape)) {
        app.code = None;
        if let Some(play) = &app.play {
            play.task.cancel();
        }
    }
}

fn original(app: &mut App, ui: &mut Ui, form: Rect, dialog: &mut Dialog, accent: &Accent) {
    ui.painter().text(form.left_top() + vec2(0.0, 14.0), Align2::LEFT_CENTER, "Conta Microsoft", theme::display(20.0), theme::TEXT);
    let about = "Para quem comprou o jogo. Entra em servidores que conferem a conta.";
    paragraph(ui.painter(), form.left_top() + vec2(0.0, 36.0), about, theme::body(14.0), theme::soft(), form.width(), 3);
    if let Some(code) = &dialog.code {
        ui.painter().text(
            pos2(form.left(), form.top() + 118.0),
            Align2::LEFT_CENTER,
            "Digite este código no navegador:",
            theme::body(14.0),
            theme::TEXT,
        );
        show_code(ui, area(form.left(), form.top() + 138.0, form.width(), 170.0), code, accent);
    }
    if let Some(error) = &dialog.error {
        paragraph(ui.painter(), form.left_top() + vec2(0.0, 118.0), error, theme::body(14.0), theme::RED, form.width(), 5);
    }
    let label = if dialog.busy { "Esperando o navegador" } else { "Entrar pelo navegador" };
    let button = area(form.left(), form.bottom() - 54.0, form.width(), 54.0);
    if Button::new(label, Look::Primary).enabled(!dialog.busy).response(ui, button, accent).clicked() {
        (dialog.busy, dialog.error) = (true, None);
        let (task, events, ctx) = (dialog.task.clone(), app.events.clone(), app.ctx.clone());
        app.run(move || {
            let result = microsoft::sign_in(&task, |code| {
                let _ = events.send(Event::DeviceCode(code));
                ctx.request_repaint();
            });
            Event::SignedIn(result.map(Account::Microsoft))
        });
    }
}
