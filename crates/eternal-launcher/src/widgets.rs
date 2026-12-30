//! The pieces every screen is made of. All of them answer to the keyboard and tell screen
//! readers what they are.
//!
//! Shapes follow the game: straight edges, corners cut in square steps and buttons that are
//! keys standing on their own side, going down when pressed.

use crate::art::crop;
use crate::motion;
use crate::theme::{self, Accent};
use eframe::egui::{
    Align2, Color32, FontId, Id, Mesh, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, TextEdit, TextureHandle, TextureId, Ui,
    Vec2, WidgetInfo, emath::GuiRounding, epaint, pos2, vec2,
};

/// The side of the square steps that cut the corners.
const STEP: f32 = 3.0;

pub fn area(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(width, height))
}

/// One line of text, cut with "…" when it does not fit. Returns where it was drawn.
pub fn line(painter: &Painter, at: Pos2, align: Align2, text: &str, font: FontId, color: Color32, width: f32) -> Rect {
    let mut job = epaint::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = epaint::text::TextWrapping::truncate_at_width(width.max(1.0));
    let galley = painter.layout_job(job);
    let rect = align.anchor_size(at, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

/// Text that breaks into lines. Returns where it was drawn.
pub fn paragraph(painter: &Painter, at: Pos2, text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> Rect {
    let mut job = epaint::text::LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap.max_rows = rows;
    let galley = painter.layout_job(job);
    let rect = Rect::from_min_size(at, galley.size());
    painter.galley(at, galley, color);
    rect
}

pub fn text_width(painter: &Painter, text: &str, font: FontId) -> f32 {
    painter.layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
}

/// A rectangle whose corners are cut in `steps` squares, painted with a part of a texture.
fn cut(painter: &Painter, rect: Rect, steps: usize, texture: TextureId, uv: Rect, color: Color32) {
    let rect = rect.round_to_pixels(painter.pixels_per_point());
    let mut mesh = Mesh::with_texture(texture);
    let mut band = |top: f32, bottom: f32, inset: f32| {
        let part = Rect::from_min_max(pos2(rect.left() + inset, top), pos2(rect.right() - inset, bottom));
        let at = |point: Pos2| uv.min + (point - rect.min) / rect.size() * uv.size();
        mesh.add_rect_with_uv(part, Rect::from_min_max(at(part.min), at(part.max)), color);
    };
    for step in 0..steps {
        let (inset, depth) = ((steps - step) as f32 * STEP, step as f32 * STEP);
        band(rect.top() + depth, rect.top() + depth + STEP, inset);
        band(rect.bottom() - depth - STEP, rect.bottom() - depth, inset);
    }
    let cut = steps as f32 * STEP;
    band(rect.top() + cut, rect.bottom() - cut, 0.0);
    painter.add(mesh);
}

pub fn block(painter: &Painter, rect: Rect, steps: usize, fill: Color32) {
    cut(painter, rect, steps, TextureId::default(), Rect::from_min_max(epaint::WHITE_UV, epaint::WHITE_UV), fill);
}

/// The border of a `block`, drawn inside it.
pub fn block_outline(painter: &Painter, rect: Rect, steps: usize, width: f32, color: Color32) {
    let rect = rect.round_to_pixels(painter.pixels_per_point()).shrink(width / 2.0);
    // One corner, from its horizontal edge to its vertical one; the others are its mirrors.
    let mut stairs = vec![vec2(steps as f32 * STEP, 0.0)];
    for step in 0..steps {
        let (inset, depth) = ((steps - step) as f32 * STEP, (step + 1) as f32 * STEP);
        stairs.extend([vec2(inset, depth), vec2(inset - STEP, depth)]);
    }
    let mut points = Vec::new();
    points.extend(stairs.iter().rev().map(|p| rect.left_top() + *p));
    points.extend(stairs.iter().map(|p| rect.right_top() + vec2(-p.x, p.y)));
    points.extend(stairs.iter().rev().map(|p| rect.right_bottom() - *p));
    points.extend(stairs.iter().map(|p| rect.left_bottom() + vec2(p.x, -p.y)));
    painter.add(Shape::closed_line(points, Stroke::new(width, color)));
}

/// A picture that fills `rect`. Above 1, `zoom` brings it closer without leaving the frame.
pub fn picture(painter: &Painter, rect: Rect, steps: usize, texture: &TextureHandle, anchor: Vec2, tint: Color32, zoom: f32) {
    let uv = crop(texture, rect.size(), anchor);
    cut(painter, rect, steps, texture.id(), Rect::from_center_size(uv.center(), uv.size() / zoom), tint);
}

/// Darkens part of a picture so that text can be read over it.
pub fn shade(painter: &Painter, rect: Rect, steps: usize, texture: &TextureHandle, color: Color32) {
    cut(painter, rect, steps, texture.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), color);
}

fn focus_ring(ui: &Ui, response: &Response, rect: Rect, steps: usize, accent: &Accent) {
    if response.has_focus() {
        block_outline(ui.painter(), rect.expand(3.0), steps, 2.0, accent.light);
    }
}

fn describe(response: &Response, kind: Role, enabled: bool, label: &str) {
    response.widget_info(|| WidgetInfo::labeled(kind, enabled, label));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    Gear,
    Help,
    Plus,
    Down,
    Left,
    Right,
    Share,
    Minimize,
    Maximize,
    Close,
    Play,
    Search,
    Check,
    Folder,
    Copy,
    Wrench,
    Trash,
    Alert,
}

/// Icons are drawn on a 24 × 24 grid, so they are sharp at any size.
pub fn icon(painter: &Painter, center: Pos2, size: f32, which: Icon, color: Color32) {
    let scale = size / 24.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * scale;
    let stroke = Stroke::new((1.8 * scale).max(1.2), color);
    let path = |points: &[(f32, f32)]| {
        painter.add(Shape::line(points.iter().map(|&(x, y)| at(x, y)).collect(), stroke));
    };
    let closed = |points: &[(f32, f32)]| {
        painter.add(Shape::closed_line(points.iter().map(|&(x, y)| at(x, y)).collect(), stroke));
    };
    let circle = |x: f32, y: f32, radius: f32| {
        painter.circle_stroke(at(x, y), radius * scale, stroke);
    };
    match which {
        Icon::Gear => {
            circle(12.0, 12.0, 3.0);
            circle(12.0, 12.0, 7.0);
            for step in 0..8 {
                let (sin, cos) = (step as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                path(&[(12.0 + cos * 7.0, 12.0 + sin * 7.0), (12.0 + cos * 9.6, 12.0 + sin * 9.6)]);
            }
        }
        Icon::Help => {
            circle(12.0, 12.0, 9.0);
            path(&[
                (9.5, 9.6),
                (9.9, 8.2),
                (11.0, 7.2),
                (12.4, 7.1),
                (13.7, 7.8),
                (14.4, 9.1),
                (14.2, 10.5),
                (13.1, 11.7),
                (12.2, 12.6),
                (12.0, 13.8),
            ]);
            painter.circle_filled(at(12.0, 17.0), 1.2 * scale, color);
        }
        Icon::Plus => {
            path(&[(12.0, 5.0), (12.0, 19.0)]);
            path(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Down => path(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        Icon::Left => path(&[(15.0, 6.0), (9.0, 12.0), (15.0, 18.0)]),
        Icon::Right => path(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]),
        Icon::Share => {
            path(&[(12.0, 15.0), (12.0, 3.5)]);
            path(&[(7.5, 8.0), (12.0, 3.5), (16.5, 8.0)]);
            path(&[(5.0, 12.0), (5.0, 20.0), (19.0, 20.0), (19.0, 12.0)]);
        }
        Icon::Minimize => path(&[(4.0, 12.0), (20.0, 12.0)]),
        Icon::Maximize => closed(&[(5.0, 5.0), (19.0, 5.0), (19.0, 19.0), (5.0, 19.0)]),
        Icon::Close => {
            path(&[(5.0, 5.0), (19.0, 19.0)]);
            path(&[(19.0, 5.0), (5.0, 19.0)]);
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(vec![at(7.0, 4.5), at(20.0, 12.0), at(7.0, 19.5)], color, Stroke::NONE));
        }
        Icon::Search => {
            circle(10.5, 10.5, 6.5);
            path(&[(15.3, 15.3), (20.5, 20.5)]);
        }
        Icon::Check => path(&[(5.0, 12.5), (10.0, 17.0), (19.0, 7.0)]),
        Icon::Folder => closed(&[(3.0, 18.0), (3.0, 6.0), (9.0, 6.0), (11.0, 8.0), (21.0, 8.0), (21.0, 18.0)]),
        Icon::Copy => {
            closed(&[(8.0, 8.0), (20.0, 8.0), (20.0, 20.0), (8.0, 20.0)]);
            path(&[(16.0, 8.0), (16.0, 4.0), (4.0, 4.0), (4.0, 16.0), (8.0, 16.0)]);
        }
        Icon::Wrench => closed(&[
            (16.0, 3.5),
            (13.3, 5.0),
            (12.2, 7.6),
            (12.8, 11.2),
            (4.0, 20.0),
            (6.0, 22.0),
            (14.8, 13.2),
            (18.0, 13.4),
            (20.3, 11.4),
            (20.5, 8.0),
            (17.5, 10.0),
            (15.0, 7.5),
        ]),
        Icon::Alert => {
            closed(&[(12.0, 3.0), (22.0, 20.5), (2.0, 20.5)]);
            path(&[(12.0, 9.0), (12.0, 14.5)]);
            path(&[(12.0, 16.8), (12.0, 18.2)]);
        }
        Icon::Trash => {
            path(&[(4.0, 7.0), (20.0, 7.0)]);
            path(&[(6.0, 7.0), (7.0, 20.0), (17.0, 20.0), (18.0, 7.0)]);
            path(&[(9.0, 7.0), (9.0, 4.0), (15.0, 4.0), (15.0, 7.0)]);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// The one thing to do on the screen.
    Primary,
    /// Everything else that can be done.
    Plain,
    /// Something that takes away.
    Danger,
}

pub struct Button<'a> {
    label: &'a str,
    icon: Option<Icon>,
    look: Look,
    enabled: bool,
    id: Option<Id>,
}

impl<'a> Button<'a> {
    pub fn new(label: &'a str, look: Look) -> Self {
        Self { label, icon: None, look, enabled: true, id: None }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// For a button that moves or repeats on the screen; the others are told apart by place.
    pub fn id(mut self, id: &'static str) -> Self {
        self.id = Some(Id::unique(("button", id)));
        self
    }

    fn font(&self) -> FontId {
        if self.look == Look::Primary { theme::bold(17.0) } else { theme::semibold(14.5) }
    }

    /// How wide the button wants to be.
    pub fn width(&self, painter: &Painter) -> f32 {
        text_width(painter, self.label, self.font()) + if self.icon.is_some() { 56.0 } else { 32.0 }
    }

    pub fn show(self, ui: &Ui, rect: Rect, accent: &Accent) -> bool {
        self.response(ui, rect, accent).clicked()
    }

    pub fn response(self, ui: &Ui, rect: Rect, accent: &Accent) -> Response {
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let id = self.id.unwrap_or_else(|| ui.scope_id().with(("button", self.label, rect.min.x as i32, rect.min.y as i32)));
        let response = ui.interact(rect, id, sense);
        describe(&response, Role::Button, self.enabled, self.label);
        let (mut face, mut edge, mut color) = match self.look {
            Look::Primary => (accent.base, accent.edge, accent.ink),
            Look::Plain => (theme::key(), theme::key_edge(), theme::TEXT),
            Look::Danger => (Color32::from_rgb(0x5A, 0x2A, 0x26), Color32::from_rgb(0x33, 0x16, 0x14), Color32::from_rgb(0xFF, 0xD3, 0xCC)),
        };
        if !self.enabled {
            (face, edge) = (theme::divider(), theme::hover());
            color = theme::faint();
        }
        let depth = if self.look == Look::Primary { 5.0 } else { 3.0 };
        let lit = motion::hover(&response);
        let face = key(ui.painter(), rect, depth, motion::press(&response), face.lerp_to_gamma(Color32::WHITE, 0.14 * lit), edge);
        focus_ring(ui, &response, rect, 1, accent);
        let width = text_width(ui.painter(), self.label, self.font());
        let mut x = face.center().x - width / 2.0;
        if let Some(which) = self.icon {
            let size = if self.look == Look::Primary { 18.0 } else { 17.0 };
            let gap = if self.label.is_empty() { 0.0 } else { size + 8.0 };
            x -= gap / 2.0;
            icon(ui.painter(), pos2(if gap == 0.0 { face.center().x } else { x + size / 2.0 }, face.center().y), size, which, color);
            x += gap;
        }
        line(ui.painter(), pos2(x, face.center().y), Align2::LEFT_CENTER, self.label, self.font(), color, rect.width());
        response
    }
}

/// A key: a face standing `depth` above its side, going down with `press`. Returns the face.
fn key(painter: &Painter, rect: Rect, depth: f32, press: f32, face: Color32, edge: Color32) -> Rect {
    let down = depth * press;
    block(painter, Rect::from_min_max(rect.min + vec2(0.0, down), rect.max), 1, edge);
    let top = Rect::from_min_max(rect.min + vec2(0.0, down), rect.max - vec2(0.0, depth - down));
    block(painter, top, 1, face);
    // The light comes from above, as on every block.
    let light = area(top.left() + STEP, top.top(), top.width() - 2.0 * STEP, 2.0);
    block(painter, light, 0, face.lerp_to_gamma(Color32::WHITE, 0.2));
    top
}

/// A square button with only an icon; `label` is read aloud and shown on hover.
pub fn icon_button(ui: &Ui, rect: Rect, which: Icon, size: f32, label: &str, accent: &Accent) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(("icon", label, rect.min.x as i32, rect.min.y as i32)), Sense::click());
    describe(&response, Role::Button, true, label);
    let lit = motion::hover(&response);
    if lit > 0.0 {
        block(ui.painter(), rect, 1, theme::hover().gamma_multiply(lit));
    }
    focus_ring(ui, &response, rect, 1, accent);
    let at = rect.center() + vec2(0.0, motion::press(&response) * 2.0);
    icon(ui.painter(), at, size, which, theme::faint().lerp_to_gamma(theme::TEXT, lit));
    let clicked = response.clicked();
    response.on_hover_text(label);
    clicked
}

/// A row of tabs starting at `at`, with a bar that slides under the chosen one. Returns the
/// one clicked.
pub fn tabs(ui: &Ui, at: Pos2, labels: &[&str], selected: usize, accent: &Accent) -> Option<usize> {
    let mut x = at.x;
    let mut clicked = None;
    for (index, label) in labels.iter().enumerate() {
        let on = index == selected;
        let width = text_width(ui.painter(), label, theme::semibold(16.0));
        let rect = area(x, at.y, width + 24.0, 44.0);
        let response = ui.interact(rect, ui.scope_id().with(("tab", label)), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, *label));
        focus_ring(ui, &response, rect, 1, accent);
        let lit = motion::toggle(ui.ctx(), response.id.with("lit"), on || response.hovered(), 0.12);
        let color = theme::soft().lerp_to_gamma(theme::TEXT, lit);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, theme::semibold(16.0), color);
        if on {
            let id = ui.scope_id().with(("tab-bar", labels[0], labels.len()));
            let left = motion::follow(ui.ctx(), id.with("x"), x + 12.0, 0.22);
            let width = motion::follow(ui.ctx(), id.with("width"), width, 0.22);
            block(ui.painter(), area(left, rect.bottom() - 6.0, width, 3.0), 0, accent.base);
        }
        if response.clicked() {
            clicked = Some(index);
        }
        x += width + 28.0;
    }
    clicked
}

fn segment_width(painter: &Painter, label: &str) -> f32 {
    text_width(painter, label, theme::semibold(14.0)) + 28.0
}

pub fn segments_width(painter: &Painter, labels: &[impl AsRef<str>]) -> f32 {
    labels.iter().map(|label| segment_width(painter, label.as_ref())).sum::<f32>() + 8.0
}

/// Options of which exactly one is on, side by side. They stretch to fill `width` when it is
/// more than they need. Returns the one clicked.
pub fn segments(ui: &Ui, at: Pos2, width: f32, labels: &[impl AsRef<str>], selected: usize, accent: &Accent) -> Option<usize> {
    let natural = segments_width(ui.painter(), labels);
    let extra = ((width - natural) / labels.len() as f32).max(0.0);
    let id = ui.scope_id().with(("segments", labels[0].as_ref(), labels.len()));
    block(ui.painter(), area(at.x, at.y, natural + extra * labels.len() as f32, 44.0), 1, theme::sunken());
    let mut x = at.x + 4.0;
    let rects: Vec<_> = labels
        .iter()
        .map(|label| {
            let rect = area(x, at.y + 4.0, segment_width(ui.painter(), label.as_ref()) + extra, 36.0);
            x = rect.right();
            rect
        })
        .collect();
    if let Some(rect) = rects.get(selected) {
        let left = motion::follow(ui.ctx(), id.with("x"), rect.left(), 0.2);
        let width = motion::follow(ui.ctx(), id.with("width"), rect.width(), 0.2);
        block(ui.painter(), area(left, rect.top(), width, rect.height()), 1, accent.soft);
    }
    let mut clicked = None;
    for (index, (label, rect)) in labels.iter().zip(rects).enumerate() {
        let on = index == selected;
        let response = ui.interact(rect, id.with(index), Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, label.as_ref()));
        focus_ring(ui, &response, rect, 1, accent);
        let lit = motion::toggle(ui.ctx(), response.id.with("lit"), on, 0.15);
        let color = theme::soft().lerp_to_gamma(theme::TEXT, motion::hover(&response)).lerp_to_gamma(accent.light, lit);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, label.as_ref(), theme::semibold(14.0), color);
        if response.clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

/// One option among others, as wide as `rect`, with an optional detail on the right.
pub fn choice(ui: &Ui, rect: Rect, name: &str, detail: &str, on: bool, enabled: bool, accent: &Accent) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, ui.scope_id().with(("choice", name)), sense);
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, on, name));
    let lit = motion::toggle(ui.ctx(), response.id.with("on"), on, 0.16);
    let ground = if enabled { theme::sunken() } else { theme::panel() };
    let fill = ground.lerp_to_gamma(theme::hover(), motion::hover(&response)).lerp_to_gamma(accent.soft, lit);
    block(ui.painter(), rect, 1, fill);
    if lit > 0.0 {
        block_outline(ui.painter(), rect, 1, 2.0, accent.base.gamma_multiply(lit));
    }
    focus_ring(ui, &response, rect, 1, accent);
    let color = if enabled { theme::TEXT } else { theme::faint() };
    if detail.is_empty() {
        line(ui.painter(), rect.center(), Align2::CENTER_CENTER, name, theme::semibold(14.5), color, rect.width() - 12.0);
    } else {
        let name = ui.painter().text(rect.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, name, theme::semibold(14.5), color);
        if text_width(ui.painter(), detail, theme::body(12.5)) <= rect.right() - name.right() - 22.0 {
            let color = if enabled { theme::soft() } else { theme::faint() };
            ui.painter().text(rect.right_center() - vec2(14.0, 0.0), Align2::RIGHT_CENTER, detail, theme::body(12.5), color);
        }
    }
    response.clicked()
}

