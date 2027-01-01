//! Draws the things in a menu. Works like `src/lib/gfx/draw.ts` of the website.
use crate::abc::number_text;
use crate::swf::{Align, Cap, Character, ColorChange, Edge, EdgeGroup, Fill, Gradient, Join, Kind, Line, Matrix, Movie, Place, Rect, Rgba, SAME, Step, TextField, Timeline};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::{Arc, LazyLock, Mutex};
use tiny_skia::{Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, MaskType, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint, Point, RadialGradient, Shader, SpreadMode, Stroke, Transform};

pub use tiny_skia;

/// How deep things can be inside each other. A broken file can hold itself.
const DEEPEST: usize = 20;
/// Half the size of a gradient in the file.
const GRADIENT: f64 = 819.2;
const MOST_TINTS: usize = 60;

type At = (f64, f64);

#[derive(Clone, Copy)]
enum Part {
    Move(At),
    Line(At),
    Curve(At, At),
    Close,
}

/// An outline with what fills it, or the line that goes along it.
struct Piece {
    parts: Vec<Part>,
    path: Option<Path>,
    look: Look,
}

enum Look {
    Fill(Fill),
    Line(Line),
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
fn mix_all<const N: usize>(a: &[f64; N], b: &[f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}
fn mix_at(a: At, b: At, t: f64) -> At {
    (mix(a.0, b.0, t), mix(a.1, b.1, t))
}

fn mix_fill(a: &Fill, b: &Fill, t: f64) -> Fill {
    match (a, b) {
        (Fill::Solid(a), Fill::Solid(b)) => Fill::Solid(mix_all(a, b, t)),
        (Fill::Picture { id, matrix, repeats, is_smooth }, Fill::Picture { matrix: to, .. }) => Fill::Picture { id: *id, matrix: mix_all(matrix, to, t), repeats: *repeats, is_smooth: *is_smooth },
        (Fill::Gradient(a), Fill::Gradient(b)) => Fill::Gradient(Gradient {
            is_radial: a.is_radial,
            matrix: mix_all(&a.matrix, &b.matrix, t),
            focus: mix(a.focus, b.focus, t),
            stops: a.stops.iter().zip(&b.stops).map(|(a, b)| (mix(a.0, b.0, t), mix_all(&a.1, &b.1, t))).collect(),
        }),
        _ => a.clone(),
    }
}

fn morph_at(start: &EdgeGroup, end: &EdgeGroup, t: f64) -> EdgeGroup {
    let edge = |(i, e): (usize, &Edge)| {
        let o = end.edges.get(i).unwrap_or(e);
        Edge { from: mix_at(e.from, o.from, t), middle: mix_at(e.middle, o.middle, t), to: mix_at(e.to, o.to, t), is_curve: e.is_curve || o.is_curve, ..*e }
    };
    EdgeGroup {
        fills: start.fills.iter().enumerate().map(|(i, f)| mix_fill(f, end.fills.get(i).unwrap_or(f), t)).collect(),
        lines: start
            .lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let o = end.lines.get(i).unwrap_or(l);
                Line { width: mix(l.width, o.width, t), fill: mix_fill(&l.fill, &o.fill, t), ..l.clone() }
            })
            .collect(),
        edges: start.edges.iter().enumerate().map(edge).collect(),
    }
}

fn round(v: f64) -> f64 {
    (v * 100. + 0.5).floor() / 100.
}
fn n(v: f64) -> String {
    number_text(round(v))
}
fn key(p: At) -> (i64, i64) {
    ((p.0 * 100. + 0.5).floor() as i64, (p.1 * 100. + 0.5).floor() as i64)
}

fn part(e: &Edge) -> Part {
    if e.is_curve { Part::Curve(e.middle, e.to) } else { Part::Line(e.to) }
}

/// Each edge says what is on its left and right, so the outline of a fill has to be put together from loose edges.
fn outline(edges: &[Edge]) -> Vec<Part> {
    let mut from: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        from.entry(key(e.from)).or_default().push(i);
    }
    let mut out = Vec::new();
    for (i, first) in edges.iter().enumerate() {
        let Some(place) = from.get(&key(first.from)).and_then(|l| l.iter().position(|k| *k == i)) else { continue };
        out.push(Part::Move(first.from));
        let (mut e, mut place) = (first, place);
        loop {
            if let Some(list) = from.get_mut(&key(e.from)) {
                list.remove(place);
            }
            out.push(part(e));
            let Some(next) = from.get(&key(e.to)).and_then(|l| l.first()) else { break };
            (e, place) = (&edges[*next], 0);
        }
        out.push(Part::Close);
    }
    out
}

fn path_of(parts: &[Part]) -> Option<Path> {
    let p = |at: At| (round(at.0) as f32, round(at.1) as f32);
    let mut b = PathBuilder::new();
    for part in parts {
        match part {
            Part::Move(a) => b.move_to(p(*a).0, p(*a).1),
            Part::Line(a) => b.line_to(p(*a).0, p(*a).1),
            Part::Curve(c, a) => b.quad_to(p(*c).0, p(*c).1, p(*a).0, p(*a).1),
            Part::Close => b.close(),
        }
    }
    b.finish()
}

