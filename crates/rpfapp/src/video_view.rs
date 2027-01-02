use crate::audio::Sound;
use crate::settings::Settings;
use crate::ui::{self, *};
use crate::volume::Volume;
use gpui::{prelude::*, *};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use rpfgame::rpfcore::bink::Video;
use rpfgame::{FileId, Game, Progress, mp4, sound};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

actions!(video, [FullVideo]);

pub struct Frame {
    number: usize,
    width: u32,
    height: u32,
    /// BGRA, already on a checkerboard when you can look through the video.
    pixels: Vec<u8>,
}

/// What the window and the thread that decodes tell each other.
struct Shared {
    /// The frame that should be on the screen now.
    wanted: AtomicUsize,
    is_closed: AtomicBool,
    frame: Mutex<Option<Frame>>,
    wake: Condvar,
    lock: Mutex<()>,
    error: Mutex<Option<String>>,
}

pub struct Loaded {
    video: Video,
    sound: Option<sound::Samples>,
    frames: usize,
    rate: f64,
    /// The kind of video, and what it holds.
    kind: String,
    facts: Vec<String>,
    notes: Vec<String>,
}

impl Loaded {
    /// Slow, so not for the thread of the window.
    pub fn read(bytes: Vec<u8>) -> anyhow::Result<Loaded> {
        let (video, info) = Video::open(bytes)?;
        let number = |key: &str| info[key].as_f64().unwrap_or(0.0);
        let (tracks, mut notes) = (info["audio"].as_array().cloned().unwrap_or_default(), Vec::new());
        let mut sound = match tracks.iter().position(|t| t["supported"] == true) {
            Some(track) => video.audio_wav(track).and_then(|wav| sound::wav(&wav)).map_err(|why| notes.push(format!("The sound could not be decoded: {why:#}"))).ok(),
            None => {
                if !tracks.is_empty() {
                    notes.push("The sound of this video uses a format that is not supported yet.".into());
                }
                None
            }
        };
        let is_silent = sound.as_ref().is_some_and(|s| s.data.iter().all(|x| *x == 0.0));
        if is_silent {
            sound = None;
            notes.push("The sound track of this video is silent. It is there, but it holds no sound.".into());
        }
        if number("keyframes") <= 1.0 && number("frames") > 300.0 {
            notes.push("This video has no jump points, so jumping back means decoding again from the start. That can take a moment.".into());
        }
        let rate = (number("fpsNum") / number("fpsDen").max(1.0)).max(1.0);
        let mut facts = vec![format!("{}×{}", number("width"), number("height")), format!("{} fps", (rate * 100.0).round() / 100.0), format!("{} frames", number("frames"))];
        if info["alpha"] == true {
            facts.push("alpha".into());
        }
        facts.push(match tracks.len() {
            0 => "no sound".into(),
            n => format!("{n} sound track{}{}", if n == 1 { "" } else { "s" }, if is_silent { " (silent)" } else { "" }),
        });
        Ok(Loaded { video, sound, frames: number("frames") as usize, rate, kind: format!("Bink 2{}", info["revision"].as_str().unwrap_or_default()), facts, notes })
    }
}

/// Plays one video. A thread of its own decodes the frames.
pub struct VideoView {
    shared: Arc<Shared>,
    sound: Option<Sound>,
    image: Option<Arc<RenderImage>>,
    frames: usize,
    rate: f64,
    kind: SharedString,
    facts: Vec<String>,
    /// What is special about this video.
    notes: Vec<String>,
    /// When the picture started to move, and at which second, without a sound to follow.
    since: Option<(Instant, f64)>,
    at: f64,
    is_playing: bool,
    is_looping: bool,
    /// Where the video comes from, and its name.
    source: (Arc<Game>, FileId, String),
    /// An MP4 file that is being made.
    saving: Option<Arc<Progress>>,
    place: Entity<SliderState>,
    /// The time that the slider shows.
    shown: f64,
    _slider: Subscription,
    volume: Entity<Volume>,
    _volume: Subscription,
}

fn checker(x: usize, y: usize) -> f32 {
    if (x / 12 + y / 12) % 2 == 0 { 58.0 } else { 38.0 }
}

