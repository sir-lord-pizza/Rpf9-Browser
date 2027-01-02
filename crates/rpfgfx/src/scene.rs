//! Works out what to draw of a menu, and where. The desktop app and the website paint that with their own tools.
use crate::abc::number_text;
use crate::swf::{Cap, Character, ColorChange, Edge, EdgeGroup, Fill, Gradient, Join, Kind, Line, Matrix, Movie, Place, Rect, Rgba, SAME, Step, TextField, Timeline};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::Arc;

/// How deep things can be inside each other. A broken file can hold itself.
const DEEPEST: usize = 20;
/// Half the size of a gradient in the file.
const GRADIENT: f64 = 819.2;

pub type At = (f64, f64);

#[derive(Clone, Copy)]
pub enum Part {
    Move(At),
    Line(At),
    Curve(At, At),
    Close,
}

/// An outline with what fills it, or the line that goes along it.
pub struct Piece {
    pub parts: Vec<Part>,
    pub look: Look,
}

pub enum Look {
    Fill(Fill),
    Line(Line),
}

impl Look {
    pub fn fill(&self) -> &Fill {
        match self {
            Look::Fill(f) => f,
            Look::Line(l) => &l.fill,
        }
    }
}

/// Something to paint. `at` says where, and `change` what happens to its colors.
pub enum Op {
    /// The pieces of a shape. Only a morph has a `ratio`, in parts of a thousand.
    Shape { id: u32, ratio: u32, at: Matrix, change: ColorChange },
    Picture { id: u32, at: Matrix, change: ColorChange },
    Text { id: u32, at: Matrix, change: ColorChange },
    /// Shows `inside` only where `mask` is.
    Masked { inside: Vec<Op>, mask: Vec<Op> },
}