/// The same outline, as SVG writes it.
fn path_text(parts: &[Part]) -> String {
    let p = |at: &At| format!("{} {}", n(at.0), n(at.1));
    parts.iter().fold(String::new(), |mut out, part| {
        let _ = match part {
            Part::Move(a) => write!(out, "M{}", p(a)),
            Part::Line(a) => write!(out, "L{}", p(a)),
            Part::Curve(c, a) => write!(out, "Q{} {}", p(c), p(a)),
            Part::Close => write!(out, "Z"),
        };
        out
    })
}

fn pieces(groups: &[EdgeGroup]) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut add = |parts: Vec<Part>, look| out.push(Piece { path: path_of(&parts), parts, look });
    for g in groups {
        let mut fills: Vec<Vec<Edge>> = vec![Vec::new(); g.fills.len()];
        let mut lines: Vec<Vec<Edge>> = vec![Vec::new(); g.lines.len()];
        for e in &g.edges {
            if e.right != e.left {
                if let Some(list) = e.right.checked_sub(1).and_then(|i| fills.get_mut(i)) {
                    list.push(*e);
                }
                if let Some(list) = e.left.checked_sub(1).and_then(|i| fills.get_mut(i)) {
                    list.push(Edge { from: e.to, to: e.from, ..*e });
                }
            }
            if let Some(list) = e.line.checked_sub(1).and_then(|i| lines.get_mut(i)) {
                list.push(*e);
            }
        }
        for (edges, fill) in fills.iter().zip(&g.fills).filter(|x| !x.0.is_empty()) {
            add(outline(edges), Look::Fill(fill.clone()));
        }
        for (edges, line) in lines.iter().zip(&g.lines).filter(|x| !x.0.is_empty()) {
            let mut parts = Vec::new();
            let mut last = None;
            for e in edges {
                if last != Some(e.from) {
                    parts.push(Part::Move(e.from));
                }
                parts.push(part(e));
                last = Some(e.to);
            }
            add(parts, Look::Line(line.clone()));
        }
    }
    out
}

const NO_CHANGE: ColorChange = ColorChange { mul: [1.; 4], add: [0.; 4] };

fn join(a: ColorChange, b: Option<ColorChange>) -> ColorChange {
    match b {
        None => a,
        Some(b) => ColorChange { mul: std::array::from_fn(|i| a.mul[i] * b.mul[i]), add: std::array::from_fn(|i| a.add[i] + b.add[i] * a.mul[i]) },
    }
}

fn color(c: &Rgba, change: &ColorChange) -> Color {
    let side = |i: usize| ((c[i] * change.mul[i] + change.add[i]).clamp(0., 255.).round() / 255.) as f32;
    let alpha = (c[3] * change.mul[3] + change.add[3] / 255.).clamp(0., 1.) as f32;
    Color::from_rgba(side(0), side(1), side(2), alpha).unwrap_or(Color::TRANSPARENT)
}

fn transform(m: &Matrix) -> Transform {
    let [a, b, c, d, x, y] = m.map(|v| v as f32);
    Transform::from_row(a, b, c, d, x, y)
}

/// Something that is on the screen in one frame, and since when.
struct Placed {
    place: Place,
    since: usize,
}

fn placed_at(t: &Timeline, frame: usize) -> Vec<Placed> {
    let mut list: BTreeMap<u32, Placed> = BTreeMap::new();
    for (f, steps) in t.frames.iter().enumerate().take(frame + 1) {
        for s in steps {
            let p = match s {
                Step::Remove(depth) => {
                    list.remove(depth);
                    continue;
                }
                Step::Place(p) => p,
            };
            match list.get_mut(&p.depth).filter(|_| p.is_move) {
                None => drop(list.insert(p.depth, Placed { place: (**p).clone(), since: f })),
                Some(old) => {
                    if p.id.is_some() && p.id != old.place.id {
                        old.since = f;
                    }
                    let o = &mut old.place;
                    o.id = p.id.or(o.id);
                    o.matrix = p.matrix.or(o.matrix);
                    o.color = p.color.or(o.color);
                    o.ratio = p.ratio.or(o.ratio);
                    o.clip = p.clip.or(o.clip);
                    o.blend = p.blend.or(o.blend);
                    o.is_visible = p.is_visible.or(o.is_visible);
                    o.name = p.name.clone().or(o.name.take());
                    o.class = p.class.clone().or(o.class.take());
                    o.filters = p.filters.clone().or(o.filters.take());
                }
            }
        }
    }
    list.into_values().collect()
}

fn corners(r: &Rect, m: &Matrix) -> [At; 4] {
    [(r.x, r.y), (r.x + r.w, r.y), (r.x, r.y + r.h), (r.x + r.w, r.y + r.h)].map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]))
}

