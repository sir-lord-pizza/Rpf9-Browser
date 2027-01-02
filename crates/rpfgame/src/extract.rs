use crate::scripts::Lists;
use crate::{ArchiveId, FileId, Game, Globs, Item, Kind, Place, Progress, Scripts, Walk, guard, sound};
use anyhow::{Context, Result, anyhow};
use rayon::prelude::*;
use rpfcore::view::BROKEN;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Every file as it is.
    Files,
    /// Only sound files, as they are.
    SoundFiles,
    /// Only sounds, in a form that normal players can play.
    Sounds,
    /// Only scripts, as C#. `better` takes longer, and `notes` explains words and natives at the top of each file.
    Scripts { better: bool, notes: bool },
}

/// What to save.
#[derive(Clone)]
pub struct Target {
    /// The name of the folder that it gets.
    pub name: String,
    pub label: String,
    /// With the path of each in that folder. A folder or archive stands for everything in it.
    pub items: Vec<(String, Item)>,
    /// Everything in this place, and then `items` does not count.
    pub place: Option<Place>,
    /// Patterns of what to leave out.
    pub skip: String,
}

#[derive(Debug, Default)]
pub struct Extract {
    pub saved: usize,
    /// Scripts that only have the quick version, when the better one was asked for.
    pub quick: usize,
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
    quick: AtomicUsize,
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
    let out = Out { folder, saved: AtomicUsize::new(0), quick: AtomicUsize::new(0), failed: Mutex::default() };
    if let What::Scripts { better, notes } = what {
        scripts(game, files, &out, (better, notes), lists, progress)?;
    } else {
        progress.total.store(files.len(), Ordering::Relaxed);
        files.par_iter().for_each(|(path, item)| {
            if progress.is_stopped() {
                return;
            }
            if let Some(file) = &item.file {
                out.check(path, guard(|| match what {
                    What::Files | What::Scripts { .. } => out.save(path, &game.read(file)?),
                    What::SoundFiles | What::Sounds => sounds(game, path, file, what == What::Sounds, &out),
                }));
            }
            progress.add_done();
        });
    }
    Ok(Extract { saved: out.saved.into_inner(), quick: out.quick.into_inner(), failed: out.failed.into_inner().unwrap() })
}

fn sounds(game: &Game, path: &str, file: &FileId, convert: bool, out: &Out) -> Result<()> {
    let data = game.read(file)?;
    if !data.starts_with(b"ADAT") {
        return Ok(());
    }
    if !convert {
        return out.save(&if path.rsplit('/').next().is_some_and(|n| n.contains('.')) { path.to_owned() } else { format!("{path}.awc") }, &data);
    }
    let (parts, broken): (Vec<_>, Vec<_>) = game.engine().view_bytes(&data, path, false)?.into_iter().partition(|p| p.kind == "audio");
    for line in broken.iter().filter(|p| p.label == BROKEN).flat_map(|p| std::str::from_utf8(&p.bytes)).flat_map(str::lines) {
        out.check(path, Err(anyhow!("{line}")));
    }
    let stem = path.strip_suffix(".awc").unwrap_or(path);
    for (i, part) in parts.iter().enumerate() {
        let ext = sound::ext(part.mime);
        // the hash that the game knows the sound by, which its label has too
        let hash = part.label.split_once('(').and_then(|l| l.1.get(..8)).map_or(String::new(), |h| format!("_{h}"));
        let to = if parts.len() == 1 { format!("{stem}.{ext}") } else { format!("{stem}/{:03}{hash}.{ext}", i + 1) };
        out.save(&to, &part.bytes)?;
    }
    Ok(())
}

fn scripts(game: &Game, files: &[(String, Item)], out: &Out, (better, notes): (bool, bool), lists: &dyn Fn() -> Arc<Lists>, progress: &Progress) -> Result<()> {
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
        scripts.write_all(game, &entries, better, progress, &|entry, code| {
            let path = wanted[&entry];
            let to = format!("{}.cs", path.strip_suffix(".zscript").unwrap_or(path));
            out.check(path, code.and_then(|code| {
                if better && !code.is_better {
                    out.quick.fetch_add(1, Ordering::Relaxed);
                }
                let notes = if notes { rpfcode::notes(&code.text, &lists.names) } else { String::new() };
                out.save(&to, (notes + &code.text).as_bytes())
            }));
            progress.add_done();
        })?;
    }
    Ok(())
}

impl Game {
    /// Every file that belongs to `target`, for `extract`. Without `unpack`, archives in archives stay one file.
    pub fn files_of(&self, target: &Target, unpack: bool, progress: &Progress) -> Vec<(String, Item)> {
        let skip = Globs::new(&target.skip).ok().filter(|g| !g.is_empty());
        let walk = |place: &Place, before: &str| {
            let fits = |path: &str| skip.as_ref().is_some_and(|g| g.fits(&format!("{before}{path}")));
            self.walk(place, Walk { nested: unpack, skip: &fits, stop: &|| progress.is_stopped(), ..Walk::default() })
        };
        if let Some(place) = &target.place {
            return walk(place, "");
        }
        let one = |(path, item): &(String, Item)| match &item.place {
            Some(place) if item.kind != Kind::Archive || unpack || item.entry.is_none() => walk(place, &format!("{path}/")).into_iter().map(|(at, x)| (format!("{path}/{at}"), x)).collect(),
            _ => vec![(path.clone(), item.clone())],
        };
        target.items.iter().flat_map(one).collect()
    }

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
