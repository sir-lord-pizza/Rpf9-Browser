#![allow(dead_code)]

mod animdict;
mod audiosettings;
mod awc;
mod bink;
mod clip;
mod faceshape;
mod find;
mod framefilter;
mod freespace;
mod fxdb;
mod graph;
mod heightmap;
mod jointlimit;
mod matcher;
mod menu;
mod meta;
mod model;
mod motion;
mod movenet;
mod particles;
mod psin;
mod pso;
mod raytrace;
mod rbf;
mod rig;
mod sound;
mod surfacemask;
mod tables;
mod texttable;
mod texture;
mod ttpf;
mod view;
mod xma;
mod ytd;
mod zasd;

use anyhow::{Context, Result};
use rpfscript::{decompile, script};
use serde_json::{json, Value};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use vicerpf_core::exe::Exe;
use vicerpf_core::hash;
use vicerpf_core::names::Names;
use vicerpf_core::rpf::{Archive, Entry, Source};

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
extern "C" {
    fn js_read(file: u32, off: f64, len: u32, dst: *mut u8) -> u32;
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn js_read(_file: u32, _off: f64, _len: u32, _dst: *mut u8) -> u32 {
    0
}

const XBOX_EXTS: &[&str] = &["rpf", "zmf", "zdr", "zft", "zdd", "ztd", "zbn", "zbd", "zpd", "zbs", "zsd", "zmt", "zsc", "zcs", "zdatb", "zbdr", "zbdd", "zbft", "zvert"];

fn read(file: u32, off: u64, len: usize) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    let n = unsafe { js_read(file, off as f64, len as u32, buf.as_mut_ptr()) } as usize;
    anyhow::ensure!(n == len, "file {file}: {n} of {len} bytes at 0x{off:x}");
    Ok(buf)
}

struct JsFile(u32);

impl Source for JsFile {
    fn read_at(&self, off: u64, len: usize) -> Result<Vec<u8>> {
        read(self.0, off, len)
    }
}

// Rust demands Send + Sync on Source, the worker is single threaded
unsafe impl Send for JsFile {}
unsafe impl Sync for JsFile {}

struct State {
    exe: Option<Exe>,
    plain: Exe,
    names: Names,
    archives: Vec<Option<Archive>>,
    stores: Vec<Option<ttpf::Store>>,
    videos: Vec<Option<bink::Video>>,
    textures: Option<((u32, u32), Vec<texture::Texture>)>,
    exe_strings: HashMap<u32, String>,
    hash_names: HashMap<u32, String>,
    listed: HashMap<u32, String>,
    /// The 64-bit hash of every name above with its place there, made when it is needed.
    by_hash64: OnceCell<Vec<(u64, u32)>>,
    wanted: script::Wanted,
    native_names: HashMap<u32, String>,
    texts: HashMap<u32, String>,
    out: Vec<u8>,
}

impl Default for State {
    fn default() -> State {
        State { exe: None, plain: Exe::with_exts(XBOX_EXTS), names: Names::default(), archives: Vec::new(), stores: Vec::new(), videos: Vec::new(), textures: None, exe_strings: HashMap::new(), hash_names: HashMap::new(), listed: HashMap::new(), by_hash64: OnceCell::new(), wanted: Default::default(), native_names: HashMap::new(), texts: HashMap::new(), out: Vec::new() }
    }
}

impl State {
    fn exe(&self) -> &Exe {
        self.exe.as_ref().unwrap_or(&self.plain)
    }
    fn name32(&self, h: u32) -> Option<&String> {
        [&self.exe_strings, &self.hash_names, &self.listed].into_iter().find_map(|m| m.get(&h))
    }
    fn name64(&self, h: u64) -> Option<String> {
        let maps = [&self.exe_strings, &self.hash_names, &self.listed];
        let all = self.by_hash64.get_or_init(|| {
            let mut all: Vec<_> = maps.iter().flat_map(|m| m.iter()).map(|(k, n)| (hash::name64(n), *k)).collect();
            all.sort_unstable();
            all.dedup_by_key(|x| x.0);
            all
        });
        let listed = all.binary_search_by_key(&h, |x| x.0).ok().and_then(|i| maps.iter().filter_map(|m| m.get(&all[i].1)).find(|n| hash::name64(n) == h));
        listed.cloned().or_else(|| self.names.get(h).map(str::to_string))
    }
    fn archive(&self, h: u32) -> Result<&Archive> {
        self.archives.get(h as usize).and_then(Option::as_ref).context("this archive is closed")
    }
    fn store(&self, h: u32) -> Result<&ttpf::Store> {
        self.stores.get(h as usize).and_then(Option::as_ref).context("this texture store is closed")
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn finish(r: Result<Vec<u8>>) -> u32 {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        match r {
            Ok(v) => {
                s.out = v;
                0
            }
            Err(e) => {
                s.out = format!("{e:#}").into_bytes();
                1
            }
        }
    })
}

