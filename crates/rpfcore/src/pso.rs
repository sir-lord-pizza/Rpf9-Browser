//! PSIN instance data to XML and back: the LSCH kind, the older big-endian kind (PMAP and PSCH, read as
//! the game makes it into the LSCH kind: `Doc::older`), and PSO resources, which are that kind as the
//! game holds it in memory (resource.rs).
//!
//! The PSIN section starts with a table of blocks, 16 bytes each { u32 type hash, u32 size, 0xAA x 8 },
//! then the blocks, each aligned to 16. A reference is a u64: block number (from 1) in the low 20
//! bits, byte offset in the block in the next 36; null when its low 56 bits are 0 (0x145161330). The
//! root struct is where the reference at +0x18 of the LRSC section points, of its block's type
//! (0x1409DFCCA). The LSCH schema gives each struct's members { name, offset, u8 type, u8 sub, u16
//! ref, u32 extra }; a container's element is the member named 0x100 at index `ref`. Types (sizes
//! from 57,105 structs, values checked against the data):
//!
//! | type | value |
//! |---|---|
//! | 1 | bool |
//! | 16, 17, 18, 19, 20, 21, 22, 23 | s8, u8, s16, u16, s32, u32, s64, u64 |
//! | 32, 33 | f16, f32 |
//! | 48, 49, 50, 51, 52, 53, 54 | 2, 3, 3, 4, 4 floats (8, 16, 12, 16, 16 bytes), 3x4 and 4x4 floats |
//! | 66 | text: a u64 reference to characters that a zero byte ends (`Doc::pointed`) |
//! | 68 | text, 16 bytes: up to 14 bytes in place, longer in the block of characters (`Doc::string`) |
//! | 74, 75 | 32-bit name hash (joaat) |
//! | 79 | 64-bit name hash (MurmurHash3) |
//! | 77 | 32-bit hash of a name in a namespace, the low 6 bits of sub (29: a text label in the item catalogs) |
//! | 96, 97, 98 | enum of 1, 2, 4 bytes; extra = the enum's hash (LENM) |
//! | 5 | struct inside this one; extra = its hash |
//! | 7 | reference to a struct (the block's type) |
//! | 80 | fixed array: extra elements |
//! | 82 | array { u64 ref, u16 count, u16 capacity } |
//! | 92 | array { u32 count, u32 capacity, u64 ref } |
//! | 113 | map { u8 1, 7 bytes, u64 ref, u16 count, u16 capacity }: count structs of the type of the block ref points into |
//! | 117 | hash map { u32 groups, u32 count, u64 ref } (`Doc::hash_map`); each pair an `<Item key="...">` with its `<value>`, an empty one `n="0"` |
//!
//! Other types (8, 12, 83, 99, 101, ...) are shown as hex. The XML holds
//! one element per value, in order; converting back walks the same order and writes only the values
//! whose text changed, in place, so an unedited file gives the same bytes. References can not change;
//! items may be added to an array or a map, anywhere in it (`grown`). XML whose root element has no `block` attribute was written before the
//! root and the maps were read (earlier builds): it starts at the first block and shows maps as hex,
//! and is applied that way. A `block` that is not the root's block is refused.

pub(crate) mod resource;

use crate::psin::Dict;
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Clone, Copy)]
struct Member {
    name: u32,
    off: u32,
    ty: u8,
    refi: u16,
    extra: u32,
}

struct Doc<'a> {
    d: &'a [u8],
    structs: HashMap<u32, (u32, Vec<Member>)>,
    enums: HashMap<u32, Vec<(i64, u32)>>,
    blocks: Vec<(u32, usize, usize)>,
    /// (type, where it is, block number) of the root struct
    root: Option<(u32, usize, usize)>,
    /// the older form: numbers are big-endian
    be: bool,
}

fn rd<const N: usize>(d: &[u8], o: usize) -> Result<[u8; N]> {
    Ok(d.get(o..o + N).context("PSIN: read past the end")?.try_into().unwrap())
}

/// A schema member of 16 bytes (`LSCH`, and a resource's schemas).
fn member(b: &[u8], q: usize) -> Result<Member> {
    Ok(Member {
        name: u32::from_le_bytes(rd(b, q)?),
        off: u32::from_le_bytes(rd(b, q + 4)?),
        ty: *b.get(q + 8).context("PSIN: read past the end")?,
        refi: u16::from_le_bytes(rd(b, q + 10)?),
        extra: u32::from_le_bytes(rd(b, q + 12)?),
    })
}