/// The planes of a frame, as the reader packs them, as BGRA.
pub fn bgra(number: usize, data: &[u8]) -> Option<Frame> {
    let word = |i: usize| Some(u32::from_le_bytes(data.get(i * 4..i * 4 + 4)?.try_into().ok()?) as usize);
    let (width, height, has_alpha) = (word(0)?, word(1)?, word(2)? == 1);
    let (half_w, half_h) = (width.div_ceil(2), height.div_ceil(2));
    let (y, rest) = data.get(12..)?.split_at_checked(width * height)?;
    let (u, rest) = rest.split_at_checked(half_w * half_h)?;
    let (v, alpha) = rest.split_at_checked(half_w * half_h)?;
    if has_alpha && alpha.len() < width * height {
        return None;
    }
    let mut pixels = vec![255u8; width * height * 4];
    for (row, out) in pixels.chunks_exact_mut((width * 4).max(1)).enumerate() {
        for (x, p) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (i, half) = (row * width + x, row / 2 * half_w + x / 2);
            let (y, u, v) = (y[i] as f32, u[half] as f32 - 128.0, v[half] as f32 - 128.0);
            let mut color = [y + 1.772 * u, y - 0.344136 * u - 0.714136 * v, y + 1.402 * v];
            if has_alpha {
                let a = alpha[i] as f32 / 255.0;
                color = color.map(|c| c.clamp(0.0, 255.0) * a + checker(x, row) * (1.0 - a));
            }
            (p[0], p[1], p[2]) = (color[0] as u8, color[1] as u8, color[2] as u8);
        }
    }
    Some(Frame { number, width: width as u32, height: height as u32, pixels })
}

fn decode(mut video: Video, shared: &Shared) {
    let mut last = None;
    while !shared.is_closed.load(Ordering::Relaxed) {
        let wanted = shared.wanted.load(Ordering::Relaxed);
        if last == Some(wanted) {
            let guard = shared.lock.lock().unwrap();
            drop(shared.wake.wait_timeout(guard, std::time::Duration::from_millis(200)));
            continue;
        }
        last = Some(wanted);
        match rpfgame::guard(|| video.frame_yuv(wanted, false)) {
            Ok(data) => *shared.frame.lock().unwrap() = bgra(wanted, &data),
            Err(why) => *shared.error.lock().unwrap() = Some(format!("{why:#}")),
        }
    }
}

