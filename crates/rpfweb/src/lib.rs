//! The functions that the website calls. All reading is in `rpfcore`.

mod code;
mod menus;

use anyhow::{Context, Result};
use rpfcore::vicerpf::{exe::Exe, rpf::{Archive, Source}};
use rpfcore::{bink, constants, meta, script, texture, ttpf, view, Engine, Pixels};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
extern "C" {
    fn js_read(file: u32, off: f64, len: u32, dst: *mut u8) -> u32;
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn js_read(_file: u32, _off: f64, _len: u32, _dst: *mut u8) -> u32 {
    0
}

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

#[derive(Default)]
struct State {
    engine: Engine,
    videos: Vec<Option<bink::Video>>,
    wanted: script::Wanted,
    native_names: HashMap<u32, String>,
    out: Vec<u8>,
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

fn keys(engine: &Engine) -> Value {
    engine.keys().map_or(Value::Null, keys_info)
}

#[no_mangle]
pub extern "C" fn load_exe(file: u32, size: f64) -> u32 {
    finish_json(with(|s| {
        s.engine.load_exe(&|off, len| read(file, off, len), size as u64)?;
        Ok(keys(&s.engine))
    }))
}

/// The executable's strings that can name fields, one a line, for the page to keep beside the key file.
#[no_mangle]
pub extern "C" fn field_names_export() -> u32 {
    finish(with(|s| Ok(s.engine.field_names())))
}

/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn field_names_import(p: *const u8, len: u32) -> u32 {
    let text = String::from_utf8_lossy(slice(p, len));
    finish_json(with(|s| Ok(json!({ "fieldNames": s.engine.load_field_names(&text) }))))
}

/// Entry `i` of archive `h` as XML: PSO resources, PSIN and RBF0 files.
#[no_mangle]
pub extern "C" fn meta_xml(h: u32, i: u32) -> u32 {
    finish(with(|s| Ok(s.engine.entry_xml(h, i)?.into_bytes())))
}

/// Entry `i` of archive `h` as what it reads as: text (JSON, XML, a script listing), pictures or sounds. With `list_sounds` it only
/// gives a list of the sounds, and `sound_entry` gives one.
#[no_mangle]
pub extern "C" fn view_entry(h: u32, i: u32, list_sounds: u32) -> u32 {
    finish(with(|s| Ok(view::pack(s.engine.view_entry(h, i, list_sounds != 0)?))))
}

#[no_mangle]
pub extern "C" fn sound_entry(h: u32, i: u32, sound: u32) -> u32 {
    finish(with(|s| Ok(view::pack(vec![view::sound(&s.engine.read(h, i)?, sound as usize)?]))))
}

/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn sound_bytes(p: *const u8, len: u32, sound: u32) -> u32 {
    finish(view::sound(slice(p, len), sound as usize).map(|x| view::pack(vec![x])))
}

/// # Safety
/// `p` must point to `len` readable bytes, `name` to `name_len`.
#[no_mangle]
pub unsafe extern "C" fn view_bytes(p: *const u8, len: u32, name: *const u8, name_len: u32, list_sounds: u32) -> u32 {
    let name = String::from_utf8_lossy(slice(name, name_len));
    finish(with(|s| Ok(view::pack(s.engine.view_bytes(slice(p, len), &name, list_sounds != 0)?))))
}

/// Raw bytes (a loose file) as XML.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn bytes_xml(p: *const u8, len: u32) -> u32 {
    finish(with(|s| Ok(s.engine.bytes_xml(slice(p, len))?.into_bytes())))
}

#[no_mangle]
pub extern "C" fn key_export() -> u32 {
    finish(with(|s| s.engine.key_file()))
}

/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn key_import(p: *const u8, len: u32) -> u32 {
    finish_json(with(|s| {
        s.engine.load_key_file(slice(p, len))?;
        Ok(keys(&s.engine))
    }))
}

#[no_mangle]
pub extern "C" fn key_info() -> u32 {
    finish_json(with(|s| Ok(keys(&s.engine))))
}

/// One name a line. A tab ends the name (the public list's second column), `#` starts a comment line.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn load_names(p: *const u8, len: u32, append: u32) -> u32 {
    let text = String::from_utf8_lossy(slice(p, len));
    finish_json(with(|s| Ok(json!({ "names": s.engine.load_names(&text, append != 0) }))))
}

