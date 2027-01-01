//! How loud sounds and videos play. Both use the same volume, also the next time.
use crate::settings::Settings;
use crate::ui::*;
use gpui::{prelude::*, *};
use gpui_component::slider::{Slider, SliderEvent, SliderState};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Level {
    /// From 0 to 1, also while there is no sound.
    volume: f32,
    is_muted: bool,
}

impl Level {
    fn now(self) -> f32 {
        if self.is_muted { 0. } else { self.volume }
    }

    /// Moving the slider up also brings the sound back.
    fn moved(self, volume: f32) -> Level {
        Level { volume, is_muted: self.is_muted && volume <= 0. }
    }

    fn icon(self) -> &'static str {
        match self.now() {
            v if v <= 0. => "mute",
            v if v > 0.5 => "loud",
            _ => "quiet",
        }
    }
}

pub struct Volume {
    level: Level,
    slider: Entity<SliderState>,
    _moves: Subscription,
}

impl Volume {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Volume {
        let saved = Settings::load();
        let level = Level { volume: saved.volume.filter(|v| v.is_finite()).unwrap_or(1.).clamp(0., 1.), is_muted: saved.is_muted };
        let slider = cx.new(|_| SliderState::new().min(0.).max(1.).step(0.05).default_value(level.now()));
        let moves = cx.subscribe_in(&slider, window, |this, _, e: &SliderEvent, _, cx| match e {
            SliderEvent::Change(to) => {
                this.level = this.level.moved(to.end());
                cx.notify();
            }
            SliderEvent::Release(_) => this.save(),
        });
        Volume { level, slider, _moves: moves }
    }

    pub fn now(&self) -> f32 {
        self.level.now()
    }

    fn save(&self) {
        let Level { volume, is_muted } = self.level;
        Settings::change(|s| (s.volume, s.is_muted) = (Some(volume), is_muted));
    }

    pub fn mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.level.is_muted = !self.level.is_muted;
        let now = self.now();
        self.slider.update(cx, |s, cx| s.set_value(now, window, cx));
        self.save();
        cx.notify();
    }
}

impl Render for Volume {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .flex_none()
            .gap(px(6.))
            .child(btn("mute", "").icon(self.level.icon()).small().ghost().tip(if self.level.is_muted { "Sound on" } else { "Mute" }).on_click(cx.listener(|this, _, window, cx| this.mute(window, cx))))
            .child(div().id("volume").w(px(70.)).tooltip(tip("Volume")).child(Slider::new(&self.slider).accessibility_label("Volume")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn mute_keeps_the_volume_and_the_slider_ends_it() {
        let level = Level { volume: 0.4, is_muted: true };
        assert_eq!((level.now(), level.icon()), (0., "mute"));
        assert_eq!(level.moved(0.), Level { volume: 0., is_muted: true });
        let back = level.moved(0.8);
        assert_eq!((back.now(), back.icon(), back.moved(0.5).icon()), (0.8, "loud", "quiet"));
    }
}
