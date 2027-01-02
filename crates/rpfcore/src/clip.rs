//! Animation clips (`.zcd`, type 67) to glTF animations. The format is in docs/FORMAT.md, "Clips"; in short:
//!
//! - A clip holds one or more animations (0x70 bytes each: frames at +0x14, frames a sequence at +0x16, the
//!   duration at +0x18, the name at +0x20, the sequences at +0x40 with their count at +0x48, the tracks at +0x50
//!   with theirs at +0x58), each sampled at its own rate over the same time: (frames - 1) / duration.
//! - A track is 12 bytes: the bone (joaat of its lowercase name), the kind (joaat: `bonerotation`,
//!   `bonetranslation`, ...) and the format (0 quaternion, 2 vec3, 4 float). Track i owns slots 4i to 4i+3.
//! - A sequence: a 32-byte header (frames at +0x1A, frame length at +0x1C, frame data at +0x20 + the u32 at
//!   +0x0C), the channel data from +0x20, the frames, then 11 u16 counts and a list of slots for each channel
//!   type (each list padded to a multiple of 4). Types: 0 static quaternion (w rebuilt), 1 static vec3, 2 static
//!   float, 4 quantized float, 5 indirect quantized float, 7 quaternion from three stored values (the list entry
//!   is 4 x track + the rebuilt component), 8 quaternion of four stored values, 10 linear float.
//! - Sequence k starts at frame k x (frames a sequence); neighbours share a frame.

use anyhow::{bail, ensure, Context, Result};

const BASE: u64 = 0x5000_0000;
/// The most values the animations of one file may have (the game's largest has 308,973,404).
pub(crate) const MOST: usize = 1 << 29;
/// The most values one animation may have (the game's largest has 21,414,800).
const ONE: usize = 1 << 26;
/// One animation of a clip: its frames, duration, tracks (bone, kind, format) and the decoded slots,
/// `frames` rows of 4 x tracks values (NaN where nothing writes).
pub struct Animation {
    pub frames: usize,
    pub duration: f32,
    pub tracks: Vec<(u32, u32, u32)>,
    pub slots: Vec<Vec<f32>>,
}

pub(crate) fn u16_at(d: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(d.get(o..o + 2).context("clip: read past the end")?.try_into()?))
}
pub(crate) fn u32_at(d: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(d.get(o..o + 4).context("clip: read past the end")?.try_into()?))
}
pub(crate) fn f32_at(d: &[u8], o: usize) -> Result<f32> {
    Ok(f32::from_bits(u32_at(d, o)?))
}
pub(crate) fn ptr(d: &[u8], o: usize) -> Option<usize> {
    let v = u64::from_le_bytes(d.get(o..o + 8)?.try_into().ok()?);
    (BASE..BASE + d.len() as u64).contains(&v).then(|| (v - BASE) as usize)
}

/// Bits of a little-endian bit string held in 32-bit words, word `w(i)` the i-th.
fn bits(w: &dyn Fn(usize) -> u32, p: usize, n: u32) -> u64 {
    let mut v = 0u64;
    for k in 0..n as usize {
        let b = p + k;
        v |= ((w(b / 32) >> (b % 32)) as u64 & 1) << k;
    }
    v
}

/// The sequences of the animation at `x`, when what is there has an animation's shape (two pointers and two
/// matching counts each).
fn sequences(d: &[u8], x: usize) -> Result<Option<Vec<usize>>> {
    let (Some(ps), Some(_)) = (ptr(d, x + 0x40), ptr(d, x + 0x50)) else { return Ok(None) };
    let (ns, ns2, nt, nt2) = (u16_at(d, x + 0x48)?, u16_at(d, x + 0x4A)?, u16_at(d, x + 0x58)?, u16_at(d, x + 0x5A)?);
    Ok((ns == ns2 && nt == nt2 && (1..1000).contains(&ns) && (1..5000).contains(&nt)).then(|| (0..ns as usize).map(|i| ptr(d, ps + 8 * i)).collect()).flatten())
}

/// Adds the values of `a` to `size`, which has to stay under `MOST`.
pub(crate) fn add(size: &mut usize, a: &Animation) -> Result<()> {
    *size += a.frames * a.tracks.len() * 4;
    ensure!(*size <= MOST, "clip: its animations have more than {MOST} values");
    Ok(())
}

