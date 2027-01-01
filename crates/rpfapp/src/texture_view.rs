use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::Sizable;
use gpui_component::button::Button;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::notification::Notification;
use gpui_component::scroll::ScrollableElement;
use gpui_component::WindowExt;
use rpfgame::{FileId, Game, Progress, TextureInfo, natural};
use std::collections::HashMap;
use std::rc::Rc;
use std::cell::Cell;
use std::sync::Arc;

const TILE: f32 = 112.;
const TILE_ROW: f32 = 132.;
const THUMB: u32 = 96;
const KEPT: usize = 600;
const MARGIN: f32 = 32.;

/// Where the pictures come from.
#[derive(Clone)]
pub enum Source {
    Game(Arc<Game>, FileId),
    /// One ready picture, as a PNG.
    Png(Arc<Vec<u8>>),
}

/// A picture as it was read, in BGRA.
#[derive(Clone)]
struct Pixels {
    width: u32,
    height: u32,
    data: Arc<Vec<u8>>,
    /// Made from a texture with a high dynamic range, so there are no channels to choose.
    is_hdr: bool,
}

/// The textures of one file.
pub struct TextureView {
    source: Source,
    name: String,
    list: Arc<Vec<TextureInfo>>,
    /// The places in `list` that fit the filter, by name.
    order: Vec<usize>,
    at: usize,
    layer: u32,
    level: u32,
    /// 0 fits the picture in the window.
    zoom: f32,
    channels: [bool; 4],
    pixels: Option<Pixels>,
    image: Option<Arc<RenderImage>>,
    is_grid: bool,
    filter: Entity<InputState>,
    thumbs: HashMap<usize, Option<Arc<RenderImage>>>,
    visible: Vec<usize>,
    is_reading: bool,
    area: Rc<Cell<Size<gpui::Pixels>>>,
    scroll: UniformListScrollHandle,
    saving: Option<Arc<Progress>>,
    error: Option<SharedString>,
    task: Option<Task<()>>,
    focus: FocusHandle,
    _filter: Subscription,
}


impl Source {
    fn read(&self, at: usize, layer: u32, level: u32) -> anyhow::Result<Pixels> {
        let (bytes, size) = match self {
            Source::Png(bytes) => (bytes.to_vec(), None),
            Source::Game(game, file) => {
                let p = rpfgame::guard(|| game.texture(file, at as u32, layer, level))?;
                (p.bytes, (!p.is_png).then_some((p.width, p.height)))
            }
        };
        Ok(match size {
            Some((width, height)) => Pixels { width, height, data: Arc::new(ui::swap(bytes)), is_hdr: false },
            None => {
                let (width, height, data) = ui::read_image(&bytes).ok_or_else(|| anyhow::anyhow!("the picture could not be read"))?;
                Pixels { width, height, data: Arc::new(data), is_hdr: matches!(self, Source::Game(..)) }
            }
        })
    }
}

/// Leaves out the channels that are off. One channel alone is shown in grey.
fn with_channels(data: &[u8], on: [bool; 4]) -> Vec<u8> {
    let [r, g, b, a] = on;
    let places = [(r, 2), (g, 1), (b, 0), (a, 3)];
    let solo = (on.iter().filter(|x| **x).count() == 1).then(|| places.iter().find(|p| p.0).map_or(0, |p| p.1));
    data.chunks_exact(4)
        .flat_map(|p| match solo {
            Some(c) => [p[c], p[c], p[c], 255],
            None => [if b { p[0] } else { 0 }, if g { p[1] } else { 0 }, if r { p[2] } else { 0 }, if a { p[3] } else { 255 }],
        })
        .collect()
}

