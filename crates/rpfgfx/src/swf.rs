//! Reads a menu (`.gfx`), which is a Flash movie of Scaleform. Works like `src/lib/gfx/swf.ts` of the website.
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::Arc;

const TWIPS: f64 = 20.;

/// The six numbers of a place: how x and y grow, and where it starts.
pub type Matrix = [f64; 6];
/// Red, green and blue from 0 to 255, and how solid it is from 0 to 1.
pub type Rgba = [f64; 4];

pub const SAME: Matrix = [1., 0., 0., 1., 0., 0.];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorChange {
    pub mul: Rgba,
    pub add: Rgba,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub is_radial: bool,
    pub matrix: Matrix,
    pub stops: Vec<(f64, Rgba)>,
    pub focus: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(Rgba),
    Gradient(Gradient),
    Picture { id: u32, matrix: Matrix, repeats: bool, is_smooth: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cap {
    Round,
    Butt,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Join {
    Round,
    Bevel,
    Miter,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub width: f64,
    pub fill: Fill,
    pub cap: Cap,
    pub join: Join,
    pub miter: f64,
}

/// A part of an outline, with the middle point of its curve, and what is on both sides of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub from: (f64, f64),
    pub middle: (f64, f64),
    pub to: (f64, f64),
    pub is_curve: bool,
    pub left: usize,
    pub right: usize,
    pub line: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EdgeGroup {
    pub fills: Vec<Fill>,
    pub lines: Vec<Line>,
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, Default)]
pub struct Place {
    pub depth: u32,
    pub is_move: bool,
    pub id: Option<u32>,
    pub class: Option<String>,
    pub matrix: Option<Matrix>,
    pub color: Option<ColorChange>,
    pub ratio: Option<f64>,
    pub name: Option<String>,
    /// It is a mask for everything up to this depth.
    pub clip: Option<u32>,
    pub blend: Option<u8>,
    pub is_visible: Option<bool>,
    pub filters: Option<Vec<&'static str>>,
}

#[derive(Clone, Debug)]
pub enum Step {
    Place(Box<Place>),
    Remove(u32),
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    pub frames: Vec<Vec<Step>>,
    pub labels: Vec<(usize, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Clone, Debug)]
pub struct TextField {
    pub bounds: Rect,
    pub text: String,
    pub font: String,
    pub height: f64,
    pub color: Rgba,
    pub align: Align,
    pub is_multiline: bool,
    pub is_html: bool,
    pub variable: String,
}

pub struct Font {
    pub is_bold: bool,
    pub is_italic: bool,
    pub codes: Vec<u16>,
    pub advances: Vec<f64>,
    data: Vec<u8>,
    /// Where each sign starts and ends in `data`.
    offsets: Vec<usize>,
}

impl Font {
    /// The size that the signs are drawn in.
    pub const EM: f64 = 1024.;

    pub fn glyph(&self, i: usize) -> Result<Vec<EdgeGroup>> {
        let (Some(from), Some(to)) = (self.offsets.get(i), self.offsets.get(i + 1)) else { return Ok(Vec::new()) };
        if to <= from {
            return Ok(Vec::new());
        }
        let data = self.data.get(*from..*to).context("it ends too early")?;
        edges(&mut Reader::new(data), 0, EdgeGroup { fills: vec![Fill::Solid([236., 232., 244., 1.])], ..EdgeGroup::default() })
    }
}

pub enum Kind {
    Shape { bounds: Rect, groups: Vec<EdgeGroup> },
    Morph { bounds: Rect, end_bounds: Rect, start: EdgeGroup, end: EdgeGroup },
    Sprite(Timeline),
    Picture { file: String, width: u32, height: u32 },
    Text(TextField),
    Font(Font),
}

/// One thing in a menu that can be drawn or used by another one.
pub struct Character {
    pub id: u32,
    pub name: String,
    pub size: usize,
    pub kind: Kind,
}

/// Something that this reader has no use for.
pub struct OtherTag {
    pub kind: u16,
    pub index: usize,
    pub data: Vec<u8>,
    pub id: Option<u16>,
}

#[derive(Default)]
pub struct Movie {
    pub version: u8,
    pub stage: Rect,
    pub rate: f64,
    pub background: Option<Rgba>,
    pub timeline: Timeline,
    pub characters: BTreeMap<u32, Arc<Character>>,
    /// The thing that each class is for.
    pub classes: HashMap<String, u32>,
    pub main_class: String,
    pub code: Vec<(String, Vec<u8>)>,
    pub others: Vec<OtherTag>,
    pub problems: Vec<String>,
}

pub struct Reader<'a> {
    d: &'a [u8],
    at: usize,
    bit: u32,
}

impl<'a> Reader<'a> {
    pub fn new(d: &'a [u8]) -> Reader<'a> {
        Reader { d, at: 0, bit: 0 }
    }

    fn left(&self) -> usize {
        self.d.len().saturating_sub(self.at)
    }

    fn align(&mut self) {
        if self.bit > 0 {
            (self.bit, self.at) = (0, self.at + 1);
        }
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        self.align();
        let out = self.at.checked_add(n).and_then(|end| self.d.get(self.at..end)).context("it ends too early")?;
        self.at += n;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into()?))
    }
    fn s16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into()?))
    }

    fn bits(&mut self, n: u32) -> Result<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.d.get(self.at).context("it ends too early")?;
            v = v << 1 | (byte >> (7 - self.bit)) as u32 & 1;
            self.bit += 1;
            if self.bit == 8 {
                (self.bit, self.at) = (0, self.at + 1);
            }
        }
        Ok(v)
    }
    fn flag(&mut self) -> Result<bool> {
        Ok(self.bits(1)? == 1)
    }
    fn sbits(&mut self, n: u32) -> Result<f64> {
        let v = self.bits(n)?;
        Ok(if n > 0 { ((v << (32 - n)) as i32 >> (32 - n)) as f64 } else { 0. })
    }

    fn text(&mut self) -> Result<String> {
        self.align();
        let rest = self.d.get(self.at..).unwrap_or_default();
        let end = rest.iter().position(|b| *b == 0).context("a text does not end")?;
        self.at += end + 1;
        Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
    fn short_text(&mut self) -> Result<String> {
        let n = self.u8()? as usize;
        let text = String::from_utf8_lossy(self.bytes(n)?).into_owned();
        Ok(text.strip_suffix('\0').map(str::to_owned).unwrap_or(text))
    }

    fn rect(&mut self) -> Result<Rect> {
        self.align();
        let n = self.bits(5)?;
        let mut side = || Ok::<f64, anyhow::Error>(self.sbits(n)? / TWIPS);
        let (x0, x1, y0, y1) = (side()?, side()?, side()?, side()?);
        self.align();
        Ok(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
    }

    fn matrix(&mut self) -> Result<Matrix> {
        self.align();
        let mut m = SAME;
        for (a, b) in [(0, 3), (1, 2)] {
            if self.flag()? {
                let n = self.bits(5)?;
                m[a] = self.sbits(n)? / 65536.;
                m[b] = self.sbits(n)? / 65536.;
            }
        }
        let n = self.bits(5)?;
        m[4] = self.sbits(n)? / TWIPS;
        m[5] = self.sbits(n)? / TWIPS;
        self.align();
        Ok(m)
    }

    fn color(&mut self, has_alpha: bool) -> Result<Rgba> {
        Ok([self.u8()? as f64, self.u8()? as f64, self.u8()? as f64, if has_alpha { self.u8()? as f64 / 255. } else { 1. }])
    }

    fn color_change(&mut self, has_alpha: bool) -> Result<ColorChange> {
        self.align();
        let (add, mul) = (self.flag()?, self.flag()?);
        let n = self.bits(4)?;
        let mut four = |scale: f64, none: f64| -> Result<Rgba> { Ok([self.sbits(n)? / scale, self.sbits(n)? / scale, self.sbits(n)? / scale, if has_alpha { self.sbits(n)? / scale } else { none }]) };
        let out = ColorChange { mul: if mul { four(256., 1.)? } else { [1.; 4] }, add: if add { four(1., 0.)? } else { [0.; 4] } };
        self.align();
        Ok(out)
    }
}

fn gradient(r: &mut Reader, kind: u8, has_alpha: bool) -> Result<Fill> {
    let matrix = r.matrix()?;
    let n = r.u8()? & 15;
    let stops = (0..n).map(|_| Ok((r.u8()? as f64 / 255., r.color(has_alpha)?))).collect::<Result<_>>()?;
    let focus = if kind == 0x13 { r.s16()? as f64 / 256. } else { 0. };
    Ok(Fill::Gradient(Gradient { is_radial: kind != 0x10, matrix, stops, focus }))
}

fn fill(r: &mut Reader, has_alpha: bool) -> Result<Fill> {
    match r.u8()? {
        0 => Ok(Fill::Solid(r.color(has_alpha)?)),
        kind @ (0x10 | 0x12 | 0x13) => gradient(r, kind, has_alpha),
        kind @ 0x40..=0x43 => Ok(Fill::Picture { id: r.u16()? as u32, matrix: r.matrix()?, repeats: kind & 1 == 0, is_smooth: kind < 0x42 }),
        kind => bail!("a fill of unknown kind {kind}"),
    }
}

/// How a line ends and turns, and whether it has a fill of its own.
fn line_flags(r: &mut Reader) -> Result<(Cap, Join, f64, bool)> {
    let cap = [Cap::Round, Cap::Butt, Cap::Square, Cap::Round][r.bits(2)? as usize];
    let join = [Join::Round, Join::Bevel, Join::Miter, Join::Round][r.bits(2)? as usize];
    let has_fill = r.flag()?;
    r.bits(11)?;
    Ok((cap, join, if join == Join::Miter { r.u16()? as f64 / 256. } else { 3. }, has_fill))
}

fn styles(r: &mut Reader, version: u8) -> Result<EdgeGroup> {
    let many = |r: &mut Reader| -> Result<u16> {
        let n = r.u8()? as u16;
        if n == 255 && version > 1 { r.u16() } else { Ok(n) }
    };
    let has_alpha = version > 2;
    let fills = (0..many(r)?).map(|_| fill(r, has_alpha)).collect::<Result<_>>()?;
    let one = |r: &mut Reader| {
        let width = r.u16()? as f64 / TWIPS;
        if version < 4 {
            return Ok(Line { width, fill: Fill::Solid(r.color(has_alpha)?), cap: Cap::Round, join: Join::Round, miter: 3. });
        }
        let (cap, join, miter, has_fill) = line_flags(r)?;
        Ok(Line { width, cap, join, miter, fill: if has_fill { fill(r, true)? } else { Fill::Solid(r.color(true)?) } })
    };
    let lines = (0..many(r)?).map(|_| one(r)).collect::<Result<_>>()?;
    Ok(EdgeGroup { fills, lines, edges: Vec::new() })
}

/// Version 0 has no styles of its own: signs of a font, and the end of a morph.
fn edges(r: &mut Reader, version: u8, first: EdgeGroup) -> Result<Vec<EdgeGroup>> {
    r.align();
    let mut groups = vec![first];
    let (mut fill_bits, mut line_bits) = (r.bits(4)?, r.bits(4)?);
    let (mut x, mut y, mut left, mut right, mut line) = (0., 0., 0, 0, 0);
    loop {
        if !r.flag()? {
            let what = r.bits(5)?;
            if what == 0 {
                break;
            }
            if what & 1 != 0 {
                let n = r.bits(5)?;
                (x, y) = (r.sbits(n)?, r.sbits(n)?);
            }
            if what & 2 != 0 {
                left = r.bits(fill_bits)? as usize;
            }
            if what & 4 != 0 {
                right = r.bits(fill_bits)? as usize;
            }
            if what & 8 != 0 {
                line = r.bits(line_bits)? as usize;
            }
            if what & 16 != 0 {
                groups.push(styles(r, version)?);
                r.align();
                (fill_bits, line_bits) = (r.bits(4)?, r.bits(4)?);
            }
            continue;
        }
        let from = (x, y);
        let is_straight = r.flag()?;
        let n = r.bits(4)? + 2;
        let middle = if is_straight {
            if r.flag()? {
                x += r.sbits(n)?;
                y += r.sbits(n)?;
            } else if r.flag()? {
                y += r.sbits(n)?;
            } else {
                x += r.sbits(n)?;
            }
            ((from.0 + x) / 2., (from.1 + y) / 2.)
        } else {
            let middle = (x + r.sbits(n)?, y + r.sbits(n)?);
            x = middle.0 + r.sbits(n)?;
            y = middle.1 + r.sbits(n)?;
            middle
        };
        let own = |p: (f64, f64)| (p.0 / TWIPS, p.1 / TWIPS);
        let edge = Edge { from: own(from), middle: own(middle), to: own((x, y)), is_curve: !is_straight, left, right, line };
        groups.last_mut().context("no group")?.edges.push(edge);
    }
    r.align();
    Ok(groups)
}

fn shape(r: &mut Reader, version: u8) -> Result<Kind> {
    let bounds = r.rect()?;
    if version == 4 {
        r.rect()?;
        r.u8()?;
    }
    let first = styles(r, version)?;
    Ok(Kind::Shape { bounds, groups: edges(r, version, first)? })
}

fn morph(r: &mut Reader, is_second: bool) -> Result<Kind> {
    let (bounds, end_bounds) = (r.rect()?, r.rect()?);
    if is_second {
        r.rect()?;
        r.rect()?;
        r.u8()?;
    }
    let offset = r.u32()? as usize;
    let end_at = r.at + offset;
    let many = |r: &mut Reader| -> Result<u16> {
        let n = r.u8()? as u16;
        if n == 255 { r.u16() } else { Ok(n) }
    };
    let pair = |r: &mut Reader| -> Result<(Fill, Fill)> {
        match r.u8()? {
            0 => Ok((Fill::Solid(r.color(true)?), Fill::Solid(r.color(true)?))),
            kind @ (0x10 | 0x12 | 0x13) => {
                let matrix = [r.matrix()?, r.matrix()?];
                let mut stops = [Vec::new(), Vec::new()];
                for _ in 0..r.u8()? & 15 {
                    for side in &mut stops {
                        side.push((r.u8()? as f64 / 255., r.color(true)?));
                    }
                }
                let focus = if kind == 0x13 { [r.s16()? as f64 / 256., r.s16()? as f64 / 256.] } else { [0.; 2] };
                let [a, b] = stops;
                let one = |i: usize, stops| Fill::Gradient(Gradient { is_radial: kind != 0x10, matrix: matrix[i], stops, focus: focus[i] });
                Ok((one(0, a), one(1, b)))
            }
            kind @ 0x40..=0x43 => {
                let id = r.u16()? as u32;
                let one = |matrix| Fill::Picture { id, matrix, repeats: kind & 1 == 0, is_smooth: kind < 0x42 };
                Ok((one(r.matrix()?), one(r.matrix()?)))
            }
            kind => bail!("a fill of unknown kind {kind}"),
        }
    };
    let (mut start, mut end) = (EdgeGroup::default(), EdgeGroup::default());
    for _ in 0..many(r)? {
        let (a, b) = pair(r)?;
        start.fills.push(a);
        end.fills.push(b);
    }
    for _ in 0..many(r)? {
        let (w0, w1) = (r.u16()? as f64 / TWIPS, r.u16()? as f64 / TWIPS);
        let (cap, join, miter, has_fill) = if is_second { line_flags(r)? } else { (Cap::Round, Join::Round, 3., false) };
        let (a, b) = if has_fill { pair(r)? } else { (Fill::Solid(r.color(true)?), Fill::Solid(r.color(true)?)) };
        start.lines.push(Line { width: w0, fill: a, cap, join, miter });
        end.lines.push(Line { width: w1, fill: b, cap, join, miter });
    }
    let start = edges(r, 0, start)?.swap_remove(0);
    r.align();
    r.at = end_at;
    let end = edges(r, 0, end)?.swap_remove(0);
    Ok(Kind::Morph { bounds, end_bounds, start, end })
}

/// Skips a filter, and gives its name.
fn filter(r: &mut Reader) -> Result<&'static str> {
    let kind = r.u8()?;
    let next = |r: &Reader, i: usize| r.d.get(r.at + i).copied().unwrap_or(0) as usize;
    let (name, size) = match kind {
        0 => ("Drop shadow", 23),
        1 => ("Blur", 9),
        2 => ("Glow", 15),
        3 => ("Bevel", 27),
        4 => ("Gradient glow", 1 + next(r, 0) * 5 + 19),
        5 => ("Convolution", 2 + 8 + next(r, 0) * next(r, 1) * 4 + 5),
        6 => ("Color matrix", 80),
        7 => ("Gradient bevel", 1 + next(r, 0) * 5 + 19),
        _ => bail!("an unknown filter"),
    };
    r.bytes(size)?;
    Ok(name)
}

