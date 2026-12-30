//! The area of the group's server.

use super::{captures, empty, hairline, instance as installation, skins};
use crate::app::{App, Detail, Load, Screen};
use crate::motion;
use crate::theme;
use crate::widgets::{self, Button, Icon, Look, area, icon_button, line, paragraph, picture};
use eframe::egui::{Align2, Color32, Pos2, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, epaint, pos2, vec2};
use eternal_core::instance::Instance;
use eternal_core::platform;
use eternal_core::realms::{self, News, Player, Seen};

const TABS: [&str; 6] = ["Início", "Mods", "Capturas", "Skins", "Ranking", "Novidades"];

/// Where the big name goes: low windows give the space to the lists.
fn title_offset(page: Rect) -> f32 {
    (page.height() - 390.0).clamp(110.0, 270.0)
}

pub fn show(app: &mut App, ui: &mut Ui, page: Rect, tab: usize) {
    if tab == 0 {
        let banner = area(page.left(), page.top(), page.width(), title_offset(page) + 190.0);
        // Crossing the portal, the realm comes into place.
        let zoom = 1.0 + 0.07 * app.crossing();
        picture(ui.painter(), banner, 0, &app.art.realm, vec2(0.5, 0.62), Color32::WHITE, zoom);
        let mut veil = epaint::Mesh::default();
        // Dark behind the tabs, clear in the middle and melting into the page at the bottom.
        for (y, strength) in [(0.0, 0.78), (0.28, 0.06), (0.5, 0.16), (0.78, 0.82), (1.0, 1.0)] {
            let y = banner.top() + banner.height() * y;
            veil.colored_vertex(pos2(banner.left(), y), theme::ground().gamma_multiply(strength));
            veil.colored_vertex(pos2(banner.right(), y), theme::ground().gamma_multiply(strength));
        }
        for band in 0..4 {
            let first = band * 2;
            veil.add_triangle(first, first + 1, first + 2);
            veil.add_triangle(first + 1, first + 2, first + 3);
        }
        ui.painter().add(veil);
    }
    if let Some(index) = widgets::tabs(ui, page.min + vec2(16.0, 12.0), &TABS, tab, &theme::accent()) {
        app.screen = Screen::Realms(index);
        app.detail = Detail::default();
    }
    let content = super::content(page);
    match tab {
        0 => home(app, ui, content, content.top() + title_offset(page)),
        1 => mods(app, ui, page, content),
        2 => captures::show(app, ui, content),
        3 => skins::show(app, ui, page),
        4 => ranking(app, ui, content, 52.0),
        _ => news(app, ui, content, 40),
    }
}