fn png(p: &Pixels) -> anyhow::Result<Vec<u8>> {
    let image = image::RgbaImage::from_raw(p.width, p.height, ui::swap(p.data.to_vec())).ok_or_else(|| anyhow::anyhow!("the picture has a strange size"))?;
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

fn small(p: &Pixels) -> Option<Arc<RenderImage>> {
    let most = p.width.max(p.height);
    if most <= THUMB {
        return ui::picture(p.width, p.height, p.data.to_vec());
    }
    let side = |x: u32| (x * THUMB / most).max(1);
    let image = image::RgbaImage::from_raw(p.width, p.height, p.data.to_vec())?;
    let image = image::imageops::thumbnail(&image, side(p.width), side(p.height));
    ui::picture(image.width(), image.height(), image.into_raw())
}

impl TextureView {
    pub fn new(source: Source, name: String, list: Vec<TextureInfo>, window: &mut Window, cx: &mut Context<Self>) -> TextureView {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by name"));
        let changed = cx.subscribe(&filter, |this: &mut Self, _, e: &InputEvent, cx| {
            if let InputEvent::Change = e {
                this.arrange(cx);
            }
        });
        let is_grid = list.len() > 1;
        let mut this = TextureView {
            source,
            name,
            list: Arc::new(list),
            order: Vec::new(),
            at: 0,
            layer: 0,
            level: 0,
            zoom: 0.,
            channels: [true; 4],
            pixels: None,
            image: None,
            is_grid,
            filter,
            thumbs: HashMap::new(),
            visible: Vec::new(),
            is_reading: false,
            area: Rc::default(),
            scroll: UniformListScrollHandle::new(),
            saving: None,
            error: None,
            task: None,
            focus: cx.focus_handle(),
            _filter: changed,
        };
        this.arrange(cx);
        if this.list.is_empty() {
            this.error = Some("This texture dictionary is empty.".into());
        } else if !is_grid {
            this.read(window, cx);
        }
        this
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let text = self.filter.read(cx).value().trim().to_lowercase();
        let list = &self.list;
        self.order = (0..list.len()).filter(|i| list[*i].name.to_lowercase().contains(&text)).collect();
        self.order.sort_by(|a, b| natural(&list[*a].name, &list[*b].name));
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let (source, at, layer, level) = (self.source.clone(), self.at, self.layer, self.level);
        let work = cx.background_executor().spawn(async move { source.read(at, layer, level) });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(pixels) => this.pixels = Some(pixels),
                    Err(why) => (this.pixels, this.error) = (None, Some(format!("{why:#}").into())),
                }
                this.draw(window, cx);
            });
        }));
        cx.notify();
    }

    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let new = self.pixels.as_ref().and_then(|p| {
            let data = if p.is_hdr || self.channels == [true; 4] { p.data.to_vec() } else { with_channels(&p.data, self.channels) };
            ui::picture(p.width, p.height, data)
        });
        if let Some(old) = std::mem::replace(&mut self.image, new) {
            cx.drop_image(old, Some(window));
        }
        cx.notify();
    }

    fn pick(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.is_grid = false;
        self.focus.focus(window, cx);
        if at != self.at || self.pixels.is_none() {
            (self.at, self.layer, self.level, self.zoom) = (at, 0, 0, 0.);
            self.read(window, cx);
        }
        cx.notify();
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.order.iter().position(|i| *i == self.at);
        if let Some(next) = now.and_then(|n| n.checked_add_signed(by)).and_then(|n| self.order.get(n).copied()) {
            self.pick(next, window, cx);
        }
    }

    fn scale(&self) -> f32 {
        if self.zoom > 0. {
            return self.zoom;
        }
        let Some(p) = &self.pixels else { return 1. };
        let room = self.area.get();
        ((f32::from(room.width) - MARGIN) / p.width as f32).min((f32::from(room.height) - MARGIN) / p.height as f32).clamp(0.01, 1.)
    }

    fn zoom_by(&mut self, by: f32, cx: &mut Context<Self>) {
        self.zoom = (self.scale() * by).clamp(0.05, 16.);
        cx.notify();
    }

    /// Reads the small pictures that are on the screen now, one after the other.
    fn read_thumbs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_reading {
            return;
        }
        let Some(at) = self.visible.iter().copied().find(|i| !self.thumbs.contains_key(i)) else { return };
        if self.thumbs.len() > KEPT {
            let gone: Vec<usize> = self.thumbs.keys().copied().filter(|i| !self.visible.contains(i)).collect();
            for image in gone.into_iter().filter_map(|i| self.thumbs.remove(&i)).flatten() {
                cx.drop_image(image, Some(&mut *window));
            }
        }
        self.is_reading = true;
        let (source, t) = (self.source.clone(), &self.list[at]);
        let level = (0..t.levels.max(1)).rev().find(|l| t.width.max(t.height) >> l >= THUMB).unwrap_or(0);
        let work = cx.background_executor().spawn(async move { source.read(at, 0, level).ok().and_then(|p| small(&p)) });
        cx.spawn_in(window, async move |this, cx| {
            let image = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_reading = false;
                this.thumbs.insert(at, image);
                this.read_thumbs(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn title(&self) -> String {
        let name = self.list.get(self.at).map(|t| t.name.as_str()).filter(|n| !n.is_empty()).unwrap_or(&self.name);
        name.strip_suffix(".dds").unwrap_or(name).to_owned()
    }

    fn save_png(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut p) = self.pixels.clone() else { return };
        if !p.is_hdr && self.channels != [true; 4] {
            p.data = Arc::new(with_channels(&p.data, self.channels));
        }
        let more = |name: &str, n: u32| if n > 0 { format!("_{name}{n}") } else { String::new() };
        ui::save_as(&format!("{}{}{}.png", self.title(), more("layer", self.layer), more("mip", self.level)), move || png(&p), window, cx);
    }

    fn save_dds(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Source::Game(game, file) = self.source.clone() else { return };
        let at = self.at as u32;
        ui::save_as(&format!("{}.dds", self.title()), move || game.texture_dds(&file, at), window, cx);
    }

    /// Saves every picture that the grid shows, in a folder.
    fn save_all(&mut self, is_png: bool, window: &mut Window, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Save here".into()) });
        let (source, list, order) = (self.source.clone(), self.list.clone(), self.order.clone());
        let name = ui::file_name(self.name.rsplit_once('.').map_or(self.name.as_str(), |x| x.0));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = asked.await else { return };
            let Some(folder) = paths.pop().map(|p| p.join(name)) else { return };
            let progress = Arc::new(Progress::default());
            let _ = this.update(cx, |this, cx| {
                this.saving = Some(progress.clone());
                cx.notify();
            });
            let total = order.len();
            let work = cx.background_executor().spawn(async move { save_all(&source, &list, &order, &folder, is_png, &progress) });
            let failed = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = None;
                window.push_notification(
                    match failed {
                        Ok(bad) if bad.is_empty() => Notification::success(format!("Saved {} images.", ui::count(total))),
                        Ok(bad) => Notification::error(format!("{} images could not be saved. {}", ui::count(bad.len()), bad.iter().take(3).cloned().collect::<Vec<_>>().join(", "))),
                        Err(why) => Notification::error(format!("The images could not be saved: {why:#}")),
                    },
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(progress) = &self.saving {
            progress.stop();
        }
        for image in self.image.take().into_iter().chain(self.thumbs.drain().filter_map(|t| t.1)) {
            cx.drop_image(image, Some(&mut *window));
        }
    }

    fn choose(&self, id: &'static str, now: String, labels: Vec<String>, at: u32, cx: &mut Context<Self>, set: fn(&mut Self, u32)) -> impl IntoElement + use<> {
        let view = cx.entity();
        Button::new(id).small().outline().label(now).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
            labels.iter().enumerate().fold(menu.scrollable(true).max_h(px(320.)), |menu, (i, label)| {
                let view = view.clone();
                menu.item(PopupMenuItem::new(label.clone()).checked(i as u32 == at).on_click(move |_, window, cx| {
                    view.update(cx, |this, cx| {
                        set(this, i as u32);
                        this.zoom = 0.;
                        this.read(window, cx);
                    })
                }))
            })
        })
    }

    fn many(&self, cx: &mut Context<Self>) -> Div {
        let now = self.order.iter().position(|i| *i == self.at);
        let is_filtered = !self.filter.read(cx).value().trim().is_empty();
        let what = if is_filtered { "Shown" } else { "All" };
        let left = bar().map(|d| {
            if self.is_grid {
                let of = if is_filtered { format!(" of {}", ui::count(self.list.len())) } else { String::new() };
                d.child(div().w(px(180.)).child(Input::new(&self.filter).small().cleanable(true))).child(muted(format!("{}{of} images", ui::count(self.order.len()))))
            } else {
                d.child(btn("grid", "All images").icon("texture").small().on_click(cx.listener(|this, _, _, cx| {
                    this.is_grid = true;
                    cx.notify();
                })))
                .child(btn("previous", "Previous").small().ghost().off(now.is_none_or(|n| n == 0)).tip("Previous image (left arrow)").on_click(cx.listener(|this, _, window, cx| this.step(-1, window, cx))))
                .child(btn("next", "Next").small().ghost().off(now.is_none_or(|n| n + 1 >= self.order.len())).tip("Next image (right arrow)").on_click(cx.listener(|this, _, window, cx| this.step(1, window, cx))))
                .child(div().min_w_0().truncate().font_weight(FontWeight::BOLD).child(self.title()))
            }
        });
        left.child(grow()).map(|d| match &self.saving {
            Some(progress) => {
                let (done, total) = progress.counts();
                let stop = progress.clone();
                d.child(spinner(12.)).child(muted(format!("Saving {} of {}", ui::count(done), ui::count(total)))).child(btn("stop", "Stop").small().on_click(move |_, _, _| stop.stop()))
            }
            None if self.is_grid => d
                .child(btn("all-png", format!("{what} as PNG")).icon("download").small().off(self.order.is_empty()).on_click(cx.listener(|this, _, window, cx| this.save_all(true, window, cx))))
                .child(btn("all-dds", format!("{what} as DDS")).icon("download").small().off(self.order.is_empty()).tip("These images as the game stores them, with their smaller versions").on_click(cx.listener(|this, _, window, cx| this.save_all(false, window, cx)))),
            None => d,
        })
    }

    fn tools(&self, t: &TextureInfo, cx: &mut Context<Self>) -> Div {
        let is_hdr = self.pixels.as_ref().is_some_and(|p| p.is_hdr);
        let kind = match t.kind {
            3 => "volume",
            2 => "cube",
            _ => "array",
        };
        let size = |l: u32| format!("{l}: {}×{}", (t.width >> l).max(1), (t.height >> l).max(1));
        let colors = [("R", 0xff7a7a), ("G", 0x6be3a1), ("B", 0x7fb4ff), ("A", FG)];
        let channels = colors.into_iter().enumerate().map(|(i, (label, color))| {
            let is_on = self.channels[i];
            div().id(label).flex().items_center().justify_center().size(px(24.)).text_size(px(11.)).font_weight(FontWeight::BOLD).cursor_pointer().text_color(rgb(if is_on { color } else { FG_3 })).child(label).on_click(cx.listener(move |this, _, window, cx| {
                this.channels[i] = !this.channels[i];
                this.draw(window, cx);
            }))
        });
        let channels: Vec<_> = channels.collect();
        bar()
            .flex_wrap()
            .when(!t.format.is_empty(), |d| d.child(badge(t.format, TEAL)))
            .child(muted(format!("{}×{}", t.width, t.height)))
            .when(t.layers > 1, |d| d.child(muted(format!("{kind} of {}", t.layers))))
            .when(t.bytes > 0, |d| d.child(muted(ui::bytes(t.bytes))))
            .child(grow())
            .when(t.layers > 1, |d| d.child(muted(if t.kind == 2 { "Face" } else { "Layer" })).child(self.choose("layer", self.layer.to_string(), (0..t.layers).map(|l| l.to_string()).collect(), self.layer, cx, |this, to| this.layer = to)))
            .when(t.levels > 1 && !is_hdr, |d| d.child(muted("Mip")).child(self.choose("mip", size(self.level), (0..t.levels).map(size).collect(), self.level, cx, |this, to| this.level = to)))
            .when(!is_hdr, |d| d.child(row().flex_none().rounded(px(5.)).border_1().border_color(rgb(LINE_2)).bg(rgb(BG_2)).children(channels)))
            .child(btn("out", "").icon("zoomout").small().ghost().tip("Zoom out").on_click(cx.listener(|this, _, _, cx| this.zoom_by(0.8, cx))))
            .child(div().flex_none().w(px(44.)).text_center().font_family(MONO).text_color(rgb(FG_1)).child(format!("{:.0}%", self.scale() * 100.)))
            .child(btn("in", "").icon("zoomin").small().ghost().tip("Zoom in").on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.25, cx))))
            .child(btn("fit", "").icon("fit").small().ghost().tip("Fit").on_click(cx.listener(|this, _, _, cx| {
                this.zoom = 0.;
                cx.notify();
            })))
            .child(btn("one", "1:1").small().ghost().tip("The real size").on_click(cx.listener(|this, _, _, cx| {
                this.zoom = 1.;
                cx.notify();
            })))
            .child(btn("png", "PNG").small().off(self.pixels.is_none()).tip("Save as a normal image").on_click(cx.listener(|this, _, window, cx| this.save_png(window, cx))))
            .when(matches!(self.source, Source::Game(..)), |d| d.child(btn("dds", "DDS").small().tip("Save as the game stores it").on_click(cx.listener(|this, _, window, cx| this.save_dds(window, cx)))))
    }

    fn grid(&self, cx: &mut Context<Self>) -> Div {
        let columns = (((f32::from(self.area.get().width) - 12.) / TILE) as usize).max(1);
        let rows = self.order.len().div_ceil(columns);
        let view = cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, window, cx| {
            this.visible = this.order.iter().copied().skip(range.start * columns).take(range.len() * columns).collect();
            this.read_thumbs(window, cx);
            range.map(|r| row().h(px(TILE_ROW)).pl(px(6.)).pt(px(6.)).items_start().gap(px(6.)).children((r * columns..((r + 1) * columns).min(this.order.len())).map(|k| this.tile(this.order[k], cx)))).collect::<Vec<_>>()
        });
        div().relative().size_full().child(uniform_list("tiles", rows, view).track_scroll(&self.scroll).size_full()).when(self.order.is_empty(), |d| d.child(div().absolute().size_full().child(message("No image has this name.")))).vertical_scrollbar(&self.scroll)
    }

    fn tile(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = &self.list[i];
        let thumb = self.thumbs.get(&i);
        let is_open = i == self.at && self.pixels.is_some();
        column()
            .id(("tile", i))
            .flex_none()
            .w(px(106.))
            .h(px(126.))
            .p(px(4.))
            .gap(px(4.))
            .items_center()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(if is_open { ACCENT } else { LINE }))
            .bg(rgb(BG_2))
            .cursor_pointer()
            .hover(|d| d.bg(rgb(BG_3)).border_color(rgb(LINE_2)))
            .tooltip(tip(format!("{}, {}×{}", t.name, t.width, t.height)))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(96.))
                    .h(px(88.))
                    .rounded(px(5.))
                    .overflow_hidden()
                    .child(checkers(6., 0x1d1a26, 0x2a2635))
                    .children(thumb.and_then(|t| t.clone()).map(|t| img(t).relative().max_w(px(92.)).max_h(px(84.)).object_fit(ObjectFit::Contain)))
                    .when(thumb.is_some_and(Option::is_none), |d| d.child(icon("alert", 16.))),
            )
            .child(div().w_full().h(px(26.)).overflow_hidden().text_center().text_size(px(10.5)).line_height(px(12.5)).child(SharedString::from(t.name.clone())))
            .on_click(cx.listener(move |this, _, window, cx| this.pick(i, window, cx)))
    }

    fn stage(&self, cx: &mut Context<Self>) -> Div {
        let scale = self.scale();
        let image = self.image.clone().zip(self.pixels.as_ref()).map(|(i, p)| img(i).flex_none().w(px(p.width as f32 * scale)).h(px(p.height as f32 * scale)).object_fit(ObjectFit::Fill).shadow_lg());
        let content = match &self.error {
            Some(why) => message(why.clone()).into_any_element(),
            None if image.is_none() => waiting("Decoding texture").into_any_element(),
            // the picture stays in the middle, and can still be scrolled when it is larger than the window
            None => div().id("stage").size_full().overflow_scroll().child(div().flex().min_w_full().min_h_full().w(px(self.pixels.as_ref().map_or(0., |p| p.width as f32 * scale) + MARGIN)).items_center().justify_center().p(px(MARGIN / 2.)).children(image)).into_any_element(),
        };
        div().relative().size_full().child(checkers(10., 0x15121d, 0x1b1824)).child(content).on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
            if e.modifiers.secondary(cx) {
                cx.stop_propagation();
                this.zoom_by(if f32::from(e.delta.pixel_delta(px(20.)).y) > 0. { 1.25 } else { 0.8 }, cx);
            }
        }))
    }
}

