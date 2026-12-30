//! The pictures taken with F2 in Eternal Realms and the ones the group shares.

use super::empty;
use crate::app::{App, Load};
use crate::motion;
use crate::pictures::Origin;
use crate::theme;
use crate::widgets::{self, Button, Icon, Look, area, block, block_outline, icon_button, line, picture, segments};
use eframe::egui::{Align2, Color32, ColorImage, Key, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use eternal_core::captures::{self, Capture, Photo, SentList, friendly_time};
use eternal_core::platform;
use std::time::{Duration, Instant};

const GAP: f32 = 10.0;
const LEAST: f32 = 236.0;
const CAPTION: f32 = 36.0;

#[derive(Default)]
pub struct State {
    list: Vec<Capture>,
    read: Option<Instant>,
    sent: SentList,
    photos: Option<Load<Vec<Photo>>>,
    /// The group's pictures instead of the player's.
    group: bool,
    /// The one filling the screen.
    open: Option<Origin>,
    /// What is waiting for a second click: "apagar", "compartilhar" and so on.
    confirm: Option<&'static str>,
    busy: bool,
}

impl State {
    /// Everything in the list being shown, in order.
    fn origins(&self) -> Vec<Origin> {
        if self.group {
            self.photos.as_ref().and_then(Load::ready).into_iter().flatten().map(|photo| Origin::Photo(photo.id.clone())).collect()
        } else {
            self.list.iter().map(|capture| Origin::File(capture.file.clone())).collect()
        }
    }
}

fn refresh(app: &mut App) {
    // A picture taken with the game open shows up by itself.
    if app.album.read.is_none_or(|read| read.elapsed() > Duration::from_secs(3)) {
        app.album.list = captures::list(&app.paths.realms_game());
        app.album.sent = SentList::load(&app.paths);
        app.album.read = Some(Instant::now());
    }
}

/// Opens the newest picture, for the preview.
pub fn open_first(app: &mut App) {
    refresh(app);
    app.album.open = app.album.origins().into_iter().next();
}

fn ask_photos(app: &mut App) {
    app.album.photos = Some(Load::Waiting);
    app.ask(captures::photos, |app, found| app.album.photos = Some(found.into()));
}

pub fn show(app: &mut App, ui: &mut Ui, content: Rect) {
    refresh(app);
    if app.play.is_some() {
        ui.ctx().request_repaint_after(Duration::from_secs(3));
    }
    let origins = app.album.origins();
    if let Some(open) = app.album.open.clone() {
        if let Some(index) = origins.iter().position(|origin| *origin == open) {
            return viewer(app, ui, content, &origins, index);
        }
        app.album.open = None;
    }
    let accent = theme::accent();
    let labels = ["Suas capturas", "Galeria do grupo"];
    if let Some(index) = segments(ui, content.min, 0.0, &labels, usize::from(app.album.group), &accent) {
        app.album.group = index == 1;
        app.album.confirm = None;
        if app.album.group {
            ask_photos(app);
        }
    }
    let button = Button::new("Abrir pasta", Look::Plain).icon(Icon::Folder);
    let width = button.width(ui.painter());
    if !app.album.group && button.show(ui, area(content.right() - width, content.top(), width, 44.0), &accent) {
        let folder = app.paths.realms_game().join("screenshots");
        let opened = std::fs::create_dir_all(&folder).map_err(Into::into).and_then(|()| platform::open_external(folder.as_os_str()));
        app.report(opened);
    }
    let body = Rect::from_min_max(content.min + vec2(0.0, 58.0), content.max);
    if app.album.group {
        match &app.album.photos {
            Some(Load::Ready(list)) if list.is_empty() => {
                return empty(ui, body, "A galeria está vazia", "Abra uma captura sua e escolha Compartilhar.");
            }
            Some(Load::Ready(_)) => {}
            Some(Load::Failed(error)) => return empty(ui, body, "A galeria não carregou", error),
            _ => return empty(ui, body, "Buscando as capturas do grupo", ""),
        }
    } else if origins.is_empty() {
        return empty(ui, body, "Nenhuma captura ainda", "Aperte F2 dentro do Eternal Realms e ela aparece aqui.");
    }
    grid(app, ui, body, &origins);
}

/// The name and the moment under each picture.
fn caption(app: &App, index: usize) -> (String, String) {
    if app.album.group {
        let photo = app.album.photos.as_ref().and_then(Load::ready).and_then(|list| list.get(index));
        photo.map(|photo| (photo.name.clone(), friendly_time(photo.created))).unwrap_or_default()
    } else {
        app.album.list.get(index).map(|capture| (friendly_time(capture.taken), String::new())).unwrap_or_default()
    }
}

fn grid(app: &mut App, ui: &mut Ui, rect: Rect, origins: &[Origin]) {
    let accent = theme::accent();
    let room = rect.width() - 12.0;
    let columns = (((room + GAP) / (LEAST + GAP)) as usize).max(1);
    let width = (room - GAP * (columns as f32 - 1.0)) / columns as f32;
    let height = width * 9.0 / 16.0;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll = ScrollArea::vertical().id_salt(("captures", app.album.group)).auto_shrink(false).min_scrolled_height(0.0);
        scroll.show_rows(ui, height + CAPTION, origins.len().div_ceil(columns), |ui, rows| {
            for row in rows {
                let (whole, _) = ui.allocate_exact_size(vec2(room, height + CAPTION), Sense::hover());
                for (column, origin) in origins.iter().skip(row * columns).take(columns).enumerate() {
                    let index = row * columns + column;
                    let frame = area(whole.left() + column as f32 * (width + GAP), whole.top(), width, height);
                    let response = ui.interact(frame, ui.scope_id().with(("capture", app.album.group, index)), Sense::click());
                    let (first, second) = caption(app, index);
                    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Captura {first} {second}")));
                    let lit = motion::hover(&response);
                    block(ui.painter(), frame, 1, theme::sunken());
                    match app.pictures.get((origin.clone(), false)) {
                        Load::Ready(texture) => {
                            // It comes in instead of blinking.
                            let shown = motion::follow(ui.ctx(), response.id.with("shown"), 1.0, 0.2);
                            let tint = Color32::from_gray(225).lerp_to_gamma(Color32::WHITE, lit).gamma_multiply(shown);
                            picture(ui.painter(), frame, 1, texture, vec2(0.5, 0.5), tint, 1.0 + 0.04 * lit);
                        }
                        Load::Failed(_) => widgets::icon(ui.painter(), frame.center(), 22.0, Icon::Alert, theme::faint()),
                        Load::Waiting => {}
                    }
                    if response.has_focus() {
                        block_outline(ui.painter(), frame, 1, 2.0, accent.light);
                    }
                    let y = frame.bottom() + 15.0;
                    let right = if second.is_empty() {
                        frame.right()
                    } else {
                        ui.painter().text(pos2(frame.right(), y), Align2::RIGHT_CENTER, &second, theme::body(12.5), theme::faint()).left()
                            - 8.0
                    };
                    let font = if second.is_empty() { theme::body(13.0) } else { theme::semibold(13.5) };
                    let color = if second.is_empty() { theme::soft() } else { theme::TEXT };
                    line(ui.painter(), pos2(frame.left(), y), Align2::LEFT_CENTER, &first, font, color, right - frame.left());
                    if let Origin::File(_) = origin
                        && app.album.list.get(index).is_some_and(|capture| app.album.sent.has(capture))
                    {
                        let badge = "No grupo";
                        ui.painter().text(pos2(frame.right(), y), Align2::RIGHT_CENTER, badge, theme::semibold(12.5), accent.light);
                    }
                    if response.clicked() {
                        app.album.open = Some(origin.clone());
                        app.album.confirm = None;
                    }
                }
            }
        });
    });
}