/// The animation at `x`.
pub(crate) fn animation(d: &[u8], x: usize) -> Result<Animation> {
    let seqs = sequences(d, x)?.context("clip: no animation here")?;
    let (pt, nt) = (ptr(d, x + 0x50).context("clip: no tracks")?, u16_at(d, x + 0x58)? as usize);
    let (frames, per) = (u16_at(d, x + 0x14)? as usize, u16_at(d, x + 0x16)? as usize);
    let duration = f32_at(d, x + 0x18)?;
    let tracks = (0..nt).map(|i| Ok((u32_at(d, pt + 12 * i)?, u32_at(d, pt + 12 * i + 4)?, u32_at(d, pt + 12 * i + 8)?))).collect::<Result<Vec<_>>>()?;
    ensure!(frames * tracks.len() * 4 <= ONE, "clip: an animation of {frames} frames and {nt} tracks");
    let mut slots = vec![vec![f32::NAN; 4 * tracks.len()]; frames];
    let mut there = vec![false; frames];
    for (k, &h) in seqs.iter().enumerate() {
        let s = sequence(d, h, tracks.len())?;
        for (f, row) in s.into_iter().enumerate().take(frames.saturating_sub(k * per)) {
            slots[k * per + f] = row;
            there[k * per + f] = true;
        }
    }
    if let Some(f) = there.iter().position(|t| !t) {
        bail!("clip: no sequence has frame {f} of {frames}");
    }
    Ok(Animation { frames, duration, tracks, slots })
}

