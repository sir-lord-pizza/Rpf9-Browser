//! XMA2 to PCM, ported from FFmpeg's wmaprodec.c (LGPL 2.1 or later). Only what XMA2 uses: one stream
//! of one or two channels, 2 KiB packets, frames of 512 samples, decode flags 0x10D6.

mod tables;

use anyhow::{ensure, Result};
use std::f64::consts::PI;
use tables::*;

const PACKET: usize = 2048;
const SPF: usize = 512;
const OUT_LEN: usize = SPF + SPF / 2;
const MIN_SUBFRAME: usize = SPF / 4;
const MAX_SUBFRAMES: usize = 32;
const MAX_BANDS: usize = 29;
const BLOCK_SIZES: usize = 3;
const LOG2_FRAME_SIZE: u32 = 15;
/// Samples FFmpeg drops at the start of an XMA stream.
const DELAY: usize = 64;

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    len: usize,
}

impl<'a> Bits<'a> {
    fn new(d: &'a [u8], len: usize) -> Self {
        Bits { d, pos: 0, len }
    }
    fn left(&self) -> isize {
        self.len as isize - self.pos as isize
    }
    fn peek32(&self) -> u32 {
        let b = self.pos >> 3;
        let mut v = 0u64;
        for i in 0..5 {
            v = v << 8 | *self.d.get(b + i).unwrap_or(&0) as u64;
        }
        ((v << (self.pos & 7)) >> 8) as u32
    }
    fn read(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek32() >> (32 - n);
        self.pos += n as usize;
        v
    }
    fn bit(&mut self) -> bool {
        self.read(1) == 1
    }
    fn sbits(&mut self, n: u32) -> i32 {
        ((self.read(n) << (32 - n)) as i32) >> (32 - n)
    }
    fn skip(&mut self, n: usize) {
        self.pos += n;
    }
    fn large(&mut self) -> u32 {
        let mut n = 8;
        if self.bit() {
            n += 8;
            if self.bit() {
                n += 8;
                if self.bit() {
                    n += 7;
                }
            }
        }
        self.read(n)
    }
}

/// A prefix code given as FFmpeg gives it: code lengths in the order of the codes.
struct Vlc {
    codes: Vec<u32>,
    lens: Vec<u8>,
    syms: Vec<i32>,
}

impl Vlc {
    fn new(lens: &[u8], syms: impl Iterator<Item = i32>) -> Self {
        let mut code = 0u64;
        let mut codes = Vec::with_capacity(lens.len());
        for &l in lens {
            codes.push(code as u32);
            code += 1 << (32 - l);
        }
        Vlc { codes, lens: lens.to_vec(), syms: syms.collect() }
    }
    fn get(&self, b: &mut Bits) -> i32 {
        let v = b.peek32();
        let i = self.codes.partition_point(|&c| c <= v).saturating_sub(1);
        b.pos += self.lens[i] as usize;
        self.syms[i]
    }
}

struct Codes {
    sf: Vlc,
    sf_rl: Vlc,
    coef: [Vlc; 2],
    vec4: Vlc,
    vec2: Vlc,
    vec1: Vlc,
}

impl Codes {
    fn new() -> Self {
        let w = |s: &[u16], off: i32| s.iter().map(move |&v| v as i32 + off).collect::<Vec<_>>().into_iter();
        Codes {
            sf: Vlc::new(&SCALE_TABLE_LENS, w(&SCALE_TABLE_SYMS, -60)),
            sf_rl: Vlc::new(&SCALE_RL_TABLE_LENS, w(&SCALE_RL_TABLE_SYMS, 0)),
            coef: [Vlc::new(&COEF0_LENS, w(&COEF0_SYMS, 0)), Vlc::new(&COEF1_TABLE_LENS, w(&COEF1_TABLE_SYMS, 0))],
            vec4: Vlc::new(&VEC4_LENS, w(&VEC4_SYMS, -1)),
            vec2: Vlc::new(&VEC2_TABLE_LENS, w(&VEC2_TABLE_SYMS, -1)),
            vec1: Vlc::new(&VEC1_TABLE_LENS, w(&VEC1_TABLE_SYMS, 0)),
        }
    }
}

