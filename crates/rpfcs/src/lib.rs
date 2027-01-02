pub mod builtins;
pub mod kept;
pub mod session;
pub mod tidy;

use anyhow::{Context, Result};
use or_gta6_script::{Profile, Stats};
use serde::Deserialize;
use serde_json::{json, Value};
use session::{ListKind, Session, OPENRAGE};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

/// Names and texts for the hashes in one script. Hashes of 64 bits are texts with `0x`, because a number in JSON is not that exact.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Known {
    names: HashMap<String, String>,
    texts: HashMap<u32, String>,
}

#[derive(Default)]
struct State {
    session: Session,
    stats: Stats,
    about: String,
    types: BTreeMap<String, u32>,
    /// Names for hashes of 64 bits from the lists.
    long: HashMap<u64, String>,
    out: Vec<u8>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn finish(work: impl FnOnce(&mut State) -> Result<Vec<u8>>) -> u32 {
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        s.out = Vec::new();
        let (out, code) = match work(s) {
            Ok(out) => (out, 0),
            Err(why) => (format!("{why:#}").into_bytes(), 1),
        };
        s.out = out;
        code
    })
}

fn finish_json(work: impl FnOnce(&mut State) -> Result<Value>) -> u32 {
    finish(|s| Ok(serde_json::to_vec(&work(s)?)?))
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

/// Gets this much memory at once and gives it back for later use. WebAssembly memory grows in small steps, and thousands of
/// those cost far more time than the work itself.
#[no_mangle]
pub extern "C" fn cs_reserve(len: u32) {
    let mut room: Vec<u8> = Vec::new();
    // without that much memory the small steps still work
    let _ = room.try_reserve_exact(len as usize);
    std::hint::black_box(&mut room);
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

/// Forgets every list and script. With `exact`, the text holds no likely guesses.
#[no_mangle]
pub extern "C" fn cs_init(exact: u32) -> u32 {
    finish_json(|s| {
        s.session = Session::new(if exact != 0 { Profile::Exact } else { Profile::Source });
        Ok(json!({ "openrage": OPENRAGE }))
    })
}

/// Adds a list. `kind` is 0 for names, 1 for natives, 2 for guessed names of natives, and 3
/// for names of hashes of 64 bits.
///
/// # Safety
/// `label` must point to `label_len` readable bytes, `p` to `len`.
#[no_mangle]
pub unsafe extern "C" fn cs_list(kind: u32, label: *const u8, label_len: u32, p: *const u8, len: u32) -> u32 {
    let (label, bytes) = (String::from_utf8_lossy(slice(label, label_len)), slice(p, len));
    finish_json(|s| {
        if kind == 3 {
            s.long.extend(rpfcode::long_names(bytes));
            return Ok(Value::Null);
        }
        let kind = match kind {
            0 => ListKind::Names,
            1 => ListKind::Natives,
            2 => ListKind::Labels,
            _ => anyhow::bail!("there is no list of kind {kind}"),
        };
        s.session.add_list(kind, &label, bytes)?;
        Ok(Value::Null)
    })
}

/// Adds a script and says which programs it imports. `file` is the hash of its file name, or 0 when that is not known.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn cs_program(file: u64, p: *const u8, len: u32) -> u32 {
    let bytes = slice(p, len).to_vec();
    finish_json(|s| {
        let at = s.session.add_script(file, bytes)?;
        let program = s.session.program(at).context("there is no such script")?;
        let imports: Vec<u32> = program.imports.iter().map(|i| i.program).collect();
        Ok(json!({ "index": at, "program": program.program, "functions": program.functions.len(), "imports": imports }))
    })
}

/// Keeps only the scripts that `program` needs. Says which are left, the new place of `program`, which programs are still
/// missing, and if `cs_text` can already be used.
#[no_mangle]
pub extern "C" fn cs_closure(program: u32) -> u32 {
    finish_json(|s| {
        let c = s.session.closure(program)?;
        let kept: Vec<u32> = (0..).map_while(|i| s.session.program(i)).map(|p| p.program).collect();
        Ok(json!({ "index": c.index, "kept": kept, "missing": c.missing, "ready": s.session.is_ready(), "better": s.session.is_better() }))
    })
}

/// Gets the scripts ready for `cs_text` in the quick way, and says which lists were refused.
#[no_mangle]
pub extern "C" fn cs_tables() -> u32 {
    finish_json(|s| Ok(json!({ "refused": s.session.tables()? })))
}

/// Gets the scripts ready for `cs_text` in the slow and better way.
#[no_mangle]
pub extern "C" fn cs_library(readings: u32) -> u32 {
    finish_json(|s| Ok(json!({ "refused": s.session.library(readings as usize)? })))
}

/// The work of `cs_library`, to keep for a next time.
#[no_mangle]
pub extern "C" fn cs_save() -> u32 {
    finish(|s| s.session.save())
}

/// Holds on to the work of `cs_save` for `cs_better`. The same lists must be there again.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn cs_keep(p: *const u8, len: u32) -> u32 {
    let bytes = slice(p, len);
    finish_json(|s| s.session.keep(bytes).map(|()| Value::Null))
}