fn place(r: &mut Reader, tag: u16) -> Result<Place> {
    if tag == 4 {
        let (id, depth, matrix) = (r.u16()? as u32, r.u16()? as u32, r.matrix()?);
        let color = if r.left() > 0 { Some(r.color_change(false)?) } else { None };
        return Ok(Place { id: Some(id), depth, matrix: Some(matrix), color, ..Place::default() });
    }
    let f = r.u8()?;
    let g = if tag == 70 { r.u8()? } else { 0 };
    let mut out = Place { depth: r.u16()? as u32, is_move: f & 1 != 0, ..Place::default() };
    if g & 8 != 0 {
        out.class = Some(r.text()?);
    }
    if f & 2 != 0 {
        out.id = Some(r.u16()? as u32);
    }
    if f & 4 != 0 {
        out.matrix = Some(r.matrix()?);
    }
    if f & 8 != 0 {
        out.color = Some(r.color_change(true)?);
    }
    if f & 16 != 0 {
        out.ratio = Some(r.u16()? as f64 / 65535.);
    }
    if f & 32 != 0 {
        out.name = Some(r.text()?);
    }
    if f & 64 != 0 {
        out.clip = Some(r.u16()? as u32);
    }
    if g & 1 != 0 {
        out.filters = Some((0..r.u8()?).map(|_| filter(r)).collect::<Result<_>>()?);
    }
    if g & 2 != 0 {
        out.blend = Some(r.u8()?);
    }
    if g & 4 != 0 {
        r.u8()?;
    }
    // some programs only write this for a hidden object, and leave out the value
    if g & 32 != 0 {
        out.is_visible = Some(r.left() > 0 && r.u8()? != 0);
    }
    Ok(out)
}

