use crate::scripts::Lists;
use crate::{ArchiveId, FileId, Game, Item, Progress, Scripts, guard};
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Every file as it is.
    Files,
    /// Only sounds, in a form that normal players can play.
    Sounds,
    /// Only scripts, as C#.
    Scripts,
}

#[derive(Debug, Default)]
pub struct Extract {
    pub saved: usize,
    /// What went wrong, with the path in front.
    pub failed: Vec<String>,
}

/// A path that Windows and Linux both accept, and that never leaves the folder.
fn clean(path: &str) -> PathBuf {
    let one = |name: &str| {
        let name: String = name.chars().map(|c| if c.is_control() || "<>:\"\\|?*".contains(c) { '_' } else { c }).collect();
        let name = name.trim_end_matches(['.', ' ']);
        if name.is_empty() { "_".to_owned() } else { name.to_owned() }
    };
    path.split('/').filter(|x| !x.is_empty()).map(one).collect()
}

struct Out<'a> {
    folder: &'a Path,
    saved: AtomicUsize,
    failed: Mutex<Vec<String>>,
}

impl Out<'_> {
    fn save(&self, path: &str, data: &[u8]) -> Result<()> {
        let to = self.folder.join(clean(path));
        std::fs::create_dir_all(to.parent().context("no folder")?)?;
        std::fs::write(&to, data).with_context(|| format!("writing {}", to.display()))?;
        self.saved.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn check(&self, path: &str, result: Result<()>) {
        if let Err(why) = result {
            self.failed.lock().unwrap().push(format!("{path}: {why:#}"));
        }
    }
}

/// Saves `files`, which `Game::walk` gives, in `folder` with all threads.
pub(crate) fn run(game: &Game, files: &[(String, Item)], what: What, folder: &Path, lists: &dyn Fn() -> Arc<Lists>, progress: &Progress) -> Result<Extract> {
    let out = Out { folder, saved: AtomicUsize::new(0), failed: Mutex::default() };
    if what == What::Scripts {
        scripts(game, files, &out, lists, progress)?;
    } else {
        progress.total.store(files.len(), Ordering::Relaxed);
        files.par_iter().for_each(|(path, item)| {
            if progress.is_stopped() {
                return;
            }
            if let Some(file) = &item.file {
                out.check(path, guard(|| if what == What::Files { out.save(&named(path, file), &game.read(file)?) } else { sounds(game, path, file, &out) }));
            }
            progress.add_done();
        });
    }
    Ok(Extract { saved: out.saved.into_inner(), failed: out.failed.into_inner().unwrap() })
}

fn named(path: &str, file: &FileId) -> String {
    if matches!(file, FileId::StoreTexture(..)) { format!("{path}.dds") } else { path.to_owned() }
}

fn sounds(game: &Game, path: &str, file: &FileId, out: &Out) -> Result<()> {
    let data = game.read(file)?;
    if !data.starts_with(b"ADAT") {
        return Ok(());
    }
    let parts = game.engine().view_bytes(&data, path, false)?;
    let stem = path.strip_suffix(".awc").unwrap_or(path);
    for (i, part) in parts.iter().enumerate() {
        let ext = match part.mime {
            "audio/ogg" => "opus",
            "audio/wav" => "wav",
            _ => "xma",
        };
        let to = if parts.len() == 1 { format!("{stem}.{ext}") } else { format!("{stem}/{:03}.{ext}", i + 1) };
        out.save(&to, &part.bytes)?;
    }
    Ok(())
}

fn scripts(game: &Game, files: &[(String, Item)], out: &Out, lists: &dyn Fn() -> Arc<Lists>, progress: &Progress) -> Result<()> {
    // scripts of one archive need each other
    let mut archives: BTreeMap<&ArchiveId, BTreeMap<u32, &str>> = BTreeMap::new();
    for (path, item) in files.iter().filter(|(_, item)| item.is_script()) {
        if let Some(FileId::Entry(id, i)) = &item.file {
            archives.entry(id).or_default().insert(*i, path);
        }
    }
    progress.total.store(archives.values().map(BTreeMap::len).sum(), Ordering::Relaxed);
    if archives.is_empty() {
        return Ok(());
    }
    progress.say("Loading the lists of names");
    let lists = lists();
    for (id, wanted) in archives {
        let scripts = Scripts::open(game, id, lists.clone())?;
        let entries: Vec<u32> = wanted.keys().copied().collect();
        scripts.write_all(game, &entries, progress, &|entry, code| {
            let path = wanted[&entry];
            let to = format!("{}.cs", path.strip_suffix(".zscript").unwrap_or(path));
            out.check(path, code.and_then(|code| out.save(&to, code.text.as_bytes())));
            progress.add_done();
        })?;
    }
    Ok(())
}

impl Game {
    /// Saves `files`, which `walk` gives, in `folder` with all threads. `lists` is only asked for scripts.
    pub fn extract(&self, files: &[(String, Item)], what: What, folder: &Path, lists: &dyn Fn() -> Arc<Lists>, progress: &Progress) -> Result<Extract> {
        run(self, files, what, folder, lists, progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_never_leaves_its_folder() {
        assert_eq!(clean("a/../b:c/d?.txt"), PathBuf::from_iter(["a", "_", "b_c", "d_.txt"]));
        assert_eq!(clean("//x/./y "), PathBuf::from_iter(["x", "_", "y"]));
    }
}