/// A switch, like a lever on its base. Returns whether it was clicked.
pub fn switch(ui: &Ui, center: Pos2, on: bool, label: &str, accent: &Accent) -> bool {
    let rect = Rect::from_center_size(center, vec2(46.0, 24.0));
    let response = ui.interact(rect.expand2(vec2(0.0, 10.0)), ui.scope_id().with(("switch", label)), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Switch, true, on, label));
    let t = motion::toggle(ui.ctx(), response.id.with("on"), on, 0.16);
    let lit = motion::hover(&response);
    block(ui.painter(), rect, 1, theme::divider().lerp_to_gamma(accent.edge, t));
    focus_ring(ui, &response, rect, 1, accent);
    let knob = area(rect.left() + 3.0 + 22.0 * t, rect.top() + 3.0, 18.0, 18.0);
    let color = theme::faint().lerp_to_gamma(accent.light, t).lerp_to_gamma(Color32::WHITE, 0.2 * lit);
    block(ui.painter(), knob, 0, color);
    block(ui.painter(), area(knob.left(), knob.bottom() - 3.0, 18.0, 3.0), 0, color.lerp_to_gamma(Color32::BLACK, 0.28));
    response.clicked()
}

#[derive(Clone, Copy, Default)]
pub struct Field<'a> {
    pub label: &'a str,
    pub hint: &'a str,
    /// Drawn before the text.
    pub icon: Option<Icon>,
    /// Hides what is typed.
    pub password: bool,
    pub wrong: bool,
}