fn finish_json(r: Result<Value>) -> u32 {
    finish(r.and_then(|v| Ok(serde_json::to_vec(&v)?)))
}

fn with<T>(f: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

unsafe fn slice<'a>(p: *const u8, len: u32) -> &'a [u8] {
    if len == 0 {
        return &[];
    }
    std::slice::from_raw_parts(p, len as usize)
}

#[no_mangle]
pub extern "C" fn alloc(len: u32) -> *mut u8 {
    let mut v = vec![0u8; len.max(1) as usize];
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `p` must come from `alloc(len)`.
#[no_mangle]
pub unsafe extern "C" fn dealloc(p: *mut u8, len: u32) {
    drop(Vec::from_raw_parts(p, len.max(1) as usize, len.max(1) as usize));
}

#[no_mangle]
pub extern "C" fn out_ptr() -> *const u8 {
    STATE.with(|s| s.borrow().out.as_ptr())
}

#[no_mangle]
pub extern "C" fn out_len() -> u32 {
    STATE.with(|s| s.borrow().out.len() as u32)
}

#[no_mangle]
pub extern "C" fn out_free() {
    STATE.with(|s| s.borrow_mut().out = Vec::new());
}

fn keys_info(exe: &Exe) -> Value {
    json!({ "platform": exe.platform.name, "ivs": exe.known_ivs() })
}

#[no_mangle]
pub extern "C" fn load_exe(file: u32, size: f64) -> u32 {
    finish_json(with(|s| {
        let exe = Exe::load_with(&|off, len| read(file, off, len)).context("reading the game executable")?;
        let info = keys_info(&exe);
        s.exe = Some(exe);
        s.by_hash64.take();
        s.exe_strings = meta::exe_strings(&|off, len| read(file, off, len), size as u64);
        Ok(info)
    }))
}

/// The executable's strings that can name fields, one a line, for the page to keep beside the key file.
#[no_mangle]
pub extern "C" fn field_names_export() -> u32 {
    finish(with(|s| Ok(meta::join(&s.exe_strings))))
}

/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn field_names_import(p: *const u8, len: u32) -> u32 {
    let text = String::from_utf8_lossy(slice(p, len)).into_owned();
    finish_json(with(|s| {
        s.by_hash64.take();
        s.exe_strings = meta::split(&text);
        Ok(json!({ "fieldNames": s.exe_strings.len() }))
    }))
}

/// Entry `i` of archive `h` as XML: PSO resources, PSIN and RBF0 files.
#[no_mangle]
pub extern "C" fn meta_xml(h: u32, i: u32) -> u32 {
    finish(with(|s| {
        let a = s.archive(h)?;
        let e = a.entries.get(i as usize).context("no such entry")?;
        let d = a.read(s.exe(), e)?;
        let lookup = |k: u32| s.name32(k).cloned();
        Ok(meta::to_xml_local(&d, e.virt, &psin::Dict(&lookup, &|h| s.name64(h)), &[&a.label, &display_name(s, e)])?.into_bytes())
    }))
}

fn view_of(s: &State, platform: &'static vicerpf_core::platform::Platform, d: &[u8], name: &str, virt: u64, label: &str) -> Result<Vec<u8>> {
    let lookup = |k: u32| s.name32(k).cloned();
    let names64 = |h: u64| s.name64(h);
    let dict = psin::Dict(&lookup, &names64);
    let all = || s.names.all().map(str::to_string).collect::<Vec<_>>();
    let c = view::Ctx { platform, dict: &dict, all_names: &all, context: vec![label.to_string(), name.to_string()] };
    Ok(view::pack(view::parts(&c, d, name, virt)?))
}

/// Entry `i` of archive `h` as what it reads as: text (JSON, XML, a script listing), pictures or sounds.
#[no_mangle]
pub extern "C" fn view_entry(h: u32, i: u32) -> u32 {
    finish(with(|s| {
        let a = s.archive(h)?;
        let e = a.entries.get(i as usize).context("no such entry")?;
        let d = a.read(s.exe(), e)?;
        view_of(s, a.platform, &d, &display_name(s, e), e.virt, &a.label)
    }))
}

/// # Safety
/// `p` must point to `len` readable bytes, `name` to `name_len`.
#[no_mangle]
pub unsafe extern "C" fn view_bytes(p: *const u8, len: u32, name: *const u8, name_len: u32) -> u32 {
    let d = slice(p, len).to_vec();
    let name = String::from_utf8_lossy(slice(name, name_len)).into_owned();
    finish(with(|s| view_of(s, s.exe().platform, &d, &name, 0, "")))
}

/// Raw bytes (a loose file) as XML.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn bytes_xml(p: *const u8, len: u32) -> u32 {
    let d = slice(p, len).to_vec();
    finish(with(|s| {
        let lookup = |k: u32| s.name32(k).cloned();
        Ok(meta::to_xml(&d, 0, &psin::Dict(&lookup, &|h| s.name64(h)))?.into_bytes())
    }))
}

#[no_mangle]
pub extern "C" fn key_export() -> u32 {
    finish(with(|s| Ok(s.exe.as_ref().context("no keys loaded")?.to_keyfile())))
}

/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn key_import(p: *const u8, len: u32) -> u32 {
    let b = slice(p, len);
    finish_json(with(|s| {
        let exe = Exe::from_keyfile(b)?;
        let info = keys_info(&exe);
        s.exe = Some(exe);
        Ok(info)
    }))
}

#[no_mangle]
pub extern "C" fn key_info() -> u32 {
    finish_json(with(|s| Ok(s.exe.as_ref().map_or(Value::Null, keys_info))))
}

/// One name a line. A tab ends the name (the public list's second column), `#` starts a comment line.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn load_names(p: *const u8, len: u32, append: u32) -> u32 {
    let text = String::from_utf8_lossy(slice(p, len)).into_owned();
    finish_json(with(|s| {
        if append == 0 {
            s.names = Names::default();
        }
        for l in text.lines() {
            let n = l.split('\t').next().unwrap_or("").trim();
            if !n.is_empty() && !n.starts_with('#') {
                s.names.add(n);
            }
        }
        Ok(json!({ "names": s.names.len() }))
    }))
}

