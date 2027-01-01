//! Saves a video of the game as an MP4 file, with H.264 pictures and AAC sound, which every player can open.
use crate::Progress;
use crate::sound::{self, Samples};
use anyhow::{Context, Result, anyhow, ensure};
use openh264::encoder::{BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, QpRange, RateControlMode, UsageType, VuiConfig};
use openh264::formats::YUVSource;
use openh264::{OpenH264API, Timestamp};
use oxideav_core::{AudioFrame, CodecId, CodecParameters, Frame, SampleFormat};
use rpfcore::bink::Video;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::Ordering;

/// Samples of sound in one packet of AAC.
const PACKET: u32 = 1024;
/// Bits for each pixel, which keeps small letters sharp.
const BITS: f64 = 0.2;
const MOST_BITS: f64 = 80e6;
const SOUND_BITS: u64 = 96_000;
const AHEAD: usize = 4;

struct Planes<'a> {
    data: &'a [u8],
    /// As the decoder gives them, and as the encoder wants them, which is always even.
    size: (usize, usize),
    shown: (usize, usize),
}

impl Planes<'_> {
    fn half(&self) -> (usize, usize) {
        (self.size.0.div_ceil(2), self.size.1.div_ceil(2))
    }
}

impl YUVSource for Planes<'_> {
    fn dimensions(&self) -> (usize, usize) {
        self.shown
    }
    fn strides(&self) -> (usize, usize, usize) {
        (self.size.0, self.half().0, self.half().0)
    }
    fn y(&self) -> &[u8] {
        &self.data[..self.size.0 * self.size.1]
    }
    fn u(&self) -> &[u8] {
        &self.data[self.size.0 * self.size.1..][..self.half().0 * self.half().1]
    }
    fn v(&self) -> &[u8] {
        &self.data[self.size.0 * self.size.1 + self.half().0 * self.half().1..][..self.half().0 * self.half().1]
    }
}

/// The samples of a track, and where its pieces are in the file.
#[derive(Default)]
struct Track {
    sizes: Vec<u32>,
    /// The place of each piece, and how many samples are in it.
    chunks: Vec<(u64, u32)>,
    keys: Vec<u32>,
}

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let size = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend((size as u32).to_be_bytes());
    out.extend(kind);
    parts.iter().for_each(|p| out.extend_from_slice(p));
    out
}

fn numbers(list: impl IntoIterator<Item = u32>) -> Vec<u8> {
    list.into_iter().flat_map(u32::to_be_bytes).collect()
}

const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

impl Track {
    fn add(&mut self, out: &mut (impl Write + Seek), samples: &mut Vec<Vec<u8>>) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        self.chunks.push((out.stream_position()?, samples.len() as u32));
        for s in samples.drain(..) {
            self.sizes.push(s.len() as u32);
            out.write_all(&s)?;
        }
        Ok(())
    }

    fn table(&self, description: &[u8], step: u32) -> Vec<u8> {
        let count = self.sizes.len() as u32;
        let mut runs = Vec::new();
        for (i, (_, n)) in self.chunks.iter().enumerate() {
            if runs.last().is_none_or(|r: &[u32; 3]| r[1] != *n) {
                runs.push([i as u32 + 1, *n, 1]);
            }
        }
        let keys = boxed(b"stss", &[&numbers([0, self.keys.len() as u32]), &numbers(self.keys.iter().copied())]);
        let places: Vec<u8> = self.chunks.iter().flat_map(|c| c.0.to_be_bytes()).collect();
        boxed(b"stbl", &[
            &boxed(b"stsd", &[&numbers([0, 1]), description]),
            &boxed(b"stts", &[&numbers([0, 1, count, step])]),
            if self.keys.is_empty() { &[] } else { &keys },
            &boxed(b"stsc", &[&numbers([0, runs.len() as u32]), &numbers(runs.into_iter().flatten())]),
            &boxed(b"stsz", &[&numbers([0, 0, count]), &numbers(self.sizes.iter().copied())]),
            &boxed(b"co64", &[&numbers([0, self.chunks.len() as u32]), &places]),
        ])
    }
}