/// One sequence's frames of slots.
fn sequence(d: &[u8], h: usize, ntracks: usize) -> Result<Vec<Vec<f32>>> {
    let (foff, nf, flen) = (u32_at(d, h + 12)? as usize, u16_at(d, h + 0x16)? as usize, u16_at(d, h + 0x18)? as usize);
    let data = h + 0x20;
    let f0 = data + foff;
    let fend = f0 + nf * flen;
    let mut lists: Vec<Vec<usize>> = Vec::new();
    let mut o = fend + 22;
    for t in 0..11 {
        let c = u16_at(d, fend + 2 * t)? as usize;
        lists.push((0..c).map(|i| u16_at(d, o + 2 * i).map(|v| v as usize)).collect::<Result<_>>()?);
        o += c.div_ceil(4) * 4 * 2;
    }
    ensure!(lists[6].is_empty(), "clip channel type 6, which the game has no decoder for");
    ensure!(lists[9].is_empty() || u16_at(d, h + 0x14)? & 0x8000 == 0, "clip channel type 9 in its second form, which vicerpf does not decode yet");
    ensure!(lists[9].is_empty() || lists[10].is_empty(), "a clip sequence with channels of type 9 and of type 10, which the game reads from one place");
    let n = 4 * ntracks;
    ensure!(nf * n <= ONE, "clip: a sequence of {nf} frames and {ntracks} tracks");
    let mut s = vec![vec![f32::NAN; n]; nf];
    let set = |s: &mut Vec<Vec<f32>>, slot: usize, f: usize, v: f32| -> Result<()> {
        *s.get_mut(f).and_then(|r| r.get_mut(slot)).context("clip slot out of range")? = v;
        Ok(())
    };
    let mut o = data;
    for &sl in &lists[0] {
        let q = [f32_at(d, o)?, f32_at(d, o + 4)?, f32_at(d, o + 8)?];
        let w = (1.0 - q.iter().map(|c| c * c).sum::<f32>()).max(0.0).sqrt();
        for f in 0..nf {
            for (c, v) in q.iter().chain([&w]).enumerate() {
                set(&mut s, sl + c, f, *v)?;
            }
        }
        o += 12;
    }
    for &sl in &lists[1] {
        for c in 0..3 {
            let v = f32_at(d, o + 4 * c)?;
            for f in 0..nf {
                set(&mut s, sl + c, f, v)?;
            }
        }
        o += 12;
    }
    for &sl in &lists[2] {
        let v = f32_at(d, o)?;
        for f in 0..nf {
            set(&mut s, sl, f, v)?;
        }
        o += 4;
    }
    let mut quant = Vec::new();
    for &sl in &lists[4] {
        quant.push((sl, u32_at(d, o)?, f32_at(d, o + 4)?, f32_at(d, o + 8)?));
        o += 12;
    }
    let mut indirect = Vec::new();
    for &sl in &lists[5] {
        let (ib, vb, n, sc, of) = (u32_at(d, o)?, u32_at(d, o + 4)?, u32_at(d, o + 8)? as usize, f32_at(d, o + 12)?, f32_at(d, o + 16)?);
        ensure!(vb > 0 && vb <= 32 && ib <= 32, "clip: indirect channel of {vb}-bit values");
        let pal = o + 20;
        ensure!(n <= d.len().saturating_sub(pal) / 4, "clip: an indirect channel of {n} words");
        let w = |i: usize| u32_at(d, pal + 4 * i).unwrap_or(0);
        let values: Vec<f32> = (0..n * 32 / vb as usize).map(|k| bits(&w, k * vb as usize, vb) as f32 * sc + of).collect();
        indirect.push((sl, ib, values));
        o += 20 + 4 * n;
    }
    let mut linear = Vec::new();
    for (&sl, lanes) in lists[9].iter().map(|s| (s, 4)).chain(lists[10].iter().map(|s| (s, 8))) {
        let n = u32_at(d, o)? as usize;
        ensure!(n <= d.len() / 4, "clip: a linear float channel of {n} words");
        let words = (0..n).map(|i| u32_at(d, o + 4 * i)).collect::<Result<Vec<_>>>()?;
        linear.push((sl, words, lanes));
        o += 4 * n;
    }
    ensure!(o == f0, "clip: the channel data ends at 0x{o:x}, the frames start at 0x{f0:x}");
    for f in 0..nf {
        let base = f0 + f * flen;
        let w = |i: usize| u32_at(d, base + 4 * i).unwrap_or(0);
        let mut p = 0;
        for &sl in &lists[3] {
            set(&mut s, sl, f, f32::from_bits(bits(&w, p, 32) as u32))?;
            p += 32;
        }
        for &(sl, b, sc, of) in &quant {
            set(&mut s, sl, f, bits(&w, p, b) as f32 * sc + of)?;
            p += b as usize;
        }
        for (sl, ib, values) in &indirect {
            let i = bits(&w, p, *ib) as usize;
            set(&mut s, *sl, f, *values.get(i).context("clip: palette index out of range")?)?;
            p += *ib as usize;
        }
    }
    for (sl, words, lanes) in &linear {
        for (f, v) in linear_float(words, nf, *lanes)?.into_iter().enumerate() {
            set(&mut s, *sl, f, v)?;
        }
    }
    // 7: three stored, the fourth (component k of the entry) rebuilt; 8: four stored; both normalized
    for (t, &e) in lists[7].iter().map(|e| (7, e)).chain(lists[8].iter().map(|e| (8, e))) {
        let (tr, k) = (e >> 2, e & 3);
        for row in s.iter_mut() {
            let q = row.get_mut(4 * tr..4 * tr + 4).context("clip quaternion out of range")?;
            if t == 7 {
                let abc = [q[0], q[1], q[2]];
                let r = (1.0 - abc.iter().map(|c| c * c).sum::<f32>()).max(0.0).sqrt();
                let mut it = abc.into_iter();
                for (c, v) in q.iter_mut().enumerate() {
                    *v = if c == k { r } else { it.next().unwrap() };
                }
            }
            let l = q.iter().map(|c| c * c).sum::<f32>().sqrt();
            if l > 0.0 {
                q.iter_mut().for_each(|c| *c /= l);
            }
        }
    }
    Ok(s)
}

