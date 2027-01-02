//! Paints menus without a browser.
use crate::scene::{At, Look, Op, Part, Piece, Scene, Span, pieces, plain_text, round};
use crate::swf::{Align, ColorChange, EdgeGroup, Fill, Kind, Matrix, Movie, Rgba, TextField};
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, LazyLock, Mutex};
use tiny_skia::{Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Mask, MaskType, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapPaint, Point, RadialGradient, Shader, SpreadMode, Stroke, Transform};

pub use tiny_skia;

const MOST_TINTS: usize = 60;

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

fn color(c: &Rgba, change: &ColorChange) -> Color {
    let side = |i: usize| ((c[i] * change.mul[i] + change.add[i]).clamp(0., 255.).round() / 255.) as f32;
    let alpha = (c[3] * change.mul[3] + change.add[3] / 255.).clamp(0., 1.) as f32;
    Color::from_rgba(side(0), side(1), side(2), alpha).unwrap_or(Color::TRANSPARENT)
}

fn transform(m: &Matrix) -> Transform {
    let [a, b, c, d, x, y] = m.map(|v| v as f32);
    Transform::from_row(a, b, c, d, x, y)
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

/// The pieces of a shape, each with its path.
type Shapes = Vec<(Piece, Option<Path>)>;

/// Draws the things of one menu. It keeps the outlines, so drawing something again is fast.
pub struct Painter {
    scene: Scene,
    /// The textures by the number of the picture that they are for.
    pub pictures: Mutex<Pictures>,
    made: Mutex<HashMap<(u32, u32), Arc<Shapes>>>,
    tints: Mutex<HashMap<String, Arc<Pixmap>>>,
}

impl Deref for Painter {
    type Target = Scene;
    fn deref(&self) -> &Scene {
        &self.scene
    }
}

impl Painter {
    pub fn new(movie: Arc<Movie>) -> Painter {
        Painter { scene: Scene { movie }, pictures: Mutex::default(), made: Mutex::default(), tints: Mutex::default() }
    }

    /// Draws one frame. With `inner`, the clips inside it play along.
    pub fn draw(&self, to: &mut Pixmap, at: Transform, id: Option<u32>, frame: usize, inner: Option<usize>) {
        self.paint(to, at, &self.frame(id, frame, inner));
    }

    fn paint(&self, to: &mut Pixmap, from: Transform, list: &[Op]) {
        for op in list {
            match op {
                Op::Shape { id, ratio, at, change } => self.shape(to, from.pre_concat(transform(at)), (*id, *ratio), change),
                Op::Text { id, at, change } => {
                    if let Some(Kind::Text(t)) = self.movie.characters.get(id).map(|c| &c.kind) {
                        self.text(to, from.pre_concat(transform(at)), t, change);
                    }
                }
                Op::Picture { id, at, change } => {
                    if let (Some(p), Some(Kind::Picture { width, height, .. })) = (self.picture(*id, change), self.movie.characters.get(id).map(|c| &c.kind)) {
                        let size = Transform::from_scale(*width as f32 / p.width() as f32, *height as f32 / p.height() as f32);
                        to.draw_pixmap(0, 0, p.as_ref().as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() }, from.pre_concat(transform(at)).pre_concat(size), None);
                    }
                }
                Op::Masked { inside, mask } => {
                    let (Some(mut shown), Some(mut cover)) = (Pixmap::new(to.width(), to.height()), Pixmap::new(to.width(), to.height())) else { return };
                    self.paint(&mut shown, from, inside);
                    self.paint(&mut cover, from, mask);
                    shown.apply_mask(&Mask::from_pixmap(cover.as_ref(), MaskType::Alpha));
                    to.draw_pixmap(0, 0, shown.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                }
            }
        }
    }

    fn shape(&self, to: &mut Pixmap, at: Transform, key: (u32, u32), change: &ColorChange) {
        let known = self.made.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned();
        let list = known.unwrap_or_else(|| {
            let list = self.pieces(key.0, key.1).into_iter().map(|p| (path_of(&p.parts), p)).map(|(path, p)| (p, path)).collect();
            let list: Arc<Shapes> = Arc::new(list);
            self.made.lock().unwrap_or_else(|e| e.into_inner()).insert(key, list.clone());
            list
        });
        for (piece, path) in list.iter() {
            let Some(path) = path else { continue };
            let mut picture = None;
            let Some(shader) = self.shader(piece.look.fill(), change, &mut picture) else { continue };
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
        let point = |at: (f64, f64)| Point::from_xy(at.0 as f32, at.1 as f32);
        let made = match g.span() {
            Span::Radial(focus, middle, size) => RadialGradient::new(point(focus), 0., point(middle), size as f32, stops, SpreadMode::Pad, Transform::identity()),
            Span::Linear(from, to) => LinearGradient::new(point(from), point(to), stops, SpreadMode::Pad, Transform::identity()),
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
        if change.is_none() {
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

    /// A shape as an SVG file, with its pictures in it.
    pub fn svg(&self, id: u32, ratio: f64) -> Option<String> {
        let picture = |id| {
            let png = self.pictures.lock().unwrap_or_else(|e| e.into_inner()).get(&id)?.encode_png().ok()?;
            Some(format!("data:image/png;base64,{}", base64(&png)))
        };
        self.scene.svg(id, ratio, picture)
    }
}

/// A sign of a font in white, in a picture with room around it, like the website shows it.
pub fn draw_glyph(groups: &[EdgeGroup], width: u32, height: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(width, height)?;
    let scale = (width as f32 / 1224.).min(height as f32 / 1350.);
    let at = Transform::from_row(scale, 0., 0., scale, 100. * scale + (width as f32 - 1224. * scale) / 2., 1000. * scale + (height as f32 - 1350. * scale) / 2.);
    let paint = Paint { shader: Shader::SolidColor(Color::from_rgba8(236, 232, 244, 255)), anti_alias: true, ..Paint::default() };
    for p in pieces(groups) {
        if let Some(path) = path_of(&p.parts) {
            out.fill_path(&path, &paint, FillRule::EvenOdd, at, None);
        }
    }
    Some(out)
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
    use crate::scene::path_text;
    use crate::swf::{Character, Edge, Place, Rect, Step, Timeline};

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