/// The inverse MDCT of FFmpeg's `imdct_half`: `n` coefficients to the middle `n` of the 2n samples.
struct Imdct {
    n: usize,
    tcos: Vec<f32>,
    tsin: Vec<f32>,
    fft: Fft,
}

impl Imdct {
    fn new(n: usize, scale: f64) -> Self {
        let full = 2 * n;
        let s = scale.sqrt();
        let (mut tcos, mut tsin) = (Vec::new(), Vec::new());
        for i in 0..full / 4 {
            let a = 2.0 * PI * (i as f64 + 0.125) / full as f64;
            tcos.push((-a.cos() * s) as f32);
            tsin.push((-a.sin() * s) as f32);
        }
        Imdct { n, tcos, tsin, fft: Fft::new(full / 4) }
    }

    fn run(&self, input: &[f32], out: &mut [f32]) {
        let (n2, n4, n8) = (self.n, self.n / 2, self.n / 4);
        let mut z = vec![(0f32, 0f32); n4];
        for k in 0..n4 {
            let (a, b) = (input[n2 - 1 - 2 * k], input[2 * k]);
            let (c, s) = (self.tcos[k], self.tsin[k]);
            z[k] = (a * c - b * s, a * s + b * c);
        }
        self.fft.run(&mut z);
        for k in 0..n8 {
            let (p, q) = (n8 - k - 1, n8 + k);
            let (zp, zq) = (z[p], z[q]);
            let r0 = zp.1 * self.tsin[p] - zp.0 * self.tcos[p];
            let i1 = zp.1 * self.tcos[p] + zp.0 * self.tsin[p];
            let r1 = zq.1 * self.tsin[q] - zq.0 * self.tcos[q];
            let i0 = zq.1 * self.tcos[q] + zq.0 * self.tsin[q];
            z[p] = (r0, i0);
            z[q] = (r1, i1);
        }
        for (k, v) in z.iter().enumerate() {
            out[2 * k] = v.0;
            out[2 * k + 1] = v.1;
        }
    }
}

struct Fft {
    n: usize,
    tw: Vec<(f32, f32)>,
}

impl Fft {
    fn new(n: usize) -> Self {
        Fft { n, tw: (0..n / 2).map(|k| { let a = 2.0 * PI * k as f64 / n as f64; (a.cos() as f32, a.sin() as f32) }).collect() }
    }

    fn run(&self, z: &mut [(f32, f32)]) {
        let n = self.n;
        let bits = n.trailing_zeros();
        for i in 0..n {
            let j = i.reverse_bits() >> (usize::BITS - bits);
            if j > i {
                z.swap(i, j);
            }
        }
        let mut size = 2;
        while size <= n {
            let step = n / size;
            for start in (0..n).step_by(size) {
                for k in 0..size / 2 {
                    let w = self.tw[k * step];
                    let a = z[start + k];
                    let b = z[start + k + size / 2];
                    let t = (b.0 * w.0 - b.1 * w.1, b.0 * w.1 + b.1 * w.0);
                    z[start + k] = (a.0 + t.0, a.1 + t.1);
                    z[start + k + size / 2] = (a.0 - t.0, a.1 - t.1);
                }
            }
            size *= 2;
        }
    }
}

#[derive(Clone)]
struct Chan {
    prev_block_len: usize,
    transmit_coefs: bool,
    num_subframes: usize,
    subframe_len: [usize; MAX_SUBFRAMES],
    cur_subframe: usize,
    decoded_samples: usize,
    grouped: bool,
    quant_step: i32,
    reuse_sf: bool,
    scale_factor_step: i32,
    max_scale_factor: i32,
    saved_sf: [[i32; MAX_BANDS]; 2],
    sf_idx: usize,
    sf_cur: usize,
    table_idx: usize,
    coeffs: usize,
    num_vec_coeffs: usize,
    out: [f32; OUT_LEN],
}