impl VideoView {
    pub fn new(loaded: Loaded, source: (Arc<Game>, FileId, String), window: &mut Window, cx: &mut Context<Self>) -> VideoView {
        let shared = Arc::new(Shared { wanted: AtomicUsize::new(0), is_closed: AtomicBool::new(false), frame: Mutex::default(), wake: Condvar::new(), lock: Mutex::new(()), error: Mutex::default() });
        let (thread, video) = (shared.clone(), loaded.video);
        std::thread::spawn(move || decode(video, &thread));
        let place = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.0005));
        let slider = cx.subscribe_in(&place, window, |this, _, e: &SliderEvent, _, cx| {
            if let SliderEvent::Change(to) = e {
                this.seek(to.end() as f64 * this.seconds(), cx);
            }
        });
        // a video without a sound card still shows its pictures
        let sound = loaded.sound.and_then(|s| Sound::new(s).ok());
        let volume = cx.new(|cx| Volume::new(window, cx));
        let louder = cx.observe(&volume, |this: &mut Self, volume, cx| {
            if let Some(sound) = &this.sound {
                sound.set_volume(volume.read(cx).now());
            }
            cx.notify();
        });
        if let Some(sound) = &sound {
            sound.set_volume(volume.read(cx).now());
        }
        VideoView { source, saving: None, volume, _volume: louder, shared, sound, image: None, frames: loaded.frames.max(1), rate: loaded.rate, kind: loaded.kind.into(), facts: loaded.facts, notes: loaded.notes, since: None, at: 0.0, shown: 0.0, is_playing: false, is_looping: Settings::load().loops.unwrap_or(true), place, _slider: slider }
    }

    fn seconds(&self) -> f64 {
        self.frames as f64 / self.rate
    }

    fn seek(&mut self, to: f64, cx: &mut Context<Self>) {
        self.at = to.clamp(0.0, self.seconds());
        self.since = self.is_playing.then(|| (Instant::now(), self.at));
        if let Some(sound) = &mut self.sound {
            let _ = sound.seek(self.at);
        }
        cx.notify();
    }

    fn step(&mut self, frames: f64, cx: &mut Context<Self>) {
        self.set_playing(false, cx);
        self.seek((self.at * self.rate).floor() / self.rate + (frames + 0.01) / self.rate, cx);
    }

    fn set_playing(&mut self, is_playing: bool, cx: &mut Context<Self>) {
        if is_playing && self.at + 1.0 / self.rate >= self.seconds() {
            self.seek(0.0, cx);
        }
        self.is_playing = is_playing;
        self.since = is_playing.then(|| (Instant::now(), self.at));
        if let Some(sound) = &self.sound {
            if is_playing { sound.play() } else { sound.pause() }
        }
        cx.notify();
    }

    fn toggle_loop(&mut self, cx: &mut Context<Self>) {
        self.is_looping = !self.is_looping;
        let is_on = self.is_looping;
        Settings::change(|s| s.loops = Some(is_on));
        cx.notify();
    }

    /// Does what a key is for. `false` when it is for something else.
    pub fn key(&mut self, key: &str, is_held: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match key {
            "," => self.step(-1.0, cx),
            "." => self.step(1.0, cx),
            "left" => self.seek(self.at - 1.0, cx),
            "right" => self.seek(self.at + 1.0, cx),
            "space" | "l" | "m" if is_held => {}
            "space" => self.set_playing(!self.is_playing, cx),
            "l" => self.toggle_loop(cx),
            "m" if self.sound.is_some() => self.volume.update(cx, |v, cx| v.mute(window, cx)),
            _ => return false,
        }
        true
    }

    /// Follows the clock, and takes the newest frame.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_playing {
            // the sound decides, because ears notice a jump sooner than eyes
            self.at = match &self.sound {
                Some(sound) if !sound.is_done() => sound.at(),
                _ => self.since.map_or(self.at, |(from, at)| at + from.elapsed().as_secs_f64()),
            };
            if self.at >= self.seconds() {
                if self.is_looping {
                    self.seek(0.0, cx);
                } else {
                    self.at = self.seconds();
                    self.set_playing(false, cx);
                }
            }
        }
        if self.shown != self.at {
            self.shown = self.at;
            let to = (self.at / self.seconds()) as f32;
            self.place.update(cx, |p, cx| p.set_value(to, window, cx));
        }
        let wanted = ((self.at * self.rate) as usize).min(self.frames - 1);
        if self.shared.wanted.swap(wanted, Ordering::Relaxed) != wanted {
            self.shared.wake.notify_all();
        }
        if let Some(f) = self.shared.frame.lock().unwrap().take() {
            debug_assert!(f.number < self.frames);
            if let Some(old) = std::mem::replace(&mut self.image, ui::picture(f.width, f.height, f.pixels)) {
                cx.drop_image(old, Some(window));
            }
        }
    }

    fn save_mp4(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_playing(false, cx);
        let (game, file, name) = self.source.clone();
        let progress = Arc::new(Progress::default());
        let (started, view, done) = (progress.clone(), cx.entity(), cx.entity().downgrade());
        let start = move |_: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.saving = Some(started);
                cx.notify();
            })
        };
        let end = move |cx: &mut App| drop(done.update(cx, |this, _| this.saving = None));
        let name = format!("{}.mp4", name.rsplit_once('.').map_or(name.as_str(), |n| n.0));
        ui::save_to(&name, start, move |to| mp4::save(game.read(&file)?, to, &progress), end, window, cx);
    }

    fn save_frame(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(image) = self.image.clone() else { return };
        let number = (self.at * self.rate) as usize;
        let work = move || {
            let (size, bytes) = (image.size(0), image.as_bytes(0).unwrap_or_default().to_vec());
            let picture = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, ui::swap(bytes)).ok_or_else(|| anyhow::anyhow!("there is no frame"))?;
            let mut out = std::io::Cursor::new(Vec::new());
            picture.write_to(&mut out, image::ImageFormat::Png)?;
            Ok(out.into_inner())
        };
        ui::save_as(&format!("frame_{number}.png"), work, window, cx);
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.image.take() {
            cx.drop_image(old, Some(window));
        }
    }
}

impl Drop for VideoView {
    fn drop(&mut self) {
        self.shared.is_closed.store(true, Ordering::Relaxed);
        self.shared.wake.notify_all();
    }
}