fn home(app: &mut App, ui: &mut Ui, content: Rect, title: f32) {
    let name = pos2(content.left() - 2.0, title - 4.0);
    ui.painter().text(name, Align2::LEFT_BOTTOM, "Eternal Realms", theme::display(52.0), theme::TEXT);
    let y = title + 18.0;
    let (color, status) = match &app.manifest {
        Load::Ready(_) => (theme::GREEN, "Servidor online"),
        Load::Waiting => (theme::AMBER, "Consultando o servidor"),
        Load::Failed(_) => (theme::RED, "Servidor sem resposta"),
    };
    let status = ui.painter().text(pos2(content.left(), y), Align2::LEFT_CENTER, status, theme::bold(15.0), color);
    let mut x = status.right() + 20.0;
    let online: Vec<_> = app.ranking.ready().into_iter().flatten().filter(|player| player.online).collect();
    for player in online.iter().take(4) {
        app.face(ui.painter(), area(x, y - 12.0, 24.0, 24.0), &player.name);
        x += 28.0;
    }
    if !online.is_empty() {
        let text = if online.len() == 1 { "1 amigo jogando".to_owned() } else { format!("{} amigos jogando", online.len()) };
        x = ui.painter().text(pos2(x + 6.0, y), Align2::LEFT_CENTER, text, theme::body(15.0), theme::TEXT).right() + 20.0;
    }
    let mods = app.manifest.ready().map(|manifest| format!(" e {} mods", manifest.mod_count())).unwrap_or_default();
    ui.painter().text(pos2(x, y), Align2::LEFT_CENTER, format!("Minecraft 1.20.1 com Forge{mods}"), theme::body(15.0), theme::bright());

    let copied = ui.scope_id().with("copied");
    let recent = ui.input(|input| input.time) - ui.data(|data| data.get_temp::<f64>(copied)).unwrap_or(-10.0) < 2.5;
    let (label, icon) = if recent { ("Endereço copiado", Icon::Check) } else { ("Copiar endereço", Icon::Copy) };
    let button = Button::new(label, Look::Plain).id("address").icon(icon);
    // As wide as the longest label, so that it does not change size when clicked.
    let width = Button::new("Endereço copiado", Look::Plain).icon(icon).width(ui.painter());
    if button.show(ui, area(content.right() - width, y - 22.0, width, 44.0), &theme::accent()) {
        ui.ctx().copy_text(realms::ADDRESS.to_owned());
        let time = ui.input(|input| input.time);
        ui.data_mut(|data| data.insert_temp(copied, time));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(3));
    }

    own_time(app, ui, pos2(content.left(), title + 42.0), content.width() - width - 24.0);

    let below = Rect::from_min_max(pos2(content.left(), title + 74.0), content.max);
    let right = Rect::from_min_max(pos2(below.right() - (below.width() * 0.38).min(420.0), below.top()), below.max);
    let left = Rect::from_min_max(below.min, pos2(right.left() - 48.0, below.bottom()));
    for (rect, heading) in [(left, "Novidades"), (right, "Quem mais jogou")] {
        ui.painter().text(rect.min, Align2::LEFT_TOP, heading, theme::bold(15.0), theme::TEXT);
        ui.painter().hline(rect.x_range(), rect.top() + 30.0, (1.0, theme::outline()));
    }
    let inside = |rect: Rect| Rect::from_min_max(pos2(rect.left(), rect.top() + 31.0), rect.max);
    news(app, ui, inside(left), 2);
    ranking(app, ui, inside(right), 48.0);
}

/// When the player was last there, below the state of the server.
fn own_time(app: &App, ui: &Ui, at: Pos2, width: f32) {
    let Some(name) = app.account.as_ref().map(|account| account.name()) else { return };
    let player = app.ranking.ready().and_then(|players| players.iter().find(|player| player.name.eq_ignore_ascii_case(name)));
    let time = player.map(|player| format!(", {} no total", realms::friendly_duration(player.total_seconds))).unwrap_or_default();
    let text = match app.seen.get(&name.to_lowercase()) {
        _ if player.is_some_and(|player| player.online) => format!("Você está jogando agora{time}"),
        Some(seen) => match seen.as_ref().and_then(Seen::when) {
            Some(when) => format!("Sua última vez: {when}{time}"),
            None => "Você ainda não jogou aqui".to_owned(),
        },
        None => return,
    };
    line(ui.painter(), at, Align2::LEFT_CENTER, &text, theme::body(14.0), theme::soft(), width);
}

/// The server's announcements, with at most `rows` lines of text in each.
fn news(app: &mut App, ui: &mut Ui, rect: Rect, rows: usize) {
    let list: &Vec<News> = match &app.news {
        Load::Ready(list) if list.is_empty() => return empty(ui, rect, "Nenhuma novidade ainda", "Os avisos do servidor aparecem aqui."),
        Load::Ready(list) => list,
        Load::Waiting => return empty(ui, rect, "Buscando as novidades", ""),
        Load::Failed(error) => return empty(ui, rect, "As novidades não carregaram", error),
    };
    let mut open = None;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt(("news", rows)).auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
            for item in list {
                let width = ui.available_width();
                // Long lines are hard to follow, so wide windows leave the rest empty.
                let measure = (width - 24.0).min(620.0);
                let body = ui.painter().layout(item.body.clone(), theme::body(14.0), theme::soft(), measure);
                let line_height = body.size().y / body.rows.len().max(1) as f32;
                let height = body.rows.len().clamp(1, rows) as f32 * line_height + 58.0;
                let sense = if item.url.is_some() { Sense::click() } else { Sense::hover() };
                let (row, response) = ui.allocate_exact_size(vec2(width, height), sense);
                let lit = if item.url.is_some() { motion::hover(&response).max(f32::from(u8::from(response.has_focus()))) } else { 0.0 };
                if lit > 0.0 {
                    ui.painter().rect_filled(row, 0, theme::hover().gamma_multiply(lit));
                }
                response.widget_info(|| WidgetInfo::labeled(Role::Link, true, &item.title));
                hairline(ui, row);
                let left = row.left() + 12.0 * lit;
                let right = pos2(row.right() - 12.0, row.top() + 26.0);
                let date = ui.painter().text(right, Align2::RIGHT_CENTER, &item.date, theme::body(13.0), theme::faint());
                let room = date.left() - left - 16.0;
                line(ui.painter(), pos2(left, row.top() + 26.0), Align2::LEFT_CENTER, &item.title, theme::bold(15.5), theme::TEXT, room);
                paragraph(ui.painter(), pos2(left, row.top() + 41.0), &item.body, theme::body(14.0), theme::soft(), measure, rows);
                if response.clicked() {
                    open = item.url.clone();
                }
            }
        });
    });
    if let Some(url) = open {
        app.report(platform::open_external(url.as_ref()));
    }
}

