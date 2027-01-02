//! Makes lists of models for the page, in small steps, so that the page can show how far it is and stop.
use crate::with;
use anyhow::{Context, Result};
use rpfcode::models::{File, Group, Maker};
use rpfwasm::{finish_json, slice};
use serde_json::{json, Value};
use std::cell::RefCell;

thread_local! {
    static MAKER: RefCell<Option<Maker>> = const { RefCell::new(None) };
}

unsafe fn group(p: *const u8, len: u32) -> Result<Group> {
    std::str::from_utf8(slice(p, len)).ok().and_then(Group::named).context("there is no such list")
}

/// The folders and archives that `models_start` has to know the files of.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn models_folders(p: *const u8, len: u32, with_files: u32) -> u32 {
    finish_json(group(p, len).map(|g| json!(g.folders(with_files != 0))))
}

/// Starts a list. `files` is JSON with the path of each file and the hash of its name.
///
/// # Safety
/// `p` must point to `len` readable bytes, `files` to `files_len`.
#[no_mangle]
pub unsafe extern "C" fn models_start(p: *const u8, len: u32, with_files: u32, files: *const u8, files_len: u32) -> u32 {
    finish_json(group(p, len).and_then(|group| {
        let list: Vec<(String, String)> = serde_json::from_slice(slice(files, files_len))?;
        let files = list.into_iter().map(|(path, hash)| Ok(File { path, hash: u64::from_str_radix(&hash, 16)? })).collect::<Result<_>>()?;
        MAKER.set(Some(Maker::new(group, with_files != 0, files)));
        Ok(Value::Null)
    }))
}

fn maker<T>(work: impl FnOnce(&mut Maker) -> Result<T>) -> Result<T> {
    MAKER.with_borrow_mut(|m| work(m.as_mut().context("no list was started")?))
}

/// The files to read now, or nothing when `models_finish` can make the list.
#[no_mangle]
pub extern "C" fn models_next() -> u32 {
    finish_json(maker(|m| Ok(m.next()?.map_or(Value::Null, |b| json!({ "what": b.what, "files": b.files })))))
}

/// Reads entry `i` of archive `h`, which is the file with number `file`.
#[no_mangle]
pub extern "C" fn models_read(h: u32, i: u32, file: u32) -> u32 {
    finish_json(maker(|m| {
        let parts = with(|s| s.engine.view_entry(h, i, false))?;
        let part = parts.iter().find(|p| p.kind == "text").context("no text")?;
        let found = m.pick(file as usize, &String::from_utf8_lossy(&part.bytes));
        m.give(file as usize, found);
        Ok(Value::Null)
    }))
}

#[no_mangle]
pub extern "C" fn models_finish() -> u32 {
    finish_json(MAKER.take().context("no list was started").and_then(Maker::finish).map(|l| json!({ "models": l.models, "json": l.json, "leftOut": l.left_out })))
}