/// A text field with its own frame.
pub fn field(ui: &mut Ui, rect: Rect, text: &mut String, options: Field, accent: &Accent) -> Response {
    let Field { label, hint, icon: before, password, wrong } = options;
    let id = Id::unique(("field", label));
    let focused = motion::toggle(ui.ctx(), id.with("focus"), ui.memory(|memory| memory.has_focus(id)), 0.12);
    block(ui.painter(), rect, 1, theme::sunken());
    let border = if wrong { theme::RED } else { theme::divider().lerp_to_gamma(accent.base, focused) };
    block_outline(ui.painter(), rect, 1, 1.0 + focused, border);
    let mut inside = rect.shrink2(vec2(14.0, 6.0));
    if let Some(which) = before {
        icon(ui.painter(), pos2(rect.left() + 23.0, rect.center().y), 18.0, which, theme::faint());
        inside.set_left(rect.left() + 42.0);
    }
    let edit = TextEdit::singleline(text)
        .id(id)
        .font(theme::semibold(15.5))
        .text_color(theme::TEXT)
        .hint_text(eframe::egui::RichText::new(hint).font(theme::body(15.0)).color(theme::faint()))
        .password(password)
        .frame(eframe::egui::Frame::NONE)
        .align(Align2::LEFT_CENTER);
    let response = ui.put(inside, edit);
    describe(&response, if password { Role::PasswordInput } else { Role::TextInput }, true, label);
    response
}