#[no_mangle]
pub extern "C" fn names_reset() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.names = Names::default();
        s.hash_names = HashMap::new();
        s.listed = HashMap::new();
        s.by_hash64.take();
    })
}

/// A name list of `format` (0 paths, 1 words, 2 hash table, 3 hash JSON), added to what is loaded.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn load_name_source(p: *const u8, len: u32, format: u32) -> u32 {
    let text = String::from_utf8_lossy(slice(p, len)).into_owned();
    finish_json(with(|s| {
        s.by_hash64.take();
        let State { names, hash_names, .. } = s;
        let (files, hashes) = meta::load_source(&text, meta::Format::of(format), names, hash_names)?;
        Ok(json!({ "files": files, "hashes": hashes }))
    }))
}

/// Ends a run of `load_name_source`: the joaat names of the parts of the file names.
#[no_mangle]
pub extern "C" fn names_finish() -> u32 {
    finish_json(with(|s| {
        s.by_hash64.take();
        s.listed = meta::listed(&s.names);
        Ok(json!({ "names": s.names.len(), "hashes": s.hash_names.len() + s.listed.len() }))
    }))
}

fn learn_chunklist(s: &mut State, h: u32) {
    let Ok(a) = s.archive(h) else { return };
    let Some(e) = a.entries.iter().find(|e| s.names.get(e.name).is_some_and(|n| n.ends_with("chunklist.txt"))) else { return };
    let Ok(d) = a.read(s.exe(), e) else { return };
    let text = String::from_utf8_lossy(&d).into_owned();
    meta::chunklist_names(&text, |n| {
        s.names.add(n);
    });
}

fn entry_name(s: &State, e: &Entry) -> (Option<String>, Option<String>) {
    let ext = e.ty.and_then(|t| s.exe().ext(t).map(str::to_string).or_else(|| Some(format!("type{t}"))));
    (s.names.get(e.name).map(str::to_string), ext)
}

fn display_name(s: &State, e: &Entry) -> String {
    let (name, ext) = entry_name(s, e);
    let base = name.unwrap_or_else(|| format!("{:016x}", e.name));
    match ext {
        Some(x) => format!("{base}.{x}"),
        None => base,
    }
}

fn archive_info(h: usize, a: &Archive) -> Value {
    let hd = &a.header;
    json!({
        "h": h,
        "label": a.label,
        "id": format!("{:016x}", hd.id()),
        "entries": a.entries.len(),
        "crypt": hd.crypt(),
        "encrypted": hd.crypt() != 0,
        "platform": a.platform.name,
        "columns": a.columns.len(),
        "tocSize": hd.toc_size(),
        "tocEnd": hd.toc_end(),
        "signed": a.toc_chunks.iter().any(|c| c.0 == 6),
        "size": a.len,
        "base": a.base,
    })
}

fn push_archive(s: &mut State, a: Archive) -> Value {
    s.archives.push(Some(a));
    let h = s.archives.len() - 1;
    archive_info(h, s.archives[h].as_ref().unwrap())
}

/// # Safety
/// `label` must point to `label_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn open_archive(file: u32, size: f64, label: *const u8, label_len: u32) -> u32 {
    let label = String::from_utf8_lossy(slice(label, label_len)).into_owned();
    finish_json(with(|s| {
        let a = Archive::open_source(s.exe(), Arc::new(JsFile(file)), Path::new(""), 0, size as u64, label.clone()).map_err(|e| {
            if s.exe.is_none() {
                e.context("this archive is encrypted: load the game executable or a key file first")
            } else {
                e
            }
        })?;
        Ok(push_archive(s, a))
    }))
}

