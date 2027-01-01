use anyhow::{bail, Context, Result};
use bink2::{Container, Decoder, DecoderOptions};
use serde_json::{json, Value};

pub struct Video {
    bytes: Vec<u8>,
    decoder: Decoder,
    last: Option<usize>,
}

impl Video {
    pub fn open(bytes: Vec<u8>) -> Result<(Video, Value)> {
        let c = Container::parse(&bytes).map_err(|e| anyhow::anyhow!("not a Bink 2 video: {e:?}"))?;
        let h = &c.header;
        let mut decoder = Decoder::new(h).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        decoder.set_options(DecoderOptions { threads: if cfg!(target_arch = "wasm32") { 1 } else { 0 }, conceal_slice_errors: true, ..Default::default() });
        let audio: Vec<Value> = h
            .audio_tracks
            .iter()
            .map(|t| json!({ "rate": t.sample_rate, "channels": if t.is_stereo() { 2 } else { 1 }, "supported": t.is_dct() }))
            .collect();
        let info = json!({
            "revision": (h.revision as char).to_string(),
            "width": h.width,
            "height": h.height,
            "fpsNum": h.fps_num,
            "fpsDen": h.fps_den,
            "frames": h.frames.len(),
            "keyframes": h.frames.iter().filter(|f| f.keyframe).count(),
            "alpha": h.has_alpha(),
            "audio": audio,
        });
        drop(c);
        Ok((Video { bytes, decoder, last: None }, info))
    }

    fn decode_to(&mut self, n: usize) -> Result<bink2::VideoFrame> {
        let c = Container::parse(&self.bytes).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let frames = &c.header.frames;
        if n >= frames.len() {
            bail!("no frame {n}");
        }
        let key = (0..=n).rev().find(|&i| frames[i].keyframe).unwrap_or(0);
        let start = match self.last {
            Some(l) if l >= key && l < n => l + 1,
            _ => {
                self.decoder.reset();
                key
            }
        };
        let mut out = None;
        for i in start..=n {
            let pkt = c.frame(i).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            let f = self.decoder.decode(pkt.video, pkt.keyframe);
            self.last = None;
            let f = f.map_err(|e| anyhow::anyhow!("frame {i}: {e:?}"))?;
            self.last = Some(i);
            if i == n {
                out = Some(f);
            }
        }
        out.context("no frame")
    }

    /// Planes as decoded, so the page can convert colors on the graphics card. `limited` maps
    /// full range to TV range, which video encoders and players expect.
    pub fn frame_yuv(&mut self, n: usize, limited: bool) -> Result<Vec<u8>> {
        let f = self.decode_to(n)?;
        let mut out = Vec::with_capacity(12 + f.y.len() * 2 + f.u.len() * 2);
        out.extend_from_slice(&(f.width as u32).to_le_bytes());
        out.extend_from_slice(&(f.height as u32).to_le_bytes());
        out.extend_from_slice(&(f.alpha.is_some() as u32).to_le_bytes());
        if limited {
            out.extend(f.y.iter().map(|&y| (16 + (y as u32 * 219 + 127) / 255) as u8));
            for p in [&f.u, &f.v] {
                out.extend(p.iter().map(|&c| (16 + (c as u32 * 224 + 127) / 255) as u8));
            }
        } else {
            out.extend_from_slice(&f.y);
            out.extend_from_slice(&f.u);
            out.extend_from_slice(&f.v);
        }
        if let Some(a) = &f.alpha {
            out.extend_from_slice(a);
        }
        Ok(out)
    }

    pub fn audio_wav(&self, track: usize) -> Result<Vec<u8>> {
        let c = Container::parse(&self.bytes).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let (samples, rate, channels) = bink2::decode_track(&c, track).map_err(|e| anyhow::anyhow!("audio track {track}: {e:?}"))?;
        let data = samples.len() as u32 * 2;
        let mut w = Vec::with_capacity(44 + data as usize);
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&channels.to_le_bytes());
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        w.extend_from_slice(&(channels * 2).to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data.to_le_bytes());
        for s in samples {
            w.extend_from_slice(&s.to_le_bytes());
        }
        Ok(w)
    }
}