fn font(r: &mut Reader) -> Result<(String, Kind)> {
    let f = r.u8()?;
    r.u8()?;
    let name = r.short_text()?;
    let n = r.u16()? as usize;
    let table = r.at;
    let is_wide = f & 8 != 0;
    let mut offsets = Vec::new();
    if n > 0 {
        for _ in 0..=n {
            offsets.push(table + if is_wide { r.u32()? as usize } else { r.u16()? as usize });
        }
        r.at = offsets[n];
    }
    let codes = (0..n).map(|_| r.u16()).collect::<Result<_>>()?;
    let mut advances = Vec::new();
    if f & 128 != 0 {
        r.at += 6;
        for _ in 0..n {
            advances.push(r.s16()? as f64 / TWIPS);
        }
    }
    Ok((name, Kind::Font(Font { is_bold: f & 1 != 0, is_italic: f & 2 != 0, codes, advances, data: r.d.to_vec(), offsets })))
}

fn text_field(r: &mut Reader) -> Result<Kind> {
    let bounds = r.rect()?;
    let (f, g) = (r.u8()?, r.u8()?);
    let mut out = TextField { bounds, text: String::new(), font: String::new(), height: 12., color: [0., 0., 0., 1.], align: Align::Left, is_multiline: f & 32 != 0, is_html: g & 2 != 0, variable: String::new() };
    if f & 1 != 0 {
        out.font = format!("#{}", r.u16()?);
    }
    if g & 128 != 0 {
        out.font = r.text()?;
    }
    if f & 1 != 0 || g & 128 != 0 {
        out.height = r.u16()? as f64 / TWIPS;
    }
    if f & 4 != 0 {
        out.color = r.color(true)?;
    }
    if f & 2 != 0 {
        r.u16()?;
    }
    if g & 32 != 0 {
        out.align = match r.u8()? {
            1 => Align::Right,
            2 => Align::Center,
            3 => Align::Justify,
            _ => Align::Left,
        };
        r.bytes(8)?;
    }
    out.variable = r.text()?;
    if f & 128 != 0 {
        out.text = r.text()?;
    }
    Ok(Kind::Text(out))
}