#[no_mangle]
pub extern "C" fn open_nested(h: u32, i: u32) -> u32 {
    finish_json(with(|s| {
        let a = s.archive(h)?;
        let e = a.entries.get(i as usize).context("no such entry")?;
        let inner = a.nested(s.exe(), e, &display_name(s, e))?;
        Ok(push_archive(s, inner))
    }))
}

#[no_mangle]
pub extern "C" fn close_archive(h: u32) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(slot) = s.archives.get_mut(h as usize) {
            *slot = None;
        }
        if s.textures.as_ref().is_some_and(|t| t.0 .0 == h) {
            s.textures = None;
        }
    })
}

fn codec_name(e: &Entry) -> &'static str {
    if e.chunks.is_empty() {
        return if e.size > e.stored { "deflate" } else { "none" };
    }
    let zlib = e.chunks.iter().any(|c| c.codec == 3);
    let other = e.chunks.iter().any(|c| c.codec != 3);
    match (zlib, other) {
        (true, false) => "zlib",
        (true, true) => "mixed",
        _ => "stored",
    }
}

/// Entries as rows of [index, name or null, name64 hex, joaat or null, type or null, ext or null, offset, stored,
/// size, virt, chunk count, chunk format, codec, encrypted, nested archive].
#[no_mangle]
pub extern "C" fn list(h: u32) -> u32 {
    finish_json(with(|s| {
        learn_chunklist(s, h);
        let a = s.archive(h)?;
        let rows: Vec<Value> = a
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let (name, ext) = entry_name(s, e);
                let nested = e.ty == Some(0) && a.is_archive(e);
                json!([i, name, format!("{:016x}", e.name), e.hash32, e.ty, ext, e.offset, e.stored, e.size, e.virt, e.chunks.len(), e.chunk_fmt, codec_name(e), e.cipher.is_some(), nested])
            })
            .collect();
        Ok(json!({ "info": archive_info(h as usize, a), "rows": rows }))
    }))
}

#[no_mangle]
pub extern "C" fn read_entry(h: u32, i: u32) -> u32 {
    finish(with(|s| {
        let a = s.archive(h)?;
        a.read(s.exe(), a.entries.get(i as usize).context("no such entry")?)
    }))
}

/// Looks in entry `i` for a text and for hashes of `size` bytes each. The answer is the size of the entry, 1 when the text is
/// in it and the place of a hash plus 1 (u32 each, or 0), and then the entry itself when the text was found.
///
/// # Safety
/// `text` must point to `text_len` readable bytes, `hashes` to `hashes_len`.
#[no_mangle]
pub unsafe extern "C" fn find_in_entry(h: u32, i: u32, text: *const u8, text_len: u32, any_case: u32, hashes: *const u8, hashes_len: u32, size: u32) -> u32 {
    let (want, hashes) = (slice(text, text_len), slice(hashes, hashes_len));
    finish(with(|s| {
        let a = s.archive(h)?;
        let d = a.read(s.exe(), a.entries.get(i as usize).context("no such entry")?)?;
        let is_text = find::text(&d, want, any_case != 0);
        let at = find::hash(&d, hashes, size as usize).map_or(0, |p| p as u32 + 1);
        let mut out: Vec<u8> = [d.len() as u32, is_text as u32, at].iter().flat_map(|v| v.to_le_bytes()).collect();
        if is_text {
            out.extend_from_slice(&d);
        }
        Ok(out)
    }))
}

/// What `find_in_script` looks for. `query` is JSON: { hashes, hashes64 (as texts), natives, text, exact }, and `table` has a line with
/// the address (hex), a tab and the name for each native.
///
/// # Safety
/// `query` must point to `query_len` readable bytes, `table` to `table_len`.
#[no_mangle]
pub unsafe extern "C" fn script_query(query: *const u8, query_len: u32, table: *const u8, table_len: u32) -> u32 {
    let (query, table) = (slice(query, query_len), String::from_utf8_lossy(slice(table, table_len)));
    finish_json(with(|s| {
        let q: Value = serde_json::from_slice(query)?;
        let numbers = |k: &str| q[k].as_array().into_iter().flatten().filter_map(|v| v.as_u64().map(|v| v as u32)).collect::<Vec<_>>();
        s.wanted = script::Wanted {
            hashes: numbers("hashes"),
            hashes64: q["hashes64"].as_array().into_iter().flatten().filter_map(|v| v.as_str()?.parse().ok()).collect(),
            natives: numbers("natives").into_iter().collect(),
            text: q["text"].as_str().unwrap_or_default().to_string(),
            exact: q["exact"].as_bool().unwrap_or(false),
        };
        s.native_names = table.lines().filter_map(|l| l.split_once('\t')).filter_map(|(a, n)| Some((u32::from_str_radix(a, 16).ok()?, n.to_string()))).collect();
        Ok(json!(s.native_names.len()))
    }))
}

