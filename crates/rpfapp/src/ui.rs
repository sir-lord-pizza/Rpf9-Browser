//! The pieces that every screen uses. They have the sizes and colors of the website, see `src/app.css`.
use gpui::{prelude::*, *};
use gpui_component::notification::Notification;
use gpui_component::scroll::ScrollbarMode;
use gpui_component::theme::{Theme, ThemeMode};
use image::{Frame, RgbaImage};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

pub const MONO: &str = if cfg!(windows) { "Cascadia Mono" } else if cfg!(target_os = "macos") { "Menlo" } else { "DejaVu Sans Mono" };
/// The key for shortcuts.
pub const CTRL: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
pub const FILE_MANAGER: &str = if cfg!(windows) {
    "Open in Explorer"
} else if cfg!(target_os = "macos") {
    "Open in Finder"
} else {
    "Open in the file manager"
};
/// Long enough to read a message and click its button.
const SAVED_TIME: Duration = Duration::from_secs(12);
const SANS: &str = if cfg!(windows) { "Segoe UI" } else { ".SystemUIFont" };

pub const BG: u32 = 0x0d0b12;
pub const BG_1: u32 = 0x13111a;
pub const BG_2: u32 = 0x1a1723;
pub const BG_3: u32 = 0x221e2d;
pub const BG_4: u32 = 0x2c2739;
pub const LINE: u32 = 0x2a2536;
pub const LINE_2: u32 = 0x3a3349;
pub const FG: u32 = 0xece8f4;
pub const FG_1: u32 = 0xc4bdd3;
pub const FG_2: u32 = 0x8e86a0;
pub const FG_3: u32 = 0x645d75;
pub const ACCENT: u32 = 0xff5fa2;
pub const ACCENT_2: u32 = 0xff8cbd;
pub const TEAL: u32 = 0x4ee6cf;
pub const AMBER: u32 = 0xffc069;
pub const RED: u32 = 0xff6b6b;
pub const GREEN: u32 = 0x6be3a1;
pub const FOLDER: u32 = 0xb9a7e8;
pub const HOVER: u32 = 0xffffff0a;
pub const SELECTED: u32 = 0xff5fa229;

/// A color with some of what is behind it, from 0 to 1.
pub fn faint(color: u32, alpha: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(alpha)
}

static ICONS: LazyLock<HashMap<String, String>> = LazyLock::new(|| serde_json::from_str(include_str!("../../../shared/icons.json")).expect("our own list reads"));

/// Our own icons, which are the ones of the website, and those of the component library.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let Some(name) = path.strip_prefix("r9/").and_then(|p| p.strip_suffix(".svg")) else { return gpui_kit_assets::AllAssets.load(path) };
        let Some(line) = ICONS.get(name) else { return Ok(None) };
        let look = if name == "github" { "fill=\"black\"" } else { "fill=\"none\" stroke=\"black\" stroke-width=\"1.7\" stroke-linecap=\"round\" stroke-linejoin=\"round\"" };
        Ok(Some(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" {look}><path d=\"{line}\"/></svg>").into_bytes().into()))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit_assets::AllAssets.list(path)
    }
}

/// An icon in the color of the text around it, unless it gets its own.
pub fn icon(name: &str, size: f32) -> Svg {
    svg().path(format!("r9/{name}.svg")).flex_none().size(px(size)).text_color(rgb(FG_2))
}

pub fn spinner(size: f32) -> impl IntoElement {
    icon("spinner", size).with_animation("spin", Animation::new(Duration::from_millis(800)).repeat(), |s, at| s.with_transformation(Transformation::rotate(percentage(at))))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Normal,
    Primary,
    Ghost,
}