pub fn tag_name(kind: u16) -> String {
    let known = match kind {
        6 | 21 | 35 | 90 => "JPEG picture",
        8 => "JPEG tables",
        10 => "Font (version 1)",
        11 | 33 => "Fixed text",
        12 => "ActionScript 2",
        13 => "Font information",
        14 => "Sound",
        15 => "Start sound",
        18 | 45 => "Sound stream",
        19 => "Sound stream block",
        20 | 36 => "Bitmap",
        34 => "Button",
        39 => "Clip",
        41 => "Product information",
        48 => "Font (version 2)",
        57 | 71 => "Import",
        59 => "ActionScript 2 of a clip",
        60 => "Video",
        61 => "Video frame",
        64 => "Debugger",
        65 => "Script limits",
        72 => "ActionScript 3",
        73 => "Font alignment",
        74 => "Text settings",
        77 => "Metadata",
        78 => "Nine part scaling",
        86 => "Scenes",
        87 => "Binary data",
        88 => "Font name",
        91 => "Font (version 4)",
        1000 => "Scaleform export information",
        _ => return format!("Tag {kind}"),
    };
    known.to_owned()
}

const WITH_ID: [u16; 20] = [6, 10, 11, 14, 20, 21, 33, 34, 35, 36, 39, 48, 60, 73, 74, 78, 87, 88, 90, 91];