fn save_all(source: &Source, list: &[TextureInfo], order: &[usize], folder: &std::path::Path, is_png: bool, progress: &Progress) -> anyhow::Result<Vec<String>> {
    std::fs::create_dir_all(folder)?;
    progress.total.store(order.len(), std::sync::atomic::Ordering::Relaxed);
    let mut used = std::collections::HashSet::new();
    let mut failed = Vec::new();
    for i in order {
        if progress.is_stopped() {
            break;
        }
        let t = &list[*i];
        let mut name = if t.name.is_empty() { format!("texture_{}", i + 1) } else { ui::file_name(&t.name) };
        // Windows sees names that only differ in case as the same file
        while !used.insert(name.to_lowercase()) {
            name += &format!("_{}", i + 1);
        }
        let save = |layer: u32| -> anyhow::Result<()> {
            let end = if is_png && t.layers > 1 { format!("_layer{layer}") } else { String::new() };
            let (bytes, ext) = match source {
                Source::Game(game, file) if !is_png => (rpfgame::guard(|| game.texture_dds(file, *i as u32))?, "dds"),
                _ => (png(&source.read(*i, layer, 0)?)?, "png"),
            };
            Ok(std::fs::write(folder.join(format!("{name}{end}.{ext}")), bytes)?)
        };
        for layer in 0..if is_png { t.layers } else { 1 } {
            if let Err(why) = save(layer) {
                failed.push(format!("{name}: {why:#}"));
            }
        }
        progress.add_done();
    }
    Ok(failed)
}

