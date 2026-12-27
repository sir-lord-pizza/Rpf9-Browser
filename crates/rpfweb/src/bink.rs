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
        decoder.set_options(DecoderOptions { threads: 1, conceal_slice_errors: true, ..Default::default() });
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

    pub fn frame(&mut self, n: usize) -> Result<Vec<u8>> {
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
        let f = out.context("no frame")?;
        let (w, h) = (f.width, f.height);
        let cw = f.chroma_width();
        let mut px = Vec::with_capacity(12 + w * h * 4);
        px.extend_from_slice(&(w as u32).to_le_bytes());
        px.extend_from_slice(&(h as u32).to_le_bytes());
        px.extend_from_slice(&0u32.to_le_bytes());
        for yy in 0..h {
            let row = yy * w;
            let crow = (yy / 2) * cw;
            for xx in 0..w {
                let y = f.y[row + xx] as i32;
                let u = f.u[crow + xx / 2] as i32 - 128;
                let v = f.v[crow + xx / 2] as i32 - 128;
                let r = y + ((91881 * v + 32768) >> 16);
                let g = y - ((22554 * u + 46802 * v + 32768) >> 16);
                let b = y + ((116130 * u + 32768) >> 16);
                let a = f.alpha.as_ref().map_or(255, |a| a[row + xx]);
                px.extend_from_slice(&[r.clamp(0, 255) as u8, g.clamp(0, 255) as u8, b.clamp(0, 255) as u8, a]);
            }
        }
        Ok(px)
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
