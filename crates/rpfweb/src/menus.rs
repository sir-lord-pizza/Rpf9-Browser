//! Menus for the page: what is in them, and what to paint. The page does the painting.
use anyhow::{Context, Result};
use rpfgfx::scene::{cap_name, join_name, path_text, plain_text, uses, Look, Op, Piece, Scene, Span};
use rpfgfx::swf::{read_movie, tag_name, Align, Character, ColorChange, Fill, Kind, Rect, Timeline};
use rpfgfx::{abc, class_file};
use rpfwasm::{finish, finish_json, slice};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::sync::Arc;

thread_local! {
    /// A closed menu leaves its place empty, because the others keep their number.
    static MENUS: RefCell<Vec<Option<Arc<Scene>>>> = const { RefCell::new(Vec::new()) };
}

fn menu(h: u32) -> Result<Arc<Scene>> {
    MENUS.with(|m| m.borrow().get(h as usize).cloned().flatten()).context("this menu is not open")
}

/// The page gives -1 for the main screen.
fn thing(id: i32) -> Option<u32> {
    u32::try_from(id).ok()
}

fn rect(r: &Rect) -> Value {
    json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
}

fn labels(t: &Timeline) -> Value {
    t.labels.iter().map(|(frame, name)| json!({ "frame": frame, "name": name })).collect()
}

fn character(c: &Character) -> Value {
    let (kind, more) = match &c.kind {
        Kind::Shape { .. } => ("shape", json!({})),
        Kind::Morph { .. } => ("morph", json!({})),
        Kind::Sprite(t) => ("sprite", json!({ "labels": labels(t) })),
        Kind::Picture { file, width, height } => ("picture", json!({ "file": file, "width": width, "height": height })),
        Kind::Text(t) => {
            let align = match t.align {
                Align::Right => "right",
                Align::Center => "center",
                _ => "left",
            };
            ("text", json!({ "bounds": rect(&t.bounds), "text": plain_text(t), "font": t.font, "height": t.height, "color": t.color, "align": align }))
        }
        Kind::Font(f) => ("font", json!({ "codes": f.codes })),
    };
    let mut out = json!({ "id": c.id, "name": c.name, "kind": kind, "uses": uses(c) });
    if let (Value::Object(out), Value::Object(more)) = (&mut out, more) {
        out.extend(more);
    }
    out
}

fn open(data: &[u8]) -> Result<Value> {
    let movie = Arc::new(read_movie(data)?);
    let mut scripts = Vec::new();
    for (_, code) in &movie.code {
        let abc = abc::read_abc(code)?;
        for c in &abc.classes {
            let s = class_file(&abc, c);
            scripts.push(json!({ "name": s.name, "folder": s.folder, "full": s.full, "base": s.base, "listed": s.listed, "text": s.text, "instructions": s.instructions }));
        }
    }
    let others: Vec<Value> = movie.others.iter().map(|o| json!({ "kind": o.kind, "name": tag_name(o.kind), "index": o.index, "id": o.id, "size": o.data.len() })).collect();
    let mut out = json!({
        "stage": rect(&movie.stage),
        "rate": movie.rate,
        "labels": labels(&movie.timeline),
        "characters": movie.characters.values().map(|c| character(c)).collect::<Vec<_>>(),
        "classes": movie.classes,
        "mainClass": movie.main_class,
        "problems": movie.problems,
        "others": others,
        "scripts": scripts,
    });
    out["handle"] = MENUS.with(|m| {
        let mut m = m.borrow_mut();
        m.push(Some(Arc::new(Scene { movie })));
        m.len() - 1
    }).into();
    Ok(out)
}

fn change(c: &ColorChange) -> Value {
    if c.is_none() { Value::Null } else { json!({ "mul": c.mul, "add": c.add }) }
}

