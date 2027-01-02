//! Finds places in C# code for the page. A place there counts the way JavaScript does, so these turn them around.
use rpfcode::hashes::HashText;
use rpfcode::links::{self, Link};
use rpfcode::natives::Natives;
use rpfwasm::{finish, finish_json, slice};
use serde_json::{json, Value};
use std::cell::RefCell;

thread_local! {
    static NATIVES: RefCell<Natives> = RefCell::default();
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "env")]
extern "C" {
    /// If the page knows a script (0) or a type (1) with this name.
    fn js_knows(kind: u32, p: *const u8, len: usize) -> u32;
}

#[cfg(not(target_arch = "wasm32"))]
unsafe fn js_knows(_kind: u32, _p: *const u8, _len: usize) -> u32 {
    0
}

fn knows(kind: u32, name: &str) -> bool {
    unsafe { js_knows(kind, name.as_ptr(), name.len()) != 0 }
}

/// The page writes its texts as UTF-8 itself, so this never fails.
unsafe fn text<'a>(p: *const u8, len: u32) -> &'a str {
    std::str::from_utf8(slice(p, len)).unwrap_or_default()
}

/// Turns places into those of the page. Fast when they are in order.
struct Places<'a> {
    text: &'a str,
    is_simple: bool,
    last: (usize, usize),
}

impl<'a> Places<'a> {
    fn new(text: &'a str) -> Places<'a> {
        Places { text, is_simple: text.is_ascii(), last: (0, 0) }
    }

    fn page(&mut self, at: usize) -> usize {
        if self.is_simple {
            return at;
        }
        if at < self.last.0 {
            self.last = (0, 0);
        }
        self.last = (at, self.last.1 + self.text[self.last.0..at].encode_utf16().count());
        self.last.1
    }

    fn ours(&self, at: usize) -> usize {
        if self.is_simple {
            return at.min(self.text.len());
        }
        let mut left = at;
        for (i, c) in self.text.char_indices() {
            if left < c.len_utf16() {
                return i;
            }
            left -= c.len_utf16();
        }
        self.text.len()
    }
}

/// The link at a place in a line.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn code_link(p: *const u8, len: u32, column: u32) -> u32 {
    let line = text(p, len);
    let mut places = Places::new(line);
    let found = links::link_at(line, places.ours(column as usize), &|s| knows(0, s), &|t| knows(1, t));
    finish_json(Ok(found.map_or(Value::Null, |(range, link)| {
        let (from, to) = (places.page(range.start), places.page(range.end));
        match link {
            Link::Function { script, at } => json!({ "kind": "function", "from": from, "to": to, "script": script, "at": at }),
            Link::Value { script, name } => json!({ "kind": "value", "from": from, "to": to, "script": script, "name": name }),
            Link::Type { name } => json!({ "kind": "type", "from": from, "to": to, "name": name }),
        }
    })))
}

/// Where a function starts, or nothing.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn code_function(p: *const u8, len: u32, at: u32) -> u32 {
    let code = text(p, len);
    finish_json(Ok(json!(links::function_place(code, at).map(|x| Places::new(code).page(x)))))
}

/// Where a type starts, or nothing.
///
/// # Safety
/// `p` must point to `len` readable bytes, `name` to `name_len`.
#[no_mangle]
pub unsafe extern "C" fn code_type(p: *const u8, len: u32, name: *const u8, name_len: u32) -> u32 {
    let code = text(p, len);
    finish_json(Ok(json!(links::type_place(code, text(name, name_len)).map(|x| Places::new(code).page(x)))))
}

/// Where a value is made, or the places that change it when `pos` is where it is made.
///
/// # Safety
/// `p` must point to `len` readable bytes, `name` to `name_len`.
#[no_mangle]
pub unsafe extern "C" fn code_values(p: *const u8, len: u32, name: *const u8, name_len: u32, pos: u32) -> u32 {
    let code = text(p, len);
    let mut places = Places::new(code);
    let list = links::value_places(code, text(name, name_len), places.ours(pos as usize));
    finish_json(Ok(list.into_iter().map(|x| places.page(x)).collect()))
}

/// The functions in the order of the text, each with its place in the game and the line that names it.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn code_heads(p: *const u8, len: u32) -> u32 {
    let code = text(p, len);
    let mut places = Places::new(code);
    finish_json(Ok(links::heads(code).map(|(at, place)| json!({ "at": at, "index": places.page(place) })).collect()))
}

/// The function that holds an instruction, or nothing.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn code_around(p: *const u8, len: u32, at: u32) -> u32 {
    let code = text(p, len);
    let mut places = Places::new(code);
    finish_json(Ok(links::function_around(code, at).map_or(Value::Null, |(at, r)| json!({ "at": at, "from": places.page(r.start), "to": places.page(r.end) }))))
}

/// The functions with their whole text.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn code_methods(p: *const u8, len: u32) -> u32 {
    let code = text(p, len);
    let mut places = Places::new(code);
    finish_json(Ok(links::methods(code).into_iter().map(|(at, r)| json!({ "at": at, "from": places.page(r.start), "to": places.page(r.end) })).collect()))
}

/// Forgets the lists of natives.
#[no_mangle]
pub extern "C" fn natives_reset() {
    NATIVES.take();
}

/// Adds a list of natives. `source` is how the page calls it.
///
/// # Safety
/// `p` must point to `len` readable bytes, `source` to `source_len`.
#[no_mangle]
pub unsafe extern "C" fn natives_add(p: *const u8, len: u32, source: *const u8, source_len: u32) {
    NATIVES.with_borrow_mut(|n| n.add(slice(p, len), text(source, source_len)));
}

#[no_mangle]
pub extern "C" fn natives_rows() -> u32 {
    finish_json(NATIVES.with_borrow(|n| Ok(serde_json::to_value(n.rows().collect::<Vec<_>>())?)))
}

/// What words mean and the other names of natives, as a comment for the top of a file.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn code_notes(p: *const u8, len: u32) -> u32 {
    finish(Ok(NATIVES.with_borrow(|n| rpfcode::notes(text(p, len), n)).into_bytes()))
}

/// A hash in every way that people write one, or nothing.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn hash_text(p: *const u8, len: u32) -> u32 {
    let text = text(p, len);
    finish_json(Ok(HashText::read(text).map_or(Value::Null, |h| {
        let key = |v: &u64| if h.size == 4 { json!(v) } else { json!(format!("0x{v:016X}")) };
        // a number in JSON is not exact enough for 64 bits
        let values: Vec<String> = h.values.iter().map(u64::to_string).collect();
        json!({ "size": h.size, "values": values, "keys": h.values.iter().map(key).collect::<Vec<_>>(), "pattern": h.pattern(), "bytes": h.bytes(), "other": h.other(text) })
    })))
}

/// What a word means that the decompiler had to make, or nothing.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn code_word(p: *const u8, len: u32) -> u32 {
    finish_json(Ok(json!(rpfcode::explain(text(p, len)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_count_like_the_page() {
        let text = "aé😀b";
        let mut p = Places::new(text);
        assert_eq!([1, 3, 7, 0].map(|x| p.page(x)), [1, 2, 4, 0]);
        assert_eq!([0, 1, 2, 4, 5, 99].map(|x| p.ours(x)), [0, 1, 3, 7, 8, 8]);
    }
}
