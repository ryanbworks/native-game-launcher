//! Movement: short, always interruptible and only when something changed.
//!
//! Everything here depends on elapsed time and not on the number of frames, so it looks the
//! same on a 60 Hz and on a 240 Hz screen, and the window only repaints until it settles.

use eframe::egui::{Context, Id, Response};
use std::time::Duration;

fn switch() -> Id {
    Id::unique("less-motion")
}

/// With less motion, things change at once instead of moving.
pub fn set_reduced(ctx: &Context, reduced: bool) {
    ctx.data_mut(|data| data.insert_temp(switch(), reduced));
}

pub fn reduced(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp(switch())).unwrap_or(false)
}

/// A frame after a long rest, or one the system delayed, counts as a normal one: movement
/// continues from where it was instead of jumping ahead.
fn step(ctx: &Context) -> f32 {
    ctx.input(|input| input.stable_dt).min(1.0 / 30.0)
}

/// Goes to `target` fast at first and gently at the end, arriving in about `seconds`. The
/// target can change midway. It starts already there, so nothing moves when a screen opens.
pub fn follow(ctx: &Context, id: Id, target: f32, seconds: f32) -> f32 {
    let current = ctx.data(|data| data.get_temp::<f32>(id)).unwrap_or(target);
    let mut next = current + (target - current) * (1.0 - (-step(ctx) * 4.5 / seconds).exp());
    if (target - next).abs() < 0.001 * target.abs().max(1.0) || reduced(ctx) {
        next = target;
    }
    if next != current || ctx.data(|data| data.get_temp::<f32>(id)).is_none() {
        ctx.data_mut(|data| data.insert_temp(id, next));
    }
    if next != target {
        ctx.request_repaint();
    }
    next
}

/// `follow` between off and on.
pub fn toggle(ctx: &Context, id: Id, on: bool, seconds: f32) -> f32 {
    follow(ctx, id, f32::from(u8::from(on)), seconds)
}

/// How lit something is under the pointer.
pub fn hover(response: &Response) -> f32 {
    toggle(&response.ctx, response.id.with("hover"), response.hovered() && response.enabled(), 0.12)
}

/// How far down something is being pressed.
pub fn press(response: &Response) -> f32 {
    toggle(&response.ctx, response.id.with("press"), response.is_pointer_button_down_on() && response.enabled(), 0.07)
}

/// Something that has just appeared.
#[derive(Clone, Copy, Debug, Default)]
pub struct Entrance {
    since: Option<f64>,
}

impl Entrance {
    pub fn restart(&mut self) {
        self.since = None;
    }

    /// From 0 to 1 in `seconds`, slowing down. The clock starts on the first frame drawn, so
    /// a slow first frame does not swallow the beginning.
    pub fn progress(&mut self, ctx: &Context, seconds: f32) -> f32 {
        if reduced(ctx) {
            self.since.get_or_insert(f64::NEG_INFINITY);
            return 1.0;
        }
        let now = ctx.input(|input| input.time);
        let elapsed = (now - *self.since.get_or_insert(now)) as f32;
        let left = (1.0 - elapsed / seconds).clamp(0.0, 1.0);
        if left > 0.0 {
            ctx.request_repaint();
        }
        1.0 - left.powi(4)
    }
}

/// A slow pulse for work of unknown length: 0 to 1 and again. Thirty frames per second are
/// enough for it.
pub fn cycle(ctx: &Context, seconds: f64) -> f32 {
    if reduced(ctx) {
        return 0.5;
    }
    ctx.request_repaint_after(Duration::from_millis(33));
    (ctx.input(|input| input.time) / seconds).fract() as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::RawInput;

    /// Runs `frames` frames of `rate` per second and returns where the movement ended.
    fn run(rate: f64, seconds: f64, reduce: bool) -> f32 {
        let ctx = Context::default();
        set_reduced(&ctx, reduce);
        let id = Id::unique("test");
        ctx.data_mut(|data| data.insert_temp(id, 0.0f32));
        let mut value = 0.0;
        for frame in 0..(rate * seconds) as u32 {
            let input = RawInput { time: Some(f64::from(frame) / rate), predicted_dt: 1.0 / rate as f32, ..Default::default() };
            ctx.run_ui(input, |ui| value = follow(ui.ctx(), id, 1.0, 0.2)).textures_delta.clear();
        }
        value
    }

    #[test]
    fn the_same_on_every_screen() {
        let (slow, fast) = (run(60.0, 0.1, false), run(240.0, 0.1, false));
        assert!((slow - fast).abs() < 0.03, "{slow} {fast}");
        assert!(slow > 0.8 && slow < 1.0, "{slow}");
        assert_eq!(run(60.0, 0.5, false), 1.0);
    }

    #[test]
    fn less_motion_arrives_at_once() {
        assert_eq!(run(60.0, 0.02, true), 1.0);
    }
}
