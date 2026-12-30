//! The pictures that come inside the program.

use eframe::egui::{ColorImage, Context, TextureFilter, TextureHandle, TextureOptions, TextureWrapMode, Vec2};

pub struct Scene {
    pub id: &'static str,
    pub name: &'static str,
    pub texture: TextureHandle,
}

pub struct Art {
    pub scenes: Vec<Scene>,
    pub realm: TextureHandle,
    pub portal: TextureHandle,
    pub emblem: TextureHandle,
    /// Transparent at the top, dark at the bottom; keeps text readable over pictures. White, so
    /// that whoever draws it chooses the color.
    pub shade: TextureHandle,
    /// The same from the left to the right.
    pub side_shade: TextureHandle,
}

/// The scenes an installation can have: id, name and picture.
pub static SCENES: [(&str, &str, &[u8]); 6] = [
    ("campina", "Campina", include_bytes!("../assets/scenes/campina.jpg")),
    ("cerejeiras", "Cerejeiras", include_bytes!("../assets/scenes/cerejeiras.jpg")),
    ("nether", "Nether", include_bytes!("../assets/scenes/nether.jpg")),
    ("ilhas", "Ilhas", include_bytes!("../assets/scenes/ilhas.jpg")),
    ("praia", "Praia", include_bytes!("../assets/scenes/praia.jpg")),
    ("horizonte", "Entardecer", include_bytes!("../assets/scenes/horizonte.jpg")),
];

fn load(ctx: &Context, name: &str, bytes: &[u8]) -> TextureHandle {
    let image = image::load_from_memory(bytes).expect("imagem embutida quebrada").to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let options = TextureOptions {
        magnification: TextureFilter::Linear,
        minification: TextureFilter::Linear,
        wrap_mode: TextureWrapMode::ClampToEdge,
        mipmap_mode: Some(TextureFilter::Linear),
    };
    ctx.load_texture(name, ColorImage::from_rgba_unmultiplied(size, image.as_raw()), options)
}

impl Art {
    pub fn load(ctx: &Context) -> Self {
        let mut pixels = Vec::new();
        for row in 0..64u32 {
            let t = row as f32 / 63.0;
            // 0 at the top, 72% a little past the middle, 94% at the bottom.
            let alpha = if t < 0.55 { t / 0.55 * 0.72 } else { 0.72 + (t - 0.55) / 0.45 * 0.22 };
            pixels.extend([255, 255, 255, (alpha * 255.0) as u8]);
        }
        let side: Vec<u8> = (0..64u32).flat_map(|column| [255, 255, 255, 240 - (column * 190 / 63) as u8]).collect();
        Self {
            scenes: SCENES.iter().map(|(id, name, picture)| Scene { id, name, texture: load(ctx, id, picture) }).collect(),
            realm: load(ctx, "realm", include_bytes!("../assets/scenes/realm.jpg")),
            portal: load(ctx, "portal", include_bytes!("../assets/scenes/portal.jpg")),
            emblem: load(ctx, "emblem", include_bytes!("../assets/emblem.png")),
            shade: ctx.load_texture("shade", ColorImage::from_rgba_unmultiplied([1, 64], &pixels), TextureOptions::LINEAR),
            side_shade: ctx.load_texture("side-shade", ColorImage::from_rgba_unmultiplied([64, 1], &side), TextureOptions::LINEAR),
        }
    }

    pub fn cover(&self, id: &str) -> &TextureHandle {
        &self.scenes.iter().find(|scene| scene.id == id).unwrap_or(&self.scenes[0]).texture
    }
}

/// The part of a picture that fills `target` without stretching; `anchor` says what to keep.
pub fn crop(texture: &TextureHandle, target: Vec2, anchor: Vec2) -> eframe::egui::Rect {
    let size = texture.resolution_vec2();
    let scale = (target.x / size.x).max(target.y / size.y);
    let part = target / (size * scale);
    let start = (Vec2::splat(1.0) - part) * anchor;
    eframe::egui::Rect::from_min_size(start.to_pos2(), part)
}