/// A linear float channel of 4 lanes (type 9) or 8 (type 10): chunks of 64 frames, each with a lane bit offset and
/// a start value; a field width per `lanes` frames (unary); frame f's field in lane f % `lanes` (word-interleaved);
/// a field is a zigzag second difference, summed twice.
fn linear_float(words: &[u32], nf: usize, lanes: usize) -> Result<Vec<f32>> {
    ensure!(words.len() >= 4, "clip: a linear float channel of {} words", words.len());
    let (b0, b1, rows) = ((words[1] & 255) as u32, ((words[1] >> 8) & 255) as u32, (words[1] >> 16) as usize);
    let (scale, offset) = (f32::from_bits(words[2]), f32::from_bits(words[3]));
    let nh = words.len().checked_sub(4 + lanes * rows).context("clip: a linear float channel shorter than its lanes")?;
    let head = |i: usize| words.get(4 + i).copied().unwrap_or(0);
    let lane = |l: usize| move |i: usize| words.get(4 + nh + l + lanes * i).copied().unwrap_or(0);
    let nc = nf.div_ceil(64);
    let mut p = 0;
    let mut offs = Vec::new();
    let mut starts = Vec::new();
    for _ in 0..nc {
        offs.push(bits(&head, p, b0) as usize);
        p += b0 as usize;
    }
    for _ in 0..nc {
        starts.push(bits(&head, p, b1) as i64);
        p += b1 as usize;
    }
    let mut widths = Vec::new();
    for c in 0..nc {
        let n = (nf - 64 * c).min(64) - 1;
        for _ in 0..n.div_ceil(lanes) {
            let mut k = 0;
            while bits(&head, p, 1) == 0 {
                p += 1;
                k += 1;
                ensure!(p < nh * 32, "clip: a linear float header runs out");
            }
            p += 1;
            widths.push(k as u32);
        }
    }
    let mut out = vec![0f32; nf];
    let mut g = 0;
    for c in 0..nc {
        let end = nf.min(64 * c + 64);
        let (mut v, mut vel, mut lp) = (starts[c], 0i64, offs[c]);
        for f in 64 * c..end {
            out[f] = v as f32 * scale + offset;
            let i = f - 64 * c;
            if f == end - 1 {
                break;
            }
            let k = widths[g + i / lanes];
            let n = bits(&lane(i % lanes), lp, k) as i64;
            vel += (n >> 1) ^ -(n & 1);
            v += vel;
            if i % lanes == lanes - 1 {
                lp += k as usize;
            }
        }
        g += (end - 64 * c - 1).div_ceil(lanes);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A linear float channel of 3 frames: start 5, then second differences +2 and -1 (zigzag 4 and 1) in lanes 0
    /// and 1, widths 3 (one group): 5, 7, 8.
    #[test]
    fn a_linear_float_channel_sums_its_differences_twice() {
        // header bits: offset (b0 = 4) 0, start (b1 = 4) 5, then the group's width 3 in unary (0001)
        let head: u32 = 5 << 4 | 0b1000 << 8;
        let mut words = vec![0u32, 4 | 4 << 8 | 1 << 16, 1f32.to_bits(), 0f32.to_bits(), head];
        // 8 lanes, one row: lane 0 holds 4 (zigzag +2), lane 1 holds 1 (zigzag -1)
        words.extend([4, 1, 0, 0, 0, 0, 0, 0]);
        words[0] = words.len() as u32;
        assert_eq!(linear_float(&words, 3, 8).unwrap(), vec![5.0, 7.0, 8.0]);
    }

    /// The same with 4 lanes, seven frames: two groups, 3 bits wide and then 2.
    #[test]
    fn a_linear_float_channel_of_four_lanes_has_a_width_every_four_frames() {
        let head: u32 = 5 << 4 | 0b1000 << 8 | 0b100 << 12;
        let mut words = vec![0u32, 4 | 4 << 8 | 1 << 16, 1f32.to_bits(), 0f32.to_bits(), head];
        // zigzag +2, -1, 0, 0 and then, from bit 3, -1, +1
        words.extend([4 | 1 << 3, 1 | 2 << 3, 0, 0]);
        words[0] = words.len() as u32;
        assert_eq!(linear_float(&words, 7, 4).unwrap(), vec![5.0, 7.0, 8.0, 9.0, 10.0, 10.0, 11.0]);
    }

    /// A float kept whole in each frame (type 3) comes before the frame's quantized ones (type 4).
    #[test]
    fn a_raw_float_comes_first_in_each_frame() {
        let mut d = vec![0u8; 0x20];
        d[0x0C] = 12;
        d[0x16] = 2;
        d[0x18] = 8;
        d.extend([8u32.to_le_bytes(), 0.5f32.to_le_bytes(), 1f32.to_le_bytes()].concat());
        for (raw, step) in [(0.1f32, 4u32), (-7.25, 6)] {
            d.extend([raw.to_le_bytes(), step.to_le_bytes()].concat());
        }
        let counts = [0u16, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0];
        let slots = [0u16, 0, 0, 0, 4, 0, 0, 0];
        d.extend(counts.iter().chain(&slots).flat_map(|v| v.to_le_bytes()));
        let s = sequence(&d, 0, 2).unwrap();
        assert_eq!([s[0][0], s[0][4], s[1][0], s[1][4]], [0.1, 3.0, -7.25, 4.0]);
    }
}
