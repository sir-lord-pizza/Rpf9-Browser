//! Reads the files for the lists of models. What is in the lists is in `rpfcode::models`.
use crate::{Game, Item, Progress, Walk};
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use rpfcode::models::{File, GROUPS, Group, List, Maker};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

pub struct Lists {
    pub models: usize,
    /// The name of each list with its JSON.
    pub files: Vec<(&'static str, String)>,
    pub failed: Vec<String>,
    /// Files that could not be read, and vehicles whose hash can not be known.
    pub skipped: usize,
    pub left_out: usize,
}

fn text(game: &Game, item: &Item) -> Result<String> {
    let id = item.file.as_ref().context("not a file")?;
    let part = crate::guard(|| game.view(id))?.into_iter().find(|p| p.kind == "text").context("no text")?;
    Ok(String::from_utf8_lossy(&part.bytes).into_owned())
}

/// `start` is the game folder that is open, as the start of a path.
fn list(game: &Game, start: &str, group: Group, with_files: bool, progress: &Progress, skipped: &mut BTreeSet<String>) -> Result<List> {
    let step = |what: &str, total: usize| {
        progress.say(what);
        progress.done.store(0, Ordering::Relaxed);
        progress.total.store(total, Ordering::Relaxed);
    };
    let folders = group.folders(with_files);
    step("Looking for files", folders.len());
    let (mut files, mut items) = (Vec::new(), Vec::new());
    for path in folders {
        let (place, _) = game.find(&format!("{start}/{path}")).with_context(|| format!("{path} was not found. Folders are found by their name, so check that the name lists are on."))?;
        for (at, item) in game.walk(&place, Walk { stop: &|| progress.is_stopped(), ..Walk::default() }) {
            if let Some(entry) = &item.entry {
                files.push(File { path: format!("{path}/{at}"), hash: entry.hash });
                items.push(item);
            }
        }
        progress.add_done();
    }
    let mut maker = Maker::new(group, with_files, files);
    while let Some(batch) = maker.next()? {
        step(batch.what, batch.files.len());
        let read = |i: &usize| {
            let found = if progress.is_stopped() { None } else { text(game, &items[*i]).ok().map(|t| maker.pick(*i, &t)) };
            progress.add_done();
            (*i, found)
        };
        let found: Vec<_> = batch.files.par_iter().map(read).collect();
        ensure!(!progress.is_stopped(), "Stopped");
        for (i, found) in found {
            match found {
                Some(found) => maker.give(i, found),
                None => drop(skipped.insert(maker.path(i).to_owned())),
            }
        }
    }
    maker.finish()
}

/// Makes a list for each of `groups`. One that fails does not stop the others.
pub fn model_lists(game: &Game, groups: &[Group], with_files: bool, progress: &Progress) -> Result<Lists> {
    let start = game.game_folders().into_iter().next().context("Open the whole game folder first.")?;
    let mut out = Lists { models: 0, files: Vec::new(), failed: Vec::new(), skipped: 0, left_out: 0 };
    let (mut skipped, mut left_out) = (BTreeSet::new(), BTreeSet::new());
    for (group, id, _, _) in GROUPS.iter().filter(|g| groups.contains(&g.0)) {
        match list(game, &start, *group, with_files, progress, &mut skipped) {
            Ok(list) => {
                out.models += list.models;
                out.files.push((id, list.json));
                left_out.extend(list.left_out);
            }
            Err(_) if progress.is_stopped() => bail!("Stopped"),
            Err(why) => out.failed.push(format!("The list of {id} could not be made: {why:#}")),
        }
    }
    (out.skipped, out.left_out) = (skipped.len(), left_out.len());
    Ok(out)
}