impl Chan {
    fn new() -> Self {
        Chan {
            prev_block_len: SPF,
            transmit_coefs: false,
            num_subframes: 0,
            subframe_len: [0; MAX_SUBFRAMES],
            cur_subframe: 0,
            decoded_samples: 0,
            grouped: false,
            quant_step: 0,
            reuse_sf: false,
            scale_factor_step: 0,
            max_scale_factor: 0,
            saved_sf: [[0; MAX_BANDS]; 2],
            sf_idx: 0,
            sf_cur: 0,
            table_idx: 0,
            coeffs: 0,
            num_vec_coeffs: 0,
            out: [0.0; OUT_LEN],
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Group {
    num_channels: usize,
    transform: bool,
    transform_band: [bool; MAX_BANDS],
    matrix: [f32; 4],
    chans: [usize; 2],
}

struct Bad;
type Step<T> = std::result::Result<T, Bad>;

struct Decoder {
    nch: usize,
    codes: Codes,
    num_sfb: [usize; BLOCK_SIZES],
    sfb_offsets: [[usize; MAX_BANDS]; BLOCK_SIZES],
    sf_offsets: [[[usize; MAX_BANDS]; BLOCK_SIZES]; BLOCK_SIZES],
    windows: Vec<Vec<f32>>,
    imdct: Vec<Imdct>,
    chans: Vec<Chan>,
    groups: Vec<Group>,
    tmp: [f32; SPF],
    saved: Vec<u8>,
    saved_bits: usize,
    packet_loss: bool,
    skip_frame: bool,
    subframe_len: usize,
    cur_chans: Vec<usize>,
    num_bands: usize,
    table_idx: usize,
    esc_len: u32,
    transmit_num_vec_coeffs: bool,
    pcm: Vec<Vec<f32>>,
}

impl Decoder {
    fn new(nch: usize, sample_rate: u32) -> Self {
        let rate = match sample_rate {
            r if r > 44100 => 48000,
            r if r > 32000 => 44100,
            r if r > 24000 => 32000,
            _ => 24000,
        };
        let mut num_sfb = [0; BLOCK_SIZES];
        let mut sfb_offsets = [[0usize; MAX_BANDS]; BLOCK_SIZES];
        for i in 0..BLOCK_SIZES {
            let len = SPF >> i;
            let mut band = 1;
            let mut x = 0;
            while x < MAX_BANDS - 1 && sfb_offsets[i][band - 1] < len {
                let offset = ((len * 2 * CRITICAL_FREQ[x] as usize) / rate + 2) & !3;
                if offset > sfb_offsets[i][band - 1] {
                    sfb_offsets[i][band] = offset;
                    band += 1;
                }
                if offset >= len {
                    break;
                }
                x += 1;
            }
            sfb_offsets[i][band - 1] = len;
            num_sfb[i] = band - 1;
        }
        let mut sf_offsets = [[[0usize; MAX_BANDS]; BLOCK_SIZES]; BLOCK_SIZES];
        for i in 0..BLOCK_SIZES {
            for b in 0..num_sfb[i] {
                let offset = ((sfb_offsets[i][b] + sfb_offsets[i][b + 1] - 1) << i) >> 1;
                for x in 0..BLOCK_SIZES {
                    let mut v = 0;
                    while v + 1 < MAX_BANDS && sfb_offsets[x][v + 1] << x < offset {
                        v += 1;
                    }
                    sf_offsets[i][x][b] = v;
                }
            }
        }
        let windows = (6..=9).map(|bits| { let n = 1usize << bits; (0..n).map(|i| ((i as f64 + 0.5) * (PI / (2.0 * n as f64))).sin() as f32).collect() }).collect();
        let imdct = (6..=9).map(|bits| { let n = 1usize << bits; Imdct::new(n, 1.0 / (n as f64 / 2.0) / 32768.0) }).collect();
        Decoder {
            nch,
            codes: Codes::new(),
            num_sfb,
            sfb_offsets,
            sf_offsets,
            windows,
            imdct,
            chans: vec![Chan::new(); nch],
            groups: Vec::new(),
            tmp: [0.0; SPF],
            saved: Vec::new(),
            saved_bits: 0,
            packet_loss: true,
            skip_frame: true,
            subframe_len: 0,
            cur_chans: Vec::new(),
            num_bands: 0,
            table_idx: 0,
            esc_len: 0,
            transmit_num_vec_coeffs: false,
            pcm: vec![Vec::new(); nch],
        }
    }

    fn save_bits(&mut self, gb: &mut Bits, mut n: usize, append: bool) {
        if !append {
            self.saved.clear();
            self.saved_bits = 0;
        }
        while n > 0 {
            let take = n.min(24) as u32;
            let v = gb.read(take);
            for k in (0..take).rev() {
                let bit = (v >> k) & 1;
                if self.saved_bits % 8 == 0 {
                    self.saved.push(0);
                }
                if bit == 1 {
                    *self.saved.last_mut().unwrap() |= 0x80 >> (self.saved_bits % 8);
                }
                self.saved_bits += 1;
            }
            n -= take as usize;
        }
    }

    fn packet(&mut self, data: &[u8]) {
        let mut gb = Bits::new(data, PACKET * 8);
        gb.read(6);
        let nbpf = gb.read(LOG2_FRAME_SIZE) as usize;
        gb.skip(3);
        gb.read(8);
        let mut done = false;
        if nbpf > 0 {
            let left = gb.left().max(0) as usize;
            let n = if nbpf >= left {
                done = true;
                left
            } else {
                nbpf
            };
            self.save_bits(&mut gb, n, true);
            if !self.packet_loss {
                let _ = self.frame();
            }
        }
        if self.packet_loss {
            self.saved.clear();
            self.saved_bits = 0;
            self.packet_loss = false;
        }
        loop {
            if gb.left() < 0 {
                self.packet_loss = true;
            }
            if self.packet_loss {
                return;
            }
            if done {
                if gb.left() > 0 {
                    let n = gb.left() as usize;
                    self.save_bits(&mut gb, n, false);
                }
                return;
            }
            if gb.left() > LOG2_FRAME_SIZE as isize {
                let size = (gb.peek32() >> (32 - LOG2_FRAME_SIZE)) as usize;
                if size > 0 && size as isize <= gb.left() {
                    self.save_bits(&mut gb, size, false);
                    done = !self.frame();
                    continue;
                }
            }
            done = true;
        }
    }

    /// One frame of the saved bits. Whether more frames follow in the packet.
    fn frame(&mut self) -> bool {
        let saved = std::mem::take(&mut self.saved);
        let mut gb = Bits::new(&saved, self.saved_bits);
        let r = self.frame_in(&mut gb);
        self.saved = saved;
        match r {
            Ok(more) => more,
            Err(Bad) => {
                self.packet_loss = true;
                false
            }
        }
    }

    fn frame_in(&mut self, gb: &mut Bits) -> Step<bool> {
        let len = gb.read(LOG2_FRAME_SIZE) as usize;
        self.tile_header(gb)?;
        if self.nch > 1 && gb.bit() && gb.bit() {
            gb.skip(4 * self.nch * self.nch);
        }
        gb.read(8);
        if gb.bit() {
            if gb.bit() {
                gb.read(10);
            }
            if gb.bit() {
                gb.read(10);
            }
        }
        let mut subframes = 0;
        for c in &mut self.chans {
            c.decoded_samples = 0;
            c.cur_subframe = 0;
            c.reuse_sf = false;
            subframes += c.num_subframes;
        }
        while subframes > 0 {
            let n = self.subframe(gb)?;
            if n == 0 {
                return Err(Bad);
            }
            subframes = subframes.saturating_sub(n);
        }
        let got = !self.skip_frame;
        self.skip_frame = false;
        for (c, pcm) in self.chans.iter_mut().zip(&mut self.pcm) {
            if got {
                pcm.extend_from_slice(&c.out[..SPF]);
            }
            c.out.copy_within(SPF..OUT_LEN, 0);
        }
        if len != gb.pos + 2 {
            return Err(Bad);
        }
        gb.skip(len - gb.pos - 1);
        Ok(gb.bit())
    }

    fn subframe_length(&self, gb: &mut Bits, offset: usize) -> Step<usize> {
        if offset == SPF - MIN_SUBFRAME {
            return Ok(MIN_SUBFRAME);
        }
        if gb.left() < 1 {
            return Err(Bad);
        }
        let shift = if gb.bit() { 1 + gb.read(1) } else { 0 };
        let len = SPF >> shift;
        if len < MIN_SUBFRAME {
            return Err(Bad);
        }
        Ok(len)
    }

    fn tile_header(&mut self, gb: &mut Bits) -> Step<()> {
        let nch = self.nch;
        let mut num_samples = [0usize; 2];
        let mut contains = [false; 2];
        let mut for_cur = nch;
        let mut min_len = 0;
        for c in &mut self.chans {
            c.num_subframes = 0;
        }
        let fixed = gb.bit();
        loop {
            for c in 0..nch {
                contains[c] = if num_samples[c] == min_len { fixed || for_cur == 1 || min_len == SPF - MIN_SUBFRAME || gb.bit() } else { false };
            }
            let len = self.subframe_length(gb, min_len)?;
            min_len += len;
            for c in 0..nch {
                let ch = &mut self.chans[c];
                if contains[c] {
                    if ch.num_subframes >= MAX_SUBFRAMES {
                        return Err(Bad);
                    }
                    ch.subframe_len[ch.num_subframes] = len;
                    num_samples[c] += len;
                    ch.num_subframes += 1;
                    if num_samples[c] > SPF {
                        return Err(Bad);
                    }
                } else if num_samples[c] <= min_len {
                    if num_samples[c] < min_len {
                        for_cur = 0;
                        min_len = num_samples[c];
                    }
                    for_cur += 1;
                }
            }
            if min_len >= SPF {
                return Ok(());
            }
        }
    }

    fn channel_transform(&mut self, gb: &mut Bits) -> Step<()> {
        self.groups.clear();
        if self.nch < 2 {
            return Ok(());
        }
        let mut remaining = self.cur_chans.len();
        if gb.bit() {
            return Err(Bad);
        }
        while remaining > 0 && self.groups.len() < self.cur_chans.len() {
            let mut g = Group { num_channels: remaining, ..Default::default() };
            let mut k = 0;
            for &c in &self.cur_chans {
                if !self.chans[c].grouped && k < 2 {
                    g.chans[k] = c;
                    k += 1;
                }
                self.chans[c].grouped = true;
            }
            if g.num_channels == 2 {
                if gb.bit() {
                    if gb.bit() {
                        return Err(Bad);
                    }
                } else {
                    g.transform = true;
                    g.matrix = [1.0, -1.0, 1.0, 1.0];
                }
            }
            if g.transform {
                if !gb.bit() {
                    for b in 0..self.num_bands {
                        g.transform_band[b] = gb.bit();
                    }
                } else {
                    g.transform_band = [true; MAX_BANDS];
                }
            }
            remaining -= g.num_channels;
            self.groups.push(g);
        }
        Ok(())
    }

    fn coeffs(&mut self, gb: &mut Bits, c: usize) {
        const FVAL: [f32; 16] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0];
        let table = gb.bit() as usize;
        let (run, level): (&[u16], &[f32]) = if table == 1 { (&COEF1_RUN, &COEF1_LEVEL) } else { (&COEF0_RUN, &COEF0_LEVEL) };
        let len = self.subframe_len;
        let ch = &mut self.chans[c];
        let base = ch.coeffs;
        let mut rl_mode = false;
        let mut cur = 0;
        let mut zeros = 0;
        while (self.transmit_num_vec_coeffs || !rl_mode) && cur + 3 < ch.num_vec_coeffs {
            let mut vals = [0f32; 4];
            let idx = self.codes.vec4.get(gb);
            if idx < 0 {
                for i in (0..4).step_by(2) {
                    let idx = self.codes.vec2.get(gb);
                    if idx < 0 {
                        let mut one = || {
                            let mut v = self.codes.vec1.get(gb) as u32;
                            if v == VEC1_TABLE_SYMS.len() as u32 - 1 {
                                v += gb.large();
                            }
                            v as f32
                        };
                        vals[i] = one();
                        vals[i + 1] = one();
                    } else {
                        vals[i] = FVAL[(idx >> 4) as usize & 15];
                        vals[i + 1] = FVAL[idx as usize & 15];
                    }
                }
            } else {
                let idx = idx as usize;
                vals = [FVAL[idx >> 12 & 15], FVAL[idx >> 8 & 15], FVAL[idx >> 4 & 15], FVAL[idx & 15]];
            }
            for v in vals {
                if v != 0.0 {
                    ch.out[base + cur] = if gb.bit() { v } else { -v };
                    zeros = 0;
                } else {
                    ch.out[base + cur] = 0.0;
                    zeros += 1;
                    rl_mode |= zeros > len >> 8;
                }
                cur += 1;
            }
        }
        if cur < len {
            ch.out[base + cur..base + len].fill(0.0);
            let vlc = &self.codes.coef[table];
            let mask = len - 1;
            let mut offset = cur;
            while offset < len {
                let code = vlc.get(gb);
                if code > 1 {
                    let code = code as usize;
                    offset += run[code] as usize;
                    let v = level[code];
                    ch.out[base + (offset & mask)] = if gb.bit() { v } else { -v };
                } else if code == 1 {
                    break;
                } else {
                    let lv = gb.large() as f32;
                    if gb.bit() {
                        if gb.bit() {
                            if gb.bit() {
                                return;
                            }
                            offset += gb.read(self.esc_len) as usize + 4;
                        } else {
                            offset += gb.read(2) as usize + 1;
                        }
                    }
                    ch.out[base + (offset & mask)] = if gb.bit() { lv } else { -lv };
                }
                offset += 1;
            }
        }
    }

    fn scale_factors(&mut self, gb: &mut Bits) -> Step<()> {
        let nb = self.num_bands;
        for &c in &self.cur_chans {
            let sf_offsets = self.sf_offsets[self.table_idx][self.chans[c].table_idx];
            let ch = &mut self.chans[c];
            ch.sf_cur = 1 - ch.sf_idx;
            if ch.reuse_sf {
                for b in 0..nb {
                    ch.saved_sf[ch.sf_cur][b] = ch.saved_sf[ch.sf_idx][sf_offsets[b]];
                }
            }
            if ch.cur_subframe == 0 || gb.bit() {
                let cur = ch.sf_cur;
                if !ch.reuse_sf {
                    ch.scale_factor_step = gb.read(2) as i32 + 1;
                    let mut val = 45 / ch.scale_factor_step;
                    for b in 0..nb {
                        val += self.codes.sf.get(gb);
                        ch.saved_sf[cur][b] = val;
                    }
                } else {
                    let mut i = 0;
                    while i < nb {
                        let idx = self.codes.sf_rl.get(gb);
                        let (val, sign, skip) = if idx == 0 {
                            let code = gb.read(14) as i32;
                            (code >> 6, (code & 1) - 1, ((code & 0x3f) >> 1) as usize)
                        } else if idx == 1 {
                            break;
                        } else {
                            let idx = idx as usize;
                            (SCALE_RL_LEVEL[idx] as i32, gb.bit() as i32 - 1, SCALE_RL_RUN[idx] as usize)
                        };
                        i += skip;
                        if i >= nb {
                            return Err(Bad);
                        }
                        ch.saved_sf[cur][i] += (val ^ sign) - sign;
                        i += 1;
                    }
                }
                ch.sf_idx = 1 - ch.sf_idx;
                ch.table_idx = self.table_idx;
                ch.reuse_sf = true;
            }
            let sf = &ch.saved_sf[ch.sf_cur][..nb];
            ch.max_scale_factor = sf.iter().copied().max().unwrap_or(0);
        }
        Ok(())
    }

    fn subframe(&mut self, gb: &mut Bits) -> Step<usize> {
        let mut offset = SPF;
        let mut len = SPF;
        for c in &mut self.chans {
            c.grouped = false;
            if offset > c.decoded_samples {
                offset = c.decoded_samples;
                len = *c.subframe_len.get(c.cur_subframe).ok_or(Bad)?;
            }
        }
        self.cur_chans.clear();
        for (i, c) in self.chans.iter_mut().enumerate() {
            if offset == c.decoded_samples && c.subframe_len.get(c.cur_subframe) == Some(&len) {
                c.decoded_samples += len;
                self.cur_chans.push(i);
            }
        }
        if len == 0 || !len.is_power_of_two() || len < MIN_SUBFRAME || len > SPF {
            return Err(Bad);
        }
        self.table_idx = (SPF / len).trailing_zeros() as usize;
        self.num_bands = self.num_sfb[self.table_idx];
        let sfb = self.sfb_offsets[self.table_idx];
        let at = offset + SPF / 2;
        for &c in &self.cur_chans {
            self.chans[c].coeffs = at;
        }
        self.subframe_len = len;
        self.esc_len = (len - 1).ilog2() + 1;

        if gb.bit() {
            let mut fill = gb.read(2) as usize;
            if fill == 0 {
                let n = gb.read(4);
                fill = gb.read(n) as usize + 1;
            }
            if gb.pos + fill > self.saved_bits {
                return Err(Bad);
            }
            gb.skip(fill);
        }
        if gb.bit() {
            return Err(Bad);
        }
        self.channel_transform(gb)?;

        let mut transmit = false;
        for &c in &self.cur_chans {
            let t = gb.bit();
            self.chans[c].transmit_coefs = t;
            transmit |= t;
        }
        if transmit {
            let mut quant_step = 90;
            self.transmit_num_vec_coeffs = gb.bit();
            if self.transmit_num_vec_coeffs {
                let bits = ((len + 3) / 4).ilog2() + 1;
                for &c in &self.cur_chans {
                    let n = (gb.read(bits) as usize) << 2;
                    if n > len {
                        return Err(Bad);
                    }
                    self.chans[c].num_vec_coeffs = n;
                }
            } else {
                for &c in &self.cur_chans {
                    self.chans[c].num_vec_coeffs = len;
                }
            }
            let mut step = gb.sbits(6);
            quant_step += step;
            if step == -32 || step == 31 {
                let sign = (step == 31) as i32 - 1;
                let mut quant = 0;
                while gb.pos + 5 < self.saved_bits {
                    step = gb.read(5) as i32;
                    if step != 31 {
                        break;
                    }
                    quant += 31;
                }
                quant_step += ((quant + step) ^ sign) - sign;
            }
            if self.cur_chans.len() == 1 {
                self.chans[self.cur_chans[0]].quant_step = quant_step;
            } else {
                let modifier = gb.read(3);
                for &c in &self.cur_chans {
                    self.chans[c].quant_step = quant_step;
                    if gb.bit() {
                        self.chans[c].quant_step += if modifier > 0 { gb.read(modifier) as i32 + 1 } else { 1 };
                    }
                }
            }
            self.scale_factors(gb)?;
        }

        for i in 0..self.cur_chans.len() {
            let c = self.cur_chans[i];
            if self.chans[c].transmit_coefs && gb.pos < self.saved_bits {
                self.coeffs(gb, c);
            } else {
                let ch = &mut self.chans[c];
                ch.out[at..at + len].fill(0.0);
            }
        }

        if transmit {
            self.inverse_channel_transform(&sfb);
            let imdct = &self.imdct[(len.trailing_zeros() - 6) as usize];
            for &c in &self.cur_chans {
                let ch = &mut self.chans[c];
                let sf = ch.saved_sf[ch.sf_cur];
                for b in 0..self.num_bands {
                    let start = sfb[b];
                    let end = sfb[b + 1].min(len);
                    let exp = ch.quant_step - (ch.max_scale_factor - sf[b]) * ch.scale_factor_step;
                    let q = 10f64.powf(exp as f64 / 20.0) as f32;
                    for i in start..end {
                        self.tmp[i] = ch.out[at + i] * q;
                    }
                }
                imdct.run(&self.tmp[..len], &mut ch.out[at..at + len]);
            }
        }

        for &c in &self.cur_chans {
            let ch = &mut self.chans[c];
            let mut winlen = ch.prev_block_len;
            let mut start = at - winlen / 2;
            if len < winlen {
                start += (winlen - len) / 2;
                winlen = len;
            }
            let win = &self.windows[(winlen.trailing_zeros() - 6) as usize];
            let half = winlen / 2;
            for i in 0..half {
                let (p, q) = (start + i, start + winlen - 1 - i);
                let (s0, s1) = (ch.out[p], ch.out[q]);
                let (wi, wj) = (win[i], win[winlen - 1 - i]);
                ch.out[p] = s0 * wj - s1 * wi;
                ch.out[q] = s0 * wi + s1 * wj;
            }
            ch.prev_block_len = len;
        }

        for &c in &self.cur_chans {
            let ch = &mut self.chans[c];
            if ch.cur_subframe >= ch.num_subframes {
                return Err(Bad);
            }
            ch.cur_subframe += 1;
        }
        Ok(self.cur_chans.len())
    }

    fn inverse_channel_transform(&mut self, sfb: &[usize; MAX_BANDS]) {
        let len = self.subframe_len;
        for g in &self.groups {
            if !g.transform {
                continue;
            }
            let (a, b) = (g.chans[0], g.chans[1]);
            let (oa, ob) = (self.chans[a].coeffs, self.chans[b].coeffs);
            for band in 0..self.num_bands {
                let start = sfb[band];
                let end = sfb[band + 1].min(len);
                for i in start..end {
                    let (x, y) = (self.chans[a].out[oa + i], self.chans[b].out[ob + i]);
                    if g.transform_band[band] {
                        self.chans[a].out[oa + i] = x * g.matrix[0] + y * g.matrix[1];
                        self.chans[b].out[ob + i] = x * g.matrix[2] + y * g.matrix[3];
                    } else if self.nch == 2 {
                        self.chans[a].out[oa + i] = x * (181.0 / 128.0);
                        self.chans[b].out[ob + i] = y * (181.0 / 128.0);
                    }
                }
            }
        }
    }
}

/// The samples of an XMA2 stream of 2 KiB packets, per channel, as floats from -1 to 1. `samples` is the
/// count played, when it is known.
pub fn decode(packets: &[u8], channels: usize, rate: u32, samples: Option<usize>) -> Result<Vec<Vec<f32>>> {
    ensure!((1..=2).contains(&channels), "XMA2 with {channels} channels in a stream is not supported");
    ensure!(!packets.is_empty() && packets.len() % PACKET == 0, "XMA2 data of {} bytes, which is not whole packets", packets.len());
    let mut d = Decoder::new(channels, rate);
    for at in (0..packets.len()).step_by(PACKET) {
        d.packet(&packets[at..]);
    }
    let mut out = d.pcm;
    for (pcm, c) in out.iter_mut().zip(&d.chans) {
        pcm.extend_from_slice(&c.out[..SPF / 2]);
        pcm.extend(std::iter::repeat(0.0).take(SPF / 2));
        pcm.drain(..DELAY.min(pcm.len()));
        if let Some(n) = samples {
            pcm.resize(n, 0.0);
        }
    }
    Ok(out)
}

/// An XMA2 stream as a 16-bit WAV file.
pub fn wav(packets: &[u8], channels: usize, rate: u32, samples: Option<usize>) -> Result<Vec<u8>> {
    let pcm = decode(packets, channels, rate, samples)?;
    let n = pcm[0].len();
    let block = 2 * channels as u32;
    let mut w = b"RIFF".to_vec();
    w.extend_from_slice(&(36 + n as u32 * block).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&(channels as u16).to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * block).to_le_bytes());
    w.extend_from_slice(&(block as u16).to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(n as u32 * block).to_le_bytes());
    for i in 0..n {
        for ch in &pcm {
            w.extend_from_slice(&((ch[i] * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
        }
    }
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The FFT inverse MDCT matches its formula, negated as FFmpeg's is.
    #[test]
    fn imdct_matches_formula() {
        for n in [64usize, 128, 256, 512] {
            let scale = 1.0 / (n as f64 / 2.0);
            let m = Imdct::new(n, scale);
            let input: Vec<f32> = (0..n).map(|k| ((k * 7919) % 97) as f32 / 50.0 - 1.0).collect();
            let mut out = vec![0f32; n];
            m.run(&input, &mut out);
            let full = 2 * n;
            for (j, &o) in out.iter().enumerate() {
                let t = j + full / 4;
                let want: f64 = -(0..n).map(|k| input[k] as f64 * (2.0 * PI / full as f64 * (t as f64 + 0.5 + full as f64 / 4.0) * (k as f64 + 0.5)).cos()).sum::<f64>() * scale;
                assert!((o as f64 - want).abs() < 1e-5, "n {n} sample {j}: {o} vs {want}");
            }
        }
    }

    /// Every code table is a complete prefix code.
    #[test]
    fn codes_are_complete() {
        for lens in [&SCALE_TABLE_LENS[..], &SCALE_RL_TABLE_LENS, &COEF0_LENS, &COEF1_TABLE_LENS, &VEC4_LENS, &VEC2_TABLE_LENS, &VEC1_TABLE_LENS] {
            assert_eq!(lens.iter().map(|&l| 1u64 << (32 - l)).sum::<u64>(), 1 << 32);
        }
    }
}
