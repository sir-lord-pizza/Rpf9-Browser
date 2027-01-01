//! Turns the sounds of the game into plain samples that a sound card can play.
use anyhow::{Context, Result, bail, ensure};
use rpfcore::view::Part;

const OPUS_RATE: u32 = 48_000;
/// What an encoder puts in front of the sound.
const OPUS_LEAD: usize = 312;

#[derive(Clone, Debug, PartialEq)]
pub struct Samples {
    pub rate: u32,
    pub channels: u16,
    pub data: Vec<f32>,
}

impl Samples {
    pub fn seconds(&self) -> f64 {
        self.data.len() as f64 / self.channels.max(1) as f64 / self.rate.max(1) as f64
    }
}

pub fn decode(part: &Part) -> Result<Samples> {
    match part.mime {
        "audio/wav" => wav(&part.bytes),
        "audio/ogg" => opus(&part.bytes),
        _ => bail!("this sound is in a form that can not be played yet"),
    }
}

/// A WAV file with samples of 16 bits, the only kind that our readers make.
pub fn wav(bytes: &[u8]) -> Result<Samples> {
    ensure!(bytes.len() > 12 && bytes.starts_with(b"RIFF"), "this is not a WAV file");
    let (mut at, mut form) = (12, None);
    while let Some(head) = bytes.get(at..at + 8) {
        let len = u32::from_le_bytes(head[4..].try_into()?) as usize;
        let body = &bytes[at + 8..(at + 8 + len).min(bytes.len())];
        match &head[..4] {
            b"fmt " => {
                ensure!(body.len() >= 16, "the WAV file is cut short");
                let word = |o: usize| u16::from_le_bytes([body[o], body[o + 1]]);
                ensure!(word(14) == 16, "only WAV files with 16 bits can be played");
                form = Some((word(2), u32::from_le_bytes(body[4..8].try_into()?)));
            }
            b"data" => {
                let (channels, rate) = form.context("the WAV file has no header")?;
                let data = body.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
                return Ok(Samples { rate, channels, data });
            }
            _ => {}
        }
        at += 8 + len.next_multiple_of(2);
    }
    bail!("the WAV file has no sound in it")
}

fn opus(bytes: &[u8]) -> Result<Samples> {
    let (packets, samples, channels) = rpfcore::awc::read_ogg(bytes)?;
    let channels = channels.max(1) as usize;
    let mut decoder = opus_decoder::OpusDecoder::new(OPUS_RATE, channels).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let mut frame = vec![0f32; decoder.max_frame_size_per_channel() * channels];
    let mut data = Vec::with_capacity((samples as usize + OPUS_LEAD) * channels);
    for p in &packets {
        let n = decoder.decode_float(p, &mut frame, false).map_err(|e| anyhow::anyhow!("decoding Opus: {e:?}"))?;
        data.extend_from_slice(&frame[..n * channels]);
    }
    data.drain(..(OPUS_LEAD * channels).min(data.len()));
    data.truncate(samples as usize * channels);
    Ok(Samples { rate: OPUS_RATE, channels: channels as u16, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_file_becomes_samples() {
        let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\xBB\0\0\0\0\0\0\x04\0\x10\0data\x04\0\0\0".to_vec();
        b.extend([0, 0x40, 0, 0xC0]);
        assert_eq!(wav(&b).unwrap(), Samples { rate: 48_000, channels: 2, data: vec![0.5, -0.5] });
        assert!(wav(b"RIFF").is_err() && wav(&b[..30]).is_err());
    }
}