fn viewer(app: &mut App, ui: &mut Ui, content: Rect, origins: &[Origin], index: usize) {
    let accent = theme::accent();
    let origin = &origins[index];
    let bar = content.top() + 22.0;
    let mut goes = None;
    if icon_button(ui, area(content.left() - 12.0, content.top(), 44.0, 44.0), Icon::Left, 20.0, "Voltar para as capturas", &accent) {
        app.album.open = None;
        return;
    }
    let (first, second) = caption(app, index);
    let title = if second.is_empty() { first } else { format!("{first}, {second}") };

    // The buttons, from right to left.
    let mut right = content.right();
    let mut button = |ui: &Ui, label: &str, look: Look, icon: Icon, enabled: bool| {
        let button = Button::new(label, look).icon(icon).enabled(enabled);
        let width = button.width(ui.painter());
        right -= width + 8.0;
        button.show(ui, area(right + 8.0, content.top(), width, 44.0), &accent)
    };
    let confirm = app.album.confirm;
    let idle = !app.album.busy;
    let mut clicked = None;
    match origin {
        Origin::File(_) => {
            let shared = app.album.list.get(index).is_some_and(|capture| app.album.sent.has(capture));
            let asking = confirm == Some("apagar");
            let (label, look) = if asking { ("Apagar mesmo?", Look::Danger) } else { ("Apagar", Look::Plain) };
            if button(ui, label, look, Icon::Trash, true) {
                clicked = Some("apagar");
            }
            if shared {
                button(ui, "No grupo", Look::Plain, Icon::Check, false);
            } else {
                let label = match (idle, confirm) {
                    (false, _) => "Enviando",
                    (_, Some("compartilhar")) => "Mostrar ao grupo?",
                    _ => "Compartilhar",
                };
                let look = if confirm == Some("compartilhar") { Look::Primary } else { Look::Plain };
                // The keys of the main action are larger; here it only changes color.
                if button(ui, label, look, Icon::Share, idle) {
                    clicked = Some("compartilhar");
                }
            }
        }
        Origin::Photo(id) => {
            let own = app.album.sent.owns(id);
            let (label, sure, icon) =
                if own { ("Tirar da galeria", "Tirar mesmo?", Icon::Trash) } else { ("Denunciar", "Denunciar mesmo?", Icon::Alert) };
            let asking = confirm == Some(label);
            if button(ui, if asking { sure } else { label }, if asking { Look::Danger } else { Look::Plain }, icon, idle) {
                clicked = Some(label);
            }
        }
    }
    if button(ui, "Copiar", Look::Plain, Icon::Copy, true) {
        clicked = Some("copiar");
    }
    line(
        ui.painter(),
        pos2(content.left() + 40.0, bar),
        Align2::LEFT_CENTER,
        &title,
        theme::bold(16.0),
        theme::TEXT,
        right - content.left() - 56.0,
    );

    let frame = Rect::from_min_max(pos2(content.left(), content.top() + 56.0), content.max - vec2(0.0, 14.0));
    block(ui.painter(), frame, 1, theme::base());
    // The small one, already open, stands in until the whole one is ready.
    let whole = app.pictures.get((origin.clone(), true));
    let failed = if let Load::Failed(error) = whole { Some(error.clone()) } else { None };
    let texture = match whole.ready().cloned() {
        Some(texture) => Some(texture),
        None => app.pictures.get((origin.clone(), false)).ready().cloned(),
    };
    if let Some(texture) = texture {
        let size = texture.resolution_vec2();
        let scale = (frame.width() / size.x).min(frame.height() / size.y);
        let place = Rect::from_center_size(frame.center(), size * scale);
        picture(ui.painter(), place, 0, &texture, vec2(0.5, 0.5), Color32::WHITE, 1.0);
    } else if let Some(error) = failed {
        empty(ui, frame, "Esta captura não abriu", &error);
    }
    let typing = ui.ctx().egui_wants_keyboard_input();
    let key = |key: Key| !typing && ui.input(|input| input.key_pressed(key));
    let side = |x: f32| area(x, frame.center().y - 28.0, 44.0, 56.0);
    let mut arrow = |rect: Rect, icon: Icon, label: &str, there: bool, pressed: bool, to: usize| {
        if !there {
            return;
        }
        block(ui.painter(), rect, 1, theme::base().gamma_multiply(0.72));
        if icon_button(ui, rect, icon, 20.0, label, &accent) || pressed {
            goes = Some(to);
        }
    };
    arrow(side(frame.left() + 12.0), Icon::Left, "Anterior", index > 0, key(Key::ArrowLeft), index.saturating_sub(1));
    arrow(side(frame.right() - 56.0), Icon::Right, "Próxima", index + 1 < origins.len(), key(Key::ArrowRight), index + 1);
    // The neighbors are opened ahead, small.
    for near in [index.wrapping_sub(1), index + 1] {
        if let Some(origin) = origins.get(near) {
            app.pictures.get((origin.clone(), false));
        }
    }
    if key(Key::Escape) {
        app.album.open = None;
    }
    if let Some(to) = goes {
        app.album.open = Some(origins[to].clone());
        app.album.confirm = None;
    }
    if let Some(what) = clicked {
        act(app, origins, index, what);
    }
}