struct Form<'a> {
    id: u32,
    /// The parts of a second that the times are in.
    scale: u32,
    step: u32,
    /// How long it plays, in milliseconds.
    length: u32,
    /// Silence that the encoder puts in front.
    skip: u32,
    size: (u32, u32),
    handler: &'a [u8; 4],
    header: Vec<u8>,
    description: Vec<u8>,
}

fn track_box(track: &Track, f: &Form) -> Vec<u8> {
    let volume = if f.handler == b"soun" { 0x0100_0000 } else { 0 };
    let head = numbers([7, 0, 0, f.id, 0, f.length, 0, 0, 0, volume].into_iter().chain(MATRIX).chain([f.size.0 << 16, f.size.1 << 16]));
    let link = boxed(b"dinf", &[&boxed(b"dref", &[&numbers([0, 1]), &boxed(b"url ", &[&numbers([1])])])]);
    let all = track.sizes.len() as u32 * f.step;
    boxed(b"trak", &[
        &boxed(b"tkhd", &[&head]),
        &boxed(b"edts", &[&boxed(b"elst", &[&numbers([0, 1, f.length, f.skip, 0x10000])])]),
        &boxed(b"mdia", &[
            &boxed(b"mdhd", &[&numbers([0, 0, 0, f.scale, all, 0x55C4_0000])]),
            &boxed(b"hdlr", &[&numbers([0, 0]), f.handler, &[0; 13]]),
            &boxed(b"minf", &[&f.header, &link, &track.table(&f.description, f.step)]),
        ]),
    ])
}

fn picture_form(sps: &[u8], pps: &[u8], (w, h): (u32, u32)) -> Result<Vec<u8>> {
    ensure!(sps.len() > 3 && !pps.is_empty(), "the video encoder gave no header");
    let part = |p: &[u8]| [&(p.len() as u16).to_be_bytes()[..], p].concat();
    let setup = boxed(b"avcC", &[&[1, sps[1], sps[2], sps[3], 0xFF, 0xE1], &part(sps), &[1], &part(pps)]);
    // the numbers for the colors of standard television, which the decoder gives
    let colors = boxed(b"colr", &[b"nclx", &[0, 6, 0, 6, 0, 6, 0]]);
    let head = [&[0; 6][..], &[0, 1], &[0; 16], &(w as u16).to_be_bytes(), &(h as u16).to_be_bytes(), &numbers([0x48_0000, 0x48_0000, 0]), &[0, 1], &[0; 32], &[0, 0x18, 0xFF, 0xFF]].concat();
    Ok(boxed(b"avc1", &[&head, &setup, &colors]))
}

fn sound_form(setup: &[u8], channels: u16, rate: u32) -> Vec<u8> {
    let tagged = |tag: u8, body: &[u8]| [&[tag, body.len() as u8], body].concat();
    let bits = numbers([0, (SOUND_BITS * channels as u64) as u32]);
    let config = tagged(4, &[&[0x40, 0x15, 0][..], &[0, 0], &bits, &tagged(5, setup)].concat());
    let es = tagged(3, &[&[0, 2, 0][..], &config, &tagged(6, &[2])].concat());
    let head = [&[0; 6][..], &[0, 1], &[0; 8], &channels.to_be_bytes(), &[0, 16, 0, 0, 0, 0], &(rate as u16).to_be_bytes(), &[0, 0]].concat();
    boxed(b"mp4a", &[&head, &boxed(b"esds", &[&numbers([0]), &es])])
}

