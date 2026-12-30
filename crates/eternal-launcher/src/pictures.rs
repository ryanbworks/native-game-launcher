//! Opens pictures in the background and keeps the ones in use, so that long lists of captures
//! neither freeze the window nor fill the memory.

use crate::app::Load;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use eternal_core::captures;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    File(PathBuf),
    /// A picture of the group's gallery.
    Photo(String),
}

/// A picture and whether it is the whole one or a small copy for lists.
pub type Wanted = (Origin, bool);
type Opened = (Wanted, Result<ColorImage, String>);

const SMALL: (u32, u32) = (560, 316);
const WHOLE: (u32, u32) = (2560, 1440);
/// Past these, the ones not seen for longer leave.
const KEPT_SMALL: usize = 120;
const KEPT_WHOLE: usize = 3;

#[derive(Default)]
struct Queue {
    /// The last one asked is the first one served: it is what is on the screen now.
    wanted: Vec<Wanted>,
    closed: bool,
}

struct Kept {
    seen: u64,
    picture: Load<TextureHandle>,
}

pub struct Pictures {
    ctx: Context,
    kept: HashMap<Wanted, Kept>,
    queue: Arc<(Mutex<Queue>, Condvar)>,
    done: (Sender<Opened>, Receiver<Opened>),
    started: bool,
    clock: u64,
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.queue.0.lock().unwrap().closed = true;
        self.queue.1.notify_all();
    }
}

fn open((origin, whole): &Wanted) -> eternal_core::Result<ColorImage> {
    let (width, height) = if *whole { WHOLE } else { SMALL };
    let picture = match origin {
        Origin::File(file) => captures::open(file, width, height)?,
        Origin::Photo(id) => captures::decode(&captures::photo(id, *whole)?, width, height)?,
    };
    Ok(ColorImage::from_rgb([picture.width() as usize, picture.height() as usize], picture.as_raw()))
}

impl Pictures {
    pub fn new(ctx: &Context) -> Self {
        Self { ctx: ctx.clone(), kept: HashMap::new(), queue: Arc::default(), done: channel(), started: false, clock: 0 }
    }

    /// Receives what was opened since the last frame. Called once in each.
    pub fn update(&mut self) {
        self.clock += 1;
        for (wanted, result) in self.done.1.try_iter() {
            let Some(kept) = self.kept.get_mut(&wanted) else { continue };
            kept.picture = match result {
                Ok(image) => Load::Ready(self.ctx.load_texture(format!("{wanted:?}"), image, TextureOptions::LINEAR)),
                Err(error) => Load::Failed(error),
            };
        }
        for (whole, limit) in [(false, KEPT_SMALL), (true, KEPT_WHOLE)] {
            let count = self.kept.keys().filter(|wanted| wanted.1 == whole).count();
            if count > limit {
                let mut old: Vec<_> =
                    self.kept.iter().filter(|(wanted, _)| wanted.1 == whole).map(|(w, kept)| (kept.seen, w.clone())).collect();
                old.sort_by_key(|(seen, _)| *seen);
                for (seen, wanted) in old.into_iter().take(count - limit) {
                    // Whatever was drawn in the last frame stays, or it would be opened again.
                    if seen + 1 < self.clock {
                        self.kept.remove(&wanted);
                    }
                }
            }
        }
    }

    /// How many are open, for the tests.
    #[cfg(test)]
    pub fn ready(&self) -> usize {
        self.kept.values().filter(|kept| kept.picture.ready().is_some()).count()
    }

    /// Forgets a picture that no longer exists.
    pub fn forget(&mut self, origin: &Origin) {
        self.kept.retain(|(other, _), _| other != origin);
    }

    /// The picture, asked for now if nobody had.
    pub fn get(&mut self, wanted: Wanted) -> &Load<TextureHandle> {
        if !self.kept.contains_key(&wanted) {
            self.start();
            self.queue.0.lock().unwrap().wanted.push(wanted.clone());
            self.queue.1.notify_one();
        }
        let kept = self.kept.entry(wanted).or_insert(Kept { seen: 0, picture: Load::Waiting });
        kept.seen = self.clock;
        &kept.picture
    }

    fn start(&mut self) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        for _ in 0..3 {
            let (queue, done, ctx) = (self.queue.clone(), self.done.0.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                loop {
                    let wanted = {
                        let mut queue =
                            queue.1.wait_while(queue.0.lock().unwrap(), |queue| queue.wanted.is_empty() && !queue.closed).unwrap();
                        if queue.closed {
                            return;
                        }
                        queue.wanted.pop()
                    };
                    let Some(wanted) = wanted else { continue };
                    let result = open(&wanted).map_err(|error| {
                        eternal_core::log::warn!(target: "arquivos", "{wanted:?} não abriu: {error:#}");
                        format!("{error:#}")
                    });
                    if done.send((wanted, result)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
    }
}