/// Progress as the game shows experience: a bar in eighteen pieces. Without a fraction, a
/// light walks along it. `id` keeps the filling smooth between one report and the next.
pub fn experience(ui: &Ui, id: Id, rect: Rect, fraction: Option<f32>, accent: &Accent) {
    const PIECES: usize = 18;
    block(ui.painter(), rect, 0, theme::sunken());
    let inside = rect.shrink(2.0);
    let width = (inside.width() - 2.0 * (PIECES as f32 - 1.0)) / PIECES as f32;
    let (filled, light) = match fraction {
        Some(fraction) => (motion::follow(ui.ctx(), id, fraction.clamp(0.0, 1.0), 0.45) * PIECES as f32, None),
        None => (0.0, Some(motion::cycle(ui.ctx(), 1.6) * (PIECES as f32 + 8.0) - 4.0)),
    };
    for index in 0..PIECES {
        let piece = area(inside.left() + index as f32 * (width + 2.0), inside.top(), width, inside.height());
        block(ui.painter(), piece, 0, theme::divider());
        if let Some(light) = light {
            let near = (1.0 - (index as f32 - light).abs() / 4.0).max(0.0);
            block(ui.painter(), piece, 0, accent.base.gamma_multiply(near));
        } else {
            let part = (filled - index as f32).clamp(0.0, 1.0);
            if part > 0.0 {
                block(ui.painter(), area(piece.left(), piece.top(), piece.width() * part, piece.height()), 0, accent.base);
                block(ui.painter(), area(piece.left(), piece.top(), piece.width() * part, 2.0), 0, accent.light);
            }
        }
    }
}

