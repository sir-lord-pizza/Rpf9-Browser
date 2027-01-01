//! A game folder on disk: what is in it, and everything that can be done with it. Nothing here draws, so the app and other
//! programs can use it. Every function may be called from many threads at the same time.
mod extract;
mod game;
mod names;
mod natives;
mod scripts;
mod search;
pub mod sound;

pub use extract::{Extract, What};
pub use game::{ArchiveId, Entry, FileId, Game, Item, Kind, Place, TextureInfo};
pub use names::{ListKind, NameList, Names, NAME_LISTS, data_dir, describe};
pub use rpfcore;
pub use scripts::{Code, Lists, Scripts};
pub use search::{Hit, Query, search};

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// How far some long work is, and a way to stop it.
#[derive(Default)]
pub struct Progress {
    stopped: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    step: std::sync::Mutex<String>,
}

impl Progress {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub fn say(&self, step: impl Into<String>) {
        *self.step.lock().unwrap() = step.into();
    }

    pub fn step(&self) -> String {
        self.step.lock().unwrap().clone()
    }

    pub fn add_done(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }
}

/// Turns a crash on a broken file into an error.
pub fn guard<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|why| {
        let text = why.downcast_ref::<String>().map(String::as_str).or_else(|| why.downcast_ref::<&str>().copied());
        Err(anyhow::anyhow!("the reader crashed on this file: {}", text.unwrap_or("no reason was given")))
    })
}