/// Where the script of entry `i` has what `script_query` asked for.
#[no_mangle]
pub extern "C" fn find_in_script(h: u32, i: u32, most: u32) -> u32 {
    finish_json(with(|s| {
        let a = s.archive(h)?;
        let d = a.read(s.exe(), a.entries.get(i as usize).context("no such entry")?)?;
        let (found, more) = script::find(&d, &s.wanted, &s.native_names, most as usize)?;
        let found: Vec<Value> = found.into_iter().map(|f| json!({ "at": f.at, "kind": f.kind, "what": f.what, "does": f.does })).collect();
        Ok(json!({ "size": d.len(), "found": found, "more": more }))
    }))
}

/// Remembers every text of the text tables in archive `h`, and says how many there are.
#[no_mangle]
pub extern "C" fn load_texts(h: u32) -> u32 {
    finish_json(with(|s| {
        let a = s.archive(h)?;
        let mut all = Vec::new();
        for e in &a.entries {
            // a table that does not read should not take the others away
            let Ok(d) = a.read(s.exe(), e) else { continue };
            if texttable::is_table(&d) {
                all.extend(texttable::entries(&d).ok().flatten().unwrap_or_default());
            }
        }
        s.texts.extend(all);
        Ok(json!(s.texts.len()))
    }))
}

/// The texts for the hashes in a JSON list, as a JSON object of hash to text.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn texts_of(p: *const u8, len: u32) -> u32 {
    let list = slice(p, len);
    finish_json(with(|s| {
        let list: Vec<u32> = serde_json::from_slice(list)?;
        Ok(list.into_iter().filter_map(|h| Some((h.to_string(), json!(s.texts.get(&h)?)))).collect::<serde_json::Map<_, _>>().into())
    }))
}

fn add_video(s: &mut State, bytes: Vec<u8>) -> Result<Value> {
    let (v, mut info) = bink::Video::open(bytes)?;
    let slot = s.videos.iter().position(Option::is_none).unwrap_or(s.videos.len());
    if slot == s.videos.len() {
        s.videos.push(None);
    }
    s.videos[slot] = Some(v);
    info["id"] = json!(slot);
    Ok(info)
}

fn video(s: &mut State, id: u32) -> Result<&mut bink::Video> {
    s.videos.get_mut(id as usize).and_then(Option::as_mut).context("this video is closed")
}

#[no_mangle]
pub extern "C" fn bink_open(h: u32, i: u32) -> u32 {
    finish_json(with(|s| {
        let a = s.archive(h)?;
        let d = a.read(s.exe(), a.entries.get(i as usize).context("no such entry")?)?;
        add_video(s, d)
    }))
}

/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn bink_open_bytes(p: *const u8, len: u32) -> u32 {
    let d = slice(p, len).to_vec();
    finish_json(with(|s| add_video(s, d)))
}

#[no_mangle]
pub extern "C" fn bink_frame_yuv(id: u32, n: u32, limited: u32) -> u32 {
    finish(with(|s| video(s, id)?.frame_yuv(n as usize, limited != 0)))
}

#[no_mangle]
pub extern "C" fn bink_audio(id: u32, track: u32) -> u32 {
    finish(with(|s| video(s, id)?.audio_wav(track as usize)))
}

#[no_mangle]
pub extern "C" fn bink_close(id: u32) {
    STATE.with(|s| {
        if let Some(slot) = s.borrow_mut().videos.get_mut(id as usize) {
            *slot = None;
        }
    })
}

#[no_mangle]
pub extern "C" fn read_raw(h: u32, i: u32) -> u32 {
    finish(with(|s| {
        let a = s.archive(h)?;
        a.read_raw(a.entries.get(i as usize).context("no such entry")?)
    }))
}

#[no_mangle]
pub extern "C" fn verify(h: u32) -> u32 {
    finish_json(with(|s| {
        let a = s.archive(h)?;
        let (bad, notes) = vicerpf_core::verify::archive(s.exe(), &s.names, a, None);
        Ok(json!({ "ok": bad.is_empty(), "problems": bad, "notes": notes }))
    }))
}

fn texture_json(t: &texture::Texture) -> Value {
    json!({
        "name": t.name,
        "width": t.width,
        "height": t.height,
        "depth": t.depth,
        "kind": t.kind,
        "levels": t.levels,
        "dxgi": t.format.dxgi,
        "format": texture::dxgi_name(t.format.dxgi),
        "tileMode": t.tile_mode,
        "bytes": t.data.len(),
    })
}

fn dictionary_of(s: &mut State, h: u32, i: u32) -> Result<()> {
    if s.textures.as_ref().is_some_and(|t| t.0 == (h, i)) {
        return Ok(());
    }
    let a = s.archive(h)?;
    let e = a.entries.get(i as usize).context("no such entry")?;
    anyhow::ensure!(e.virt > 0, "not a resource");
    let d = a.read(s.exe(), e)?;
    let list = texture::dictionary(a.platform, &d, e.virt as usize)?;
    s.textures = Some(((h, i), list));
    Ok(())
}

