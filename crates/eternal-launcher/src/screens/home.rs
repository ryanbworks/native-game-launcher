//! The shelf of installations and the last worlds played.

use super::{empty, minecraft_tabs};
use crate::app::{App, Screen, ago};
use crate::motion;
use crate::theme;
use crate::widgets::{self, Button, Icon, Look, area, block, block_outline, line, picture, shade};
use eframe::egui::text::LayoutJob;
use eframe::egui::{Align2, Color32, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use eternal_core::launch::Destination;

const GAP: f32 = 8.0;
const NARROW: f32 = 116.0;
/// Height of the last worlds, below the shelf.
const RECENTS: f32 = 148.0;

pub fn show(app: &mut App, ui: &mut Ui, page: Rect) {
    let accent = theme::accent();
    minecraft_tabs(app, ui, page, 0);
    let content = super::content(page);
    let button = Button::new("Nova instalação", Look::Plain).icon(Icon::Plus);
    let width = button.width(ui.painter());
    if button.show(ui, area(content.right() - width, page.top() + 12.0, width, 44.0), &accent) {
        app.screen = Screen::Versions;
    }

    let shelf = Rect::from_min_size(content.min, vec2(content.width(), content.height() - RECENTS));
    if app.instances.is_empty() {
        picture(ui.painter(), shelf, 3, app.art.cover("campina"), vec2(0.5, 0.35), Color32::from_gray(52), 1.0);
        empty(ui, shelf, "Sua estante está vazia", "Escolha uma versão do Minecraft para criar a primeira instalação.");
        let button = area(shelf.center().x - 110.0, shelf.center().y + 44.0, 220.0, 52.0);
        if Button::new("Ver as versões", Look::Primary).show(ui, button, &accent) {
            app.screen = Screen::Versions;
        }
    } else {
        ui.scope_builder(UiBuilder::new().max_rect(shelf), |ui| show_shelf(app, ui, shelf));
    }
    recents(app, ui, Rect::from_min_max(pos2(content.left(), shelf.bottom() + 20.0), content.max));
}

fn show_shelf(app: &mut App, ui: &mut Ui, shelf: Rect) {
    let accent = theme::accent();
    // One wide picture and as many narrow ones as fit, always with the selected one in sight.
    let wide = 560.0_f32.min(shelf.width());
    let fits = 1 + ((shelf.width() - wide) / (NARROW + GAP)).floor().max(0.0) as usize;
    let count = app.instances.len();
    let start = app.selected.saturating_sub(fits / 2).min(count.saturating_sub(fits));
    let shown = start..(start + fits).min(count);

    let weights: Vec<f32> = shown
        .clone()
        .map(|index| motion::toggle(ui.ctx(), ui.scope_id().with(("grow", &app.instances[index].id)), index == app.selected, 0.3))
        .collect();
    let free = shelf.width() - GAP * (weights.len() as f32 - 1.0) - NARROW * weights.len() as f32;
    let total = weights.iter().sum::<f32>().max(0.001);
    let mut x = shelf.left();
    let mut open = None;
    for (index, weight) in shown.zip(&weights) {
        let instance = &app.instances[index];
        let on = index == app.selected;
        let width = NARROW + free * weight / total;
        let rect = area(x, shelf.top(), width, shelf.height());
        x += width + GAP;
        let response = ui.interact(rect, ui.scope_id().with(("instance", &instance.id)), Sense::click());
        response.widget_info(|| {
            let label = format!("{}, {}, {}", instance.name, instance.version, instance.description());
            WidgetInfo::selected(Role::RadioButton, true, on, label)
        });
        let lit = motion::hover(&response);
        let tint = Color32::from_gray(190).lerp_to_gamma(Color32::WHITE, weight.max(lit));
        picture(ui.painter(), rect, 3, app.art.cover(&instance.cover), vec2(0.5, 0.35), tint, 1.0 + 0.04 * lit * (1.0 - weight));
        let low = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 220.0), rect.max);
        shade(ui.painter(), low, 3, &app.art.shade, theme::base());
        if response.has_focus() {
            block_outline(ui.painter(), rect, 3, 2.0, accent.light);
        }
        let painter = ui.painter().with_clip_rect(rect);
        // The narrow label leaves before the wide one arrives, so they never overlap.
        let (small, large) = ((1.0 - weight * 2.5).max(0.0), (weight * 2.5 - 1.5).max(0.0));
        if small > 0.0 {
            let at = |up: f32| pos2(rect.left() + 14.0, rect.bottom() - up);
            let room = NARROW - 24.0;
            let color = theme::bright().gamma_multiply(small);
            line(&painter, at(18.0), Align2::LEFT_BOTTOM, &instance.version, theme::body(13.0), color, room);
            let mut job = LayoutJob::simple(instance.name.clone(), theme::bold(14.5), theme::TEXT.gamma_multiply(small), room);
            job.wrap.max_rows = 2;
            let name = painter.layout_job(job);
            painter.galley(at(37.0) - vec2(0.0, name.size().y), name, theme::TEXT);
        }
        if large > 0.0 {
            let left = rect.left() + 28.0;
            let bottom = rect.bottom() - 26.0;
            let color = theme::TEXT.gamma_multiply(large);
            line(&painter, pos2(left, bottom - 26.0), Align2::LEFT_BOTTOM, &instance.name, theme::display(32.0), color, width - 230.0);
            let mut parts = vec![format!("{}, {}", instance.version, instance.description())];
            if instance.loader.is_some() {
                parts.push(mod_count(app.mods_of(instance).len()));
            }
            parts.push(instance.last_played.map_or("nunca jogada".to_owned(), |when| format!("jogada {}", ago(when))));
            let color = theme::bright().gamma_multiply(large);
            line(&painter, pos2(left, bottom), Align2::LEFT_BOTTOM, &parts.join("  ·  "), theme::body(14.5), color, width - 230.0);
            if on && *weight > 0.98 {
                let button = Button::new(if instance.horizon { "Ajustes" } else { "Mods e ajustes" }, Look::Plain).icon(Icon::Gear);
                let wanted = button.width(ui.painter());
                if button.show(ui, area(rect.right() - 24.0 - wanted, rect.bottom() - 68.0, wanted, 44.0), &accent) {
                    open = Some(instance.id.clone());
                }
            }
        }
        if response.clicked() {
            app.selected = index;
        }
        if response.double_clicked() {
            open = Some(app.instances[index].id.clone());
        }
    }
    if let Some(id) = open {
        app.open_instance(&id);
    }
}