impl Render for TextureView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (area, view) = (self.area.clone(), cx.entity());
        let measure = canvas(
            move |bounds, window, cx| {
                if area.replace(bounds.size) != bounds.size {
                    // the size is only known after the first drawing
                    window.defer(cx, move |_, cx| view.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let t = self.list.get(self.at).cloned();
        column()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| match e.keystroke.key.as_str() {
                "left" if !this.is_grid => this.step(-1, window, cx),
                "right" if !this.is_grid => this.step(1, window, cx),
                _ => {}
            }))
            .when(self.list.len() > 1, |d| d.child(self.many(cx)))
            .children(t.filter(|_| !self.is_grid).map(|t| self.tools(&t, cx)))
            .child(div().relative().flex_1().min_h_0().w_full().overflow_hidden().child(measure).child(if self.is_grid { self.grid(cx) } else { self.stage(cx) }))
            .when(!self.is_grid && self.pixels.as_ref().is_some_and(|p| p.is_hdr), |d| d.child(foot().child("HDR texture, shown tone mapped. The DDS keeps the full range.")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has one of its own
    use core::prelude::v1::test;

    #[test]
    fn channels_can_be_left_out() {
        let bgra = [1, 2, 3, 4];
        assert_eq!(with_channels(&bgra, [true, false, true, true]), [1, 0, 3, 4]);
        assert_eq!(with_channels(&bgra, [true, true, true, false]), [1, 2, 3, 255]);
        assert_eq!(with_channels(&bgra, [true, false, false, false]), [3, 3, 3, 255]);
        assert_eq!(with_channels(&bgra, [false, false, false, true]), [4, 4, 4, 255]);
    }

    #[test]
    fn a_small_picture_keeps_its_shape() {
        let p = Pixels { width: 400, height: 100, data: Arc::new(vec![7; 160_000]), is_hdr: false };
        assert_eq!(small(&p).unwrap().size(0), size(DevicePixels(96), DevicePixels(24)));
        assert_eq!(ui::read_image(&png(&p).unwrap()).unwrap().2, p.data.to_vec());
    }
}
