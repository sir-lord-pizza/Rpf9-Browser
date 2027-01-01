use crate::audio::Sound;
use crate::ui::{self, *};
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
}

impl SoundView {
    pub fn new(game: Arc<Game>, file: FileId, list: Vec<Line>, window: &mut Window, cx: &mut Context<Self>) -> SoundView {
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
        SoundView { game, file, list, at: None, sound: None, place, scroll: UniformListScrollHandle::new(), error: None, task: None, _clock: clock, _slider: slider }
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

impl Render for SoundView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_playing = self.sound.as_ref().is_some_and(|s| !s.is_paused());
        let list = uniform_list(
            "sounds",
            self.list.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let (line, is_this) = (&this.list[i], this.at == Some(i));
                        row()
                            .id(i)
                            .h(px(30.))
                            .px_3()
                            .gap_3()
                            .text_size(px(13.))
                            .cursor_pointer()
                            .when(is_this, |d| d.bg(rgba(SELECTED)))
                            .hover(|d| d.bg(rgba(HOVER)))
                            .child(div().w(px(16.)).child(icon(if is_this && is_playing { "pause" } else { "play" }, 14.).text_color(rgb(ACCENT))))
                            .child(div().flex_1().min_w_0().truncate().child(line.label.clone()))
                            .children(line.seconds.map(|s| div().text_color(rgb(FG_2)).child(ui::time(s))))
                            .on_click(cx.listener(move |this, _, window, cx| this.play(i, window, cx)))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let times = self.sound.as_ref().map(|s| format!("{} of {}", ui::time(s.at()), ui::time(s.seconds())));
        column()
            .size_full()
            .child(div().relative().flex_1().min_h_0().w_full().child(list).vertical_scrollbar(&self.scroll))
            .children(self.error.clone().map(|e| div().p_3().text_size(px(13.)).text_color(rgb(RED)).child(e)))
            .children(self.at.map(|line| {
                row()
                    .flex_none()
                    .w_full()
                    .h(px(48.))
                    .px_3()
                    .gap_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(btn("play", if is_playing { "Pause" } else { "Play" }).icon(if is_playing { "pause" } else { "play" }).small().primary().on_click(cx.listener(move |this, _, window, cx| this.play(line, window, cx))))
                    .child(div().flex_1().child(Slider::new(&self.place)))
                    .child(div().text_size(px(13.)).text_color(rgb(FG_2)).child(times.unwrap_or("Loading".into())))
            }))
    }
}