fn dictionary_texture(s: &mut State, h: u32, i: u32, t: u32) -> Result<&texture::Texture> {
    dictionary_of(s, h, i)?;
    s.textures.as_ref().unwrap().1.get(t as usize).context("no such texture")
}

#[no_mangle]
pub extern "C" fn texture_list(h: u32, i: u32) -> u32 {
    finish_json(with(|s| {
        dictionary_of(s, h, i)?;
        Ok(Value::Array(s.textures.as_ref().unwrap().1.iter().map(texture_json).collect()))
    }))
}

/// Level `level` of slice `slice` as 8 bit RGBA: u32 width, u32 height, u32 0, then the pixels. HDR formats come as a
/// tone mapped PNG of level 0 instead: u32 width, u32 height, u32 1, then the PNG.
fn rgba(t: &texture::Texture, slices: &[Vec<Vec<u8>>], slice: u32, level: u32) -> Result<Vec<u8>> {
    let head = |w: u32, h: u32, png: u32| [w.to_le_bytes(), h.to_le_bytes(), png.to_le_bytes()].concat();
    let levels = slices.get(slice as usize).context("no such layer")?;
    if texture::is_hdr(t.format.dxgi) {
        let png = texture::hdr_png(t, &levels[0], 0.0)?;
        return Ok([head(t.width, t.height, 1), png].concat());
    }
    let level = (level as usize).min(levels.len() - 1);
    let (w, h) = ((t.width >> level).max(1), (t.height >> level).max(1));
    let px = rgba8(texture::decode(t.format.dxgi, w, h, &levels[level])?);
    Ok([head(w, h, 0), px].concat())
}

fn rgba8(img: texture::Image) -> Vec<u8> {
    match img.kind {
        texture::Px::Rgba8 => img.px,
        texture::Px::Rgba16 => img.px.chunks_exact(2).map(|b| b[1]).collect(),
        texture::Px::Grey16 => img.px.chunks_exact(2).flat_map(|b| [b[1], b[1], b[1], 255]).collect(),
    }
}

fn dds(t: &texture::Texture) -> Result<Vec<u8>> {
    let slices = texture::slices(t)?;
    Ok(if slices.len() == 1 { texture::dds(t, &slices[0]) } else { texture::dds_slices(t, &slices) })
}

#[no_mangle]
pub extern "C" fn texture_rgba(h: u32, i: u32, t: u32, slice: u32, level: u32) -> u32 {
    finish(with(|s| {
        let tex = dictionary_texture(s, h, i, t)?;
        rgba(tex, &texture::slices(tex)?, slice, level)
    }))
}

#[no_mangle]
pub extern "C" fn texture_dds(h: u32, i: u32, t: u32) -> u32 {
    finish(with(|s| dds(dictionary_texture(s, h, i, t)?)))
}

/// The game's placeholder for a part with no texture of its own: a grey and white checkerboard.
fn checker_png() -> Option<Vec<u8>> {
    const SIZE: u32 = 64;
    let px: Vec<u8> = (0..SIZE * SIZE)
        .flat_map(|i| {
            let on = ((i % SIZE) / 8 + (i / SIZE) / 8) % 2 == 0;
            if on { [235, 235, 235, 255] } else { [120, 120, 120, 255] }
        })
        .collect();
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, SIZE, SIZE);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().ok()?.write_image_data(&px).ok()?;
    Some(out)
}

/// A drawable, fragment, drawable dictionary or vertex set as glTF binary. Textures come from the open texture stores.
#[no_mangle]
pub extern "C" fn model_glb(h: u32, i: u32) -> u32 {
    finish(with(|s| {
        let a = s.archive(h)?;
        let e = a.entries.get(i as usize).context("no such entry")?;
        anyhow::ensure!(e.virt > 0, "this file is not a resource, so it holds no model");
        let d = a.read(s.exe(), e)?;
        let name = display_name(s, e);
        let mut ds = if name.ends_with(&a.platform.ext("vert")) { model::vertex_sets(&d, e.virt as usize)? } else { model::drawables(&d, e.virt as usize)? };
        anyhow::ensure!(!ds.is_empty(), "this file holds no model that can be read");
        for b in ds.iter_mut().flat_map(|d| &mut d.bones).filter(|b| b.name.is_empty()) {
            b.name = s.exe_strings.get(&b.hash).or_else(|| s.hash_names.get(&b.hash)).cloned().unwrap_or_default();
        }
        let stores: Vec<&ttpf::Store> = s.stores.iter().flatten().collect();
        let checker = vicerpf_core::hash::name64("givemechecker");
        let mut cache: HashMap<u64, Option<Vec<u8>>> = HashMap::new();
        let mut tex = |hash: u64| -> Option<Vec<u8>> {
            cache
                .entry(hash)
                .or_insert_with(|| {
                    stores
                        .iter()
                        .find_map(|st| st.textures.iter().find(|t| t.hash == hash).and_then(|t| st.png(t).ok()))
                        .or_else(|| (hash == checker).then(checker_png).flatten())
                })
                .clone()
        };
        let glb = model::glb(&name, &ds, &mut tex)?;
        let mut wanted: Vec<u64> = ds.iter().flat_map(|d| d.diffuse.iter().chain(&d.bump)).flatten().copied().collect();
        wanted.sort_unstable();
        wanted.dedup();
        let textures: Vec<Value> = wanted
            .iter()
            .map(|h| {
                let found = cache.get(h).is_some_and(Option::is_some);
                let in_store = stores.iter().any(|st| st.textures.iter().any(|t| t.hash == *h));
                let placeholder = *h == checker && !in_store;
                json!({ "hash": format!("{h:016x}"), "name": s.names.get(*h), "found": found && !placeholder, "inStore": in_store, "placeholder": placeholder })
            })
            .collect();
        let head = serde_json::to_vec(&json!({ "textures": textures, "stores": stores.len() }))?;
        Ok([(head.len() as u32).to_le_bytes().to_vec(), head, glb].concat())
    }))
}