/// The member type the game gives a member of the older form's PSCH (its type and the low 6 bits of
/// its subtype): 0x1402948A0, through the jump tables at 0x146763808 and 0x1467638AC and the byte
/// tables at 0x1465A1E80 (strings) and 0x1465A1E90 (arrays). 0 is no type (types 8, 9 and 10 among them).
fn older_type(t: u8, sub: u8) -> u8 {
    let pick = |table: &[u8]| table.get(sub as usize).copied().unwrap_or(0);
    match t {
        0 => 1,
        1..=6 => t + 15,
        7 => 33,
        11 => pick(b"@BBDEGIJJJKMMNOO"),
        12 => pick(&[5, 7, 7, 7, 7, 12, 10]),
        13 => pick(b"RSPXPVZZZ\0\\T^"),
        14 => pick(&[105, 98, 97, 96]),
        15 => pick(&[101, 100, 99, 103, 104]),
        16 => pick(&[0, 113, 115, 117]),
        17 | 23 => 54,
        18 | 24 => 56,
        19 => 49,
        20 => 51,
        21 | 36 => 52,
        22 => 53,
        25 => 34,
        26 => 2,
        27 => 3,
        28 | 31 => 22,
        29 | 32 => 23,
        30 => 32,
        33 => 35,
        34 => 8,
        35 => 48,
        37 => 57,
        38 => pick(&[118, 119]),
        39 => 13,
        40 => 50,
        200..=206 => [68, 73, 92, 82, 115, 117, 113][t as usize - 200],
        _ => 0,
    }
}

/// The width of the numbers the game swaps in a value of this type when it reads the older form
/// (0x145B4C5B0: 0x14407C9C0 swaps a u16, 0x14407C9D0 a u32, 0x14407C9E0 a u64, 0x14407CA30,
/// 0x14407CA50 and 0x14407CA80 16, 48 and 64 bytes as u32s, 0x14407C9F0 two u32 for type 48 and
/// 0x14407CA10 three for type 50).
fn width(ty: u8) -> Option<usize> {
    Some(match ty {
        1 | 16 | 17 | 96 => 1,
        18 | 19 | 32 | 97 => 2,
        20 | 21 | 33 | 74 | 75 | 98 | 48..=54 => 4,
        22 | 23 | 79 => 8,
        _ => return None,
    })
}

struct Out<'a> {
    xml: Option<(String, &'a Dict<'a>)>,
    /// values and containers walked, plus the values' bytes: arrays and references that repeat one
    /// another (or elements of no size) could otherwise make an XML of any size from a small file
    cost: usize,
    /// the bytes of the texts of type 66 shown, each counted for every value that has it
    texts: usize,
    /// for each reference of type 66: how many bytes its text takes to read, and `usize::MAX` for one shown as hex.
    /// So each text is read once to find out, however many values point at it
    reads: HashMap<u64, usize>,
}

/// A hash map (117): its key and its value, a key's bytes, a pair's bytes, where in a pair its value is, and where each
/// pair is.
struct Pairs {
    key: Member,
    value: Member,
    klen: usize,
    pair: usize,
    voff: usize,
    slots: Vec<usize>,
}

/// The bytes of a hash map's key, for the types the data has as keys (79 is a 64-bit hash).
fn key_len(ty: u8) -> Option<usize> {
    Some(match ty {
        17 | 96 => 1,
        19 => 2,
        20 | 21 | 74 | 75 | 77 | 98 => 4,
        22 | 23 | 79 => 8,
        _ => return None,
    })
}

/// What a hash map places a key by: a hash as it is, a number (its bytes, zeros after) mixed as MurmurHash3's last step
/// does, in 32 bits or 64. Its low 7 bits are the control byte, the rest modulo the groups the group it goes in.
fn key_hash(ty: u8, k: u64) -> u64 {
    match ty {
        17 | 19 | 20 | 21 | 96 | 98 => {
            let mut h = k as u32;
            h = (h ^ h >> 16).wrapping_mul(0x85EB_CA6B);
            h = (h ^ h >> 13).wrapping_mul(0xC2B2_AE35);
            (h ^ h >> 16) as u64
        }
        22 | 23 => {
            let mut h = (k ^ k >> 33).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
            h = (h ^ h >> 33).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
            h ^ h >> 33
        }
        _ => k,
    }
}

thread_local! {
    /// What is shown as earlier builds showed it, while XML they wrote is applied (`apply`): 0 nothing; 1 text (types 66 and 68),
    /// and a list of it, as hex; 2 as builds up to 0.9.9, hash maps of a hash to a reference only, and an empty one as hex too;
    /// 3 as builds up to 0.9.4, type 77 as hex too.
    static BEFORE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

fn size(ty: u8) -> Option<usize> {
    Some(match ty {
        1 | 16 | 17 | 96 => 1,
        18 | 19 | 32 | 97 => 2,
        20 | 21 | 33 | 74 | 75 | 98 => 4,
        77 if BEFORE.get() < 3 => 4,
        66 if BEFORE.get() < 1 => 8,
        68 if BEFORE.get() < 1 => 16,
        22 | 23 | 48 | 7 | 79 => 8,
        50 => 12,
        49 | 51 | 52 | 82 | 92 => 16,
        53 => 48,
        54 => 64,
        _ => return None,
    })
}

/// A character that XML can not hold, or would not give back as it was.
fn unshowable(c: char) -> bool {
    c < ' ' || matches!(c, '\u{FFFE}' | '\u{FFFF}')
}

/// Whether a value of type 68 points at its characters.
fn is_long(b: &[u8]) -> bool {
    b[15] & 0x80 == 0 && b[..7].iter().any(|&x| x != 0)
}

fn f16_to_f32(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, ((h >> 10) & 0x1F) as u32, (h & 0x3FF) as u32);
    let bits = match (e, m) {
        (0, 0) => s << 31,
        (0, _) => {
            // subnormal: normalise
            let mut e = 127 - 15 + 1;
            let mut m = m;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            s << 31 | (e as u32) << 23 | (m & 0x3FF) << 13
        }
        (31, 0) => s << 31 | 0xFF << 23,
        (31, _) => s << 31 | 0xFF << 23 | m << 13,
        _ => s << 31 | (e + 127 - 15) << 23 | m << 13,
    };
    f32::from_bits(bits)
}