fn act(app: &mut App, origins: &[Origin], index: usize, what: &'static str) {
    if what == "copiar" {
        let origin = origins[index].clone();
        return app.ask(
            move || {
                let picture = match &origin {
                    Origin::File(file) => captures::open(file, 7680, 4320)?,
                    Origin::Photo(id) => captures::decode(&captures::photo(id, true)?, 7680, 4320)?,
                };
                Ok(ColorImage::from_rgb([picture.width() as usize, picture.height() as usize], picture.as_raw()))
            },
            |app, image: eternal_core::Result<ColorImage>| match image {
                Ok(image) => {
                    app.ctx.copy_image(image);
                    app.say("Captura copiada. Cole onde quiser com Ctrl+V.", false);
                }
                Err(error) => app.say(format!("{error:#}"), true),
            },
        );
    }
    // Everything else needs a second click.
    if app.album.confirm != Some(what) {
        app.album.confirm = Some(what);
        return;
    }
    app.album.confirm = None;
    let next = origins.get(index + 1).or_else(|| index.checked_sub(1).and_then(|before| origins.get(before))).cloned();
    match &origins[index] {
        Origin::File(file) if what == "apagar" => {
            let (file, origin) = (file.clone(), origins[index].clone());
            app.ask(
                move || platform::recycle(&file),
                move |app, result| {
                    if result.is_ok() {
                        app.pictures.forget(&origin);
                        if app.album.open.as_ref() == Some(&origin) {
                            app.album.open = next;
                        }
                        app.say("Captura na Lixeira.", false);
                    } else {
                        app.report(result);
                    }
                    app.album.read = None;
                },
            );
        }
        Origin::File(_) => {
            let Some(name) = app.account.as_ref().map(|account| account.name().to_owned()) else {
                return app.say("Entre na sua conta antes de compartilhar.", true);
            };
            let Some(capture) = app.album.list.get(index).cloned() else { return };
            app.album.busy = true;
            let paths = app.paths.clone();
            app.ask(
                move || captures::share(&paths, &capture, &name),
                |app, result| {
                    (app.album.busy, app.album.read) = (false, None);
                    match result {
                        Ok(true) => app.say("Captura enviada. Ela aparece depois que for aprovada.", false),
                        Ok(false) => app.say("Captura na galeria do grupo.", false),
                        Err(error) => app.say(format!("{error:#}"), true),
                    }
                },
            );
        }
        Origin::Photo(id) => {
            app.album.busy = true;
            let (paths, id, own) = (app.paths.clone(), id.clone(), app.album.sent.owns(id));
            app.ask(
                move || if own { captures::unshare(&paths, &id) } else { captures::report(&id) },
                move |app, result| {
                    (app.album.busy, app.album.read) = (false, None);
                    match result {
                        Ok(()) if own => {
                            app.album.open = None;
                            app.say("Captura fora da galeria.", false);
                            ask_photos(app);
                        }
                        Ok(()) => app.say("Denúncia enviada para quem cuida da galeria.", false),
                        Err(error) => app.say(format!("{error:#}"), true),
                    }
                },
            );
        }
    }
}