#[no_mangle]
pub extern "C" fn names_reset() {
    STATE.with(|s| s.borrow_mut().engine.reset_names())
}

/// A name list of `format` (0 paths, 1 words, 2 hash table, 3 hash JSON), added to what is loaded.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn load_name_source(p: *const u8, len: u32, format: u32) -> u32 {
    let text = String::from_utf8_lossy(slice(p, len));
    finish_json(with(|s| {
        let (files, hashes) = s.engine.load_name_source(&text, meta::Format::of(format))?;
        Ok(json!({ "files": files, "hashes": hashes }))
    }))
}

/// Ends a run of `load_name_source`: the joaat names of the parts of the file names.
#[no_mangle]
pub extern "C" fn names_finish() -> u32 {
    finish_json(with(|s| {
        let (names, hashes) = s.engine.finish_names();
        Ok(json!({ "names": names, "hashes": hashes }))
    }))
}

fn archive_info(h: u32, a: &Archive) -> Value {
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

/// # Safety
/// `label` must point to `label_len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn open_archive(file: u32, size: f64, label: *const u8, label_len: u32) -> u32 {
    let label = String::from_utf8_lossy(slice(label, label_len)).into_owned();
    finish_json(with(|s| {
        let h = s.engine.open(Arc::new(JsFile(file)), size as u64, label)?;
        Ok(archive_info(h, s.engine.archive(h)?))
    }))
}

#[no_mangle]
pub extern "C" fn open_nested(h: u32, i: u32) -> u32 {
    finish_json(with(|s| {
        let h = s.engine.open_nested(h, i)?;
        Ok(archive_info(h, s.engine.archive(h)?))
    }))
}

#[no_mangle]
pub extern "C" fn close_archive(h: u32) {
    STATE.with(|s| s.borrow_mut().engine.close(h))
}

/// Entries as rows of [index, name or null, name64 hex, joaat or null, type or null, ext or null, offset, stored,
/// size, virt, chunk count, chunk format, codec, encrypted, nested archive].
#[no_mangle]
pub extern "C" fn list(h: u32) -> u32 {
    finish_json(with(|s| {
        s.engine.learn_chunklist(h);
        let a = s.engine.archive(h)?;
        let rows: Vec<Value> = s
            .engine
            .rows(a)
            .enumerate()
            .map(|(i, r)| {
                let e = r.entry;
                json!([i, r.name, format!("{:016x}", e.name), e.hash32, e.ty, r.ext, e.offset, e.stored, e.size, e.virt, e.chunks.len(), e.chunk_fmt, r.codec, e.cipher.is_some(), r.nested])
            })
            .collect();
        Ok(json!({ "info": archive_info(h, a), "rows": rows }))
    }))
}

#[no_mangle]
pub extern "C" fn read_entry(h: u32, i: u32) -> u32 {
    finish(with(|s| s.engine.read(h, i)))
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
        let hit = s.engine.find(h, i, want, any_case != 0, hashes, size as usize)?;
        let at = hit.hash_at.map_or(0, |p| p as u32 + 1);
        let mut out: Vec<u8> = [hit.size as u32, hit.is_text as u32, at].iter().flat_map(|v| v.to_le_bytes()).collect();
        out.extend(hit.data.unwrap_or_default());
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
        let f = s.engine.find_in_script(h, i, &s.wanted, &s.native_names, most as usize)?;
        let found: Vec<Value> = f.found.into_iter().map(|f| json!({ "at": f.at, "kind": f.kind, "what": f.what, "does": f.does })).collect();
        Ok(json!({ "size": f.size, "found": found, "more": f.more }))
    }))
}

/// Remembers every text of the text tables in archive `h`, and says how many there are.
#[no_mangle]
pub extern "C" fn load_texts(h: u32) -> u32 {
    finish_json(with(|s| Ok(json!(s.engine.load_texts(h)?))))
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
        Ok(list.into_iter().filter_map(|h| Some((h.to_string(), json!(s.engine.text_of(h)?)))).collect::<serde_json::Map<_, _>>().into())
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
        let d = s.engine.read(h, i)?;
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
    finish(with(|s| s.engine.read_raw(h, i)))
}