/// A player's face. Without the real skin, the colors come from the name, so each friend
/// is always the same.
pub fn face(painter: &Painter, rect: Rect, name: &str) {
    const HAIR: [u32; 5] = [0x3B2417, 0xD9A520, 0x7A3B1E, 0x20222B, 0xB5482F];
    const SKIN: [u32; 4] = [0xC68E6A, 0xA9744F, 0xE3B48F, 0x7C5238];
    const EYES: [u32; 4] = [0x4B3FA8, 0x2F6B4F, 0x3A6FB0, 0x5B3A22];
    let color = |value: u32| Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8);
    let mut seed = name.bytes().fold(0usize, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.to_ascii_lowercase().into()));
    if name.is_empty() || name == "Steve" {
        seed = 0;
    }
    let (hair, skin, eyes) = (color(HAIR[seed % 5]), color(SKIN[seed / 5 % 4]), color(EYES[seed / 20 % 4]));
    let unit = rect.width() / 8.0;
    let paint = |x: f32, y: f32, w: f32, h: f32, fill: Color32| {
        block(painter, area(rect.left() + x * unit, rect.top() + y * unit, w * unit, h * unit), 0, fill);
    };
    paint(0.0, 0.0, 8.0, 8.0, skin);
    paint(0.0, 0.0, 8.0, 2.0, hair);
    paint(0.0, 2.0, 1.0, 1.0, hair);
    paint(7.0, 2.0, 1.0, 1.0, hair);
    paint(1.0, 4.0, 1.0, 1.0, Color32::WHITE);
    paint(6.0, 4.0, 1.0, 1.0, Color32::WHITE);
    paint(2.0, 4.0, 1.0, 1.0, eyes);
    paint(5.0, 4.0, 1.0, 1.0, eyes);
    paint(3.0, 5.0, 2.0, 1.0, Color32::from_black_alpha(46));
    paint(2.0, 6.0, 4.0, 1.0, Color32::from_black_alpha(82));
}

