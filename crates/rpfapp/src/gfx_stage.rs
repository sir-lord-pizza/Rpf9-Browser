//! Draws one thing of a menu, plays it, and saves it.
use crate::gfx_file::{Clip, Menu, even};
use crate::model_view::wheel_steps;
use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use rpfgame::Progress;
use rpfgfx::draw::tiny_skia::{Pixmap, Transform};
use rpfgfx::swf::{Kind, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

const MARGIN: f32 = 40.;
const SIZES: [f64; 5] = [0.25, 0.5, 1., 2., 4.];
/// The last three are for video programs that can remove one color.
const COLORS: [(&str, u32); 5] = [("Black", 0), ("White", 0xffffff), ("Green", 0x00ff00), ("Blue", 0x0000ff), ("Red", 0xff0000)];
/// More pixels than this is too much for the video encoder.
const MOST_PIXELS: u64 = 9_437_184;

#[derive(Clone, Copy, PartialEq)]
enum Back {
    Grid,
    Dark,
    Light,
}

/// Everything that decides how the picture looks.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    frame: usize,
    inner: bool,
    scale: f32,
    pan: (f32, f32),
    size: (f32, f32),
    /// Pixels of the screen for each pixel of the window.
    dots: f32,
}

pub struct Stage {
    menu: Arc<Menu>,
    /// Nothing for the main screen.
    id: Option<u32>,
    frame: usize,
    /// When it started to play, and at which frame.
    playing: Option<(Instant, usize)>,
    plays_inner: bool,
    own: usize,
    longest: usize,
    bounds: Option<Rect>,
    /// 0 fits it in the window.
    zoom: f32,
    pan: (f32, f32),
    back: Back,
    area: Rc<Cell<Bounds<Pixels>>>,
    held: Option<Point<Pixels>>,
    image: Option<(Arc<RenderImage>, Look)>,
    is_drawing: bool,
    /// A new picture came in, so the same look gives another drawing.
    is_old: bool,
    place: Entity<SliderState>,
    shown: usize,
    is_exporting: bool,
    is_gif: bool,
    factor: f64,
    behind: Option<usize>,
    job: Option<Arc<Progress>>,
    _slider: Subscription,
}