fn ranking(app: &mut App, ui: &mut Ui, rect: Rect, row_height: f32) {
    let list: &Vec<Player> = match &app.ranking {
        Load::Ready(list) if list.is_empty() => return empty(ui, rect, "Ninguém jogou ainda", "Seja o primeiro."),
        Load::Ready(list) => list,
        Load::Waiting => return empty(ui, rect, "Buscando o ranking", ""),
        Load::Failed(error) => return empty(ui, rect, "O ranking não carregou", error),
    };
    let own = app.account.as_ref().map(|account| account.name().to_lowercase());
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let area_id = ("ranking", row_height as i32);
        ScrollArea::vertical().id_salt(area_id).auto_shrink(false).min_scrolled_height(0.0).show_rows(
            ui,
            row_height,
            list.len(),
            |ui, range| {
                for player in &list[range] {
                    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::hover());
                    let you = own.as_deref() == Some(player.name.to_lowercase().as_str());
                    if you {
                        ui.painter().rect_filled(row, 0, theme::accent().soft);
                    }
                    hairline(ui, row);
                    // Gold, iron and copper.
                    let color = match player.rank {
                        1 => Color32::from_rgb(0xF7, 0xCB, 0x45),
                        2 => Color32::from_rgb(0xDD, 0xE1, 0xE6),
                        3 => Color32::from_rgb(0xEB, 0x9C, 0x74),
                        _ => theme::soft(),
                    };
                    let y = row.center().y;
                    let at = |x: f32| pos2(row.left() + x, y);
                    ui.painter().text(at(10.0), Align2::LEFT_CENTER, player.rank, theme::display(14.0), color);
                    app.face(ui.painter(), area(row.left() + 46.0, y - 12.0, 24.0, 24.0), &player.name);
                    let total = realms::friendly_duration(player.total_seconds);
                    let time =
                        ui.painter().text(pos2(row.right() - 12.0, y), Align2::RIGHT_CENTER, &total, theme::body(14.5), theme::bright());
                    let last = app.seen.get(&player.name.to_lowercase()).and_then(|seen| seen.as_ref()?.when());
                    let below = match last {
                        _ if player.online => Some(("Jogando agora".to_owned(), theme::GREEN)),
                        Some(when) => Some((format!("Última vez: {when}"), theme::soft())),
                        None => None,
                    };
                    response.widget_info(|| {
                        let last = below.as_ref().map(|(text, _)| format!(". {text}")).unwrap_or_default();
                        WidgetInfo::labeled(Role::ListItem, true, format!("{}, {total}{last}", player.name))
                    });
                    let room = time.left() - row.left() - 82.0 - 12.0;
                    let write = |up: f32, text: &str, font, color| {
                        line(ui.painter(), at(82.0) + vec2(0.0, up), Align2::LEFT_CENTER, text, font, color, room);
                    };
                    write(if below.is_some() { -8.5 } else { 0.0 }, &player.name, theme::bold(15.0), theme::TEXT);
                    if let Some((text, color)) = below {
                        write(9.5, &text, theme::body(12.5), color);
                    }
                }
            },
        );
    });
}