fn around(points: &[At]) -> Option<Rect> {
    let first = points.first()?;
    let (low, high) = points.iter().fold((*first, *first), |(l, h), p| ((l.0.min(p.0), l.1.min(p.1)), (h.0.max(p.0), h.1.max(p.1))));
    Some(Rect { x: low.0, y: low.1, w: high.0 - low.0, h: high.1 - low.1 })
}

fn timeline_uses(t: &Timeline) -> BTreeSet<u32> {
    t.frames.iter().flatten().filter_map(|s| if let Step::Place(p) = s { p.id } else { None }).collect()
}

/// The other things that this one is made of.
pub fn uses(c: &Character) -> BTreeSet<u32> {
    let groups = match &c.kind {
        Kind::Sprite(t) => return timeline_uses(t),
        Kind::Shape { groups, .. } => &groups[..],
        Kind::Morph { start, .. } => std::slice::from_ref(start),
        _ => &[],
    };
    groups.iter().flat_map(|g| g.fills.iter().chain(g.lines.iter().map(|l| &l.fill))).filter_map(|f| if let Fill::Picture { id, .. } = f { Some(*id).filter(|id| *id != 65535) } else { None }).collect()
}

/// The text of a field without its HTML.
pub fn plain_text(t: &TextField) -> String {
    let lines = |s: &str| s.replace("\r\n", "\n").replace('\r', "\n");
    if !t.is_html {
        return lines(&t.text);
    }
    let (mut out, mut rest) = (String::new(), t.text.as_str());
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find('>') else { break };
        let tag = rest[1..end].to_ascii_lowercase();
        rest = &rest[end + 1..];
        if tag.trim_end_matches(['/', ' ']) == "br" || tag == "/p" && !rest.is_empty() {
            out.push('\n');
        }
    }
    out.push_str(rest);
    let named = [("&nbsp;", "\u{a0}"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&apos;", "'"), ("&#39;", "'"), ("&amp;", "&")];
    lines(&named.iter().fold(out, |s, (from, to)| s.replace(from, to)))
}

/// A normal font of this computer, for the text fields. The real one is in another file of the game.
static FONT: LazyLock<Option<(Vec<u8>, u32)>> = LazyLock::new(|| {
    let mut all = fontdb::Database::new();
    all.load_system_fonts();
    let wanted = ["Arial", "Helvetica", "Helvetica Neue", "DejaVu Sans", "Liberation Sans", "Noto Sans"].map(fontdb::Family::Name);
    let id = all.query(&fontdb::Query { families: &wanted, ..Default::default() }).or_else(|| all.faces().next().map(|f| f.id))?;
    all.with_face_data(id, |data, index| (data.to_vec(), index))
});

struct Glyph<'a>(&'a mut PathBuilder, f32, f32, f32);

impl ttf_parser::OutlineBuilder for Glyph<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(self.1 + x * self.3, self.2 - y * self.3);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(self.1 + x * self.3, self.2 - y * self.3);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to(self.1 + a * self.3, self.2 - b * self.3, self.1 + x * self.3, self.2 - y * self.3);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(self.1 + a * self.3, self.2 - b * self.3, self.1 + c * self.3, self.2 - d * self.3, self.1 + x * self.3, self.2 - y * self.3);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn text_path(t: &TextField) -> Option<Path> {
    let (data, index) = FONT.as_ref()?;
    let face = ttf_parser::Face::parse(data, *index).ok()?;
    let scale = t.height as f32 / face.units_per_em() as f32;
    let b = t.bounds;
    let mut out = PathBuilder::new();
    for (i, line) in plain_text(t).split('\n').enumerate() {
        let ids: Vec<_> = line.chars().filter_map(|c| face.glyph_index(c)).collect();
        let step = |id| face.glyph_hor_advance(id).unwrap_or(0) as f32 * scale;
        let width: f32 = ids.iter().map(|id| step(*id)).sum();
        let mut x = match t.align {
            Align::Right => (b.x + b.w) as f32 - 2. - width,
            Align::Center => (b.x + b.w / 2.) as f32 - width / 2.,
            _ => b.x as f32 + 2.,
        };
        let y = (b.y + 2. + i as f64 * t.height * 1.2) as f32 + face.ascender() as f32 * scale;
        for id in ids {
            face.outline_glyph(id, &mut Glyph(&mut out, x, y, scale));
            x += step(id);
        }
    }
    out.finish()
}

pub type Pictures = HashMap<u32, Arc<Pixmap>>;

/// Draws the things of one menu. It keeps the outlines, so drawing something again is fast.
pub struct Painter {
    pub movie: Arc<Movie>,
    /// The textures by the number of the picture that they are for.
    pub pictures: Mutex<Pictures>,
    made: Mutex<HashMap<(u32, u32), Arc<Vec<Piece>>>>,
    tints: Mutex<HashMap<String, Arc<Pixmap>>>,
}

