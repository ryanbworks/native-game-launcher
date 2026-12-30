pub mod account;
pub mod captures;
pub mod home;
pub mod instance;
pub mod logs;
pub mod realms;
pub mod settings;
pub mod skins;
pub mod switcher;
pub mod versions;

use crate::app::{App, Screen};
use crate::theme;
use crate::widgets;
use eframe::egui::{Align2, Rect, Ui, pos2, vec2};
use eternal_core::boost::BoostKind;
use eternal_core::optifine;
use eternal_core::versions::{LoaderKind, Version};

/// The tabs of the Minecraft side.
fn minecraft_tabs(app: &mut App, ui: &Ui, page: Rect, selected: usize) {
    if let Some(index) = widgets::tabs(ui, page.min + vec2(16.0, 12.0), &["Início", "Versões", "Skins"], selected, &theme::accent()) {
        app.screen = [Screen::Home, Screen::Versions, Screen::Skins][index].clone();
    }
}

/// What a screen shows below its tabs, away from the edges.
fn content(page: Rect) -> Rect {
    Rect::from_min_max(pos2(page.left() + 28.0, page.top() + 68.0), pos2(page.right() - 28.0, page.bottom()))
}

/// The line between two rows of a list.
fn hairline(ui: &Ui, row: Rect) {
    ui.painter().hline(row.x_range(), row.bottom() - 0.5, (1.0, theme::divider()));
}

/// A short message in the middle of an empty area.
fn empty(ui: &Ui, rect: Rect, title: &str, text: &str) {
    let center = rect.center();
    ui.painter().text(center - vec2(0.0, 14.0), Align2::CENTER_CENTER, title, theme::bold(17.0), theme::TEXT);
    widgets::line(
        ui.painter(),
        center + vec2(0.0, 13.0),
        Align2::CENTER_CENTER,
        text,
        theme::body(14.0),
        theme::soft(),
        rect.width() - 48.0,
    );
}

/// What the modern mods are called with this loader, or with the one they would bring along.
fn mods_name(version: &Version, loader: Option<LoaderKind>) -> &'static str {
    version.renderer(loader).or_else(|| version.fast_mods.first().map(|(_, name)| *name)).unwrap_or("Sodium")
}

/// One sentence about the chosen optimization, or about why there is none to choose.
fn about_boost(version: &Version, loader: Option<LoaderKind>, boost: Option<BoostKind>) -> String {
    match (boost, &version.optifine) {
        (Some(BoostKind::OptiFine), Some(found)) => {
            let trial = if optifine::is_preview(&found.build) { " (versão de teste)" } else { "" };
            let name = optifine::short_name(&found.build);
            match found.partner.as_ref().filter(|_| loader.is_some()) {
                Some(partner) => {
                    let number = partner.version.as_deref().unwrap_or_default();
                    format!("OptiFine {name}{trial} e o {} {number}, que combina com ele.", partner.kind.name())
                }
                None => format!("OptiFine {name}{trial}, direto no jogo original."),
            }
        }
        (Some(_), _) if version.renderer(loader) == Some("Embeddium") => {
            "Embeddium e Oculus, que fazem no Forge o papel do Sodium e do Iris, e outros mods leves.".to_owned()
        }
        (Some(_), _) => "Sodium, Iris para shaders e outros mods leves, baixados do Modrinth.".to_owned(),
        (None, found) => match (loader, found.is_some(), version.fast_mods.is_empty()) {
            _ if !version.boosts(loader).is_empty() => "Deixa o jogo mais leve e abre shaders. Dá para trocar depois.".to_owned(),
            (_, false, true) => "Não há otimização para esta versão.".to_owned(),
            (None, false, false) => "O OptiFine não saiu para esta versão. O Sodium traz o Fabric junto.".to_owned(),
            (Some(kind), true, _) => format!("O OptiFine não funciona com o {} aqui. Ele roda sozinho ou com o Forge.", kind.name()),
            (Some(kind), ..) => format!("Nenhuma otimização funciona com o {} nesta versão.", kind.name()),
            (None, true, _) => String::new(),
        },
    }
}
