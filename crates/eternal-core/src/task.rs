//! A long job the interface follows from another thread.

use anyhow::{Result, bail};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub label: String,
    /// 0.0 to 1.0, or nothing when the length is unknown.
    pub fraction: Option<f32>,
}

#[derive(Debug, Default)]
pub struct Task {
    cancelled: AtomicBool,
    progress: Mutex<Progress>,
    /// When the current stage began.
    since: Mutex<Option<Instant>>,
}

pub const CANCELLED: &str = "Cancelado. O que já baixou fica guardado.";

impl Task {
    pub fn cancel(&self) {
        let stage = self.progress().label;
        if !stage.is_empty() {
            log::info!(target: "preparo", "Cancelado em: {stage}");
        }
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    /// Ends the job here when the player asked to stop.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            bail!(CANCELLED);
        }
        Ok(())
    }
    pub fn stage(&self, label: impl Into<String>) {
        let new = Progress { label: label.into(), fraction: None };
        let old = std::mem::replace(&mut *self.progress.lock().unwrap(), new.clone());
        let since = self.since.lock().unwrap().replace(Instant::now());
        if let Some(since) = since.filter(|_| old.label != new.label) {
            log::debug!(target: "preparo", "Terminou em {} ms: {}", since.elapsed().as_millis(), old.label);
        }
        if old.label != new.label {
            log::info!(target: "preparo", "{}", new.label);
        }
    }
    pub fn advance(&self, done: u64, total: u64) {
        self.progress.lock().unwrap().fraction = (total > 0).then(|| (done as f64 / total as f64).min(1.0) as f32);
    }
    pub fn progress(&self) -> Progress {
        self.progress.lock().unwrap().clone()
    }
}