/// The packets of the sound, and what a player needs to read them.
fn sound_packets(s: &Samples) -> Result<(Vec<Vec<u8>>, Vec<u8>)> {
    let channels = s.channels.max(1);
    let mut p = CodecParameters::audio(CodecId::new("aac"));
    (p.sample_rate, p.channels, p.sample_format, p.bit_rate) = (Some(s.rate), Some(channels), Some(SampleFormat::F32), Some(SOUND_BITS * channels as u64));
    p.options = p.options.set("transport", "raw");
    let mut encoder = oxideav_aac::codec_encoder::make_encoder(&p).map_err(|e| anyhow!("the sound can not be saved: {e}"))?;
    let setup = encoder.output_params().extradata.clone();
    let mut out = Vec::new();
    for part in s.data.chunks(s.rate as usize * channels as usize) {
        let data = vec![part.iter().flat_map(|v| v.to_le_bytes()).collect()];
        encoder.send_frame(&Frame::Audio(AudioFrame { samples: (part.len() / channels as usize) as u32, pts: None, data })).map_err(|e| anyhow!("{e}"))?;
        while let Ok(packet) = encoder.receive_packet() {
            out.push(packet.data);
        }
    }
    encoder.flush().map_err(|e| anyhow!("{e}"))?;
    while let Ok(packet) = encoder.receive_packet() {
        out.push(packet.data);
    }
    Ok((out, setup))
}