/// Gets the scripts ready for `cs_text` with the work of `cs_keep`, which is as good as `cs_library` and much faster.
#[no_mangle]
pub extern "C" fn cs_better() -> u32 {
    finish_json(|s| Ok(json!({ "refused": s.session.better()? })))
}

/// The program of a script, the ones that it uses, and the places of the functions that it calls there. This does not add it.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn cs_imports(p: *const u8, len: u32) -> u32 {
    let bytes = slice(p, len);
    finish_json(|_| {
        let uses = kept::uses(bytes)?;
        Ok(json!({ "program": uses.program, "imports": uses.imports, "calls": uses.calls }))
    })
}

/// Says which functions the scripts call that are not here, before `cs_library`. `calls` is a JSON object of program to places.
///
/// # Safety
/// `calls` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn cs_calls(calls: *const u8, len: u32) -> u32 {
    let calls = slice(calls, len);
    finish_json(|s| {
        s.session.set_calls(serde_json::from_slice(calls)?);
        Ok(Value::Null)
    })
}

/// Which programs are worth the work of `cs_library`. `list` is a JSON object of each program to the ones that it uses.
///
/// # Safety
/// `list` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn cs_shared(list: *const u8, len: u32) -> u32 {
    let list = slice(list, len);
    finish_json(|_| Ok(json!(kept::shared(&serde_json::from_slice(list)?))))
}

/// Script `i` as C#. `names` is a JSON object of hash to name, with names that the lists may not have.
///
/// # Safety
/// `known` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn cs_text(i: u32, known: *const u8, len: u32) -> u32 {
    let known = slice(known, len);
    finish(|s| {
        let known: Known = if known.is_empty() { Known::default() } else { serde_json::from_slice(known)? };
        let (mut names, mut long) = (Vec::new(), s.long.clone());
        for (hash, name) in known.names {
            match hash.strip_prefix("0x") {
                Some(hash) => drop(long.insert(u64::from_str_radix(hash, 16)?, name)),
                None => names.push((hash.parse()?, name)),
            }
        }
        names.sort_unstable();
        let text = s.session.text(i as usize, &names)?;
        s.stats = text.stats;
        s.about = text.about;
        s.types = text.types;
        Ok(rpfcode::with_texts(&rpfcode::with_long_names(&text.code, &long), &known.texts).into_bytes())
    })
}

/// The hashes in script `i` that are only in its lists of types, like the members of an enum.
#[no_mangle]
pub extern "C" fn cs_members(i: u32) -> u32 {
    finish_json(|s| Ok(json!(s.session.members(i as usize))))
}

/// The explanation of the words in the last `cs_text`.
#[no_mangle]
pub extern "C" fn cs_about() -> u32 {
    finish(|s| Ok(s.about.clone().into_bytes()))
}

/// What the last `cs_text` names in other scripts: `modules` are the scripts themselves, `types` their types. Each has the
/// program that it is in.
#[no_mangle]
pub extern "C" fn cs_links() -> u32 {
    finish_json(|s| Ok(json!({ "modules": s.session.modules()?.into_iter().collect::<BTreeMap<_, _>>(), "types": s.types })))
}

/// The numbers of the last `cs_text`.
#[no_mangle]
pub extern "C" fn cs_stats() -> u32 {
    finish_json(|s| {
        let n = &s.stats;
        Ok(json!({ "functions": n.functions, "failed": n.incomplete, "gotos": n.gotos_out, "nativeCalls": n.native_calls, "nativesNamed": n.natives_named }))
    })
}