fn next_tag<'a>(r: &mut Reader<'a>) -> Result<Option<(u16, &'a [u8])>> {
    if r.left() < 2 {
        return Ok(None);
    }
    let head = r.u16()?;
    let size = if head & 63 == 63 { r.u32()? as usize } else { (head & 63) as usize };
    Ok(Some((head >> 6, r.bytes(size)?)))
}

fn read_tags(r: &mut Reader, line: &mut Timeline, movie: &mut Movie, exported: &mut Vec<(u32, String)>) -> Result<()> {
    let mut steps = Vec::new();
    let mut index = 0;
    while let Some((kind, data)) = next_tag(r)? {
        index += 1;
        if kind == 0 {
            break;
        }
        if kind == 1 {
            line.frames.push(std::mem::take(&mut steps));
            continue;
        }
        let known = read_tag(kind, data, line, &mut steps, movie, exported);
        if let Err(why) = &known {
            movie.problems.push(format!("{} (number {index}): {why:#}", tag_name(kind)));
        }
        if !matches!(known, Ok(true)) {
            let id = (WITH_ID.contains(&kind) && data.len() > 1).then(|| u16::from_le_bytes([data[0], data[1]]));
            movie.others.push(OtherTag { kind, index, data: data.to_vec(), id });
        }
    }
    if !steps.is_empty() || line.frames.is_empty() {
        line.frames.push(steps);
    }
    Ok(())
}