/// Bytes that are readable text followed by only zero bytes, as a fixed size text field stores a name.
fn padded_text(b: &[u8]) -> Option<String> {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    let (text, rest) = b.split_at(end);
    let readable = text.len() >= 3 && text.iter().all(|&c| (0x20..0x7F).contains(&c));
    (readable && rest.iter().all(|&c| c == 0)).then(|| String::from_utf8_lossy(text).into_owned())
}

/// The name behind a hash, if XML accepts it as the name of a tag.
pub(crate) fn xml_name(dict: &Dict, h: u32) -> String {
    match (dict.0)(h) {
        Some(n) if n.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && n.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) => n,
        _ => format!("_0x{h:08X}"),
    }
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl<'a> Doc<'a> {
    /// A PSIN file, or a PSO resource (`virt` bytes of virtual block, then its physical block).
    fn parse(d: &'a [u8], virt: u64) -> Result<Option<Doc<'a>>> {
        if !d.starts_with(b"PSIN") && d.get(0x10..0x14) == Some(b"0DRP") {
            return resource::parse(d, virt as usize).map(Some);
        }
        ensure!(d.starts_with(b"PSIN"), "not a PSIN file");
        let mut secs = HashMap::new();
        let mut p = 0;
        while p + 8 <= d.len() {
            let n = u32::from_be_bytes(rd(d, p + 4)?) as usize;
            if n < 8 || p + n > d.len() {
                break;
            }
            secs.insert(<[u8; 4]>::try_from(&d[p..p + 4]).unwrap(), (p, n));
            p += n;
        }
        let Some(&(o, n)) = secs.get(b"LSCH") else { return Doc::older(d, &secs) };
        let body = &d[o + 8..o + n];
        let (mut hdrs, mut q) = (Vec::new(), 0);
        while q + 32 <= body.len() && body[q + 16..q + 24] == [0xAA; 8] {
            hdrs.push((u32::from_le_bytes(rd(body, q)?), u32::from_le_bytes(rd(body, q + 24)?), u16::from_le_bytes(rd(body, q + 30)?)));
            q += 32;
        }
        let mut structs = HashMap::new();
        for (name, sz, cnt) in hdrs {
            let mems = (0..cnt as usize).map(|k| member(body, q + 16 * k)).collect::<Result<_>>()?;
            q += 16 * cnt as usize;
            structs.insert(name, (sz, mems));
        }
        let mut enums = HashMap::new();
        if let Some(&(o, n)) = secs.get(b"LENM") {
            for e in crate::psin::parse_lenm(&d[o + 8..o + n])? {
                enums.insert(e.name_hash, e.values.iter().map(|&(v, n)| (v, n as u32)).collect());
            }
        }
        let mut blocks = Vec::new();
        let mut p = 8;
        let mut hs = Vec::new();
        while p + 16 <= d.len() && d[p + 8..p + 16] == [0xAA; 8] {
            hs.push((u32::from_le_bytes(rd(d, p)?), u32::from_le_bytes(rd(d, p + 4)?) as usize));
            p += 16;
        }
        let mut at = (8 + 16 * hs.len()).next_multiple_of(16);
        for (t, n) in hs {
            ensure!(at + n <= d.len(), "PSIN block past the end");
            blocks.push((t, at, n));
            at = (at + n).next_multiple_of(16);
        }
        let mut doc = Doc { d, structs, enums, blocks, root: None, be: false };
        // LRSC holds a 0DRP resource header whose +0x10 is the root's reference: 0x1420ACB90 copies it
        // to +0x20 of the resource, which 0x1409DFCCA reads.
        if let Some(&(o, n)) = secs.get(b"LRSC") {
            if n >= 0x20 {
                doc.set_root(u64::from_le_bytes(rd(d, o + 0x18)?))?;
            }
        }
        Ok(Some(doc))
    }

    /// The root from its reference. A root that is a 0xDE396FE2 document is the binary-XML kind, psin.rs's.
    fn set_root(&mut self, r: u64) -> Result<()> {
        let x = self.reference(r)?.filter(|x| x.0 != 0xDE39_6FE2 && self.structs.contains_key(&x.0));
        self.root = x.map(|x| (x.0, x.1, (r & 0xF_FFFF) as usize));
        Ok(())
    }

    /// The older form: `PSIN`, `PMAP`, `PSCH` and no `LSCH`, its numbers big-endian. When the reader
    /// 0x14407E700 finds no `LRSC` (from 0x14407ECDB) it swaps PMAP (0x145F029B0) and PSCH (0x14407C850)
    /// in place, makes the schema of the form above from PSCH (0x145B60AB0: a structure 0x145B60BA0,
    /// a member 0x145B60E90, its type 0x1402948A0), the blocks from PMAP (0x145DE2500), the root's
    /// reference from PMAP +8 (0x14407ED70), and swaps each block's values by that schema
    /// (0x145B925D0). vicerpf reads it the same way, but does not swap: it reads the numbers big-endian.
    fn older(d: &'a [u8], secs: &HashMap<[u8; 4], (usize, usize)>) -> Result<Option<Doc<'a>>> {
        let (Some(&(pm, _)), Some(&(ps, _)), Some(&(sc, _))) = (secs.get(b"PMAP"), secs.get(b"PSIN"), secs.get(b"PSCH")) else { return Ok(None) };
        let be16 = |o: usize| -> Result<u16> { Ok(u16::from_be_bytes(rd(d, o)?)) };
        let be32 = |o: usize| -> Result<u32> { Ok(u32::from_be_bytes(rd(d, o)?)) };
        // PMAP: u32 root block at +8, u16 count at +0x10, then { u32 type, u32 offset from the PSIN
        // section, u32, u32 size } a block from +0x18; a type below 0x100 is a member type (0x145B926C0)
        let mut blocks = Vec::new();
        for i in 0..be16(pm + 0x10)? as usize {
            let e = pm + 0x18 + 16 * i;
            let (t, at, n) = (be32(e)?, ps + be32(e + 4)? as usize, be32(e + 12)? as usize);
            ensure!(at + n <= d.len(), "PSIN block past the end");
            let t = match t {
                11 | 13..=16 => 0,
                12 => 66,
                0..=0xFF => older_type(t as u8, 0) as u32,
                _ => t,
            };
            blocks.push((t, at, n));
        }
        // PSCH: u32 count, then { u32 name, u32 offset } an element. A structure (first byte 0): u16
        // count at +2, u32 size at +4, members of 12 bytes from +0xC { u32 name, u8 type, u8 subtype
        // (its top 2 bits are bits 16 and 17 of the offset), u16 offset, u32 reference: a structure's or
        // enum's hash, else two u16 }. An enum (1): u16 count at +2, values of 16 bytes from +4
        // { u32 name, 4 bytes, s64 value }.
        let (mut structs, mut enums) = (HashMap::new(), HashMap::new());
        for i in 0..be32(sc + 8)? as usize {
            let (name, at) = (be32(sc + 12 + 8 * i)?, sc + be32(sc + 16 + 8 * i)? as usize);
            let n = be16(at + 2)? as usize;
            match rd::<1>(d, at)?[0] {
                0 => {
                    let mut mems = Vec::new();
                    for m in (0..n).map(|k| at + 12 + 12 * k) {
                        let [t, sub] = rd(d, m + 4)?;
                        let ty = older_type(t, sub & 0x3F);
                        let (hi, lo) = (be16(m + 8)?, be16(m + 10)?);
                        // as 0x145B60E90 fills a member's ref and extra, by its type's high nibble
                        let (refi, extra) = match ty >> 4 {
                            5 => (lo & 0xFFF, hi as u32),
                            6 if (99..=104).contains(&ty) => (hi, 0),
                            7 => (0, hi as u32 | (lo as u32) << 16),
                            4 | 8 => (0, hi as u32),
                            _ => (0, be32(m + 8)?),
                        };
                        mems.push(Member { name: be32(m)?, off: be16(m + 6)? as u32 | ((sub >> 6) as u32) << 16, ty, refi, extra });
                    }
                    structs.insert(name, (be32(at + 4)?, mems));
                }
                1 => {
                    let vals = (0..n).map(|k| at + 4 + 16 * k).map(|v| Ok((i64::from_be_bytes(rd(d, v + 8)?), be32(v)?))).collect::<Result<_>>()?;
                    enums.insert(name, vals);
                }
                k => bail!("PSCH: element {i} is of kind {k}"),
            }
        }
        let mut doc = Doc { d, structs, enums, blocks, root: None, be: true };
        // the game takes the 8 bytes at PMAP +8 for the root's reference, the first 4 swapped
        doc.set_root(be32(pm + 8)? as u64 | (u32::from_le_bytes(rd(d, pm + 12)?) as u64) << 32)?;
        Ok(Some(doc))
    }

    /// A count of `n` bytes at `at`, in the file's byte order.
    fn num(&self, at: usize, n: usize) -> Result<u64> {
        let mut v = [0u8; 8];
        v[..n].copy_from_slice(self.d.get(at..at + n).context("PSIN: read past the end")?);
        if self.be {
            v[..n].reverse();
        }
        Ok(u64::from_le_bytes(v))
    }

    /// The reference at `at`. In the older form the game swaps only its first 4 bytes (0x14407C9D0).
    fn ref_at(&self, at: usize) -> Result<u64> {
        Ok(if self.be { self.num(at, 4)? | (u32::from_le_bytes(rd(self.d, at + 4)?) as u64) << 32 } else { self.num(at, 8)? })
    }

    /// Whether a value of this type is shown as a value (else as hex).
    fn decoded(&self, ty: u8) -> bool {
        size(ty).is_some() && (!self.be || width(ty).is_some())
    }

    /// A value's bytes in little-endian order (or back): in the older form, its numbers reversed.
    fn le(&self, ty: u8, b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        if let (true, Some(w)) = (self.be, width(ty)) {
            v.chunks_mut(w).for_each(|c| c.reverse());
        }
        v
    }

    /// (block type, where it points, where its block ends), None for null.
    fn reference(&self, r: u64) -> Result<Option<(u32, usize, usize)>> {
        if r << 8 == 0 {
            return Ok(None);
        }
        let (bi, off) = ((r & 0xF_FFFF) as usize, (r >> 20 & 0xF_FFFF_FFFF) as usize);
        let &(t, at, n) = self.blocks.get(bi.wrapping_sub(1)).with_context(|| format!("reference 0x{r:x}: no block {bi}"))?;
        ensure!(off <= n, "reference 0x{r:x} past its block");
        Ok(Some((t, at + off, at + n)))
    }

    /// A hash map (type 117): { u32 groups, u32 count, u64 ref }, the reference to `groups` (a power of two) groups, each
    /// 16 control bytes (the low 7 bits of a slot's key as `key_hash` has it, 0x80 for an empty slot) then 16 pairs, whose
    /// form is in the schema (`pair_form`). `extra` holds the key's and the value's member numbers (low and high 16 bits).
    /// Its pairs are in the groups' order. None for an empty map (shown as `n="0"`), and for one of the older form and one
    /// where a key is not where the game looks for it, which stay hex: a key is in its group, or in a later one when all from its own on are full.
    fn hash_map(&self, m: &Member, mems: &[Member], at: usize) -> Result<Option<Pairs>> {
        let before = BEFORE.get() > 1;
        let el = |i: u32| mems.get(i as usize).filter(|e| e.name == 0x100).copied();
        let (Some(key), Some(value)) = (el(m.extra & 0xFFFF), el(m.extra >> 16)) else { return Ok(None) };
        let Some(klen) = key_len(key.ty) else { return Ok(None) };
        if if before { !matches!(key.ty, 74 | 75) || value.ty != 7 } else { self.be } {
            return Ok(None);
        }
        let (groups, count) = (self.num(at, 4)? as usize, self.num(at + 4, 4)? as usize);
        let Some((t, p, end)) = self.reference(self.ref_at(at + 8)?)? else { return Ok(None) };
        let form = if before { Some((16, 8)) } else { self.pair_form(t, klen, &key, &value) };
        let Some((pair, voff)) = form.filter(|_| count > 0 && (before || groups.is_power_of_two())) else { return Ok(None) };
        let step = 16 + 16 * pair;
        if groups.checked_mul(step).is_none_or(|n| n > end - p) {
            return Ok(None);
        }
        let full = |g: usize| (0..16).all(|i| self.d[p + g * step + i] != 0x80);
        // how many groups right before this one are full, the last ones before the first
        let mut run = (0..groups).rev().take_while(|&g| full(g)).count();
        let mut slots = Vec::new();
        for g in 0..groups {
            let c = p + g * step;
            for i in (0..16).filter(|&i| self.d[c + i] != 0x80) {
                let s = c + 16 + i * pair;
                let h = key_hash(key.ty, self.num(s, klen)?);
                let past = g.wrapping_sub((h >> 7) as usize) & (groups - 1);
                // a control byte that is not its key's, or a key the game would not find: not this form
                if self.d[c + i] as u64 != h & 0x7F || !before && past > run {
                    return Ok(None);
                }
                slots.push(s);
            }
            run = if full(g) { run + 1 } else { 0 };
        }
        Ok((slots.len() == count).then_some(Pairs { key, value, klen, pair, voff, slots }))
    }

    /// The bytes of a pair, and where in it the value is, in a hash map whose groups are the struct `t`: its 16 control
    /// bytes, then a fixed array of 16 pairs, each a struct of the key and the value.
    fn pair_form(&self, t: u32, klen: usize, key: &Member, value: &Member) -> Option<(usize, usize)> {
        let Some((size, mems)) = self.structs.get(&t) else { return (matches!(key.ty, 74 | 75) && value.ty == 7).then_some((16, 8)) };
        let find = |ms: &[Member], n: u32| ms.iter().find(|m| m.name == n).copied();
        let pairs = find(mems, 0x93C4_95AF).filter(|m| m.ty == 80 && m.off == 16 && m.extra == 16)?;
        let el = mems.get(pairs.refi as usize).filter(|e| e.name == 0x100 && e.ty == 5)?;
        let (pair, ms) = self.structs.get(&el.extra)?;
        let (k, v) = (find(ms, 0x6098_A50E)?, find(ms, 0x063F_A3F2)?);
        let (pair, voff) = (*pair as usize, v.off as usize);
        let long = match value.ty {
            117 => 16,
            113 => 24,
            _ => self.stride(value).unwrap_or(1),
        };
        (k.off == 0 && voff >= klen && voff + long <= pair && *size as usize == 16 + 16 * pair).then_some((pair, voff))
    }

    fn stride(&self, m: &Member) -> Option<usize> {
        if m.ty == 5 { self.structs.get(&m.extra).map(|s| s.0 as usize) } else { self.sized(m.ty) }
    }

    /// `size`, but for text of the older form, whose layout is not known: it stays hex, and so does a list of it.
    fn sized(&self, ty: u8) -> Option<usize> {
        size(ty).filter(|_| !matches!(ty, 66 | 68) || !self.be)
    }

    /// The text of a value of type 68, its 16 bytes given. In place when the last byte has its top bit set: its low 7 bits
    /// are the length, and zeros fill what is left. Else { u64 reference into the characters' block, u16 length, u16
    /// capacity (the closing zero too), u32 1 }. All zeros are an empty text. None for bytes that no text in XML would give
    /// back, which stay hex; a length or a reference that is outside is an error.
    fn string(&self, b: &[u8]) -> Result<Option<String>> {
        if b.iter().all(|&x| x == 0) {
            return Ok(Some(String::new()));
        }
        let chars = if b[15] & 0x80 != 0 {
            let n = (b[15] & 0x7F) as usize;
            ensure!(n <= 15, "a text of {n} bytes in the place of 15");
            if b[n..15].iter().any(|&x| x != 0) {
                return Ok(None);
            }
            &b[..n]
        } else {
            let n = u16::from_le_bytes([b[8], b[9]]) as usize;
            match self.reference(u64::from_le_bytes(b[..8].try_into().unwrap())).context("a text")? {
                None if n == 0 => return Ok(None),
                None => bail!("a text of {n} bytes with no reference to them"),
                Some((_, p, end)) => {
                    ensure!(n <= end - p, "a text of {n} bytes past the end of its block");
                    &self.d[p..p + n]
                }
            }
        };
        Ok(std::str::from_utf8(chars).ok().filter(|t| !t.chars().any(unshowable)).map(str::to_string))
    }

    /// The text of a value of type 66, its 8 bytes given: a reference to characters that a zero byte ends, in a block of
    /// type 0x10. Also how many bytes were read to find that zero. None for null and for a reference to anything but
    /// the start of a text that XML would give back: these stay hex, as they were before this was read.
    fn pointed(&self, b: &[u8]) -> (Option<String>, usize) {
        let r = u64::from_le_bytes(b[..8].try_into().unwrap());
        let Some((0x10, p, end)) = self.reference(r).ok().flatten() else { return (None, 0) };
        // the first in the block, or right after another's zero
        if r >> 20 & 0xF_FFFF_FFFF != 0 && self.d[p - 1] != 0 {
            return (None, 0);
        }
        let chars = &self.d[p..end];
        let Some(n) = chars.iter().position(|&x| x == 0) else { return (None, chars.len()) };
        (std::str::from_utf8(&chars[..n]).ok().filter(|t| !t.chars().any(unshowable)).map(str::to_string), n + 1)
    }

    fn walk_struct(&self, name: u32, at: usize, depth: usize, out: &mut Out) -> Result<()> {
        ensure!(depth < 64, "PSIN nested too deep");
        let (sz, mems) = self.structs.get(&name).context("struct not in the schema")?;
        ensure!(at + *sz as usize <= self.d.len(), "struct past the end");
        let real: Vec<u32> = mems.iter().filter(|m| m.name != 0x100).map(|m| m.off).collect();
        for m in mems.iter().filter(|m| m.name != 0x100) {
            // a value's room: up to the next member, or the struct's end
            let room = real.iter().copied().filter(|&o| o > m.off).min().unwrap_or(*sz).saturating_sub(m.off);
            let tag = match &out.xml { Some((_, dict)) => xml_name(dict, m.name), None => String::new() };
            self.walk_value(m, mems, at + m.off as usize, room as usize, &tag, depth, out)?;
        }
        Ok(())
    }

    fn open(&self, out: &mut Out, depth: usize, tag: &str, attrs: &str) {
        if let Some((x, _)) = &mut out.xml {
            let _ = writeln!(x, "{}<{tag}{attrs}>", "  ".repeat(depth));
        }
    }
    fn close(&self, out: &mut Out, depth: usize, tag: &str) {
        if let Some((x, _)) = &mut out.xml {
            let _ = writeln!(x, "{}</{tag}>", "  ".repeat(depth));
        }
    }
    fn empty(&self, out: &mut Out, depth: usize, tag: &str, attrs: &str) {
        if let Some((x, _)) = &mut out.xml {
            let _ = writeln!(x, "{}<{tag}{attrs} />", "  ".repeat(depth));
        }
    }

    /// A file's values each have bytes of their own, so 8 walks and value bytes per byte of the file means repeats;
    /// every PSIN file and PSO resource of the package stays under it (the surveys).
    fn fits(&self, out: &Out) -> Result<()> {
        ensure!(out.cost <= 8 * self.d.len() + 1024, "PSIN: more values than the file holds bytes (arrays, references or texts that repeat one another, or elements of no size)");
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn leaf(&self, out: &mut Out, depth: usize, tag: &str, at: usize, ty: u8, len: usize, extra: u32) -> Result<()> {
        // a member's offset is not checked against its struct's size
        ensure!(at + len <= self.d.len(), "PSIN: a value past the end");
        out.cost += len;
        let mut hex = !self.decoded(ty);
        if ty == 68 && !hex {
            let b = &self.d[at..at + len];
            // the characters count before they are read, also those that stay hex: many values may share them
            if is_long(b) {
                out.cost += u16::from_le_bytes([b[8], b[9]]) as usize;
                self.fits(out)?;
            }
            hex = self.string(b)?.is_none();
        }
        if ty == 66 && !hex {
            // many values may share a long text: what goes over the limit stays hex, as no value may make a file that
            // earlier builds read unreadable. The limit is the texts' own, so the values after them still fit
            let b = &self.d[at..at + len];
            let read = *out.reads.entry(self.ref_at(at)? << 8).or_insert_with(|| match self.pointed(b) {
                (Some(_), n) => n,
                (None, _) => usize::MAX,
            });
            hex = out.texts.saturating_add(read) > 8 * self.d.len() + 1024;
            if !hex {
                out.texts += read;
            }
        }
        if let Some((x, dict)) = &mut out.xml {
            // `show` has the text, also where it is over the limit
            let padded = if hex { padded_text(&self.d[at..at + len]) } else { None };
            let text = if let Some(t) = padded.clone() {
                t
            } else if ty == 66 && hex {
                self.d[at..at + len].iter().map(|b| format!("{b:02x}")).collect()
            } else {
                self.show(at, ty, len, extra, Some(dict))
            };
            let hex = if hex && padded.is_none() { " hex=\"1\"" } else { "" };
            let _ = writeln!(x, "{}<{tag}{hex}>{}</{tag}>", "  ".repeat(depth), esc(&text));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_value(&self, m: &Member, mems: &[Member], at: usize, room: usize, tag: &str, depth: usize, out: &mut Out) -> Result<()> {
        // an array or map can name itself as its own element, and never gets to `walk_struct`
        ensure!(depth < 96, "PSIN nested too deep");
        let d = depth + 1;
        out.cost += 1;
        self.fits(out)?;
        let name_of = |out: &Out, h: u32| match &out.xml { Some((_, dict)) => xml_name(dict, h), None => String::new() };
        match m.ty {
            5 if self.structs.contains_key(&m.extra) => {
                let t = name_of(out, m.extra);
                self.open(out, d, tag, &format!(" type=\"{t}\""));
                self.walk_struct(m.extra, at, d, out)?;
                self.close(out, d, tag);
            }
            7 => match self.reference(self.ref_at(at)?)? {
                None => self.empty(out, d, tag, " null=\"1\""),
                Some((t, p, _)) if self.structs.contains_key(&t) => {
                    let tn = name_of(out, t);
                    self.open(out, d, tag, &format!(" type=\"{tn}\""));
                    self.walk_struct(t, p, d, out)?;
                    self.close(out, d, tag);
                }
                Some(_) => self.leaf(out, d, tag, at, 0, 8, 0)?,
            },
            80 | 82 | 92 | 113 => {
                let mut el = mems.get(m.refi as usize).filter(|e| e.name == 0x100).copied();
                let (count, base) = match m.ty {
                    80 => (m.extra as usize, Some(at)),
                    // the counts and references where 0x145B4C5B0 swaps them for 82 (0x145B4C9F0) and 92 (0x14407CA10)
                    82 => (self.num(at + 8, 2)? as usize, self.reference(self.ref_at(at)?)?.map(|x| x.1)),
                    92 => (self.num(at, 4)? as usize, self.reference(self.ref_at(at + 8)?)?.map(|x| x.1)),
                    _ => {
                        // a map: 0x140C0FB90 takes its reference at +8, 0x14407CAF0 swaps it and the
                        // u16 count and capacity after it; its pairs are structs of the type of the block
                        // it points into (the data: all 5,649 non-empty maps of data.rpf's files)
                        let r = self.reference(self.ref_at(at + 8)?)?;
                        el = r.map(|x| Member { name: 0x100, off: 0, ty: 5, refi: 0, extra: x.0 });
                        (self.num(at + 16, 2)? as usize, r.map(|x| x.1))
                    }
                };
                let stride = el.as_ref().and_then(|e| self.stride(e));
                match (el, stride, base) {
                    (Some(el), Some(stride), Some(base)) if count > 0 => {
                        ensure!(base + count * stride <= self.d.len(), "array past the end");
                        self.open(out, d, tag, &format!(" n=\"{count}\""));
                        for i in 0..count {
                            self.walk_value(&el, mems, base + i * stride, stride, "Item", d, out)?;
                        }
                        self.close(out, d, tag);
                    }
                    (_, _, _) if count == 0 => {
                        self.empty(out, d, tag, " n=\"0\"")
                    }
                    _ => self.leaf(out, d, tag, at, 0, if matches!(m.ty, 80 | 113) { room } else { 16 }, 0)?,
                }
            }
            117 => match self.hash_map(m, mems, at)? {
                Some(p) => {
                    self.open(out, d, tag, "");
                    for &s in &p.slots {
                        let key = match &out.xml { Some((_, dict)) => esc(&self.show(s, p.key.ty, p.klen, p.key.extra, Some(dict))), None => String::new() };
                        self.open(out, d + 1, "Item", &format!(" key=\"{key}\""));
                        self.walk_value(&p.value, mems, s + p.voff, p.pair - p.voff, "value", d + 1, out)?;
                        self.close(out, d + 1, "Item");
                    }
                    self.close(out, d, tag);
                }
                None if BEFORE.get() < 2 && self.d.get(at..at + 16).is_some_and(|b| b.iter().all(|&x| x == 0)) => {
                    self.empty(out, d, tag, " n=\"0\"")
                }
                None => self.leaf(out, d, tag, at, 117, room.min(self.d.len().saturating_sub(at)), 0)?,
            },
            t if self.sized(t).is_some() => self.leaf(out, d, tag, at, t, self.sized(t).unwrap(), m.extra)?,
            // hex; the member type is kept for the survey (show and parse_value treat it as hex)
            t => self.leaf(out, d, tag, at, t, room.min(self.d.len().saturating_sub(at)), 0)?,
        }
        Ok(())
    }

    /// A value as text (with names when `dict` is given).
    fn show(&self, at: usize, ty: u8, len: usize, extra: u32, dict: Option<&Dict>) -> String {
        let raw = &self.d[at..at + len];
        if !self.decoded(ty) {
            return raw.iter().map(|x| format!("{x:02x}")).collect();
        }
        let b = &self.le(ty, raw)[..];
        let f = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let floats = |n: usize| (0..n).map(|i| format!("{}", f(4 * i))).collect::<Vec<_>>().join(", ");
        let int = |signed: bool| -> i128 {
            let mut v = [0u8; 16];
            v[..len].copy_from_slice(b);
            let u = u128::from_le_bytes(v);
            if signed && len < 16 && b[len - 1] & 0x80 != 0 { (u | !0u128 << (8 * len)) as i128 } else { u as i128 }
        };
        match ty {
            1 => if b[0] != 0 { "true".into() } else { "false".into() },
            16 | 18 | 20 | 22 => int(true).to_string(),
            17 | 19 | 21 | 23 => int(false).to_string(),
            32 => format!("{}", f16_to_f32(u16::from_le_bytes([b[0], b[1]]))),
            33 => format!("{}", f(0)),
            48 => floats(2),
            49 | 50 => floats(3),
            51 | 52 => floats(4),
            53 => floats(12),
            54 => floats(16),
            74 | 75 | 77 => {
                let h = u32::from_le_bytes(b.try_into().unwrap());
                dict.and_then(|dict| (dict.0)(h)).filter(|_| h != 0).unwrap_or_else(|| format!("0x{h:08X}"))
            }
            79 => {
                let h = u64::from_le_bytes(b.try_into().unwrap());
                dict.map_or_else(|| format!("0x{h:016X}"), |dict| dict.text64(h))
            }
            96..=98 => {
                let v = int(true) as i64;
                let name = self.enums.get(&extra).and_then(|vals| vals.iter().find(|x| x.0 == v)).and_then(|x| dict.and_then(|dict| (dict.0)(x.1)));
                name.unwrap_or_else(|| v.to_string())
            }
            _ => {
                let text = match ty {
                    66 if self.decoded(66) => self.pointed(b).0,
                    68 => self.string(b).ok().flatten(),
                    _ => None,
                };
                text.unwrap_or_else(|| b.iter().map(|x| format!("{x:02x}")).collect())
            }
        }
    }
}

/// The data of a PSIN entry or a PSO resource as XML; None when it is not of the kind decoded here.
pub fn to_xml(d: &[u8], virt: u64, dict: &Dict) -> Result<Option<String>> {
    let Some(doc) = Doc::parse(d, virt)? else { return Ok(None) };
    let Some((root, at, block)) = doc.root else { return Ok(None) };
    let mut out = Out { xml: Some((String::new(), dict)), cost: 0, texts: 0, reads: HashMap::new() };
    let t = xml_name(dict, root);
    if let Some((x, _)) = &mut out.xml {
        let kind = if d.starts_with(b"PSIN") { "PSIN" } else { "PSO resource" };
        let rule = "values may be edited, items added to an array or a map (copy an <Item>, set n; mark it new=\"1\" to put it in where it is, not at the end) or taken out (<Item delete=\"1\">); references may not change";
        let _ = writeln!(x, "<?xml version=\"1.0\"?>\n<!-- {kind} data (vicerpf): {rule} -->");
        let _ = writeln!(x, "<{t} type=\"{t}\" block=\"{block}\">");
    }
    doc.walk_struct(root, at, 0, &mut out)?;
    let (mut x, _) = out.xml.unwrap();
    let _ = writeln!(x, "</{t}>");
    Ok(Some(x))
}

