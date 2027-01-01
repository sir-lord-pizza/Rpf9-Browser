use crate::audio::Sound;
use crate::ui::{self, *};
use crate::volume::Volume;
use gpui::{prelude::*, *};
use gpui_component::scroll::ScrollableElement;
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use rpfgame::{FileId, Game, sound};
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;

/// One line of the list that the reader gives.
#[derive(Clone, Deserialize)]
pub struct Line {
    at: usize,
    label: SharedString,
    seconds: Option<f64>,
}

/// The sounds of one file.
pub struct SoundView {
    game: Arc<Game>,
    file: FileId,
    name: String,
    list: Vec<Line>,
    /// The line that plays, or that is being read.
    at: Option<usize>,
    sound: Option<Sound>,
    place: Entity<SliderState>,
    scroll: UniformListScrollHandle,
    error: Option<SharedString>,
    task: Option<Task<()>>,
    _clock: Task<()>,
    _slider: Subscription,
    volume: Entity<Volume>,
    _volume: Subscription,
}

impl SoundView {
    pub fn new(game: Arc<Game>, file: FileId, name: String, list: Vec<Line>, window: &mut Window, cx: &mut Context<Self>) -> SoundView {
        let place = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.001));
        let slider = cx.subscribe_in(&place, window, |this, _, e: &SliderEvent, _, cx| {
            if let (SliderEvent::Change(to), Some(sound)) = (e, &mut this.sound) {
                let _ = sound.seek(to.end() as f64 * sound.seconds());
                cx.notify();
            }
        });
        let clock = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                if this.update_in(cx, |this, window, cx| this.tick(window, cx)).is_err() {
                    return;
                }
            }
        });
        let volume = cx.new(|cx| Volume::new(window, cx));
        let louder = cx.observe(&volume, |this: &mut Self, volume, cx| {
            if let Some(sound) = &this.sound {
                sound.set_volume(volume.read(cx).now());
            }
            cx.notify();
        });
        SoundView { volume, _volume: louder, game, file, name, list, at: None, sound: None, place, scroll: UniformListScrollHandle::new(), error: None, task: None, _clock: clock, _slider: slider }
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sound) = self.sound.as_ref().filter(|s| !s.is_paused()) else { return };
        let to = if sound.is_done() { 1.0 } else { sound.at() / sound.seconds().max(0.001) };
        if sound.is_done() {
            sound.pause();
        }
        self.place.update(cx, |p, cx| p.set_value(to as f32, window, cx));
        cx.notify();
    }

    fn save(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (game, file, at) = (self.game.clone(), self.file.clone(), self.list[line].at);
        let name = if self.list.len() > 1 { format!("{}_{:03}", self.name, at + 1) } else { self.name.clone() };
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| game.sound(&file, at)) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(part) => {
                    let end = match part.mime {
                        "audio/ogg" => "opus",
                        "audio/wav" => "wav",
                        _ => "xma",
                    };
                    ui::save_as(&format!("{name}.{end}"), move || Ok(part.bytes), window, cx);
                }
                Err(why) => {
                    this.error = Some(format!("{why:#}").into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn play(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(sound), true) = (&mut self.sound, self.at == Some(line)) {
            if sound.is_done() {
                let _ = sound.seek(0.0);
                sound.play();
            } else if sound.is_paused() {
                sound.play();
            } else {
                sound.pause();
            }
            return cx.notify();
        }
        (self.at, self.sound, self.error) = (Some(line), None, None);
        let (game, file, at) = (self.game.clone(), self.file.clone(), self.list[line].at);
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| sound::decode(&game.sound(&file, at)?)) });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result.and_then(Sound::new) {
                    Ok(sound) => {
                        sound.set_volume(this.volume.read(cx).now());
                        sound.play();
                        this.sound = Some(sound);
                    }
                    Err(why) => this.error = Some(format!("{why:#}").into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

/// How long a sound is, like 4.2 s or 1:05.
fn length(seconds: f64) -> String {
    if seconds < 60.0 { format!("{seconds:.1} s") } else { ui::time(seconds.round()) }
}

impl Render for SoundView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_playing = self.sound.as_ref().is_some_and(|s| !s.is_paused());
        let is_reading = self.at.is_some() && self.sound.is_none() && self.error.is_none();
        let list = uniform_list(
            "sounds",
            self.list.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let (line, is_this) = (&this.list[i], this.at == Some(i));
                        let name = if is_this && is_playing { "pause" } else { "play" };
                        row()
                            .id(i)
                            .w_full()
                            .h(px(34.))
                            .px(px(12.))
                            .gap(px(8.))
                            .text_size(px(12.))
                            .cursor_pointer()
                            .when(is_this, |d| d.bg(rgba(SELECTED)))
                            .hover(|d| d.bg(rgba(HOVER)))
                            .child(div().flex_none().w(px(26.)).flex().justify_center().child(if is_this && is_reading { spinner(14.).into_any_element() } else { icon(name, 14.).into_any_element() }))
                            .child(div().flex_1().min_w_0().truncate().font_family(MONO).child(line.label.clone()))
                            .children(line.seconds.map(|s| muted(length(s)).flex_none()))
                            .child(btn(("save-sound", i), "").icon("download").small().ghost().tip("Save this sound").on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.save(i, window, cx);
                            })))
                            .on_click(cx.listener(move |this, _, window, cx| this.play(i, window, cx)))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let (at, all) = self.sound.as_ref().map_or((0.0, 0.0), |s| (s.at(), s.seconds()));
        let label = self.at.map_or("Press play on a sound to hear it".into(), |i| self.list[i].label.clone());
        let count = self.list.len();
        column()
            .size_full()
            .child(
                column()
                    .flex_none()
                    .w_full()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .text_size(px(12.))
                    .child(row().w_full().gap(px(10.)).child(div().flex_1().min_w_0().truncate().font_family(MONO).child(label)).child(muted(format!("{} {}", ui::count(count), if count == 1 { "sound" } else { "sounds" }))))
                    .child(
                        row()
                            .w_full()
                            .gap(px(8.))
                            .child(btn("play", "").icon(if is_playing { "pause" } else { "play" }).small().off(self.sound.is_none()).tip(if is_playing { "Pause" } else { "Play" }).on_click(cx.listener(|this, _, window, cx| {
                                if let Some(line) = this.at {
                                    this.play(line, window, cx);
                                }
                            })))
                            .child(div().flex_1().min_w(px(60.)).px(px(6.)).child(Slider::new(&self.place)))
                            .child(div().flex_none().font_family(MONO).text_size(px(11.5)).child(format!("{} / {}", ui::time(at), ui::time(all))))
                            .child(self.volume.clone()),
                    )
                    .children(self.error.clone().map(|e| div().text_color(rgb(RED)).child(e))),
            )
            .child(div().relative().flex_1().min_h_0().w_full().child(list).vertical_scrollbar(&self.scroll))
            .child(div().flex_none().w_full().px(px(12.)).py(px(6.)).border_t_1().border_color(rgb(LINE)).text_size(px(11.5)).text_color(rgb(FG_2)).child("Sounds are converted when you play or save them. Opus sounds stay as they are stored. Xbox XMA2 sounds become WAV, because most programs cannot play XMA2."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_short_sound_shows_parts_of_a_second() {
        assert_eq!([0.42, 4.25, 65.2].map(length), ["0.4 s", "4.2 s", "1:05"]);
    }
}