/// The parts of a picture without the marks between them.
fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i..].starts_with(&[0, 0, 1]) {
            let mark = if i > 0 && data[i - 1] == 0 { i - 1 } else { i };
            starts.push((mark, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    (0..starts.len()).map(move |k| &data[starts[k].1..starts.get(k + 1).map_or(data.len(), |n| n.0)])
}

/// What goes into a file: pictures as the video decoder packs them, and their sound.
struct Film {
    frames: u32,
    size: (u32, u32),
    /// A picture takes `step` parts of a second, which has `scale` of them.
    scale: u32,
    step: u32,
    sound: Option<Samples>,
}

fn write_video(bytes: Vec<u8>, to: &Path, progress: &Progress) -> Result<()> {
    let (mut video, info) = Video::open(bytes)?;
    let number = |key: &str| info[key].as_u64().unwrap_or(0) as u32;
    let track = info["audio"].as_array().and_then(|t| t.iter().position(|t| t["supported"] == true));
    // a video with sound that can not be read is still worth saving
    let sound = track.and_then(|t| video.audio_wav(t).ok()).and_then(|w| sound::wav(&w).ok()).filter(|s| s.data.iter().any(|x| *x != 0.0));
    let film = Film { frames: number("frames"), size: (number("width") & !1, number("height") & !1), scale: number("fpsNum").max(1), step: number("fpsDen").max(1), sound };
    write(film, move |n| video.frame_yuv(n, true), to, progress)
}

fn write(film: Film, mut picture: impl FnMut(usize) -> Result<Vec<u8>> + Send + 'static, to: &Path, progress: &Progress) -> Result<()> {
    let Film { frames, size, scale, step, sound } = film;
    ensure!(frames > 0 && size.0 > 0 && size.1 > 0, "this video has no pictures");
    progress.total.store(frames as usize, Ordering::Relaxed);
    let rate = scale as f64 / step as f64;
    let sound = sound.map(|s| sound_packets(&s).map(|(packets, setup)| (s, packets, setup))).transpose()?;

    let bits = (size.0 as f64 * size.1 as f64 * rate * BITS).clamp(1e6, MOST_BITS);
    let config = EncoderConfig::new()
        .usage_type(UsageType::CameraVideoRealTime)
        .rate_control_mode(RateControlMode::Quality)
        .bitrate(BitRate::from_bps(bits as u32))
        .max_frame_rate(FrameRate::from_hz(rate as f32))
        .complexity(Complexity::Medium)
        .qp(QpRange::new(8, 30))
        .intra_frame_period(IntraFramePeriod::from_num_frames((rate * 2.0).ceil() as u32))
        .skip_frames(false)
        .vui(VuiConfig::bt601());
    let mut encoder = Encoder::with_api_config(OpenH264API::from_source(), config)?;

    let mut out = BufWriter::with_capacity(1 << 20, File::create(to).with_context(|| format!("writing {}", to.display()))?);
    out.write_all(&boxed(b"ftyp", &[b"isom", &numbers([512]), b"isomiso2avc1mp41"]))?;
    let mdat = out.stream_position()?;
    out.write_all(&[numbers([1]), b"mdat".to_vec(), vec![0; 8]].concat())?;

    let (mut pictures, mut sounds) = (Track::default(), Track::default());
    let (mut sps, mut pps) = (Vec::new(), Vec::new());
    let mut waiting = Vec::new();
    let mut packets = sound.as_ref().map(|s| s.1.clone()).unwrap_or_default().into_iter();
    let piece = rate.ceil() as u32;
    // the next pictures are decoded while this one is encoded
    let (give, next) = std::sync::mpsc::sync_channel(AHEAD);
    std::thread::spawn(move || (0..frames).all(|n| give.send(picture(n as usize)).is_ok()));
    for n in 0..frames {
        ensure!(!progress.is_stopped(), "stopped");
        let data = next.recv().context("the video decoder stopped")??;
        let word = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let planes = Planes { data: &data[12..], size: (word(0), word(4)), shown: (size.0 as usize, size.1 as usize) };
        let coded = encoder.encode_at(&planes, Timestamp::from_millis((n as f64 * 1000.0 / rate) as u64))?;
        if matches!(coded.frame_type(), FrameType::IDR) {
            pictures.keys.push(n + 1);
        }
        let all = coded.to_vec();
        let mut sample = Vec::with_capacity(all.len() + 16);
        for unit in nal_units(&all).filter(|u| !u.is_empty()) {
            match unit[0] & 31 {
                7 => sps = unit.to_vec(),
                8 => pps = unit.to_vec(),
                _ => {
                    sample.extend((unit.len() as u32).to_be_bytes());
                    sample.extend_from_slice(unit);
                }
            }
        }
        ensure!(!sample.is_empty(), "the video encoder left out picture {n}");
        waiting.push(sample);
        if waiting.len() as u32 == piece || n + 1 == frames {
            pictures.add(&mut out, &mut waiting)?;
            // the sound of the same second comes next, so that a player does not have to jump around in the file
            let until = (n + 1) as f64 / rate * sound.as_ref().map_or(0.0, |s| s.0.rate as f64) / PACKET as f64;
            let count = if n + 1 == frames { usize::MAX } else { (until as usize + 1).saturating_sub(sounds.sizes.len()) };
            sounds.add(&mut out, &mut packets.by_ref().take(count).collect())?;
        }
        progress.done.store(n as usize + 1, Ordering::Relaxed);
    }

    let length = (frames as f64 / rate * 1000.0).round() as u32;
    let picture = Form { id: 1, scale, step, length, skip: 0, size, handler: b"vide", header: boxed(b"vmhd", &[&numbers([1, 0, 0])]), description: picture_form(&sps, &pps, size)? };
    let mut parts = vec![track_box(&pictures, &picture)];
    if let Some((s, _, setup)) = &sound {
        let own = (s.seconds() * 1000.0).round() as u32;
        let form = Form { id: 2, scale: s.rate, step: PACKET, length: own, skip: PACKET, size: (0, 0), handler: b"soun", header: boxed(b"smhd", &[&numbers([0, 0])]), description: sound_form(setup, s.channels, s.rate) };
        parts.push(track_box(&sounds, &form));
    }
    let head = numbers([0, 0, 0, 1000, length, 0x10000, 0x0100_0000, 0, 0].into_iter().chain(MATRIX).chain([0, 0, 0, 0, 0, 0, 3]));
    let end = out.stream_position()?;
    out.write_all(&boxed(b"moov", &[&boxed(b"mvhd", &[&head]), &parts.concat()]))?;
    out.seek(SeekFrom::Start(mdat + 8))?;
    out.write_all(&(end - mdat).to_be_bytes())?;
    out.flush()?;
    Ok(())
}

/// A file that is not finished is taken away again.
fn whole(to: &Path, work: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let part = to.with_extension("mp4.part");
    let result = work(&part).and_then(|()| std::fs::rename(&part, to).with_context(|| format!("writing {}", to.display())));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Writes the whole video with its sound.
pub fn save(bytes: Vec<u8>, to: &Path, progress: &Progress) -> Result<()> {
    whole(to, |part| write_video(bytes, part, progress))
}

/// Writes drawings as a video without sound. `draw` gives RGBA pixels. Both sides of `size` have to be even.
pub fn save_drawings(frames: usize, rate: f64, size: (u32, u32), mut draw: impl FnMut(usize) -> Result<Vec<u8>> + Send + 'static, to: &Path, progress: &Progress) -> Result<()> {
    let film = Film { frames: frames as u32, size, scale: (rate * 1000.).round().max(1.) as u32, step: 1000, sound: None };
    whole(to, |part| write(film, move |n| Ok(planes(&draw(n)?, size)), part, progress))
}

/// RGBA as the planes that the encoder wants, with the numbers of standard television.
fn planes(rgba: &[u8], (w, h): (u32, u32)) -> Vec<u8> {
    let (width, height) = (w as usize, h as usize);
    let mut out = [w, h, 0].into_iter().flat_map(u32::to_le_bytes).collect::<Vec<u8>>();
    out.reserve(width * height * 3 / 2);
    let mix = |p: &[u8], k: [f32; 3], more: f32| (p[0] as f32 * k[0] + p[1] as f32 * k[1] + p[2] as f32 * k[2] + more).round() as u8;
    out.extend(rgba.chunks_exact(4).map(|p| mix(p, [0.256788, 0.504129, 0.097906], 16.)));
    for k in [[-0.148223, -0.290993, 0.439216], [0.439216, -0.367788, -0.071427]] {
        for y in (0..height).step_by(2) {
            for x in (0..width).step_by(2) {
                let corner = |i: usize| (0..4).map(|c| rgba[((y + c / 2) * width + x + c % 2) * 4 + i] as f32).sum::<f32>() / 4.;
                let [r, g, b] = [corner(0), corner(1), corner(2)];
                out.push((r * k[0] + g * k[1] + b * k[2] + 128.).round() as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_lose_their_marks() {
        let data = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 0, 4];
        assert_eq!(nal_units(&data).collect::<Vec<_>>(), [&[0x67u8, 1, 2][..], &[0x68, 3], &[0x65, 0, 4]]);
    }

    #[test]
    fn a_box_knows_its_size() {
        assert_eq!(boxed(b"abcd", &[&[1], &[2, 3]]), [0, 0, 0, 11, b'a', b'b', b'c', b'd', 1, 2, 3]);
    }

    #[test]
    fn drawings_become_a_video() {
        let red = [255u8, 0, 0, 255].repeat(32 * 16);
        let made = planes(&red, (32, 16));
        assert_eq!((made.len(), made[12], made[12 + 512], made[12 + 640]), (12 + 512 * 3 / 2, 81, 90, 240));
        let to = std::env::temp_dir().join(format!("drawings{}.mp4", std::process::id()));
        save_drawings(5, 30., (32, 16), move |_| Ok(red.clone()), &to, &Progress::default()).unwrap();
        let file = std::fs::read(&to).unwrap();
        std::fs::remove_file(&to).unwrap();
        assert!(file[4..].starts_with(b"ftyp") && file.windows(4).any(|w| w == b"avc1"));
    }

    #[test]
    fn a_sound_becomes_packets() {
        let data: Vec<f32> = (0..48_000).flat_map(|i| [(i as f32 * 0.05).sin() * 0.5; 2]).collect();
        let (packets, setup) = sound_packets(&Samples { rate: 48_000, channels: 2, data }).unwrap();
        assert!(packets.len() >= 47 && setup.len() >= 2 && packets.iter().all(|p| !p.is_empty()));
    }
}