/// `false` for something that is not used here.
fn read_tag(kind: u16, data: &[u8], line: &mut Timeline, steps: &mut Vec<Step>, movie: &mut Movie, exported: &mut Vec<(u32, String)>) -> Result<bool> {
    let mut t = Reader::new(data);
    let r = &mut t;
    let mut name = String::new();
    match kind {
        2 | 22 | 32 | 83 | 46 | 84 | 75 | 37 | 39 => {
            let id = r.u16()? as u32;
            let made = match kind {
                2 => shape(r, 1)?,
                22 => shape(r, 2)?,
                32 => shape(r, 3)?,
                83 => shape(r, 4)?,
                46 | 84 => morph(r, kind == 84)?,
                75 => {
                    let (own, font) = font(r)?;
                    name = own;
                    font
                }
                37 => text_field(r)?,
                _ => {
                    r.u16()?;
                    let mut timeline = Timeline::default();
                    read_tags(&mut Reader::new(&data[4..]), &mut timeline, movie, exported)?;
                    Kind::Sprite(timeline)
                }
            };
            movie.characters.insert(id, Arc::new(Character { id, name, size: data.len(), kind: made }));
        }
        1009 => {
            let id = r.u32()?;
            r.u16()?;
            let (width, height) = (r.u16()? as u32, r.u16()? as u32);
            let (name, file) = (r.short_text()?, r.short_text()?);
            movie.characters.insert(id, Arc::new(Character { id, name, size: data.len(), kind: Kind::Picture { file, width, height } }));
        }
        4 | 26 | 70 => steps.push(Step::Place(Box::new(place(r, kind)?))),
        5 => {
            r.u16()?;
            steps.push(Step::Remove(r.u16()? as u32));
        }
        28 => steps.push(Step::Remove(r.u16()? as u32)),
        43 => line.labels.push((line.frames.len(), r.text()?)),
        9 => movie.background = Some(r.color(false)?),
        56 | 76 => {
            for _ in 0..r.u16()? {
                let (id, name) = (r.u16()? as u32, r.text()?);
                match id {
                    _ if kind == 56 => exported.push((id, name)),
                    0 => movie.main_class = name,
                    _ => drop(movie.classes.insert(name, id)),
                }
            }
        }
        82 => {
            r.u32()?;
            let name = r.text()?;
            movie.code.push((name, data[r.at..].to_vec()));
        }
        69 => {}
        _ => return Ok(false),
    }
    Ok(true)
}

