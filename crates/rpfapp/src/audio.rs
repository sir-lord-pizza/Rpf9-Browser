//! Plays samples on the sound card.
use anyhow::{Context, Result};
use rodio::buffer::SamplesBuffer;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player};
use rpfgame::sound::Samples;
use std::cell::RefCell;
use std::num::NonZero;
use std::time::Duration;

thread_local! {
    // the sound card of the window, which is only opened when something plays
    static OUTPUT: RefCell<Option<MixerDeviceSink>> = const { RefCell::new(None) };
}

/// One sound that can be paused and moved.
pub struct Sound {
    player: Player,
    samples: Samples,
    /// Where the samples in the player start.
    from: Duration,
}

impl Sound {
    /// Makes a sound that is still paused.
    pub fn new(samples: Samples) -> Result<Sound> {
        let player = OUTPUT.with(|o| {
            let mut output = o.borrow_mut();
            if output.is_none() {
                let mut sink = DeviceSinkBuilder::open_default_sink().context("no sound card was found")?;
                sink.log_on_drop(false);
                *output = Some(sink);
            }
            output.as_ref().map(|o| Player::connect_new(o.mixer())).context("no sound card was found")
        })?;
        player.pause();
        let mut out = Sound { player, samples, from: Duration::ZERO };
        out.seek(0.0)?;
        Ok(out)
    }

    pub fn seconds(&self) -> f64 {
        self.samples.seconds()
    }

    pub fn at(&self) -> f64 {
        (self.from + self.player.get_pos()).as_secs_f64().min(self.seconds())
    }

    pub fn is_done(&self) -> bool {
        self.player.empty()
    }

    pub fn is_paused(&self) -> bool {
        self.player.is_paused()
    }

    pub fn play(&self) {
        self.player.play();
    }

    pub fn pause(&self) {
        self.player.pause();
    }

    pub fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    pub fn seek(&mut self, seconds: f64) -> Result<()> {
        let was_paused = self.player.is_paused();
        let channels = self.samples.channels.max(1);
        let first = (seconds.max(0.0) * self.samples.rate as f64) as usize * channels as usize;
        let rest = self.samples.data.get(first..).unwrap_or_default().to_vec();
        self.player.clear();
        self.player.append(SamplesBuffer::new(NonZero::new(channels).context("no channels")?, NonZero::new(self.samples.rate).context("no rate")?, rest));
        self.from = Duration::from_secs_f64(seconds.max(0.0)).saturating_sub(self.player.get_pos());
        if was_paused {
            self.player.pause();
        } else {
            self.player.play();
        }
        Ok(())
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.player.stop();
    }
}