impl Stage {
    pub fn new(menu: Arc<Menu>, id: Option<u32>, window: &mut Window, cx: &mut Context<Self>) -> Stage {
        let (own, longest) = (menu.painter.frames(id).max(1), menu.painter.longest(id));
        let frame = menu.painter.first_frame(id);
        // a clip of one frame can only move by what is inside it
        let total = if own == 1 { longest } else { own };
        let (place, slider) = Self::slider(total, frame, window, cx);
        let mut this = Stage { menu, id, frame, playing: None, plays_inner: false, own, longest, bounds: None, zoom: 0., pan: (0., 0.), back: Back::Grid, area: Rc::default(), held: None, image: None, is_drawing: false, is_old: true, place, shown: frame, is_exporting: false, is_gif: true, factor: 1., behind: None, job: None, _slider: slider };
        this.measure();
        let menu = this.menu.clone();
        let work = cx.background_executor().spawn(async move { menu.load_pictures(id) });
        cx.spawn_in(window, async move |this, cx| {
            if work.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.is_old = true;
                    this.draw(window, cx);
                });
            }
        })
        .detach();
        this
    }

    fn slider(total: usize, at: usize, window: &mut Window, cx: &mut Context<Self>) -> (Entity<SliderState>, Subscription) {
        let place = cx.new(|_| SliderState::new().min(0.).max(total.saturating_sub(1).max(1) as f32).step(1.).default_value(at as f32));
        let changes = cx.subscribe_in(&place, window, |this: &mut Self, _, e: &SliderEvent, window, cx| {
            if let SliderEvent::Change(to) = e {
                let to = to.end().round() as usize;
                this.shown = to;
                this.go(to, window, cx);
            }
        });
        (place, changes)
    }

    fn inner(&self) -> bool {
        if self.longest > self.own { self.own == 1 || self.plays_inner } else { self.plays_inner }
    }

    fn total(&self) -> usize {
        if self.inner() { self.own.max(self.longest) } else { self.own }
    }

    fn is_morph(&self) -> bool {
        self.id.and_then(|i| self.menu.item(i)).is_some_and(|c| matches!(c.kind, Kind::Morph { .. }))
    }

    fn measure(&mut self) {
        self.bounds = self.menu.painter.all_bounds(self.id, self.inner(), false);
    }

    fn scale(&self) -> f32 {
        let (Some(b), room) = (self.bounds, self.area.get().size) else { return 1. };
        if self.zoom > 0. {
            return self.zoom;
        }
        ((f32::from(room.width) - MARGIN) / (b.w as f32).max(1.)).min((f32::from(room.height) - MARGIN) / (b.h as f32).max(1.)).clamp(0.02, 1.)
    }

    fn look(&self, window: &Window) -> Look {
        let room = self.area.get().size;
        Look { frame: self.frame, inner: self.inner(), scale: self.scale(), pan: self.pan, size: (room.width.into(), room.height.into()), dots: window.scale_factor() }
    }

    /// Draws on another thread. What changes in the meantime is drawn right after it.
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let (look, Some(b)) = (self.look(window), self.bounds) else { return };
        if self.is_drawing || look.size.0 < 1. || look.size.1 < 1. || !self.is_old && self.image.as_ref().is_some_and(|i| i.1 == look) {
            return;
        }
        (self.is_drawing, self.is_old) = (true, false);
        let (menu, id, own) = (self.menu.clone(), self.id, self.own);
        let work = cx.background_executor().spawn(async move {
            let (w, h) = (look.size.0 * look.dots, look.size.1 * look.dots);
            let mut out = Pixmap::new(w.round().max(1.) as u32, h.round().max(1.) as u32)?;
            let s = look.scale * look.dots;
            let middle = ((b.x + b.w / 2.) as f32, (b.y + b.h / 2.) as f32);
            let at = Transform::from_row(s, 0., 0., s, w / 2. + look.pan.0 * look.dots - middle.0 * s, h / 2. + look.pan.1 * look.dots - middle.1 * s);
            menu.painter.draw(&mut out, at, id, look.frame % own, look.inner.then_some(look.frame));
            let (w, h) = (out.width(), out.height());
            ui::picture(w, h, ui::swap(out.take_demultiplied()))
        });
        cx.spawn_in(window, async move |this, cx| {
            let image = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_drawing = false;
                if let Some((old, _)) = std::mem::replace(&mut this.image, image.map(|i| (i, look))) {
                    cx.drop_image(old, Some(&mut *window));
                }
                this.draw(window, cx);
            });
        })
        .detach();
    }

    fn go(&mut self, frame: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.frame = frame.min(self.total() - 1);
        if let Some(playing) = &mut self.playing {
            *playing = (Instant::now(), self.frame);
        }
        self.draw(window, cx);
    }

    pub fn play(&mut self, cx: &mut Context<Self>) {
        self.playing = if self.playing.is_some() || self.total() < 2 { None } else { Some((Instant::now(), self.frame)) };
        cx.notify();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((since, from)) = self.playing {
            let gone = (since.elapsed().as_secs_f64() * self.rate()) as usize;
            self.frame = (from + gone) % self.total();
            self.draw(window, cx);
        }
        if self.shown != self.frame {
            self.shown = self.frame;
            let to = self.frame as f32;
            self.place.update(cx, |p, cx| p.set_value(to, window, cx));
        }
        cx.notify();
    }

    fn rate(&self) -> f64 {
        self.menu.movie.rate.max(1.)
    }

    fn set_zoom(&mut self, zoom: f32, window: &mut Window, cx: &mut Context<Self>) {
        (self.zoom, self.pan) = (zoom, (0., 0.));
        self.draw(window, cx);
    }

    /// Zooms around a place, counted from the middle.
    fn zoom_by(&mut self, by: f32, around: (f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        let now = self.scale();
        let next = (now * by).clamp(0.02, 64.);
        let move_ = |at: f32, pan: f32| at - (at - pan) * next / now;
        self.pan = (move_(around.0, self.pan.0), move_(around.1, self.pan.1));
        self.zoom = next;
        self.draw(window, cx);
    }

    fn name(&self) -> String {
        let what = self.id.map_or("screen".into(), |i| i.to_string());
        format!("{}_{what}", self.menu.stem())
    }

    fn save_picture(&self, is_svg: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (menu, id, frame) = (self.menu.clone(), self.id, self.frame);
        let number = if self.total() > 1 { format!("_{}", frame + 1) } else { String::new() };
        let name = format!("{}{number}.{}", self.name(), if is_svg { "svg" } else { "png" });
        let is_morph = self.is_morph();
        ui::save_as(&name, move || match id.filter(|_| is_svg) {
            Some(id) => menu.svg(id, if is_morph { frame } else { 0 }),
            None => menu.png(id, frame),
        }, window, cx);
    }

    /// The sizes that an animation can have.
    fn sizes(&self) -> Vec<(f64, u32, u32)> {
        let Some(b) = self.bounds else { return Vec::new() };
        let most = if self.is_gif { 2048 } else { 4096 };
        let fits = |(k, w, h): &(f64, u32, u32)| *k == 1. || *w.min(h) >= 16 && *w.max(h) <= most && (self.is_gif || *w as u64 * *h as u64 <= MOST_PIXELS);
        SIZES.iter().map(|k| (*k, even(b.w * k), even(b.h * k))).filter(fits).collect()
    }

    fn save_moving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scale = self.sizes().iter().find(|s| s.0 == self.factor).map_or(1., |s| s.0);
        let back = self.behind.map(|i| COLORS[i].1).or((!self.is_gif).then_some(0));
        let clip = Clip { id: self.id, frames: self.total(), inner: self.inner(), scale, back, is_gif: self.is_gif };
        self.playing = None;
        let progress = Arc::new(Progress::default());
        let (menu, started, view, done) = (self.menu.clone(), progress.clone(), cx.entity().downgrade(), cx.entity().downgrade());
        let start = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.job = Some(started);
                cx.notify();
            });
        };
        let end = move |cx: &mut App| {
            let _ = done.update(cx, |this, cx| {
                this.job = None;
                cx.notify();
            });
        };
        let name = format!("{}.{}", self.name(), if self.is_gif { "gif" } else { "mp4" });
        ui::save_to(&name, start, move |to| menu.save_clip(clip, to, &progress), end, window, cx);
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        self.playing = None;
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.playing = None;
        if let Some((old, _)) = self.image.take() {
            cx.drop_image(old, Some(window));
        }
    }

    fn tools(&self, cx: &mut Context<Self>) -> Div {
        let small = |id: &'static str, name: &'static str| btn(id, "").icon(name).small().ghost();
        let back = |id: &'static str, back: Back, color: u32| {
            let tile = div().id(id).relative().flex_none().size(px(18.)).rounded(px(4.)).border_1().border_color(rgb(if self.back == back { ACCENT } else { LINE_2 })).overflow_hidden().bg(rgb(color)).cursor_pointer();
            tile.when(back == Back::Grid, |d| d.child(checkers(4., 0x1d1a26, 0x2a2635))).tooltip(tip(format!("Background: {id}"))).on_click(cx.listener(move |this, _, _, cx| {
                this.back = back;
                cx.notify();
            }))
        };
        let can_svg = self.is_morph() || self.id.and_then(|i| self.menu.item(i)).is_some_and(|c| matches!(c.kind, Kind::Shape { .. }));
        let backs = row().gap(px(4.)).child(back("grid", Back::Grid, 0x1d1a26)).child(back("dark", Back::Dark, 0)).child(back("light", Back::Light, 0xe8e6ee));
        let Some(b) = self.bounds else { return bar().child(backs) };
        let export = btn("export", "GIF or MP4").icon("download").small().tip("Save the whole animation");
        bar()
            .child(muted(format!("{} × {}", b.w.round(), b.h.round())))
            .child(backs)
            .child(grow())
            .child(small("out", "zoomout").tip("Zoom out").on_click(cx.listener(|this, _, window, cx| this.zoom_by(0.8, (0., 0.), window, cx))))
            .child(div().flex_none().w(px(44.)).text_center().font_family(MONO).text_color(rgb(FG_1)).child(format!("{:.0}%", self.scale() * 100.)))
            .child(small("in", "zoomin").tip("Zoom in").on_click(cx.listener(|this, _, window, cx| this.zoom_by(1.25, (0., 0.), window, cx))))
            .child(small("fit", "fit").tip("Fit").on_click(cx.listener(|this, _, window, cx| this.set_zoom(0., window, cx))))
            .child(btn("one", "1:1").small().ghost().tip("The real size").on_click(cx.listener(|this, _, window, cx| this.set_zoom(1., window, cx))))
            .when(can_svg, |d| d.child(btn("svg", "SVG").icon("download").small().on_click(cx.listener(|this, _, window, cx| this.save_picture(true, window, cx)))))
            .child(btn("png", "PNG").icon("download").small().on_click(cx.listener(|this, _, window, cx| this.save_picture(false, window, cx))))
            .when(self.total() > 1, |d| {
                d.child(if self.is_exporting { export.primary() } else { export }.on_click(cx.listener(|this, _, _, cx| {
                    this.is_exporting = !this.is_exporting;
                    cx.notify();
                })))
            })
    }

    fn export(&self, cx: &mut Context<Self>) -> Div {
        if let Some(job) = &self.job {
            let ((done, all), stop) = (job.counts(), job.clone());
            let part = done as f32 / all.max(1) as f32;
            return bar()
                .child(spinner(13.))
                .child(format!("Saving frame {done} of {}", self.total()))
                .child(div().flex_1().h(px(4.)).rounded(px(4.)).bg(rgb(BG_4)).child(div().h_full().rounded(px(4.)).w(relative(part)).bg(rgb(ACCENT))))
                .child(btn("stop-export", "Stop").small().on_click(move |_, _, _| stop.stop()));
        }
        let change = |work: fn(&mut Self, usize)| {
            let view = cx.entity();
            move |i: usize, _: &mut Window, cx: &mut App| {
                view.update(cx, |this, cx| {
                    work(this, i);
                    cx.notify();
                })
            }
        };
        let sizes = self.sizes();
        let label = |s: &(f64, u32, u32)| format!("{}%: {}×{}", s.0 * 100., s.1, s.2);
        let size = sizes.iter().position(|s| s.0 == self.factor).or(sizes.iter().position(|s| s.0 == 1.)).unwrap_or(0);
        let none = if self.is_gif { "See through" } else { "Black" };
        // black is there already when there is no see through
        let skip = usize::from(!self.is_gif);
        let backs: Vec<String> = [none].into_iter().chain(COLORS.iter().skip(skip).map(|c| c.0)).map(str::to_owned).collect();
        let back = self.behind.map_or(0, |i| i + 1 - skip);
        let hint = self.is_gif && self.behind.is_none();
        column()
            .flex_none()
            .w_full()
            .child(
                bar()
                    .child(muted("Format"))
                    .child(ui::choose("format", if self.is_gif { "GIF" } else { "MP4" }, vec!["GIF".into(), "MP4".into()], Some(usize::from(!self.is_gif)), change(|this, i| {
                        this.is_gif = i == 0;
                        if !this.is_gif && this.behind == Some(0) {
                            this.behind = None;
                        }
                    })))
                    .child(muted("Size"))
                    .child(ui::choose("size", sizes.get(size).map(label).unwrap_or_default(), sizes.iter().map(label).collect(), Some(size), change(|this, i| this.factor = this.sizes().get(i).map_or(1., |s| s.0))))
                    .child(muted("Background"))
                    .child(ui::choose("behind", backs[back].clone(), backs, Some(back), change(|this, i| this.behind = i.checked_sub(1).map(|i| i + usize::from(!this.is_gif)))))
                    .child(muted(format!("{:.1} seconds", self.total() as f64 / self.rate())))
                    .child(grow())
                    .child(btn("save-export", "Save").icon("download").small().primary().on_click(cx.listener(|this, _, window, cx| this.save_moving(window, cx)))),
            )
            .when(hint, |d| d.child(muted("A GIF cannot store soft edges on a see through background. For glows and shadows, pick a background color or MP4.").w_full().px(px(12.)).py(px(5.)).border_b_1().border_color(rgb(LINE)).text_size(px(11.5))))
    }

    fn player(&self, cx: &mut Context<Self>) -> Div {
        let labels: Vec<(usize, String)> = match self.id.map(|i| self.menu.item(i).map(|c| &c.kind)) {
            None => self.menu.movie.timeline.labels.clone(),
            Some(Some(Kind::Sprite(t))) => t.labels.clone(),
            _ => Vec::new(),
        };
        let now = labels.iter().rposition(|l| l.0 <= self.frame % self.own);
        let places: Vec<usize> = labels.iter().map(|l| l.0).collect();
        let view = cx.entity();
        bar()
            .border_b_0()
            .border_t_1()
            .child(btn("play", if self.playing.is_some() { "Pause" } else { "Play" }).small().tip("Space").on_click(cx.listener(|this, _, _, cx| this.play(cx))))
            .child(div().flex_1().min_w(px(120.)).px(px(6.)).child(Slider::new(&self.place)))
            .child(div().flex_none().min_w(px(60.)).text_right().child(if self.is_morph() { format!("{}%", self.frame) } else { format!("{} / {}", self.frame + 1, self.total()) }))
            .when(!labels.is_empty(), |d| {
                let name = now.map_or("Named frames".to_owned(), |i| labels[i].1.clone());
                d.child(ui::choose("labels", name, labels.into_iter().map(|l| l.1).collect(), now, move |i, window, cx| {
                    view.update(cx, |this, cx| {
                        this.playing = None;
                        this.go(places[i], window, cx);
                    })
                }))
            })
            .when(self.own > 1 && self.longest > 1, |d| {
                d.child(check("inner", "Play clips inside", self.plays_inner).tooltip(tip("Clips inside this clip normally wait for a script. This plays them all")).on_click(cx.listener(|this, _, window, cx| {
                    this.plays_inner = !this.plays_inner;
                    this.measure();
                    this.frame = this.frame.min(this.total() - 1);
                    (this.place, this._slider) = Self::slider(this.total(), this.frame, window, cx);
                    this.shown = this.frame;
                    this.go(this.frame, window, cx);
                })))
            })
    }

    fn view(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (area, view) = (self.area.clone(), cx.entity());
        let measure = canvas(
            move |bounds, window, cx| {
                if area.replace(bounds).size != bounds.size {
                    window.defer(cx, move |window, cx| view.update(cx, |this, cx| this.draw(window, cx)));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        // until the new drawing is ready, the old one moves along
        let image = self.image.as_ref().map(|(image, old)| {
            let (by, size) = (self.scale() / old.scale, old.size);
            let room = self.area.get().size;
            let left = |room: Pixels, pan: f32, was: f32, side: f32| px(f32::from(room) / 2. + pan - was * by - side * by / 2.);
            img(image.clone()).absolute().left(left(room.width, self.pan.0, old.pan.0, size.0)).top(left(room.height, self.pan.1, old.pan.1, size.1)).w(px(size.0 * by)).h(px(size.1 * by)).object_fit(ObjectFit::Fill)
        });
        let back = match self.back {
            Back::Grid => checkers(10., 0x1d1a26, 0x2a2635),
            Back::Dark => div().absolute().size_full().bg(rgb(0)),
            Back::Light => div().absolute().size_full().bg(rgb(0xe8e6ee)),
        };
        let has_drawing = self.bounds.is_some();
        div()
            .id("drawing")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .cursor_grab()
            .child(back)
            .child(measure)
            .children(image.filter(|_| has_drawing))
            .when(!has_drawing, |d| d.child(div().absolute().size_full().child(message("There is nothing to draw here. Scripts fill this while the game runs."))))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, _| this.held = Some(e.position)))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                let (Some(from), Some(_)) = (this.held, e.pressed_button) else {
                    this.held = None;
                    return;
                };
                let by = e.position - from;
                this.held = Some(e.position);
                this.pan = (this.pan.0 + f32::from(by.x), this.pan.1 + f32::from(by.y));
                this.draw(window, cx);
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                let at = e.position - this.area.get().center();
                this.zoom_by((wheel_steps(&e.delta) * 0.15).exp(), (at.x.into(), at.y.into()), window, cx);
            }))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            job.stop();
        }
    }
}

impl Render for Stage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.playing.is_some() || self.job.is_some() || self.shown != self.frame {
            let view = cx.entity();
            window.on_next_frame(move |window, cx| view.update(cx, |this, cx| this.tick(window, cx)));
        }
        let can_move = self.bounds.is_some() && self.total() > 1;
        column()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(self.tools(cx))
            .when(self.is_exporting && can_move, |d| d.child(self.export(cx)))
            .child(self.view(cx))
            .when(self.total() > 1, |d| d.child(self.player(cx)))
    }
}