/// The player's own mods, to turn on and off, beside the ones the server asks for.
fn mods(app: &mut App, ui: &mut Ui, page: Rect, content: Rect) {
    let accent = theme::accent();
    let instance = Instance::realms();
    let dropped = app.dropped("jar");
    installation::add_files(app, &instance, dropped);
    if app.detail.searching {
        return installation::search(app, ui, content.translate(vec2(0.0, -8.0)), &instance);
    }
    let top = page.top() + 12.0;
    let add = Button::new("Adicionar mod", Look::Plain).icon(Icon::Plus);
    let mut right = content.right() - add.width(ui.painter());
    if add.show(ui, Rect::from_min_max(pos2(right, top), pos2(content.right(), top + 44.0)), &accent) {
        let instance = instance.clone();
        app.pick("Adicionar mod", "Mods do Minecraft (.jar)", &["jar"], move |app, files| installation::add_files(app, &instance, files));
    }
    let search = Button::new("Modrinth", Look::Plain).icon(Icon::Search);
    let width = search.width(ui.painter());
    right -= width + 8.0;
    if search.show(ui, area(right, top, width, 44.0), &accent) {
        app.detail.searching = true;
        installation::start_search(app, &instance);
    }

    let half = (content.width() - 40.0) / 2.0;
    let own = area(content.left(), content.top(), half, content.height());
    let theirs = area(own.right() + 40.0, content.top(), half, content.height());
    let list = app.own_mods();
    let on = list.iter().filter(|entry| entry.enabled).count();
    let summary = if list.is_empty() { String::new() } else { format!("{on} ligados de {}", list.len()) };
    let count = app.manifest.ready().map(|manifest| manifest.mod_count().to_string()).unwrap_or_default();
    for (rect, heading, detail) in [(own, "Seus mods", summary), (theirs, "Do servidor", count)] {
        let title = ui.painter().text(rect.min, Align2::LEFT_TOP, heading, theme::bold(15.0), theme::TEXT);
        let at = pos2(title.right() + 10.0, title.center().y);
        ui.painter().text(at, Align2::LEFT_CENTER, detail, theme::body(13.5), theme::soft());
        ui.painter().hline(rect.x_range(), rect.top() + 30.0, (1.0, theme::outline()));
    }
    let folder = area(own.right() - 74.0, own.top() - 12.0, 40.0, 40.0);
    if icon_button(ui, folder, Icon::Folder, 18.0, "Abrir a pasta de mods", &accent) {
        let folder = app.paths.realms_game().join("mods");
        let opened = std::fs::create_dir_all(&folder).map_err(Into::into).and_then(|()| platform::open_external(folder.as_os_str()));
        app.report(opened);
    }
    let inside = |rect: Rect| Rect::from_min_max(pos2(rect.left(), rect.top() + 31.0), rect.max);
    if list.is_empty() {
        let text = "Adicione um arquivo .jar ou busque no Modrinth.";
        empty(ui, inside(own), "Você ainda não colocou nenhum", text);
    } else {
        installation::mod_list(app, ui, inside(own), &instance, &list);
    }
    server_mods(app, ui, inside(theirs));
}

fn server_mods(app: &App, ui: &mut Ui, content: Rect) {
    let manifest = match &app.manifest {
        Load::Ready(manifest) => manifest,
        Load::Waiting => return empty(ui, content, "Buscando os mods", ""),
        Load::Failed(error) => return empty(ui, content, "A lista não carregou", error),
    };
    let mut files: Vec<_> = manifest.files.iter().filter_map(|file| Some((file.path.strip_prefix("mods/")?, file.size))).collect();
    files.sort_by_key(|(name, _)| name.to_lowercase());
    ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let list = ScrollArea::vertical().id_salt("server-mods").auto_shrink(false).min_scrolled_height(0.0);
        list.show_rows(ui, 42.0, files.len(), |ui, range| {
            for (name, size) in &files[range] {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
                let name = name.trim_end_matches(".jar");
                line(ui.painter(), row.left_center(), Align2::LEFT_CENTER, name, theme::semibold(14.5), theme::TEXT, row.width() - 130.0);
                let size = size.map(|size| format!("{:.1} MB", size as f64 / 1_048_576.0).replace('.', ",")).unwrap_or_default();
                let right = row.right_center() - vec2(12.0, 0.0);
                ui.painter().text(right, Align2::RIGHT_CENTER, size, theme::body(13.5), theme::soft());
                hairline(ui, row);
            }
        });
    });
}