impl Painter {
    pub fn new(movie: Arc<Movie>) -> Painter {
        Painter { movie, pictures: Mutex::default(), made: Mutex::default(), tints: Mutex::default() }
    }

    fn timeline_of(&self, id: Option<u32>) -> Option<&Timeline> {
        match id {
            None => Some(&self.movie.timeline),
            Some(id) => match &self.movie.characters.get(&id)?.kind {
                Kind::Sprite(t) => Some(t),
                _ => None,
            },
        }
    }

    pub fn frames(&self, id: Option<u32>) -> usize {
        let is_morph = id.and_then(|id| self.movie.characters.get(&id)).is_some_and(|c| matches!(c.kind, Kind::Morph { .. }));
        self.timeline_of(id).map_or(if is_morph { 101 } else { 1 }, |t| t.frames.len())
    }

    /// The longest clip in a thing, also when that is a clip inside another one.
    pub fn longest(&self, id: Option<u32>) -> usize {
        fn look(p: &Painter, id: Option<u32>, known: &mut HashMap<Option<u32>, usize>) -> usize {
            if let Some(n) = known.get(&id) {
                return *n;
            }
            // a thing that holds itself ends here
            known.insert(id, 1);
            let n = p.timeline_of(id).map_or(1, |t| timeline_uses(t).into_iter().map(|u| look(p, Some(u), known)).max().unwrap_or(1).max(t.frames.len()));
            known.insert(id, n);
            n
        }
        look(self, id, &mut HashMap::new())
    }

    fn inner_frame(&self, p: &Placed, inner: Option<usize>) -> usize {
        let total = p.place.id.map_or(1, |id| self.timeline_of(Some(id)).map_or(1, |t| t.frames.len())) as i64;
        inner.map_or(0, |f| (f as i64 - p.since as i64).rem_euclid(total.max(1)) as usize)
    }

    fn bounds_at(&self, id: u32, frame: usize, inner: Option<usize>, deep: usize) -> Option<Rect> {
        let c = self.movie.characters.get(&id).filter(|_| deep <= DEEPEST)?;
        match &c.kind {
            Kind::Shape { bounds, .. } => Some(*bounds),
            Kind::Text(t) => Some(t.bounds),
            Kind::Morph { bounds, end_bounds, .. } => around(&[corners(bounds, &SAME), corners(end_bounds, &SAME)].concat()),
            Kind::Picture { width, height, .. } => Some(Rect { x: 0., y: 0., w: *width as f64, h: *height as f64 }),
            Kind::Font(_) => None,
            Kind::Sprite(t) => {
                let one = |p: &Placed| {
                    let id = p.place.id.filter(|_| p.place.clip.unwrap_or(0) == 0)?;
                    Some(corners(&self.bounds_at(id, self.inner_frame(p, inner), inner, deep + 1)?, &p.place.matrix.unwrap_or(SAME)))
                };
                around(&placed_at(t, frame).iter().filter_map(one).flatten().collect::<Vec<_>>())
            }
        }
    }

    /// The space that all frames together need, so that the picture does not jump while it plays.
    pub fn all_bounds(&self, id: Option<u32>, inner: bool, every: bool) -> Option<Rect> {
        let Some(thing) = id else { return Some(self.movie.stage) };
        let own = self.timeline_of(id).map_or(1, |t| t.frames.len()).max(1);
        let total = if inner { own.max(self.longest(id)) } else { own };
        let step = if every { 1 } else { (total / 40).max(1) };
        let points: Vec<At> = (0..total).step_by(step).filter_map(|f| self.bounds_at(thing, f % own, inner.then_some(f), 0)).flat_map(|r| corners(&r, &SAME)).collect();
        around(&points)
    }

    /// Clips often wait in an empty frame.
    pub fn first_frame(&self, id: Option<u32>) -> usize {
        let (Some(thing), Some(t)) = (id, self.timeline_of(id)) else { return 0 };
        (0..t.frames.len()).find(|f| self.bounds_at(thing, *f, None, 0).is_some_and(|b| b.w + b.h > 0.)).unwrap_or(0)
    }

    /// The pictures that are needed to draw a thing.
    pub fn needs(&self, id: Option<u32>) -> BTreeSet<u32> {
        let (mut out, mut seen) = (BTreeSet::new(), BTreeSet::new());
        let mut todo: Vec<u32> = id.map_or_else(|| timeline_uses(&self.movie.timeline).into_iter().collect(), |id| vec![id]);
        while let Some(i) = todo.pop() {
            let Some(c) = self.movie.characters.get(&i).filter(|_| seen.insert(i)) else { continue };
            if matches!(c.kind, Kind::Picture { .. }) {
                out.insert(i);
            }
            todo.extend(uses(c));
        }
        out
    }

    /// Draws one frame. With `inner`, the clips inside it play along.
    pub fn draw(&self, to: &mut Pixmap, at: Transform, id: Option<u32>, frame: usize, inner: Option<usize>) {
        match id {
            None => self.timeline(to, at, &self.movie.timeline, frame, NO_CHANGE, inner, 0),
            Some(id) => self.character(to, at, id, frame, NO_CHANGE, inner, frame as f64 / 100., 0),
        }
    }