impl Render for VideoView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // this view draws itself again for each frame of the screen, as long as it is open
        let view = cx.entity();
        window.on_next_frame(move |window, cx| {
            view.update(cx, |this, cx| {
                this.tick(window, cx);
                cx.notify();
            })
        });
        let error = self.shared.error.lock().unwrap().clone();
        let (is_full, is_silent) = (window.is_fullscreen(), self.sound.is_none());
        let frame = ((self.at * self.rate) as usize).min(self.frames - 1) + 1;
        let small = |id: &'static str, name: &'static str| btn(id, "").icon(name).small().ghost();
        let hint = |keys: &[&'static str], text: &'static str| row().gap(px(4.)).children(keys.iter().map(|k| key(k))).child(text);
        column()
            .size_full()
            .bg(rgb(BG_1))
            .child(
                bar()
                    .child(badge(self.kind.clone(), TEAL))
                    .children(self.facts.iter().map(|f| muted(f.clone())))
                    .child(grow())
                    .child(btn("frame", "PNG").small().tip("Save this frame as a picture").off(self.image.is_none()).on_click(cx.listener(|this, _, window, cx| this.save_frame(window, cx))))
                    .map(|d| match &self.saving {
                        None => d.child(btn("mp4", "MP4").small().tip("Save the whole video with its sound as an MP4 file").on_click(cx.listener(|this, _, window, cx| this.save_mp4(window, cx)))),
                        Some(progress) => {
                            let (done, all) = progress.counts();
                            let progress = progress.clone();
                            d.child(muted(format!("Making MP4 {}%", done * 100 / all.max(1)))).child(btn("stop-mp4", "Cancel").small().on_click(move |_, _, _| progress.stop()))
                        }
                    }),
            )
            .child(
                div()
                    .id("picture")
                    .flex_1()
                    .min_h(px(150.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .relative()
                    .p(px(12.))
                    .cursor_pointer()
                    .child(checkers(10., 0x15121d, 0x1b1824).top_0().left_0())
                    .children(self.image.clone().map(|i| img(i).size_full().object_fit(ObjectFit::Contain)))
                    .children(error.map(message))
                    .on_click(cx.listener(|this, e: &ClickEvent, window, cx| {
                        this.set_playing(!this.is_playing, cx);
                        if e.click_count() == 2 {
                            window.dispatch_action(Box::new(FullVideo), cx);
                        }
                    })),
            )
            .child(
                row()
                    .flex_none()
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .flex_wrap()
                    .gap(px(6.))
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .text_size(px(11.5))
                    .child(btn("play", "").icon(if self.is_playing { "pause" } else { "play" }).small().tip(if self.is_playing { "Pause (Space)" } else { "Play (Space)" }).on_click(cx.listener(|this, _, _, cx| this.set_playing(!this.is_playing, cx))))
                    .child(small("back", "chevron").turned(0.5).tip("Previous frame (,)").on_click(cx.listener(|this, _, _, cx| this.step(-1.0, cx))))
                    .child(small("next", "chevron").tip("Next frame (.)").on_click(cx.listener(|this, _, _, cx| this.step(1.0, cx))))
                    .child(div().flex_1().min_w(px(160.)).px(px(6.)).child(Slider::new(&self.place)))
                    .child(div().flex_none().font_family(MONO).child(format!("{} / {}", ui::time(self.at), ui::time(self.seconds()))))
                    .child(muted(format!("{frame}/{}", self.frames)).flex_none().min_w(px(60.)).text_right().font_family(MONO).text_size(px(11.)))
                    .children((!is_silent).then(|| self.volume.clone()))
                    .child(div().id("loop").flex_none().pl(px(12.)).pr(px(6.)).cursor_pointer().text_color(rgb(if self.is_looping { ACCENT } else { FG_1 })).tooltip(tip("Play again from the start at the end (L)")).child("Loop").on_click(cx.listener(|this, _, _, cx| this.toggle_loop(cx))))
                    .child(small("full", if is_full { "unfull" } else { "full" }).tip(if is_full { "Leave full screen (F)" } else { "Full screen (F)" }).on_click(|_, window, cx| window.dispatch_action(Box::new(FullVideo), cx))),
            )
            // in a low window the picture is more important
            .child(
                column()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        row()
                            .flex_none()
                            .flex_wrap()
                            .w_full()
                            .gap_x(px(16.))
                            .gap_y(px(4.))
                            .px(px(10.))
                            .pb(px(8.))
                            .text_size(px(11.5))
                            .text_color(rgb(FG_2))
                            .child(hint(&["Space"], "play or pause"))
                            .child(hint(&[",", "."], "previous or next frame"))
                            .child(hint(&["←", "→"], "1 second back or forward"))
                            .child(hint(&["L"], "loop"))
                            .children((!is_silent).then(|| hint(&["M"], "mute")))
                            .child(hint(&["F"], "full screen")),
                    )
                    .children(self.notes.iter().map(|n| muted(n.clone()).flex_none().w_full().px(px(10.)).pb(px(8.)).text_size(px(11.5))))
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has one of its own
    use core::prelude::v1::test;

    #[test]
    fn a_frame_becomes_colors() {
        let data = [&2u32.to_le_bytes()[..], &2u32.to_le_bytes(), &0u32.to_le_bytes(), &[255, 0, 128, 128], &[128], &[128]].concat();
        let f = bgra(0, &data).unwrap();
        assert_eq!((&f.pixels[..4], &f.pixels[4..8], &f.pixels[8..12]), (&[255; 4][..], &[0, 0, 0, 255][..], &[128, 128, 128, 255][..]));
        assert!(bgra(0, &data[..15]).is_none());
    }
}