/// The movie behind its first 8 bytes, which say how it is packed.
fn unpack(d: &[u8]) -> Result<Vec<u8>> {
    ensure!(d.len() > 8, "This is not a Flash movie that can be read.");
    match &d[..3] {
        b"FWS" | b"GFX" => Ok(d[8..].to_vec()),
        b"CWS" | b"CFX" => {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(&d[8..]).read_to_end(&mut out)?;
            Ok(out)
        }
        _ => bail!("This is not a Flash movie that can be read."),
    }
}

pub fn read_movie(d: &[u8]) -> Result<Movie> {
    let data = unpack(d)?;
    let mut r = Reader::new(&data);
    let stage = r.rect()?;
    let rate = r.u16()? as f64 / 256.;
    r.u16()?;
    let mut movie = Movie { version: d[3], stage, rate, ..Movie::default() };
    let (mut timeline, mut exported) = (Timeline::default(), Vec::new());
    read_tags(&mut r, &mut timeline, &mut movie, &mut exported)?;
    movie.timeline = timeline;
    let mut classes: Vec<_> = movie.classes.iter().map(|(name, id)| (*id, name.clone())).collect();
    classes.sort();
    exported.extend(classes);
    for (id, name) in exported {
        if let Some(c) = movie.characters.get_mut(&id).filter(|c| !matches!(c.kind, Kind::Font(_))).and_then(Arc::get_mut) {
            c.name = name;
        }
    }
    Ok(movie)
}