    #[expect(clippy::too_many_arguments, reason = "they all change on the way down")]
    fn character(&self, to: &mut Pixmap, at: Transform, id: u32, frame: usize, change: ColorChange, inner: Option<usize>, ratio: f64, deep: usize) {
        let Some(c) = self.movie.characters.get(&id).filter(|_| deep <= DEEPEST) else { return };
        match &c.kind {
            Kind::Shape { groups, .. } => self.shape(to, at, (id, 0), || pieces(groups), &change),
            Kind::Morph { start, end, .. } => self.shape(to, at, (id, (ratio * 1000.).round() as u32), || pieces(&[morph_at(start, end, ratio)]), &change),
            Kind::Sprite(t) => self.timeline(to, at, t, frame, change, inner, deep),
            Kind::Text(t) => self.text(to, at, t, &change),
            Kind::Picture { width, height, .. } => {
                if let Some(p) = self.picture(id, &change) {
                    let size = Transform::from_scale(*width as f32 / p.width() as f32, *height as f32 / p.height() as f32);
                    to.draw_pixmap(0, 0, p.as_ref().as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() }, at.pre_concat(size), None);
                }
            }
            Kind::Font(_) => {}
        }
    }

    #[expect(clippy::too_many_arguments, reason = "they all change on the way down")]
    fn timeline(&self, to: &mut Pixmap, at: Transform, t: &Timeline, frame: usize, change: ColorChange, inner: Option<usize>, deep: usize) {
        let list = placed_at(t, frame);
        let one = |to: &mut Pixmap, p: &Placed, change: ColorChange| {
            let Some(id) = p.place.id.filter(|_| p.place.is_visible != Some(false)) else { return };
            let own = p.place.matrix.map_or(at, |m| at.pre_concat(transform(&m)));
            self.character(to, own, id, self.inner_frame(p, inner), change, inner, p.place.ratio.unwrap_or(0.), deep + 1);
        };
        let mut i = 0;
        while let Some(p) = list.get(i) {
            i += 1;
            let Some(clip) = p.place.clip.filter(|c| *c > 0) else {
                one(to, p, join(change, p.place.color));
                continue;
            };
            let (Some(mut inside), Some(mut mask)) = (Pixmap::new(to.width(), to.height()), Pixmap::new(to.width(), to.height())) else { return };
            while let Some(x) = list.get(i).filter(|x| x.place.depth <= clip) {
                one(&mut inside, x, join(change, x.place.color));
                i += 1;
            }
            one(&mut mask, p, ColorChange { mul: [0., 0., 0., 1.], add: [0., 0., 0., 255.] });
            inside.apply_mask(&Mask::from_pixmap(mask.as_ref(), MaskType::Alpha));
            to.draw_pixmap(0, 0, inside.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
    }

    fn shape(&self, to: &mut Pixmap, at: Transform, key: (u32, u32), make: impl FnOnce() -> Vec<Piece>, change: &ColorChange) {
        let known = self.made.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned();
        let list = known.unwrap_or_else(|| {
            let list = Arc::new(make());
            self.made.lock().unwrap_or_else(|e| e.into_inner()).insert(key, list.clone());
            list
        });
        for piece in list.iter() {
            let Some(path) = &piece.path else { continue };
            let fill = match &piece.look {
                Look::Fill(f) => f,
                Look::Line(l) => &l.fill,
            };
            let mut picture = None;
            let Some(shader) = self.shader(fill, change, &mut picture) else { continue };
            let paint = Paint { shader, anti_alias: true, ..Paint::default() };
            match &piece.look {
                Look::Fill(_) => to.fill_path(path, &paint, FillRule::EvenOdd, at, None),
                Look::Line(l) => {
                    let scale = (at.sx * at.sy - at.kx * at.ky).abs().sqrt();
                    let stroke = Stroke {
                        width: (l.width as f32).max(1. / if scale > 0. { scale } else { 1. }),
                        miter_limit: l.miter as f32,
                        line_cap: [LineCap::Round, LineCap::Butt, LineCap::Square][l.cap as usize],
                        line_join: [LineJoin::Round, LineJoin::Bevel, LineJoin::Miter][l.join as usize],
                        dash: None,
                    };
                    to.stroke_path(path, &paint, &stroke, at, None);
                }
            }
        }
    }

    fn shader<'a>(&self, f: &Fill, change: &ColorChange, picture: &'a mut Option<Arc<Pixmap>>) -> Option<Shader<'a>> {
        let g = match f {
            Fill::Solid(c) => return Some(Shader::SolidColor(color(c, change))),
            Fill::Picture { id, matrix, repeats, is_smooth } => {
                let Kind::Picture { width, height, .. } = &self.movie.characters.get(id)?.kind else { return None };
                let own = self.picture(*id, change)?;
                let (sx, sy) = (*width as f32 / own.width() as f32 / 20., *height as f32 / own.height() as f32 / 20.);
                let quality = if *is_smooth { FilterQuality::Bilinear } else { FilterQuality::Nearest };
                let at = transform(matrix).pre_scale(sx, sy);
                // without an empty edge the last pixels go on and on
                let (own, at) = if *repeats { (own, at) } else { (self.edged(*id, change, &own)?, at.pre_translate(-1., -1.)) };
                let p: &'a Pixmap = picture.insert(own);
                return Some(Pattern::new(p.as_ref(), if *repeats { SpreadMode::Repeat } else { SpreadMode::Pad }, quality, 1., at));
            }
            Fill::Gradient(g) => g,
        };
        let stops: Vec<GradientStop> = g.stops.iter().map(|(at, c)| GradientStop::new(at.clamp(0., 1.) as f32, color(c, change))).collect();
        let last = g.stops.last().map(|s| Shader::SolidColor(color(&s.1, change)));
        let [a, b, c, d, x, y] = g.matrix;
        let point = |x: f64, y: f64| Point::from_xy(x as f32, y as f32);
        let made = if g.is_radial {
            let size = a.hypot(b).max(c.hypot(d)) * GRADIENT;
            RadialGradient::new(point(x + a * GRADIENT * g.focus, y + b * GRADIENT * g.focus), 0., point(x, y), size.max(0.01) as f32, stops, SpreadMode::Pad, Transform::identity())
        } else {
            // the slant of a gradient that is not evenly scaled can not be shown exactly
            let ((px, py), (qx, qy)) = ((c * GRADIENT, d * GRADIENT), (a * GRADIENT, b * GRADIENT));
            let length = px * px + py * py;
            let k = (qx * px + qy * py) / if length > 0. { length } else { 1. };
            let (vx, vy) = (qx - k * px, qy - k * py);
            LinearGradient::new(point(x - vx, y - vy), point(x + vx, y + vy), stops, SpreadMode::Pad, Transform::identity())
        };
        made.or(last)
    }

    fn change_key(id: u32, change: &ColorChange) -> String {
        change.mul.iter().chain(&change.add).fold(id.to_string(), |s, v| format!("{s} {v:.2}"))
    }

    fn kept(&self, key: String, make: impl FnOnce() -> Option<Pixmap>) -> Option<Arc<Pixmap>> {
        if let Some(known) = self.tints.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Some(known.clone());
        }
        let new = Arc::new(make()?);
        let mut all = self.tints.lock().unwrap_or_else(|e| e.into_inner());
        if all.len() > MOST_TINTS {
            all.clear();
        }
        all.insert(key, new.clone());
        Some(new)
    }

    fn edged(&self, id: u32, change: &ColorChange, own: &Pixmap) -> Option<Arc<Pixmap>> {
        self.kept(format!("edge {}", Self::change_key(id, change)), || {
            let mut out = Pixmap::new(own.width() + 2, own.height() + 2)?;
            out.draw_pixmap(1, 1, own.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            Some(out)
        })
    }

    fn picture(&self, id: u32, change: &ColorChange) -> Option<Arc<Pixmap>> {
        let own = self.pictures.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned()?;
        if *change == NO_CHANGE {
            return Some(own);
        }
        self.kept(Self::change_key(id, change), || {
            let mut out = Pixmap::new(own.width(), own.height())?;
            for (to, from) in out.pixels_mut().iter_mut().zip(own.pixels()) {
                let c = from.demultiply();
                let side = |v: u8, i: usize| (v as f64 * change.mul[i] + if i < 3 || c.alpha() > 0 { change.add[i] } else { 0. }).clamp(0., 255.).round() as u8;
                *to = tiny_skia::ColorU8::from_rgba(side(c.red(), 0), side(c.green(), 1), side(c.blue(), 2), side(c.alpha(), 3)).premultiply();
            }
            Some(out)
        })
    }

    fn text(&self, to: &mut Pixmap, at: Transform, t: &TextField, change: &ColorChange) {
        let b = t.bounds;
        let room = tiny_skia::Rect::from_xywh(b.x as f32, b.y as f32, b.w as f32, b.h as f32).map(PathBuilder::from_rect);
        let (Some(path), Some(room), Some(mut clip)) = (text_path(t), room, Mask::new(to.width(), to.height())) else { return };
        clip.fill_path(&room, FillRule::Winding, true, at);
        let paint = Paint { shader: Shader::SolidColor(color(&t.color, change)), anti_alias: true, ..Paint::default() };
        to.fill_path(&path, &paint, FillRule::Winding, at, Some(&clip));
    }

    /// A shape as an SVG file, which drawing programs can open.
    pub fn svg(&self, id: u32, ratio: f64) -> Option<String> {
        let list = match &self.movie.characters.get(&id)?.kind {
            Kind::Shape { groups, .. } => pieces(groups),
            Kind::Morph { start, end, .. } => pieces(&[morph_at(start, end, ratio)]),
            _ => return None,
        };
        let line = list.iter().map(|p| if let Look::Line(l) = &p.look { l.width } else { 0. }).fold(0., f64::max);
        let b = self.bounds_at(id, 0, None, 0)?;
        let mut defs: Vec<String> = Vec::new();
        let mut paint = |f: &Fill, what: &str| -> String {
            let name = format!("f{}", defs.len());
            let matrix = |m: &Matrix| m.iter().map(|v| number_text(*v)).collect::<Vec<_>>().join(" ");
            match f {
                Fill::Solid(c) => return format!("\"{}\"{}", hex(c), if c[3] < 1. { format!(" {what}-opacity=\"{}\"", n(c[3])) } else { String::new() }),
                Fill::Picture { id, matrix: m, .. } => {
                    let own = self.picture(*id, &NO_CHANGE);
                    let (Some(png), Some(Kind::Picture { width, height, .. })) = (own.and_then(|p| p.encode_png().ok()), self.movie.characters.get(id).map(|c| &c.kind)) else { return "\"none\"".into() };
                    let size = format!("width=\"{width}\" height=\"{height}\"");
                    let m = [m[0] / 20., m[1] / 20., m[2] / 20., m[3] / 20., m[4], m[5]];
                    defs.push(format!("<pattern id=\"{name}\" patternUnits=\"userSpaceOnUse\" {size} patternTransform=\"matrix({})\"><image {size} preserveAspectRatio=\"none\" href=\"data:image/png;base64,{}\"/></pattern>", matrix(&m), base64(&png)));
                }
                Fill::Gradient(g) => {
                    let stops: String = g.stops.iter().map(|(at, c)| format!("<stop offset=\"{}\" stop-color=\"{}\" stop-opacity=\"{}\"/>", n(*at), hex(c), n(c[3]))).collect();
                    let (tag, place) = if g.is_radial { ("radialGradient", format!("cx=\"0\" cy=\"0\" r=\"{GRADIENT}\" fx=\"{}\" fy=\"0\"", n(g.focus * GRADIENT))) } else { ("linearGradient", format!("x1=\"-{GRADIENT}\" x2=\"{GRADIENT}\" y1=\"0\" y2=\"0\"")) };
                    defs.push(format!("<{tag} id=\"{name}\" gradientUnits=\"userSpaceOnUse\" {place} gradientTransform=\"matrix({})\">{stops}</{tag}>", matrix(&g.matrix)));
                }
            }
            format!("\"url(#{name})\"")
        };
        let body: String = list
            .iter()
            .map(|p| match &p.look {
                Look::Fill(f) => format!("<path fill-rule=\"evenodd\" fill={} d=\"{}\"/>", paint(f, "fill"), path_text(&p.parts)),
                Look::Line(l) => format!("<path fill=\"none\" stroke={} stroke-width=\"{}\" stroke-linecap=\"{}\" stroke-linejoin=\"{}\" d=\"{}\"/>", paint(&l.fill, "stroke"), n(l.width), cap_name(l.cap), join_name(l.join), path_text(&p.parts)),
            })
            .collect();
        let size = [b.x - line / 2., b.y - line / 2., b.w + line, b.h + line].map(n);
        let defs = if defs.is_empty() { String::new() } else { format!("<defs>{}</defs>", defs.concat()) };
        Some(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{}\" width=\"{}\" height=\"{}\">{defs}{body}</svg>", size.join(" "), size[2], size[3]))
    }
}

