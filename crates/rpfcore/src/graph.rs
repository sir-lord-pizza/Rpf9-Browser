//! Compute graphs (`.zcg`): lists of matrix commands that turn the controls of a face into its expressions, and those into
//! how far each point of the head moves. A graph's numbers are in the `.zcgc` of its name, and a compute scheme
//! (`.zcps`) says which track, joint or parameter goes into which of its values. The layouts are in docs/FORMAT.md
//! (Types 95, 99 and 114). Read only.

use crate::clip::{ptr, u16_at, u32_at};
use crate::framefilter::take;
use crate::psin::Dict;
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use vicerpf_core::hash::joaat;

/// The buffers an operand can lie in, by its low 3 bits.
const BUFFERS: [&str; 6] = ["input", "input", "constants", "scratch", "kept", "output"];
/// What a word of a command holds, by the word's place.
#[derive(Clone, Copy)]
enum Field {
    /// A place in a buffer.
    At(usize),
    Count(usize),
    Float(usize),
    /// A list: the word with its length, or that length itself, and its first word.
    List(usize, usize),
    Fixed(usize, usize),
}
use Field::{At, Count, Fixed, Float, List};

/// An operation: its number, name, size in bytes and fields after its destination, which is always word 1.
type Op = (u8, &'static str, usize, &'static [(&'static str, Field)]);

const ONE: &[(&str, Field)] = &[("from", At(2)), ("count", Count(3))];
const TWO: &[(&str, Field)] = &[("a", At(2)), ("b", At(3)), ("count", Count(4))];
const LIMITS: &[(&str, Field)] = &[("from", At(2)), ("count", Count(3)), ("low", Float(4)), ("high", Float(5))];
const SPREAD: &[(&str, Field)] = &[("a", At(2)), ("b", At(3)), ("a_strides", Fixed(4, 4)), ("b_strides", Fixed(4, 8))];
const PRODUCT: &[(&str, Field)] = &[("x", At(2)), ("matrix", At(3)), ("rows", Count(4)), ("inner", Count(5)), ("columns", Count(6))];
const PLACE: &[(&str, Field)] = &[("from", At(2)), ("to_value", Count(3)), ("from_value", Count(4)), ("count", Count(5))];
const SEGMENT: &[(&str, Field)] = &[("to_value", At(2)), ("from", At(3)), ("index", At(5)), ("start", At(6)), ("length", At(7)), ("count", Count(8))];

/// The operations the game's graphs use. The game knows more of them.
const OPS: &[Op] = &[
    (0x01, "zero", 0x10, &[("count", Count(3))]),
    (0x06, "sigmoid", 0x10, ONE),
    (0x08, "relu", 0x10, ONE),
    (0x0A, "silu", 0x10, ONE),
    (0x0B, "clamp", 0x18, LIMITS),
    (0x0C, "to_bytes", 0x18, LIMITS),
    (0x0E, "largest", 0x18, &[("from", At(2)), ("histogram", At(3))]),
    (0x11, "add", 0x14, TWO),
    (0x12, "subtract", 0x14, TWO),
    (0x13, "multiply", 0x14, TWO),
    (0x19, "add_spread", 0x3C, SPREAD),
    (0x1A, "subtract_spread", 0x3C, SPREAD),
    (0x1B, "multiply_spread", 0x3C, SPREAD),
    (0x1C, "divide_spread", 0x3C, SPREAD),
    (0x20, "sum", 0x1C, &[("from", At(2)), ("summed", Count(3)), ("outer", Count(4)), ("stride", Count(5)), ("inner", Count(6))]),
    (0x2E, "matrix", 0x60, PRODUCT),
    (0x2F, "matrix_turned", 0x9C, PRODUCT),
    (0x30, "matrix_plus", 0x64, &[("plus", At(2)), ("x", At(3)), ("matrix", At(4)), ("rows", Count(5)), ("inner", Count(6)), ("columns", Count(7))]),
    (0x35, "join", 0, &[]),
    (0x36, "cut", 0xA0, &[("from", At(2)), ("dims", List(24, 25)), ("start", List(24, 35)), ("size", List(24, 30))]),
    (0x39, "copy", 0x10, ONE),
    (0x3C, "gather", 0x64, &[("from", At(2)), ("index", At(3)), ("dims", List(4, 5)), ("index_dims", List(10, 11)), ("to_dims", List(16, 17)), ("axis", Count(22))]),
    (0x3D, "scatter", 0x50, &[("base", At(2)), ("index", At(3)), ("values", At(4)), ("dims", List(5, 6)), ("value_dims", List(11, 12)), ("axis", Count(17)), ("count", Count(18)), ("total", Count(19))]),
    (0x43, "place", 0x18, PLACE),
    (0x44, "place_add", 0x18, PLACE),
    (0x45, "weighted_sum", 0, &[]),
    (0x46, "weighted_sum_add", 0, &[]),
    (0x4E, "formula", 0x18, &[("from", At(2)), ("numbers", At(3)), ("program", At(4)), ("memory", At(5))]),
    (0x5A, "range_sum", 0x2C, &[("x", At(3)), ("x_start", At(4)), ("low", At(5)), ("low_start", At(6)), ("high", At(7)), ("high_start", At(8)), ("lengths", At(9)), ("count", Count(10))]),
    (0x5B, "segment_gather", 0x24, SEGMENT),
    (0x5C, "segment_product", 0x24, SEGMENT),
    (0x5D, "add", 0x14, TWO),
    (0x5F, "multiply", 0x14, TWO),
];

pub struct Command {
    op: &'static Op,
    /// Commands of one batch do not wait for each other.
    batch: u8,
    /// All words of it, the operation's own first.
    w: Vec<u32>,
}

pub struct Graph {
    /// Sizes in bytes.
    input: usize,
    output: usize,
    scratch: usize,
    kept: usize,
    /// The element types of the input and the output: 7 is a half float, 8 a u32.
    types: [u16; 2],
    /// The same as in the graph's constants.
    pub hash: u64,
    pub commands: Vec<Command>,
}

fn u64_at(d: &[u8], o: usize) -> Result<u64> {
    Ok(u32_at(d, o)? as u64 | (u32_at(d, o + 4)? as u64) << 32)
}

/// The graph of a `.zcg`. `d` is its virtual block.
pub fn read(d: &[u8]) -> Result<Graph> {
    let n = u32_at(d, 0x10)? as usize;
    let at = ptr(d, 0x18).context("commands that point nowhere")?;
    let b = at.checked_add(n).and_then(|e| d.get(at..e)).context("the commands run past the end")?;
    let size = |o: usize| u32_at(d, o).map(|n| n as usize);
    let mut g = Graph { input: size(0x38)?, output: size(0x40)?, scratch: size(0x34)?, kept: size(0x30)?, types: [u16_at(d, 0x50)?, u16_at(d, 0x52)?], hash: u64_at(d, 0x48)?, commands: Vec::new() };
    let mut o = 0;
    while o < n {
        if b[o] == 0 {
            ensure!(b[o..].iter().enumerate().all(|(i, &x)| x == if i == 1 { 0xFF } else { 0 }), "data after the last command");
            return Ok(g);
        }
        let c = command(&b[o..]).with_context(|| format!("command {} at 0x{:X}", g.commands.len(), at + o))?;
        g.check(&c).with_context(|| format!("command {} at 0x{:X}, {}", g.commands.len(), at + o, c.op.1))?;
        o += 4 * c.w.len();
        g.commands.push(c);
    }
    bail!("the commands have no end")
}

fn command(b: &[u8]) -> Result<Command> {
    let op = OPS.iter().find(|x| x.0 == b[0]).with_context(|| format!("operation 0x{:02X}, which no file of the game has", b[0]))?;
    let words = match op.0 {
        0x35 => 6 + 2 * (u32_at(b, 8)? & 0xFF) as usize + (u32_at(b, 12)? & 15) as usize,
        0x45 | 0x46 => 4 + (u32_at(b, 8)? & 0xFF) as usize,
        _ => op.2 / 4,
    };
    let b = b.get(..4 * words).context("it runs past the end")?;
    Ok(Command { op, batch: b[1], w: b.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect() })
}

impl Command {
    /// The fields of the command by name.
    fn fields(&self) -> Result<Vec<(&'static str, Field)>> {
        let w = &self.w;
        let mut f = vec![("to", At(1))];
        f.extend(self.op.3);
        match self.op.0 {
            0x35 => {
                let (m, rank) = ((w[2] & 0xFF) as usize, (w[3] & 15) as usize);
                f.extend((0..m).map(|i| ("from", At(6 + i))));
                f.extend([("to_dims", Fixed(rank, 6 + m)), ("sizes", Fixed(m, 6 + m + rank))]);
            }
            0x45 | 0x46 => {
                let m = (w[2] & 0xFF) as usize;
                ensure!(m > 0, "no weights");
                f.push(("count", Count(3)));
                f.extend((0..m - 1).map(|i| ("from", At(4 + i))));
                f.push(("weights", At(3 + m)));
            }
            _ => {}
        }
        for (name, x) in &f {
            if let List(n, at) = x {
                ensure!(w[*n] <= 5 && at + w[*n] as usize <= w.len(), "{} {name}", w[*n]);
            }
        }
        Ok(f)
    }

    fn list(&self, n: usize, at: usize) -> Result<Vec<usize>> {
        Ok(self.w.get(at..at + n).context("a list that runs past the command")?.iter().map(|&x| x as usize).collect())
    }

    fn json(&self) -> Result<String> {
        let w = &self.w;
        let mut m: Vec<(&str, Value)> = vec![("op", self.op.1.into()), ("batch", self.batch.into())];
        let place = |x: u32| Value::from(format!("{}+0x{:X}", BUFFERS[(x & 7) as usize], x >> 3));
        for (name, x) in self.fields()? {
            let v = match x {
                At(i) => place(w[i]),
                Count(i) => w[i].into(),
                Float(i) => f32::from_bits(w[i]).into(),
                List(n, at) => self.list(w[n] as usize, at)?.into(),
                Fixed(n, at) => self.list(n, at)?.into(),
            };
            match m.iter_mut().find(|x| x.0 == name) {
                // a command with more sources than one
                Some((_, Value::Array(l))) => l.push(v),
                Some((_, old)) => *old = json!([old.take(), v]),
                None => m.push((name, v)),
            }
        }
        match self.op.0 {
            0x0E => {
                m.push(("count", (w[4] & 0xFFFF).into()));
                m.push(("keep", (w[4] >> 16).into()));
                m.push(("least", (w[5] & 0xFF).into()));
            }
            0x19..=0x1C => {
                m.push(("dims", json!([w[12] & 0xFFFF, w[12] >> 16, w[13] & 0xFFFF, w[13] >> 16, w[14] & 0xFFFF])));
                let one = ["", "a", "b"].get((w[14] >> 16 & 0xFF) as usize).context("it spreads neither side")?;
                m.push(("one_value_a_row", (*one).into()));
            }
            0x35 => {
                m.push(("axis", (w[3] >> 4).into()));
            }
            _ => {}
        }
        Ok(line(&m))
    }
}

/// A JSON object on one line, its fields in this order.
fn line(fields: &[(&str, Value)]) -> String {
    let l: Vec<String> = fields.iter().map(|(name, v)| format!("\"{name}\": {v}")).collect();
    format!("{{{}}}", l.join(", "))
}

impl Graph {
    /// Each place of the command is in its buffer.
    fn check(&self, c: &Command) -> Result<()> {
        let size = [self.input, self.input, usize::MAX, self.scratch, self.kept, self.output];
        for (name, f) in c.fields()? {
            if let At(i) = f {
                let (buffer, at) = ((c.w[i] & 7) as usize, (c.w[i] >> 3) as usize);
                ensure!(at < *size.get(buffer).with_context(|| format!("{name} is in buffer {buffer}"))?, "{name} is past the end of the {}", BUFFERS[buffer]);
            }
        }
        Ok(())
    }

}

/// The commands of a `.zcg` as JSON, a line for each. `d` is its virtual block.
pub fn to_json(d: &[u8]) -> Result<String> {
    let g = read(d)?;
    let kind = |t: u16| match t {
        7 => json!("half float"),
        8 => json!("u32"),
        t => json!(t),
    };
    let lines = g.commands.iter().map(|c| Ok(format!("    {}", c.json()?))).collect::<Result<Vec<_>>>()?;
    let buffer = |n: usize, t: u16| line(&[("bytes", n.into()), ("type", kind(t))]);
    Ok(format!(
        "{{\n  \"input\": {},\n  \"output\": {},\n  \"scratch_bytes\": {},\n  \"kept_bytes\": {},\n  \"constants\": \"0x{:016X}\",\n  \"commands\": [\n{}\n  ]\n}}\n",
        buffer(g.input, g.types[0]),
        buffer(g.output, g.types[1]),
        g.scratch,
        g.kept,
        g.hash,
        lines.join(",\n")
    ))
}

/// The values one side of a scheme fills or takes, each with its number in the graph's list.
#[derive(Default)]
struct Side {
    /// The hash of the track's name and kind, and its values.
    tracks: Vec<(u32, u32, Vec<u16>)>,
    /// The same of a joint, and its axes: 1 x, 2 y, 4 z, 0x80 for a value that adds to the pose the ped stands in.
    joints: Vec<(u32, u32, u8, Vec<u16>)>,
    /// The same of a parameter, its one value and its type.
    parameters: Vec<(u32, u32, u16, u8)>,
    /// Which special value it is: 0 is the time of a frame.
    special: Vec<(u8, u16)>,
}

struct Scheme {
    name: u32,
    input: Side,
    output: Side,
}

fn scheme(d: &[u8]) -> Result<Scheme> {
    ensure!(u32_at(d, 0x10)? == u32_at(d, 0x14)?, "it has two names");
    Ok(Scheme { name: u32_at(d, 0x10)?, input: side(d, 0x18).context("inputs")?, output: side(d, 0xE8).context("outputs")? })
}

fn side(d: &[u8], o: usize) -> Result<Side> {
    let mut left = d.len();
    let mut list = |at: usize, size: usize| -> Result<Vec<&[u8]>> {
        let n = u32_at(d, o + at)? as usize;
        let bytes = n.checked_mul(size).context("a list too long")?;
        take(&mut left, bytes)?;
        if n == 0 {
            return Ok(Vec::new());
        }
        let p = ptr(d, o + at + 8).with_context(|| format!("the list at +0x{at:X} points nowhere"))?;
        Ok(d.get(p..p + bytes).with_context(|| format!("the list at +0x{at:X} runs past the end"))?.chunks_exact(size).collect())
    };
    let small = |l: Vec<&[u8]>| -> Vec<u16> { l.iter().map(|b| u16::from_le_bytes([b[0], b[1]])).collect() };
    let named = |l: Vec<&[u8]>| l.iter().map(|b| Ok((u32_at(b, 0)?, u32_at(b, 4)?))).collect::<Result<Vec<_>>>();
    let mut s = Side::default();
    let (tracks, values, counts) = (named(list(0, 8)?)?, small(list(0x10, 2)?), list(0x20, 1)?);
    ensure!(tracks.len() == counts.len(), "{} tracks, sizes for {}", tracks.len(), counts.len());
    let mut at = 0;
    for ((name, kind), n) in tracks.into_iter().zip(counts) {
        let n = n[0] as usize;
        s.tracks.push((name, kind, values.get(at..at + n).context("a track without its values")?.to_vec()));
        at += n;
    }
    ensure!(at == values.len(), "values of no track");
    let (joints, values, starts, axes) = (named(list(0x40, 8)?)?, small(list(0x50, 2)?), small(list(0x60, 2)?), list(0x70, 1)?);
    ensure!(joints.len() == starts.len() && joints.len() == axes.len(), "{} joints, starts for {}, axes for {}", joints.len(), starts.len(), axes.len());
    for (((name, kind), at), axes) in joints.into_iter().zip(starts).zip(axes) {
        let (at, n) = (at as usize, (axes[0] & 7).count_ones() as usize);
        s.joints.push((name, kind, axes[0], values.get(at..at + n).context("a joint without its values")?.to_vec()));
    }
    let (parameters, values, types) = (named(list(0x80, 8)?)?, small(list(0x90, 2)?), list(0xA0, 1)?);
    ensure!(parameters.len() == values.len() && parameters.len() == types.len(), "{} parameters, values for {}, types for {}", parameters.len(), values.len(), types.len());
    s.parameters = parameters.into_iter().zip(values).zip(types).map(|(((name, kind), v), t)| (name, kind, v, t[0])).collect();
    let (values, which) = (small(list(0xB0, 2)?), list(0xC0, 1)?);
    ensure!(values.len() == which.len(), "{} special values, kinds for {}", values.len(), which.len());
    s.special = which.into_iter().map(|w| w[0]).zip(values).collect();
    Ok(s)
}

impl Side {
    fn json(&self, names: &Dict) -> Vec<String> {
        let name = |h: u32| Value::from((names.0)(h).unwrap_or_else(|| format!("0x{h:08X}")));
        let tracks = self.tracks.iter().map(|(n, kind, v)| line(&[("track", name(*n)), ("kind", name(*kind)), ("values", json!(v))]));
        let joints = self.joints.iter().map(|(n, kind, axes, v)| {
            let what = ["bonerotation", "bonetranslation", "bonescale"].into_iter().find(|k| joaat(k) == *kind);
            let along: String = [(1, 'x'), (2, 'y'), (4, 'z')].iter().filter(|(b, _)| axes & b != 0).map(|x| x.1).collect();
            let kind = what.map_or_else(|| name(*kind), |k| k[4..].into());
            line(&[("joint", name(*n)), ("kind", kind), ("axes", along.into()), ("adds", (axes & 0x80 != 0).into()), ("values", json!(v))])
        });
        let parameters = self.parameters.iter().map(|(n, kind, v, t)| {
            let t = if *t == 5 { json!("float") } else { json!(t) };
            line(&[("parameter", name(*n)), ("kind", name(*kind)), ("type", t), ("values", json!([v]))])
        });
        let special = self.special.iter().map(|(w, v)| line(&[("special", if *w == 0 { json!("frame time") } else { json!(w) }), ("values", json!([v]))]));
        tracks.chain(joints).chain(parameters).chain(special).collect()
    }
}

/// The inputs and outputs of a `.zcps` as JSON, a line for each. `d` is its virtual block.
pub fn scheme_json(d: &[u8], names: &Dict) -> Result<String> {
    let s = scheme(d)?;
    let list = |side: &Side| {
        let l: Vec<String> = side.json(names).iter().map(|v| format!("    {v}")).collect();
        if l.is_empty() { "[]".into() } else { format!("[\n{}\n  ]", l.join(",\n")) }
    };
    let name = Value::from((names.0)(s.name).unwrap_or_else(|| format!("0x{:08X}", s.name)));
    Ok(format!("{{\n  \"name\": {name},\n  \"inputs\": {},\n  \"outputs\": {}\n}}\n", list(&s.input), list(&s.output)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: u64 = 0x5000_0000;

    fn put(d: &mut Vec<u8>, o: usize, b: &[u8]) {
        if d.len() < o + b.len() {
            d.resize(o + b.len(), 0);
        }
        d[o..o + b.len()].copy_from_slice(b);
    }

    fn at(buffer: u32, value: u32) -> u32 {
        value * 2 << 3 | buffer
    }

    fn graph(input: u32, scratch: u32, output: u32, commands: &[Vec<u32>]) -> Vec<u8> {
        let mut c: Vec<u8> = commands.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
        c.extend([0, 0xFF, 0, 0, 0, 0, 0, 0]);
        let mut d = vec![0u8; 0x60];
        for (o, n) in [(0x10, c.len() as u32), (0x14, c.len() as u32), (0x34, scratch * 2), (0x38, input * 2), (0x3C, input * 2), (0x40, output * 2), (0x44, output * 2), (0x50, 0x0007_0007)] {
            put(&mut d, o, &n.to_le_bytes());
        }
        put(&mut d, 0x18, &(V + 0x60).to_le_bytes());
        put(&mut d, 0x48, &0x1122_3344_5566_7788u64.to_le_bytes());
        put(&mut d, 0x60, &c);
        d
    }

    fn sized(op: u32, bytes: usize, words: &[u32]) -> Vec<u32> {
        let mut w = vec![op];
        w.extend(words);
        w.resize(bytes / 4, 0);
        w
    }

    /// Two inputs, one point, every operation of a face.
    fn face() -> Vec<u8> {
        face_with(2)
    }

    /// The same with a clamp of `count` values.
    fn face_with(count: u32) -> Vec<u8> {
        let mut gather = sized(0x3C, 0x64, &[at(3, 2), at(3, 0), at(2, 8), 1, 2]);
        (gather[10], gather[11], gather[16], gather[17]) = (1, 2, 1, 2);
        let mut cut = sized(0x36, 0xA0, &[at(3, 8), at(3, 4)]);
        (cut[24], cut[25], cut[26], cut[30], cut[31], cut[35], cut[36]) = (2, 2, 2, 2, 1, 0, 1);
        graph(2, 16, 3, &[
            sized(0x01, 0x10, &[at(5, 0), 0, 3]),
            sized(0x0B, 0x18, &[at(3, 0), at(0, 0), count, 0f32.to_bits(), 1f32.to_bits()]),
            // 2, 3 are 1, 0 turned around
            gather,
            // [a b][1 2; 3 4], then [b a] by the same turned
            sized(0x2E, 0x60, &[at(3, 4), at(3, 0), at(2, 0), 1, 2, 2]),
            sized(0x2F, 0x9C, &[at(3, 6), at(3, 2), at(2, 0), 1, 2, 2]),
            // the second of each of the two pairs
            cut,
            // those two and the first of 4..
            vec![0x35, at(3, 10), 2, 1, 0, 0, at(3, 8), at(3, 4), 3, 2, 1],
            sized(0x43, 0x18, &[at(5, 0), at(3, 10), 0, 0, 3]),
            sized(0x44, 0x18, &[at(5, 0), at(3, 10), 1, 0, 2]),
        ])
    }

    #[test]
    fn a_graph_is_a_line_for_each_command() {
        let text = to_json(&face()).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["constants"], "0x1122334455667788");
        assert_eq!(v["input"], json!({ "bytes": 4, "type": "half float" }));
        assert!(text.contains(r#"{"op": "clamp", "batch": 0, "to": "scratch+0x0", "from": "input+0x0", "count": 2, "low": 0.0, "high": 1.0}"#), "{text}");
        assert!(text.contains(r#""to": "scratch+0x14", "from": ["scratch+0x10","scratch+0x8"], "to_dims": [3], "sizes": [2,1], "axis": 0"#), "{text}");
        assert_eq!(v["commands"].as_array().unwrap().len(), 9);
        // an operation no file has
        let e = read(&graph(1, 1, 3, &[sized(0x02, 0x10, &[])])).err().unwrap();
        assert!(format!("{e:#}").contains("operation 0x02"), "{e:#}");
    }

    #[test]
    fn a_scheme_says_what_each_value_is() {
        let d = made_up_scheme();
        let text = scheme_json(&d, &Dict::short(&|h| (h == joaat("smile")).then(|| "smile".into()))).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["inputs"], json!([
            { "track": "smile", "kind": "0x364D3BDB", "values": [0, 1] },
            { "joint": format!("0x{:08X}", joaat("head")), "kind": "rotation", "axes": "xz", "adds": true, "values": [2, 3] },
            { "parameter": format!("0x{:08X}", joaat("speed")), "kind": "0x833288FB", "type": "float", "values": [4] },
            { "special": "frame time", "values": [5] },
        ]));
        assert_eq!(v["outputs"], json!([]));
    }

    /// One track of two values, one joint that turns about x and z, one parameter and the frame time.
    fn made_up_scheme() -> Vec<u8> {
        let mut d = vec![0u8; 0x1B8];
        for o in [0x10, 0x14] {
            put(&mut d, o, &joaat("a_scheme").to_le_bytes());
        }
        let two = |a: u32, b: u32| [a.to_le_bytes(), b.to_le_bytes()].concat();
        let lists: [(usize, usize, Vec<u8>); 11] = [
            (0x00, 1, two(joaat("smile"), 0x364D_3BDB)),
            (0x10, 2, vec![0, 0, 1, 0]),
            (0x20, 1, vec![2]),
            (0x40, 1, two(joaat("head"), joaat("bonerotation"))),
            (0x50, 2, vec![2, 0, 3, 0]),
            (0x60, 1, vec![0, 0]),
            (0x70, 1, vec![0x85]),
            (0x80, 1, two(joaat("speed"), 0x8332_88FB)),
            (0x90, 1, vec![4, 0]),
            (0xA0, 1, vec![5]),
            (0xB0, 1, vec![5, 0]),
        ];
        for (o, n, b) in lists.into_iter().chain([(0xC0, 1, vec![0])]) {
            let to = d.len().next_multiple_of(16);
            put(&mut d, to, &b);
            put(&mut d, 0x18 + o, &two(n as u32, n as u32));
            put(&mut d, 0x20 + o, &(V + to as u64).to_le_bytes());
        }
        d
    }
}
