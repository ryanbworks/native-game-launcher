//! Colors and type. Each side of the launcher has its own ground: moss for Minecraft and
//! obsidian for Eternal Realms. Crossing from one to the other blends every color.

use eframe::egui::ecolor::Hsva;
use eframe::egui::style::HandleShape;
use eframe::egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Shadow, Stroke, Style, TextStyle, Visuals, vec2};
use std::cell::Cell;
use std::sync::Arc;

pub const TEXT: Color32 = Color32::from_rgb(0xF4, 0xF5, 0xEF);
pub const GREEN: Color32 = Color32::from_rgb(0x7F, 0xD6, 0x5A);
pub const AMBER: Color32 = Color32::from_rgb(0xF2, 0xB9, 0x3B);
pub const RED: Color32 = Color32::from_rgb(0xFF, 0x9E, 0x92);

thread_local! {
    /// 0 on the Minecraft side, 1 on the Eternal Realms side, in between while crossing.
    static SIDE: Cell<f32> = const { Cell::new(0.0) };
}

pub fn set_side(side: f32) {
    SIDE.set(side);
}

const fn hex(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn blend(minecraft: Color32, realms: Color32) -> Color32 {
    match SIDE.get() {
        0.0 => minecraft,
        1.0 => realms,
        side => minecraft.lerp_to_gamma(realms, side),
    }
}

macro_rules! colors {
    ($($(#[$doc:meta])* $name:ident: $minecraft:literal, $realms:literal;)*) => {
        $($(#[$doc])* pub fn $name() -> Color32 { blend(const { hex($minecraft) }, const { hex($realms) }) })*
    };
}

colors! {
    ground: 0x151A11, 0x16101F;
    /// The rail and the dock, a step below the ground.
    base: 0x0F130C, 0x100B18;
    /// Side panels and windows, a step above it.
    panel: 0x1D2417, 0x1F172D;
    /// Where the player types or chooses.
    sunken: 0x0E120B, 0x0F0A17;
    hover: 0x252E1D, 0x2A203C;
    divider: 0x2C3623, 0x32274A;
    /// Buttons that are not the main one, and the side of the key they stand on.
    key: 0x36422B, 0x3D305A;
    key_edge: 0x1F2718, 0x241B37;
    outline: 0x4A5A3B, 0x54427A;
    bright: 0xD9DFCF, 0xDCD4E9;
    soft: 0xB3BDA5, 0xB9AECB;
    faint: 0x929D83, 0x9A8EB2;
}

/// The color that means "yours to act on" on each side.
#[derive(Clone, Copy)]
pub struct Accent {
    pub base: Color32,
    pub light: Color32,
    /// Text over `base`.
    pub ink: Color32,
    /// The side of the main button.
    pub edge: Color32,
    pub soft: Color32,
}

/// The top of a grass block.
pub const MINECRAFT: Accent =
    Accent { base: hex(0x7FC241), light: hex(0xBCE690), ink: hex(0x0D1806), edge: hex(0x4A7F24), soft: hex(0x2F4420) };
/// The portal.
pub const REALMS: Accent =
    Accent { base: hex(0xA67CFF), light: hex(0xD0BCFF), ink: hex(0x150829), edge: hex(0x6B45C6), soft: hex(0x3A2A63) };

/// Green and purple are opposites: mixing them gives gray. The accents go around it instead,
/// through turquoise and blue, and stay alive all the way.
fn turn(minecraft: Color32, realms: Color32) -> Color32 {
    let side = SIDE.get();
    if side == 0.0 || side == 1.0 {
        return blend(minecraft, realms);
    }
    let (from, to) = (Hsva::from(minecraft), Hsva::from(realms));
    let at = |from: f32, to: f32| from + (to - from) * side;
    Hsva::new(at(from.h, to.h), at(from.s, to.s), at(from.v, to.v), 1.0).into()
}

pub fn accent() -> Accent {
    Accent {
        base: turn(MINECRAFT.base, REALMS.base),
        light: turn(MINECRAFT.light, REALMS.light),
        ink: blend(MINECRAFT.ink, REALMS.ink),
        edge: turn(MINECRAFT.edge, REALMS.edge),
        soft: turn(MINECRAFT.soft, REALMS.soft),
    }
}

pub fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
/// The wide cut of the same family, only for names and titles.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    let files: [(&str, &[u8]); 4] = [
        ("body", include_bytes!("../assets/fonts/Archivo-Regular.ttf")),
        ("semibold", include_bytes!("../assets/fonts/Archivo-SemiBold.ttf")),
        ("bold", include_bytes!("../assets/fonts/Archivo-Bold.ttf")),
        ("display", include_bytes!("../assets/fonts/ArchivoExpanded-ExtraBold.ttf")),
    ];
    for (name, bytes) in files {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
        // Worlds can have names in any alphabet; the system's font covers what Archivo does not.
        fonts.families.insert(FontFamily::Name(name.into()), vec![name.into(), "body".into()]);
    }
    let system = if cfg!(windows) {
        vec!["C:/Windows/Fonts/segoeui.ttf", "C:/Windows/Fonts/msgothic.ttc"]
    } else {
        vec![
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        ]
    };
    for path in system {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(path.into(), Arc::new(FontData::from_owned(bytes)));
            for family in fonts.families.values_mut() {
                family.push(path.into());
            }
        }
    }
    let body = fonts.families[&FontFamily::Name("body".into())].clone();
    fonts.families.insert(FontFamily::Proportional, body.clone());
    fonts.families.insert(FontFamily::Monospace, body);
    fonts
}

/// Colors for the few things the library draws by itself: menus, slider, scroll bars and the
/// text cursor. Called again whenever the side changes.
pub fn style(style: &mut Style) {
    let accent = accent();
    let visuals = &mut style.visuals;
    *visuals = Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.window_fill = panel();
    visuals.window_stroke = Stroke::new(1.0, outline());
    visuals.menu_corner_radius = 0.into();
    visuals.window_corner_radius = 0.into();
    visuals.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
    visuals.panel_fill = ground();
    visuals.extreme_bg_color = sunken();
    visuals.selection.bg_fill = accent.base.gamma_multiply(0.45);
    visuals.selection.stroke = Stroke::new(1.0, TEXT);
    visuals.text_cursor.stroke = Stroke::new(2.0, accent.base);
    visuals.handle_shape = HandleShape::Rect { aspect_ratio: 0.55 };
    // The window behind a dialog is darkened by the dialog itself, gradually.
    visuals.disabled_alpha = 1.0;
    let widgets = &mut visuals.widgets;
    for (state, fill) in [
        (&mut widgets.inactive, divider()),
        (&mut widgets.hovered, outline()),
        (&mut widgets.active, outline()),
        (&mut widgets.open, key()),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.corner_radius = 0.into();
        state.expansion = 0.0;
    }
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    style.spacing.button_padding = vec2(12.0, 10.0);
    style.spacing.menu_margin = 6.into();
    style.spacing.scroll.floating_width = 6.0;
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.foreground_color = false;
    style.text_styles.insert(TextStyle::Button, semibold(14.0));
    style.text_styles.insert(TextStyle::Body, body(14.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color32) -> f32 {
        let channel = |value: u8| {
            let value = f32::from(value) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast(one: Color32, other: Color32) -> f32 {
        let (one, other) = (luminance(one) + 0.05, luminance(other) + 0.05);
        one.max(other) / one.min(other)
    }

    #[test]
    fn every_text_can_be_read() {
        for side in [0.0, 1.0] {
            set_side(side);
            let accent = accent();
            for (name, ground) in [("chão", ground()), ("base", base()), ("painel", panel()), ("campo", sunken()), ("realce", hover())] {
                for (text, color) in [("texto", TEXT), ("claro", bright()), ("suave", soft()), ("fraco", faint()), ("erro", RED)] {
                    let value = contrast(color, ground);
                    assert!(value >= 4.5, "lado {side}: {text} sobre {name} = {value:.2}");
                }
            }
            for (name, color, ground) in
                [("principal", accent.ink, accent.base), ("escolhido", accent.light, accent.soft), ("botão", TEXT, key())]
            {
                assert!(contrast(color, ground) >= 4.5, "lado {side}: {name} = {:.2}", contrast(color, ground));
            }
        }
        // On the way from one side to the other, the main button never goes gray.
        for step in 0..=10 {
            set_side(step as f32 / 10.0);
            let Accent { base, ink, .. } = accent();
            assert!(Hsva::from(base).s > 0.5 && contrast(ink, base) >= 4.5, "passo {step}: {base:?}");
        }
        set_side(0.0);
    }
}