fn ops(list: &[Op]) -> Value {
    let one = |op: &Op| match op {
        Op::Shape { id, ratio, at, change: c } => json!({ "kind": "shape", "id": id, "ratio": ratio, "at": at, "change": change(c) }),
        Op::Picture { id, at, change: c } => json!({ "kind": "picture", "id": id, "at": at, "change": change(c) }),
        Op::Text { id, at, change: c } => json!({ "kind": "text", "id": id, "at": at, "change": change(c) }),
        Op::Masked { inside, mask } => json!({ "kind": "masked", "inside": ops(inside), "mask": ops(mask) }),
    };
    list.iter().map(one).collect()
}

fn fill(f: &Fill) -> Value {
    match f {
        Fill::Solid(color) => json!({ "kind": "solid", "color": color }),
        Fill::Picture { id, matrix, repeats, .. } => json!({ "kind": "picture", "id": id, "matrix": matrix, "repeats": repeats }),
        Fill::Gradient(g) => match g.span() {
            Span::Linear(from, to) => json!({ "kind": "linear", "from": from, "to": to, "stops": g.stops }),
            Span::Radial(focus, middle, size) => json!({ "kind": "radial", "focus": focus, "middle": middle, "size": size, "stops": g.stops }),
        },
    }
}

fn piece(p: &Piece) -> Value {
    let line = if let Look::Line(l) = &p.look { json!({ "width": l.width, "cap": cap_name(l.cap), "join": join_name(l.join), "miter": l.miter }) } else { Value::Null };
    json!({ "path": path_text(&p.parts), "fill": fill(p.look.fill()), "line": line })
}

/// Reads a menu and all its scripts. It stays open until `menu_close`.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn menu_open(p: *const u8, len: u32) -> u32 {
    finish_json(open(slice(p, len)))
}

#[no_mangle]
pub extern "C" fn menu_close(h: u32) {
    MENUS.with(|m| m.borrow_mut().get_mut(h as usize).map(Option::take));
}

/// A part of the file that this reader has no use for.
#[no_mangle]
pub extern "C" fn menu_other(h: u32, i: u32) -> u32 {
    finish(menu(h).and_then(|m| Ok(m.movie.others.get(i as usize).context("no such part")?.data.clone())))
}

#[no_mangle]
pub extern "C" fn menu_thing(h: u32, id: i32) -> u32 {
    let id = thing(id);
    finish_json(menu(h).map(|m| json!({ "frames": m.frames(id), "longest": m.longest(id), "first": m.first_frame(id), "needs": m.needs(id) })))
}

#[no_mangle]
pub extern "C" fn menu_bounds(h: u32, id: i32, inner: u32, every: u32) -> u32 {
    finish_json(menu(h).map(|m| m.all_bounds(thing(id), inner != 0, every != 0).map_or(Value::Null, |r| rect(&r))))
}

/// What to paint for one frame. `inner` is the frame of the clips inside it, or -1 when they stand still.
#[no_mangle]
pub extern "C" fn menu_frame(h: u32, id: i32, frame: u32, inner: i32) -> u32 {
    finish_json(menu(h).map(|m| ops(&m.frame(thing(id), frame as usize, usize::try_from(inner).ok()))))
}

#[no_mangle]
pub extern "C" fn menu_pieces(h: u32, id: u32, ratio: u32) -> u32 {
    finish_json(menu(h).map(|m| m.pieces(id, ratio).iter().map(piece).collect()))
}

/// The outline of a sign of a font.
#[no_mangle]
pub extern "C" fn menu_glyph(h: u32, id: u32, i: u32) -> u32 {
    finish(menu(h).and_then(|m| {
        let Some(Kind::Font(f)) = m.movie.characters.get(&id).map(|c| &c.kind) else { anyhow::bail!("this is not a font") };
        Ok(rpfgfx::scene::pieces(&f.glyph(i as usize)?).iter().map(|p| path_text(&p.parts)).collect::<String>().into_bytes())
    }))
}

/// A shape as SVG. It has `picture:` and the number of a picture where the page has to put that picture.
#[no_mangle]
pub extern "C" fn menu_svg(h: u32, id: u32, ratio: f64) -> u32 {
    finish(menu(h).and_then(|m| Ok(m.svg(id, ratio, |p| Some(format!("picture:{p}"))).context("only shapes can be saved as SVG")?.into_bytes())))
}
