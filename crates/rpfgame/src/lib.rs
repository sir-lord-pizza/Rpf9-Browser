//! A game folder on disk: what is in it, and everything that can be done with it. Nothing here draws, so the app and other
//! programs can use it. Every function may be called from many threads at the same time.
mod code;
mod extract;
mod game;
mod modellists;
pub mod mp4;
mod names;
mod natives;
mod scripts;
mod search;
pub mod sound;

pub use code::notes;
pub use extract::{Extract, Target, What};
pub use game::{Again, ArchiveId, ArchiveInfo, Entry, FileId, Game, Item, Kind, Place, StoreTexture, TextureInfo, Walk};
pub use modellists::{GROUPS, Group, Lists as ModelLists, model_lists};
pub use names::{ListKind, NAME_LISTS, NameChoice, NameList, Names, data_dir, describe};
pub use rpfcode::{explain, links};
pub use rpfcore;
pub use scripts::{Code, Lists, Scripts};
pub use search::{Globs, Hit, Match, Query, collect, search};

use anyhow::Context;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// Writes a file under another name first, so that a file with this name is always whole.
pub fn whole(to: &Path, work: impl FnOnce(&Path) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(format!(".{}.part", std::process::id()));
    let part = PathBuf::from(part);
    std::fs::create_dir_all(to.parent().unwrap_or(to))?;
    let result = work(&part).and_then(|()| std::fs::rename(&part, to).with_context(|| format!("writing {}", to.display())));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// How far some long work is, and a way to stop it.
#[derive(Default)]
pub struct Progress {
    stopped: AtomicBool,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    /// How many files could not be read, and how many bytes were.
    pub failed: AtomicUsize,
    pub bytes: AtomicU64,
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

/// The order of a browser.
const SIGNS: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

/// Puts names in the order that people expect: `a2` before `a10`, whatever the case is.
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    // signs go before digits, and digits before letters
    let rank = |c: char| match c {
        _ if c.is_alphabetic() => (3, 0),
        '0'..='9' => (2, 0),
        _ => SIGNS.find(c).map_or((1, 0), |i| (0, i)),
    };
    let (mut x, mut y) = (a, b);
    loop {
        let (Some(c), Some(d)) = (x.chars().next(), y.chars().next()) else { break };
        if c.is_ascii_digit() && d.is_ascii_digit() {
            let split = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
            let ((n, next_x), (m, next_y)) = (x.split_at(split(x)), y.split_at(split(y)));
            let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
            match n.len().cmp(&m.len()).then_with(|| n.cmp(m)) {
                Ordering::Equal => (x, y) = (next_x, next_y),
                other => return other,
            }
            continue;
        }
        match rank(c).cmp(&rank(d)).then_with(|| c.to_lowercase().cmp(d.to_lowercase())) {
            Ordering::Equal => (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]),
            other => return other,
        }
    }
    x.len().cmp(&y.len()).then_with(|| a.cmp(b))
}

/// Turns a crash on a broken file into an error.
pub fn guard<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|why| {
        let text = why.downcast_ref::<String>().map(String::as_str).or_else(|| why.downcast_ref::<&str>().copied());
        Err(anyhow::anyhow!("the reader crashed on this file: {}", text.unwrap_or("no reason was given")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_whole_or_stays_as_it_was() {
        let to = std::env::temp_dir().join(format!("whole{}", std::process::id())).join("a.txt");
        whole(&to, |part| Ok(std::fs::write(part, "one")?)).unwrap();
        let stopped = whole(&to, |part| {
            std::fs::write(part, "tw")?;
            anyhow::bail!("stopped")
        });
        let folder = to.parent().unwrap();
        assert!(stopped.is_err() && std::fs::read(&to).unwrap() == b"one" && std::fs::read_dir(folder).unwrap().count() == 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn signs_are_in_the_order_of_a_browser() {
        let mut names = ["a.x", "ab", "a b", "a-b.x", "a_b.x", "a1", "story000.rpf", "story000_script.rpf", "story000"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["a b", "a_b.x", "a-b.x", "a.x", "a1", "ab", "story000", "story000_script.rpf", "story000.rpf"]);
    }

    #[test]
    fn folders_without_folders_are_known() {
        let game = Game::new();
        game.open(std::path::Path::new(env!("CARGO_MANIFEST_DIR")), Again::Skip).unwrap();
        let place = |path: &str| Place::Folder(path.into());
        assert!(game.leaves(&place("rpfgame")).contains(&place("rpfgame/src")) && game.leaves(&place("")).is_empty());
    }

    #[test]
    fn a_result_knows_its_file_on_the_computer() {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let game = Game::new();
        game.open(here, Again::Skip).unwrap();
        let mut item = game.find("rpfgame/src/lib.rs").unwrap().1.unwrap();
        assert_eq!(game.on_disk(&item), here.join("src").join("lib.rs"));
        item.file = Some(FileId::Entry(ArchiveId { disk: "rpfgame/src/a.rpf".into(), chain: vec![1] }, 2));
        assert_eq!(game.on_disk(&item), here.join("src").join("a.rpf"));
        (item.file, item.place) = (None, Some(Place::Folder("rpfgame/src".into())));
        assert_eq!(game.on_disk(&item), here.join("src"));
    }

    #[test]
    fn names_are_in_the_order_of_the_website() {
        let right = ["_a", "0c9b.dds", "0c230a.dds", "2e943.dds", "02eec.dds", "2f8bb.dds", "9dd.dds", "19a5.dds", "A2", "a10", "b"];
        let mut mixed = right;
        mixed.reverse();
        mixed.sort_by(|a, b| natural(a, b));
        assert_eq!(mixed, right);
    }

    #[test]
    fn a_crash_becomes_an_error() {
        assert!(guard(|| -> anyhow::Result<()> { panic!("broken") }).unwrap_err().to_string().contains("broken"));
    }
}