/// A button as the website has them.
#[derive(IntoElement)]
pub struct Btn {
    id: ElementId,
    look: Look,
    icon: Option<&'static str>,
    /// How far the icon is turned, from 0 to 1.
    turn: f32,
    label: SharedString,
    is_small: bool,
    is_off: bool,
    is_busy: bool,
    tip: Option<SharedString>,
    click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

pub fn btn(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Btn {
    Btn { id: id.into(), look: Look::Normal, icon: None, turn: 0., label: label.into(), is_small: false, is_off: false, is_busy: false, tip: None, click: None }
}

impl Btn {
    pub fn look(mut self, look: Look) -> Btn {
        self.look = look;
        self
    }
    pub fn primary(self) -> Btn {
        self.look(Look::Primary)
    }
    pub fn ghost(self) -> Btn {
        self.look(Look::Ghost)
    }
    pub fn icon(mut self, name: &'static str) -> Btn {
        self.icon = Some(name);
        self
    }
    pub fn turned(mut self, turn: f32) -> Btn {
        self.turn = turn;
        self
    }
    pub fn small(mut self) -> Btn {
        self.is_small = true;
        self
    }
    pub fn off(mut self, is_off: bool) -> Btn {
        self.is_off = is_off;
        self
    }
    pub fn busy(mut self, is_busy: bool) -> Btn {
        self.is_busy = is_busy;
        self
    }
    pub fn tip(mut self, text: impl Into<SharedString>) -> Btn {
        self.tip = Some(text.into());
        self
    }
    /// Only the icon, for a window with little room. The text shows when the mouse is on it.
    pub fn short(mut self, is_short: bool) -> Btn {
        if is_short {
            let label = std::mem::take(&mut self.label);
            self.tip = self.tip.or(Some(label));
        }
        self
    }
    pub fn on_click(mut self, work: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Btn {
        self.click = Some(Box::new(work));
        self
    }
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |window, cx| gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

impl RenderOnce for Btn {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (height, pad, text) = if self.is_small { (26., 9., 12.) } else { (30., 12., 13.) };
        let (back, edge, color, over): (Hsla, Hsla, u32, Hsla) = match self.look {
            Look::Normal => (rgb(BG_3).into(), rgb(LINE_2).into(), FG, rgb(BG_4).into()),
            Look::Primary => (rgb(ACCENT).into(), rgb(ACCENT).into(), 0x1a0b13, rgb(ACCENT_2).into()),
            Look::Ghost => (transparent_black(), transparent_black(), FG_1, rgba(HOVER).into()),
        };
        let size = if self.is_small { 13. } else { 15. };
        let is_bare = self.label.is_empty();
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .h(px(height))
            .map(|d| if is_bare { d.w(px(height)) } else { d.px(px(pad)) })
            .rounded(px(5.))
            .border_1()
            .border_color(edge)
            .bg(back)
            .text_color(rgb(color))
            .text_size(px(text))
            .font_weight(if self.look == Look::Primary { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
            .whitespace_nowrap()
            .when(self.is_busy, |d| d.child(spinner(size)))
            .children(self.icon.filter(|_| !self.is_busy).map(|i| icon(i, size).text_color(rgb(color)).with_transformation(Transformation::rotate(percentage(self.turn)))))
            .when(!is_bare, |d| d.child(self.label))
            .when(self.is_off, |d| d.opacity(0.45))
            .when(!self.is_off, |d| d.cursor_pointer().hover(move |d| d.bg(over)))
            .when_some(self.tip, |d, t| d.tooltip(tip(t)))
            .when_some(self.click.filter(|_| !self.is_off), |d, click| d.on_click(click))
    }
}

pub fn badge(text: impl Into<SharedString>, color: u32) -> Div {
    let back = if color == FG_2 { rgb(BG_3).into() } else { faint(color, 0.12) };
    div().flex().flex_none().items_center().h(px(18.)).px(px(6.)).rounded(px(4.)).bg(back).text_color(rgb(color)).text_size(px(10.5)).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(text.into())
}

/// Two or more choices next to each other, of which one is on.
pub fn modes() -> Div {
    div().flex().flex_none().p(px(2.)).rounded(px(7.)).border_1().border_color(rgb(LINE)).bg(rgb(BG_2))
}

pub fn mode(id: impl Into<ElementId>, label: &'static str, is_on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(12.))
        .h(px(26.))
        .rounded(px(5.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(if is_on { FG } else { FG_2 }))
        .when(is_on, |d| d.bg(rgb(BG_4)))
        .cursor_pointer()
        .child(label)
}

/// A small switch between the parts of a file.
pub fn pill(id: impl Into<ElementId>, label: impl Into<SharedString>, is_on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(9.))
        .py(px(3.))
        .rounded(px(6.))
        .border_1()
        .text_size(px(12.))
        .cursor_pointer()
        .map(|d| if is_on { d.border_color(faint(ACCENT, 0.35)).bg(faint(ACCENT, 0.12)).text_color(rgb(FG)) } else { d.border_color(rgb(LINE)).bg(rgb(BG_2)).text_color(rgb(FG_1)) })
        .child(label.into())
}

/// A small round link to something else.
pub fn chip(id: impl Into<ElementId>, name: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    row().id(id).flex_none().max_w(px(320.)).gap(px(5.)).px(px(8.)).h(px(21.)).rounded(px(10.)).border_1().border_color(rgb(LINE_2)).bg(rgb(BG_2)).text_color(rgb(FG_1)).text_size(px(11.5)).cursor_pointer().hover(|d| d.border_color(faint(ACCENT, 0.35))).child(icon(name, 11.)).child(div().min_w_0().truncate().child(label.into()))
}

/// The square of a check box. `None` is for a part of a list.
pub fn tick(is_on: Option<bool>) -> Div {
    let fill = is_on != Some(false);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(13.))
        .rounded(px(2.5))
        .border_1()
        .border_color(rgb(if fill { ACCENT } else { 0x858585 }))
        .bg(rgb(if fill { ACCENT } else { 0x3b3b3b }))
        .when(is_on == Some(true), |d| d.child(icon("check", 11.).text_color(rgb(0x1a0b13))))
        .when(is_on.is_none(), |d| d.child(div().w(px(7.)).h(px(2.)).bg(rgb(0x1a0b13))))
}

pub fn check(id: impl Into<ElementId>, label: impl IntoElement, is_on: bool) -> Stateful<Div> {
    div().id(id).flex().items_center().gap(px(7.)).cursor_pointer().text_color(rgb(FG_1)).child(tick(Some(is_on))).child(label)
}

/// One of a few choices under each other.
pub fn radio(id: impl Into<ElementId>, label: impl IntoElement, is_on: bool) -> Stateful<Div> {
    let dot = div().flex().flex_none().items_center().justify_center().size(px(13.)).rounded_full().border_1().border_color(rgb(if is_on { ACCENT } else { 0x858585 })).when(is_on, |d| d.child(div().size(px(7.)).rounded_full().bg(rgb(ACCENT))));
    div().id(id).flex().items_center().gap(px(7.)).cursor_pointer().text_color(rgb(FG_1)).child(dot).child(label)
}

/// The row with buttons above a viewer.
pub fn bar() -> Div {
    div().flex().flex_none().flex_wrap().w_full().items_center().gap_x(px(8.)).gap_y(px(6.)).px(px(10.)).py(px(6.)).min_h(px(39.)).border_b_1().border_color(rgb(LINE)).text_size(px(12.))
}

pub fn row() -> Div {
    div().flex().items_center()
}

pub fn column() -> Div {
    div().flex().flex_col()
}

pub fn muted(text: impl Into<SharedString>) -> Div {
    div().text_color(rgb(FG_2)).child(text.into())
}

/// A key of the keyboard.
pub fn key(text: &'static str) -> Div {
    div().px(px(5.)).rounded(px(4.)).border_1().border_color(rgb(LINE_2)).bg(rgb(BG_2)).text_color(rgb(FG_1)).font_family(MONO).text_size(px(11.)).child(text)
}

pub fn grow() -> Div {
    div().flex_1()
}

/// A line under each other part of a pane, with the number of items or bytes.
pub fn foot() -> Div {
    row().flex_none().w_full().h(px(26.)).px(px(14.)).gap(px(12.)).border_t_1().border_color(rgb(LINE)).text_size(px(11.5)).text_color(rgb(FG_2))
}

/// A text in the middle of an empty pane.
pub fn message(text: impl Into<SharedString>) -> Div {
    column().size_full().items_center().justify_center().gap(px(10.)).p(px(30.)).text_center().text_color(rgb(FG_2)).child(div().max_w(px(380.)).child(text.into()))
}

pub fn waiting(text: impl Into<SharedString>) -> Div {
    row().size_full().justify_center().gap(px(10.)).text_color(rgb(FG_2)).child(spinner(20.)).child(text.into())
}

/// The squares behind something that you can look through.
pub fn checkers(size: f32, dark: u32, light: u32) -> Div {
    div().absolute().size_full().bg(rgb(dark)).child(div().absolute().size_full().bg(checkerboard(rgb(light), size)))
}

/// A button that opens a list to choose from.
pub fn choose(id: &'static str, now: impl Into<SharedString>, labels: Vec<String>, at: Option<usize>, pick: impl Fn(usize, &mut Window, &mut App) + 'static) -> AnyElement {
    use gpui_component::menu::{DropdownMenu, PopupMenuItem};
    use gpui_component::{Sizable, button::Button};
    let pick = std::rc::Rc::new(pick);
    Button::new(id).small().outline().label(now).dropdown_caret(true).dropdown_menu(move |menu, _, _| {
        labels.iter().enumerate().fold(menu.scrollable(true).max_h(px(320.)), |menu, (i, label)| {
            let pick = pick.clone();
            menu.item(PopupMenuItem::new(label.clone()).checked(Some(i) == at).on_click(move |_, window, cx| pick(i, window, cx)))
        })
    })
    .into_any_element()
}

/// A picture for GPUI from BGRA pixels.
pub fn picture(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    Some(Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::from_raw(width, height, bgra)?)])))
}

