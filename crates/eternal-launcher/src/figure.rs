//! A player made from the skin: the face for lists and the whole body, turned to any side.

use crate::widgets::area;
use eframe::egui::{Color32, ColorImage, Context, Mesh, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};
use eternal_core::skins::{SIDE, Skin};

/// A skin ready to be drawn.
#[derive(Clone)]
pub struct Dressed {
    pub skin: Skin,
    pub texture: TextureHandle,
}

impl Dressed {
    pub fn new(ctx: &Context, skin: Skin) -> Self {
        let image = ColorImage::from_rgba_unmultiplied([SIDE, SIDE], &skin.pixels);
        let texture = ctx.load_texture(format!("skin-{}", skin.name), image, TextureOptions::NEAREST);
        Self { skin, texture }
    }
}

fn part(left: f32, top: f32, width: f32, height: f32) -> Rect {
    let side = SIDE as f32;
    Rect::from_min_size(pos2(left / side, top / side), vec2(width / side, height / side))
}

/// The face with the hat over it.
pub fn face(painter: &Painter, rect: Rect, texture: &TextureHandle) {
    for left in [8.0, 40.0] {
        painter.image(texture.id(), rect, part(left, 8.0, 8.0, 8.0), Color32::WHITE);
    }
}

/// A piece of the body: where it is and its size, in pixels of the skin, and where its picture
/// and the one of the clothes over it begin. X goes to the right of who looks, Y goes down
/// from the top of the head and Z comes closer.
struct Piece {
    at: [f32; 3],
    size: [f32; 3],
    picture: (f32, f32),
    over: (f32, f32),
}

/// How much the camera looks down.
const TILT: f32 = 0.16;

/// Draws the whole body inside `rect`, turned `angle` radians; at 0 it faces who looks.
pub fn body(painter: &Painter, rect: Rect, dressed: &Dressed, angle: f32) {
    let arm = if dressed.skin.slim { 3.0 } else { 4.0 };
    let piece = |at, size, picture, over| Piece { at, size, picture, over };
    let mut pieces = [
        piece([-4.0, 20.0, -2.0], [4.0, 12.0, 4.0], (0.0, 16.0), (0.0, 32.0)),
        piece([0.0, 20.0, -2.0], [4.0, 12.0, 4.0], (16.0, 48.0), (0.0, 48.0)),
        piece([-4.0 - arm, 8.0, -2.0], [arm, 12.0, 4.0], (40.0, 16.0), (40.0, 32.0)),
        piece([4.0, 8.0, -2.0], [arm, 12.0, 4.0], (32.0, 48.0), (48.0, 48.0)),
        piece([-4.0, 8.0, -2.0], [8.0, 12.0, 4.0], (16.0, 16.0), (16.0, 32.0)),
        piece([-4.0, 0.0, -4.0], [8.0, 8.0, 8.0], (0.0, 0.0), (32.0, 0.0)),
    ];
    let cell = (rect.width() / 17.5).min(rect.height() / 34.5);
    let center = rect.center();
    let ((sin, cos), (tilt_sin, tilt_cos)) = (angle.sin_cos(), TILT.sin_cos());
    // Where a point lands on the screen and how close it is.
    let project = |[x, y, z]: [f32; 3]| -> (Pos2, f32) {
        let (across, near, down) = (x * cos + z * sin, z * cos - x * sin, y - 16.0);
        (center + vec2(across, down * tilt_cos + near * tilt_sin) * cell, near * tilt_cos - down * tilt_sin)
    };
    let depth = |piece: &Piece| project(std::array::from_fn(|axis| piece.at[axis] + piece.size[axis] / 2.0)).1;
    // The farthest first, so that whatever is closer covers it.
    pieces.sort_by(|a, b| depth(a).total_cmp(&depth(b)));

    let mut mesh = Mesh::with_texture(dressed.texture.id());
    for Piece { at, size: [w, h, d], picture, over } in pieces {
        // The hat stands half a pixel out of the head, and the clothes a quarter.
        let out = if h == 8.0 { 0.5 } else { 0.25 };
        for ((u, v), grow) in [(picture, 0.0), (over, out)] {
            let [x0, y0, z0] = at.map(|side| side - grow);
            let (x1, y1, z1) = (at[0] + w + grow, at[1] + h + grow, at[2] + d + grow);
            // Each side from its top left corner, clockwise, with its picture and light.
            let sides = [
                ([[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]], part(u + 2.0 * d + w, v + d, w, h), 205),
                ([[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]], part(u, v + d, d, h), 200),
                ([[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]], part(u + d + w, v + d, d, h), 200),
                ([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]], part(u + d, v, w, d), 255),
                ([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]], part(u + d, v + d, w, h), 240),
            ];
            for (corners, uv, light) in sides {
                let [a, b, c, e] = corners.map(|corner| project(corner).0);
                // Seen from behind, the corners go the other way around.
                let (across, down) = (b - a, c - b);
                if across.x * down.y - across.y * down.x <= 0.0 {
                    continue;
                }
                let first = mesh.vertices.len() as u32;
                // A hair inside, so that neighbors in the picture never show.
                let uv = uv.shrink(0.02 / SIDE as f32);
                for (at, uv) in [(a, uv.left_top()), (b, uv.right_top()), (c, uv.right_bottom()), (e, uv.left_bottom())] {
                    mesh.vertices.push(eframe::epaint::Vertex { pos: at, uv, color: Color32::from_gray(light) });
                }
                mesh.add_triangle(first, first + 1, first + 2);
                mesh.add_triangle(first, first + 2, first + 3);
            }
        }
    }
    painter.add(mesh);
}

/// The shape of a player while there is no skin to show.
pub fn silhouette(painter: &Painter, rect: Rect, color: Color32) {
    let cell = (rect.width() / 17.5).min(rect.height() / 34.5);
    let origin = rect.center() - vec2(8.0, 16.0) * cell;
    for (x, y, w, h) in [(4.0, 0.0, 8.0, 8.0), (0.0, 8.0, 16.0, 12.0), (4.0, 20.0, 8.0, 12.0)] {
        painter.rect_filled(area(origin.x + x * cell, origin.y + y * cell, w * cell, h * cell), 0, color);
    }
}