#[no_mangle]
pub extern "C" fn ttpf_open(file: u32, size: f64) -> u32 {
    finish_json(with(|s| {
        let st = ttpf::Store::open(Arc::new(JsFile(file)), size as u64)?;
        let count = st.textures.len();
        s.stores.push(Some(st));
        Ok(json!({ "h": s.stores.len() - 1, "textures": count }))
    }))
}

#[no_mangle]
pub extern "C" fn ttpf_close(h: u32) {
    STATE.with(|s| {
        if let Some(slot) = s.borrow_mut().stores.get_mut(h as usize) {
            *slot = None;
        }
    })
}

#[no_mangle]
pub extern "C" fn ttpf_list(h: u32) -> u32 {
    finish_json(with(|s| {
        let st = s.store(h)?;
        let rows: Vec<Value> = st
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| {
                json!({
                    "i": i,
                    "hash": format!("{:016x}", t.hash),
                    "name": s.names.get(t.hash),
                    "width": t.width,
                    "height": t.height,
                    "levels": t.mips,
                    "dxgi": t.dxgi,
                    "format": texture::dxgi_name(t.dxgi),
                    "arraySize": t.array_size,
                    "tileMode": t.tile_mode,
                    "cube": t.is_cube(),
                    "volume": ttpf::is_volume(t),
                })
            })
            .collect();
        Ok(Value::Array(rows))
    }))
}

#[no_mangle]
pub extern "C" fn ttpf_rgba(h: u32, t: u32, slice: u32, level: u32) -> u32 {
    finish(with(|s| {
        let st = s.store(h)?;
        let tex = st.textures.get(t as usize).context("no such texture")?;
        if tex.array_size > 1 {
            let (whole, slices) = st.array_slices(tex)?;
            return rgba(&whole, &slices, slice, level);
        }
        let one = st.texture(tex)?.0;
        rgba(&one, &texture::slices(&one)?, slice, level)
    }))
}

#[no_mangle]
pub extern "C" fn ttpf_dds(h: u32, t: u32) -> u32 {
    finish(with(|s| {
        let st = s.store(h)?;
        let tex = st.textures.get(t as usize).context("no such texture")?;
        if tex.array_size > 1 {
            let (whole, slices) = st.array_slices(tex)?;
            return Ok(texture::dds_slices(&whole, &slices));
        }
        dds(&st.texture(tex)?.0)
    }))
}

/// The script programs being read, then all of them as one package. A worker holds one package for as long as it runs,
/// so the bytes are never freed.
#[derive(Default)]
struct Scripts {
    entries: Vec<(String, Vec<u8>)>,
    package: Option<decompile::Package<'static>>,
}

thread_local! {
    static SCRIPTS: RefCell<Scripts> = RefCell::new(Scripts::default());
}

fn add_script(name: String, d: Result<Vec<u8>>) -> Result<Value> {
    // an entry that does not read keeps its place, the page counts on it
    let (bytes, r) = match d {
        Ok(d) => (d, Ok(Value::Null)),
        Err(e) => (Vec::new(), Err(e)),
    };
    SCRIPTS.with(|s| s.borrow_mut().entries.push((name, bytes)));
    r
}

fn package<T>(f: impl FnOnce(&mut decompile::Package<'static>) -> Result<T>) -> Result<T> {
    SCRIPTS.with(|s| f(s.borrow_mut().package.as_mut().context("the scripts are not read yet")?))
}

/// Entry `i` of archive `h` as the next program of the package.
///
/// # Safety
/// `name` must point to `name_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn script_add(h: u32, i: u32, name: *const u8, name_len: u32) -> u32 {
    let name = String::from_utf8_lossy(slice(name, name_len)).into_owned();
    let d = with(|s| {
        let a = s.archive(h)?;
        a.read(s.exe(), a.entries.get(i as usize).context("no such entry")?)
    });
    finish_json(add_script(name, d))
}