fn mod_count(count: usize) -> String {
    match count {
        0 => "nenhum mod".to_owned(),
        1 => "1 mod".to_owned(),
        count => format!("{count} mods"),
    }
}

fn recents(app: &mut App, ui: &mut Ui, rect: Rect) {
    ui.painter().text(rect.min, Align2::LEFT_TOP, "Continuar de onde parou", theme::bold(15.0), theme::TEXT);
    let top = rect.top() + 28.0;
    if app.recents.is_empty() {
        let at = pos2(rect.left(), top + 22.0);
        ui.painter().text(at, Align2::LEFT_CENTER, "Os mundos que você jogar aparecem aqui.", theme::body(14.5), theme::soft());
        return;
    }
    let accent = theme::accent();
    let width = rect.width() / 3.0;
    let mut chosen = None;
    for (index, recent) in app.recents.iter().enumerate() {
        let rect = area(rect.left() - 10.0 + index as f32 * width, top, width - 6.0, 72.0);
        let response = ui.interact(rect, ui.scope_id().with(("recent", index)), Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(Role::Button, true, format!("Jogar o mundo {} em {}", recent.world.folder, recent.instance.name))
        });
        let lit = motion::hover(&response);
        if lit > 0.0 {
            block(ui.painter(), rect, 1, theme::hover().gamma_multiply(lit));
        }
        if response.has_focus() {
            block_outline(ui.painter(), rect, 1, 2.0, accent.light);
        }
        let thumb = area(rect.left() + 10.0, rect.top() + 8.0, 56.0, 56.0);
        picture(ui.painter(), thumb, 1, app.art.cover(&recent.instance.cover), vec2(0.5, 0.6), Color32::WHITE, 1.0 + 0.08 * lit);
        let left = thumb.right() + 14.0;
        let room = rect.right() - left - 44.0;
        let at = |down: f32| pos2(left, rect.center().y + down);
        line(ui.painter(), at(-10.0), Align2::LEFT_CENTER, &recent.world.folder, theme::bold(15.5), theme::TEXT, room);
        let detail = format!("{}, {}", recent.instance.name, ago(recent.world.played));
        line(ui.painter(), at(11.0), Align2::LEFT_CENTER, &detail, theme::body(13.0), theme::soft(), room);
        let play = theme::faint().lerp_to_gamma(accent.base, lit);
        widgets::icon(ui.painter(), pos2(rect.right() - 22.0 + 3.0 * lit, rect.center().y), 16.0, Icon::Play, play);
        if response.clicked() {
            chosen = Some((recent.instance.clone(), recent.world.folder.clone()));
        }
    }
    if let Some((instance, world)) = chosen {
        app.selected = app.instances.iter().position(|other| other.id == instance.id).unwrap_or(app.selected);
        app.play(instance, Some(Destination::World(world)));
    }
}