/// Turns RGBA into the BGRA of GPUI, and the other way around.
pub fn swap(mut pixels: Vec<u8>) -> Vec<u8> {
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    pixels
}

pub fn read_image(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = image::load_from_memory(bytes).ok()?.into_rgba8();
    Some((image.width(), image.height(), swap(image.into_raw())))
}

pub fn bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let (mut v, mut unit) = (bytes as f64 / 1024.0, "KB");
    for next in ["MB", "GB", "TB"] {
        if v < 1024.0 {
            break;
        }
        (v, unit) = (v / 1024.0, next);
    }
    match v {
        _ if v < 10.0 => format!("{v:.2} {unit}"),
        _ if v < 100.0 => format!("{v:.1} {unit}"),
        _ => format!("{v:.0} {unit}"),
    }
}

/// A number with a comma for each thousand.
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let first = digits.len() % 3;
    let parts = (first > 0).then(|| &digits[..first]).into_iter().chain((first..digits.len()).step_by(3).map(|i| &digits[i..i + 3]));
    parts.collect::<Vec<_>>().join(",")
}

pub fn time(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn duration(d: Duration) -> String {
    match d.as_secs() {
        0 => format!("{} ms", d.as_millis()),
        1..60 => format!("{:.1} s", d.as_secs_f64()),
        s => format!("{} min {} s", s / 60, s % 60),
    }
}

/// Where a save window starts.
pub fn downloads() -> std::path::PathBuf {
    dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default()
}

/// A name without the signs that a file can not have.
pub fn file_name(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect()
}

/// Adds a button to a message that shows what was saved: the files in a folder, or one file in its folder.
pub fn with_place(note: Notification, path: std::path::PathBuf) -> Notification {
    use gpui_component::{Sizable, button::Button};
    let button = move |_: &mut Notification, _: &mut Window, cx: &mut Context<Notification>| {
        let path = path.clone();
        Button::new("show-saved").small().outline().label(FILE_MANAGER).on_click(cx.listener(move |note, _, window, cx| {
            if path.is_dir() { cx.open_with_system(&path) } else { cx.reveal_path(&path) }
            note.dismiss(window, cx);
        }))
    };
    note.action(button).timeout(Some(SAVED_TIME))
}

/// Asks where to save something, and writes it there on another thread. Says how it went at the bottom of the window.
pub fn save_as(name: &str, work: impl FnOnce() -> anyhow::Result<Vec<u8>> + Send + 'static, window: &mut Window, cx: &mut App) {
    save_to(name, |_, _| {}, move |to| Ok(std::fs::write(to, work()?)?), |_| {}, window, cx);
}

/// The same for work that writes the file itself. `start` runs when a place is chosen, and `end` when the work is over.
pub fn save_to(name: &str, start: impl FnOnce(&mut Window, &mut App) + 'static, work: impl FnOnce(&std::path::Path) -> anyhow::Result<()> + Send + 'static, end: impl FnOnce(&mut App) + 'static, window: &mut Window, cx: &mut App) {
    use gpui_component::WindowExt;
    let name = file_name(name);
    let asked = cx.prompt_for_new_path(&downloads(), Some(&name));
    window
        .spawn(cx, async move |cx| {
            let to = match asked.await {
                Ok(Ok(Some(to))) => to,
                Ok(Err(why)) => {
                    let _ = cx.update(|window, cx| window.push_notification(Notification::error(format!("The window to save a file did not open: {why:#}")), cx));
                    return;
                }
                _ => return,
            };
            let _ = cx.update(|window, cx| start(window, cx));
            let place = to.clone();
            // someone can have typed another name
            let name = to.file_name().map_or(name, |n| n.to_string_lossy().into_owned());
            let result = cx.background_executor().spawn(async move { rpfgame::whole(&to, |part| rpfgame::guard(|| work(part))) }).await;
            let _ = cx.update(|window, cx| {
                end(cx);
                let note = match result {
                    Err(why) if why.to_string() == "stopped" => return,
                    Ok(()) => with_place(Notification::success(format!("Saved {name}.")), place),
                    Err(why) => Notification::error(format!("{name} could not be saved: {why:#}")),
                };
                window.push_notification(note, cx)
            });
        })
        .detach();
}

pub fn use_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        let c = |v: u32| Hsla::from(rgb(v));
        theme.font_family = SANS.into();
        theme.mono_font_family = MONO.into();
        let t = &mut theme.colors;
        (t.background, t.foreground) = (c(BG), c(FG));
        (t.border, t.input) = (c(LINE), c(LINE_2));
        (t.muted, t.muted_foreground) = (c(BG_3), c(FG_2));
        (t.primary, t.primary_hover, t.primary_active, t.primary_foreground) = (c(ACCENT), c(ACCENT_2), c(0xe04f8d), c(0x1a0b13));
        (t.button_primary, t.button_primary_hover, t.button_primary_active, t.button_primary_foreground) = (c(ACCENT), c(ACCENT_2), c(0xe04f8d), c(0x1a0b13));
        (t.secondary, t.secondary_hover, t.secondary_active) = (c(BG_3), c(BG_4), c(LINE_2));
        (t.title_bar, t.title_bar_border, t.sidebar) = (c(BG_1), c(LINE), c(BG_1));
        (t.popover, t.popover_foreground) = (c(BG_2), c(FG));
        (t.list_hover, t.list_active) = (rgba(HOVER).into(), rgba(SELECTED).into());
        (t.ring, t.progress_bar, t.slider_bar) = (c(ACCENT), c(ACCENT), c(ACCENT));
        (t.scrollbar_thumb, t.scrollbar_thumb_hover) = (c(BG_4), c(LINE_2));
        t.selection = faint(ACCENT, 0.28);
        let mut look = (*theme.highlight_theme).clone();
        (look.style.editor_background, look.style.editor_gutter_background, look.style.editor_foreground) = (Some(c(BG_1)), Some(c(BG_1)), Some(c(FG)));
        (look.style.editor_active_line, look.style.editor_line_number, look.style.editor_active_line_number) = (Some(rgba(0xffffff08).into()), Some(c(FG_3)), Some(c(FG_1)));
        theme.highlight_theme = Arc::new(look);
    });
    Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has one of its own
    use core::prelude::v1::test;

    #[test]
    fn every_icon_of_the_website_loads() {
        assert!(ICONS.len() > 30);
        for name in ICONS.keys() {
            assert!(Assets.load(&format!("r9/{name}.svg")).unwrap().is_some());
        }
        assert!(Assets.load("r9/nothing.svg").unwrap().is_none());
    }

    #[test]
    fn a_name_for_a_file_has_no_strange_signs() {
        assert_eq!(file_name("a/b:c?.dds"), "b_c_.dds");
    }

    #[test]
    fn numbers_are_easy_to_read() {
        assert_eq!([count(7), count(1234), count(1_234_567)], ["7", "1,234", "1,234,567"]);
        assert_eq!([bytes(5), bytes(2048), bytes(20 << 10), bytes(3 << 30)], ["5 B", "2.00 KB", "20.0 KB", "3.00 GB"]);
        assert_eq!(time(125.9), "2:05");
        assert_eq!(swap(vec![1, 2, 3, 4]), [3, 2, 1, 4]);
    }
}