/// A sign of a font in white, in a picture with room around it, like the website shows it.
pub fn draw_glyph(groups: &[EdgeGroup], width: u32, height: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(width, height)?;
    let scale = (width as f32 / 1224.).min(height as f32 / 1350.);
    let at = Transform::from_row(scale, 0., 0., scale, 100. * scale + (width as f32 - 1224. * scale) / 2., 1000. * scale + (height as f32 - 1350. * scale) / 2.);
    let paint = Paint { shader: Shader::SolidColor(Color::from_rgba8(236, 232, 244, 255)), anti_alias: true, ..Paint::default() };
    for p in pieces(groups) {
        if let Some(path) = &p.path {
            out.fill_path(path, &paint, FillRule::EvenOdd, at, None);
        }
    }
    Some(out)
}

fn cap_name(cap: Cap) -> &'static str {
    ["round", "butt", "square"][cap as usize]
}
fn join_name(join: Join) -> &'static str {
    ["round", "bevel", "miter"][join as usize]
}

fn hex(c: &Rgba) -> String {
    let [r, g, b, _] = c.map(|v| v.round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn base64(data: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let v = (c[0] as u32) << 16 | (c.get(1).copied().unwrap_or(0) as u32) << 8 | c.get(2).copied().unwrap_or(0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { SIGNS[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Writes an animation as a GIF file, one frame after the other.
pub struct Gif<W: std::io::Write> {
    encoder: gif::Encoder<W>,
    size: (u16, u16),
    time: f64,
    written: f64,
}

impl<W: std::io::Write> Gif<W> {
    pub fn new(to: W, width: u32, height: u32) -> anyhow::Result<Gif<W>> {
        let size = (u16::try_from(width)?, u16::try_from(height)?);
        let mut encoder = gif::Encoder::new(to, size.0, size.1, &[])?;
        encoder.set_repeat(gif::Repeat::Infinite)?;
        Ok(Gif { encoder, size, time: 0., written: 0. })
    }

    pub fn add(&mut self, picture: &Pixmap, seconds: f64) -> anyhow::Result<()> {
        // a pixel of a GIF is there or not, nothing in between
        let mut pixels: Vec<u8> = picture.pixels().iter().map(|p| p.demultiply()).flat_map(|c| if c.alpha() > 127 { [c.red(), c.green(), c.blue(), 255] } else { [0; 4] }).collect();
        let mut frame = gif::Frame::from_rgba_speed(self.size.0, self.size.1, &mut pixels, 10);
        // a GIF counts in hundredths of a second, so the rounding is spread over the frames
        self.time += seconds * 100.;
        let delay = self.time.round() - self.written;
        self.written += delay;
        (frame.delay, frame.dispose) = (delay as u16, gif::DisposalMethod::Background);
        Ok(self.encoder.write_frame(&frame)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(size: f64, right: usize, fill: Fill) -> EdgeGroup {
        let p = [(0., 0.), (size, 0.), (size, size), (0., size)];
        let edge = |i: usize| Edge { from: p[i], middle: (0., 0.), to: p[(i + 1) % 4], is_curve: false, left: 0, right, line: 0 };
        // in a strange order, as the files have them
        EdgeGroup { fills: vec![fill], lines: Vec::new(), edges: [2, 0, 3, 1].map(edge).to_vec() }
    }

    fn movie(list: Vec<(u32, Kind)>) -> Painter {
        let characters = list.into_iter().map(|(id, kind)| (id, Arc::new(Character { id, name: String::new(), size: 0, kind }))).collect();
        Painter::new(Arc::new(Movie { characters, ..Movie::default() }))
    }

    fn placed(id: u32, depth: u32, x: f64, clip: Option<u32>) -> Step {
        Step::Place(Box::new(Place { id: Some(id), depth, clip, matrix: Some([1., 0., 0., 1., x, 0.]), ..Place::default() }))
    }

    #[test]
    fn loose_edges_become_one_outline() {
        let list = pieces(&[square(10., 1, Fill::Solid([255., 0., 0., 1.]))]);
        assert_eq!(path_text(&list[0].parts), "M10 10L0 10L0 0L10 0L10 10Z");
    }

    #[test]
    fn a_mask_cuts_what_is_above_it() {
        let red = Fill::Solid([255., 0., 0., 1.]);
        let bounds = Rect { x: 0., y: 0., w: 10., h: 10. };
        let clip = Timeline { frames: vec![vec![placed(2, 1, 0., Some(5)), placed(1, 2, 5., None)], vec![Step::Remove(1)]], labels: Vec::new() };
        let p = movie(vec![(1, Kind::Shape { bounds, groups: vec![square(10., 1, red.clone())] }), (2, Kind::Shape { bounds, groups: vec![square(10., 1, red)] }), (3, Kind::Sprite(clip))]);
        let draw = |frame| {
            let mut out = Pixmap::new(20, 10).unwrap();
            p.draw(&mut out, Transform::identity(), Some(3), frame, None);
            [2, 7, 12].map(|x| out.pixel(x, 5).unwrap().alpha())
        };
        assert_eq!((draw(0), draw(1)), ([0, 255, 0], [0, 255, 255]));
        assert_eq!((p.all_bounds(Some(3), false, true).unwrap().x, p.frames(Some(3)), p.longest(Some(3))), (5., 2, 2));
    }

    #[test]
    fn a_clip_that_holds_itself_ends() {
        let p = movie(vec![(1, Kind::Sprite(Timeline { frames: vec![vec![placed(1, 1, 1., None)]], labels: Vec::new() }))]);
        p.draw(&mut Pixmap::new(4, 4).unwrap(), Transform::identity(), Some(1), 0, Some(3));
        assert!(p.longest(Some(1)) == 1 && p.needs(Some(1)).is_empty() && p.all_bounds(Some(1), true, false).is_none());
    }

    #[test]
    fn html_becomes_plain_text() {
        let t = |text: &str| plain_text(&TextField { bounds: Rect::default(), text: text.into(), font: String::new(), height: 12., color: [0.; 4], align: Align::Left, is_multiline: false, is_html: true, variable: String::new() });
        assert_eq!((t("<p>a &amp; b</p><p>c<br/>d</p>"), t("x < y")), ("a & b\nc\nd".into(), "x < y".into()));
        assert_eq!([base64(b"a"), base64(b"ab"), base64(b"abc")], ["YQ==", "YWI=", "YWJj"]);
    }
}