#[no_mangle]
pub extern "C" fn verify(h: u32) -> u32 {
    finish_json(with(|s| {
        let (bad, notes) = s.engine.verify(h)?;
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

#[no_mangle]
pub extern "C" fn texture_list(h: u32, i: u32) -> u32 {
    finish_json(with(|s| Ok(s.engine.textures(h, i)?.iter().map(texture_json).collect())))
}

/// u32 width, u32 height, u32 1 for a PNG or 0 for 8 bit RGBA, and then the picture.
fn pack_pixels(p: Pixels) -> Vec<u8> {
    let head = [p.width, p.height, p.is_png as u32].map(u32::to_le_bytes).concat();
    [head, p.bytes].concat()
}

#[no_mangle]
pub extern "C" fn texture_rgba(h: u32, i: u32, t: u32, slice: u32, level: u32) -> u32 {
    finish(with(|s| Ok(pack_pixels(s.engine.texture_pixels(h, i, t, slice, level)?))))
}

#[no_mangle]
pub extern "C" fn texture_dds(h: u32, i: u32, t: u32) -> u32 {
    finish(with(|s| s.engine.texture_dds(h, i, t)))
}

/// A drawable, fragment, drawable dictionary or vertex set as glTF binary. Textures come from the open texture stores.
#[no_mangle]
pub extern "C" fn model_glb(h: u32, i: u32) -> u32 {
    finish(with(|s| {
        let m = s.engine.model(h, i)?;
        let textures: Vec<Value> = m.textures.iter().map(|t| json!({ "hash": format!("{:016x}", t.hash), "name": t.name, "found": t.found, "inStore": t.in_store, "placeholder": t.placeholder })).collect();
        let head = serde_json::to_vec(&json!({ "textures": textures, "stores": m.stores }))?;
        Ok([(head.len() as u32).to_le_bytes().to_vec(), head, m.glb].concat())
    }))
}

#[no_mangle]
pub extern "C" fn ttpf_open(file: u32, size: f64) -> u32 {
    finish_json(with(|s| {
        let h = s.engine.open_store(Arc::new(JsFile(file)), size as u64)?;
        Ok(json!({ "h": h, "textures": s.engine.store(h)?.textures.len() }))
    }))
}

#[no_mangle]
pub extern "C" fn ttpf_close(h: u32) {
    STATE.with(|s| s.borrow_mut().engine.close_store(h))
}

#[no_mangle]
pub extern "C" fn ttpf_list(h: u32) -> u32 {
    finish_json(with(|s| {
        let st = s.engine.store(h)?;
        let rows: Vec<Value> = st
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| {
                json!({
                    "i": i,
                    "hash": format!("{:016x}", t.hash),
                    "name": s.engine.names().get(t.hash),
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
    finish(with(|s| Ok(pack_pixels(s.engine.store_pixels(h, t, slice, level)?))))
}

#[no_mangle]
pub extern "C" fn ttpf_dds(h: u32, t: u32) -> u32 {
    finish(with(|s| s.engine.store_dds(h, t)))
}

/// Hashes for the page: 32-bit ones as numbers, and 64-bit ones as texts, because a number in JSON is not that exact.
fn hash_list(c: constants::Constants) -> Value {
    c.short.into_iter().map(Value::from).chain(c.long.into_iter().map(|h| format!("0x{h:016X}").into())).collect()
}

fn hash64(text: &str) -> Option<u64> {
    text.strip_prefix("0x").filter(|h| h.len() == 16).and_then(|h| u64::from_str_radix(h, 16).ok())
}

/// The numbers in a script that can be a hash.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn constants_of(p: *const u8, len: u32) -> u32 {
    finish_json(constants::constants_of(slice(p, len)).map(hash_list))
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
        let named = |h: &Value| match h {
            Value::String(t) => Some((t.clone(), s.engine.name64(hash64(t)?).filter(|n| constants::is_name(n))?.into())),
            h => u32::try_from(h.as_u64()?).ok().and_then(|h| Some((h.to_string(), s.engine.constant_name(h)?.clone().into()))),
        };
        Ok(list.iter().filter_map(named).collect::<serde_json::Map<_, _>>().into())
    }))
}