/// Raw bytes (a loose file) as the next program of the package.
///
/// # Safety
/// `p` must point to `len` readable bytes, `name` to `name_len`.
#[no_mangle]
pub unsafe extern "C" fn script_add_bytes(p: *const u8, len: u32, name: *const u8, name_len: u32) -> u32 {
    let d = slice(p, len).to_vec();
    let name = String::from_utf8_lossy(slice(name, name_len)).into_owned();
    finish_json(add_script(name, Ok(d)))
}

/// Ends a run of `script_add`: works out what the programs need from each other.
#[no_mangle]
pub extern "C" fn script_finish() -> u32 {
    let entries: &'static [(String, Vec<u8>)] = SCRIPTS.with(|s| std::mem::take(&mut s.borrow_mut().entries)).leak();
    let pk = decompile::Package::new(entries);
    let info = json!({ "programs": pk.programs(), "called": pk.called() });
    SCRIPTS.with(|s| s.borrow_mut().package = Some(pk));
    finish_json(Ok(info))
}

/// Names natives with a table of ViceHook or OpenRage, where the tables before have no name. Says how that went: used,
/// invalid, or other (another build's table).
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn script_natives(p: *const u8, len: u32) -> u32 {
    let table = script::natives(slice(p, len));
    finish_json(package(|pk| {
        Ok(json!(match table {
            Err(_) => "invalid",
            Ok(t) => if pk.add_natives(t) { "used" } else { "other" },
        }))
    }))
}

/// Names types and methods with a list of OpenRage, and says how many names it took.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn script_names(p: *const u8, len: u32) -> u32 {
    let list = String::from_utf8_lossy(slice(p, len));
    finish_json(package(|pk| Ok(json!(pk.add_names(&list)))))
}

/// The name of each script in the text of the others, in the order they were added.
#[no_mangle]
pub extern "C" fn script_shown() -> u32 {
    finish_json(package(|pk| Ok(json!(pk.shown_names()))))
}

/// Hashes for the page: 32-bit ones as numbers, and 64-bit ones as texts, because a number in JSON is not that exact.
fn hash_list(c: decompile::Constants) -> Value {
    c.short.into_iter().map(Value::from).chain(c.long.into_iter().map(|h| format!("0x{h:016X}").into())).collect()
}

fn hash64(text: &str) -> Option<u64> {
    text.strip_prefix("0x").filter(|h| h.len() == 16).and_then(|h| u64::from_str_radix(h, 16).ok())
}

/// The numbers in a script that can be a hash, without the package.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn constants_of(p: *const u8, len: u32) -> u32 {
    finish_json(decompile::constants_of(slice(p, len)).map(hash_list))
}

#[no_mangle]
pub extern "C" fn script_constants(i: u32) -> u32 {
    finish_json(package(|pk| Ok(hash_list(pk.constants(i as usize)?))))
}

/// Program `i` of the package as C-like text. `names` is a JSON object of constant to name, `texts` one of constant to text.
///
/// # Safety
/// `names` must point to `len` readable bytes, `texts` to `texts_len`.
#[no_mangle]
pub unsafe extern "C" fn script_text(i: u32, names: *const u8, len: u32, texts: *const u8, texts_len: u32) -> u32 {
    let (names, texts) = (slice(names, len), slice(texts, texts_len));
    finish(package(|pk| {
        let read = |d: &[u8]| if d.is_empty() { Ok(HashMap::new()) } else { serde_json::from_slice::<HashMap<String, String>>(d) };
        let short = |all: &HashMap<String, String>| all.iter().filter_map(|(h, n)| Some((h.parse().ok()?, n.clone()))).collect();
        let names = read(names)?;
        let murmur64 = names.iter().filter_map(|(h, n)| Some((hash64(h)?, n.clone()))).collect();
        pk.set_consts(decompile::Consts { joaat: short(&names), murmur64, labels: short(&read(texts)?) });
        Ok(pk.program(i as usize, None)?.into_bytes())
    }))
}

/// Names for the hashes in a JSON list as `hash_list` makes it, as a JSON object of hash to name.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn hash_names(p: *const u8, len: u32) -> u32 {
    let list = slice(p, len);
    finish_json(with(|s| {
        let list: Vec<Value> = serde_json::from_slice(list)?;
        let name = |h: u32| [&s.exe_strings, &s.hash_names, &s.listed].into_iter().filter_map(|m| m.get(&h)).find(|n| decompile::names_constant(h, n));
        let named = |h: &Value| match h {
            Value::String(t) => Some((t.clone(), s.name64(hash64(t)?).filter(|n| decompile::is_name(n))?.into())),
            h => u32::try_from(h.as_u64()?).ok().and_then(|h| Some((h.to_string(), name(h)?.clone().into()))),
        };
        Ok(list.iter().filter_map(named).collect::<serde_json::Map<_, _>>().into())
    }))
}