/// Where a gradient goes from and to.
pub enum Span {
    Linear(At, At),
    /// The brightest place, the middle, and the size.
    Radial(At, At, f64),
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

/// A number for a path, which needs no more than two digits.
pub fn round(v: f64) -> f64 {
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

/// The same outline, as SVG writes it.
pub fn path_text(parts: &[Part]) -> String {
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

pub fn pieces(groups: &[EdgeGroup]) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut add = |parts, look| out.push(Piece { parts, look });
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

impl ColorChange {
    pub fn is_none(&self) -> bool {
        *self == NO_CHANGE
    }
}

fn join(a: ColorChange, b: Option<ColorChange>) -> ColorChange {
    match b {
        None => a,
        Some(b) => ColorChange { mul: std::array::from_fn(|i| a.mul[i] * b.mul[i]), add: std::array::from_fn(|i| a.add[i] + b.add[i] * a.mul[i]) },
    }
}

/// First `b`, and then `a`.
pub fn both(a: &Matrix, b: &Matrix) -> Matrix {
    [a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5]]
}

impl Gradient {
    pub fn span(&self) -> Span {
        let [a, b, c, d, x, y] = self.matrix;
        if self.is_radial {
            let size = a.hypot(b).max(c.hypot(d)) * GRADIENT;
            return Span::Radial((x + a * GRADIENT * self.focus, y + b * GRADIENT * self.focus), (x, y), size.max(0.01));
        }
        // the slant of a gradient that is not evenly scaled can not be shown exactly
        let ((px, py), (qx, qy)) = ((c * GRADIENT, d * GRADIENT), (a * GRADIENT, b * GRADIENT));
        let length = px * px + py * py;
        let k = (qx * px + qy * py) / if length > 0. { length } else { 1. };
        let (vx, vy) = (qx - k * px, qy - k * py);
        Span::Linear((x - vx, y - vy), (x + vx, y + vy))
    }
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

/// The things of one menu, and how they are put together.
pub struct Scene {
    pub movie: Arc<Movie>,
}

impl Scene {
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
        fn look(p: &Scene, id: Option<u32>, known: &mut HashMap<Option<u32>, usize>) -> usize {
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

    /// The pieces of a shape, or of a morph at a place from 0 to 1.
    fn pieces_at(&self, id: u32, ratio: f64) -> Option<Vec<Piece>> {
        match &self.movie.characters.get(&id)?.kind {
            Kind::Shape { groups, .. } => Some(pieces(groups)),
            Kind::Morph { start, end, .. } => Some(pieces(&[morph_at(start, end, ratio)])),
            _ => None,
        }
    }

    /// The pieces that an [`Op::Shape`] is about.
    pub fn pieces(&self, id: u32, ratio: u32) -> Vec<Piece> {
        self.pieces_at(id, ratio as f64 / 1000.).unwrap_or_default()
    }

    /// What to paint for one frame. With `inner`, the clips inside it play along.
    pub fn frame(&self, id: Option<u32>, frame: usize, inner: Option<usize>) -> Vec<Op> {
        let (mut out, here) = (Vec::new(), Here { at: SAME, change: NO_CHANGE, deep: 0 });
        match id {
            None => self.timeline(&mut out, &self.movie.timeline, frame, inner, &here),
            Some(id) => self.character(&mut out, id, frame, inner, frame as f64 / 100., here),
        }
        out
    }

    fn character(&self, out: &mut Vec<Op>, id: u32, frame: usize, inner: Option<usize>, ratio: f64, here: Here) {
        let Some(c) = self.movie.characters.get(&id).filter(|_| here.deep <= DEEPEST) else { return };
        let Here { at, change, .. } = here;
        match &c.kind {
            Kind::Shape { .. } => out.push(Op::Shape { id, ratio: 0, at, change }),
            Kind::Morph { .. } => out.push(Op::Shape { id, ratio: (ratio * 1000.).round() as u32, at, change }),
            Kind::Sprite(t) => self.timeline(out, t, frame, inner, &here),
            Kind::Text(_) => out.push(Op::Text { id, at, change }),
            Kind::Picture { .. } => out.push(Op::Picture { id, at, change }),
            Kind::Font(_) => {}
        }
    }

    fn timeline(&self, out: &mut Vec<Op>, t: &Timeline, frame: usize, inner: Option<usize>, here: &Here) {
        let list = placed_at(t, frame);
        let one = |out: &mut Vec<Op>, p: &Placed, change: ColorChange| {
            let Some(id) = p.place.id.filter(|_| p.place.is_visible != Some(false)) else { return };
            let at = p.place.matrix.map_or(here.at, |m| both(&here.at, &m));
            self.character(out, id, self.inner_frame(p, inner), inner, p.place.ratio.unwrap_or(0.), Here { at, change, deep: here.deep + 1 });
        };
        let mut rest = list.iter().peekable();
        while let Some(p) = rest.next() {
            let Some(clip) = p.place.clip.filter(|c| *c > 0) else {
                one(out, p, join(here.change, p.place.color));
                continue;
            };
            let (mut inside, mut mask) = (Vec::new(), Vec::new());
            while let Some(x) = rest.next_if(|x| x.place.depth <= clip) {
                one(&mut inside, x, join(here.change, x.place.color));
            }
            one(&mut mask, p, ColorChange { mul: [0., 0., 0., 1.], add: [0., 0., 0., 255.] });
            out.push(Op::Masked { inside, mask });
        }
    }

    /// A shape as an SVG file, which drawing programs can open. `picture` gives the address of a picture.
    pub fn svg(&self, id: u32, ratio: f64, picture: impl Fn(u32) -> Option<String>) -> Option<String> {
        let list = self.pieces_at(id, ratio)?;
        let line = list.iter().map(|p| if let Look::Line(l) = &p.look { l.width } else { 0. }).fold(0., f64::max);
        let b = self.bounds_at(id, 0, None, 0)?;
        let mut defs: Vec<String> = Vec::new();
        let mut paint = |f: &Fill, what: &str| -> String {
            let name = format!("f{}", defs.len());
            let matrix = |m: &Matrix| m.iter().map(|v| number_text(*v)).collect::<Vec<_>>().join(" ");
            match f {
                Fill::Solid(c) => return format!("\"{}\"{}", hex(c), if c[3] < 1. { format!(" {what}-opacity=\"{}\"", n(c[3])) } else { String::new() }),
                Fill::Picture { id, matrix: m, .. } => {
                    let (Some(address), Some(Kind::Picture { width, height, .. })) = (picture(*id), self.movie.characters.get(id).map(|c| &c.kind)) else { return "\"none\"".into() };
                    let size = format!("width=\"{width}\" height=\"{height}\"");
                    let m = [m[0] / 20., m[1] / 20., m[2] / 20., m[3] / 20., m[4], m[5]];
                    defs.push(format!("<pattern id=\"{name}\" patternUnits=\"userSpaceOnUse\" {size} patternTransform=\"matrix({})\"><image {size} preserveAspectRatio=\"none\" href=\"{address}\"/></pattern>", matrix(&m)));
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

/// What everything inside a clip gets from it.
struct Here {
    at: Matrix,
    change: ColorChange,
    deep: usize,
}

pub fn cap_name(cap: Cap) -> &'static str {
    ["round", "butt", "square"][cap as usize]
}

pub fn join_name(join: Join) -> &'static str {
    ["round", "bevel", "miter"][join as usize]
}

fn hex(c: &Rgba) -> String {
    let [r, g, b, _] = c.map(|v| v.round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