/// The grass block that stands for Minecraft.
pub fn grass_block(painter: &Painter, rect: Rect) {
    let scale = rect.width() / 60.0;
    let shape = |points: &[(f32, f32)], color: u32| {
        let points = points.iter().map(|&(x, y)| rect.min + vec2(x, y) * scale).collect();
        painter.add(Shape::convex_polygon(points, Color32::from_rgb((color >> 16) as u8, (color >> 8) as u8, color as u8), Stroke::NONE));
    };
    block(painter, rect, 2, Color32::from_rgb(0x2B, 0x41, 0x20));
    shape(&[(11.0, 21.0), (30.0, 31.0), (30.0, 51.0), (11.0, 41.0)], 0x7C5A3B);
    shape(&[(49.0, 21.0), (49.0, 41.0), (30.0, 51.0), (30.0, 31.0)], 0x5C4129);
    for (index, drop) in [7.0, 10.0, 6.0, 9.0, 6.0].into_iter().enumerate() {
        let (x0, x1) = (index as f32 * 3.8, (index as f32 + 1.0) * 3.8);
        let slope = 10.0 / 19.0;
        shape(
            &[
                (11.0 + x0, 21.0 + x0 * slope),
                (11.0 + x1, 21.0 + x1 * slope),
                (11.0 + x1, 21.0 + x1 * slope + drop),
                (11.0 + x0, 21.0 + x0 * slope + drop),
            ],
            0x5E9A3A,
        );
        shape(
            &[
                (49.0 - x0, 21.0 + x0 * slope),
                (49.0 - x0, 21.0 + x0 * slope + drop),
                (49.0 - x1, 21.0 + x1 * slope + drop),
                (49.0 - x1, 21.0 + x1 * slope),
            ],
            0x48792C,
        );
    }
    shape(&[(30.0, 11.0), (49.0, 21.0), (30.0, 31.0), (11.0, 21.0)], 0x7DBB4C);
}
