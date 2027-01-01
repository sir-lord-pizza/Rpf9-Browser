//! Small pieces that every screen uses.
use gpui::{App, Div, Hsla, ParentElement, RenderImage, Styled, div, px, rgb, rgba};
use gpui_component::theme::{ActiveTheme, Theme, ThemeMode};
use gpui_component::{h_flex, v_flex};
use image::{Frame, RgbaImage};
use std::sync::Arc;

pub const MONO: &str = if cfg!(windows) { "Cascadia Mono" } else if cfg!(target_os = "macos") { "Menlo" } else { "DejaVu Sans Mono" };

/// A picture for GPUI from BGRA pixels.
pub fn picture(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    Some(Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::from_raw(width, height, bgra)?)])))
}

/// Turns RGBA into the BGRA of GPUI, and the other way around.
pub fn swap(mut pixels: Vec<u8>) -> Vec<u8> {
    pixels.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    pixels
}

pub fn read_image(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = image::load_from_memory(bytes).ok()?.into_rgba8();
    Some((image.width(), image.height(), swap(image.into_raw())))
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", bytes as f64 / 1_073_741_824.0),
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

pub fn use_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        let c = |v: u32| Hsla::from(rgb(v));
        let t = &mut theme.colors;
        (t.background, t.foreground) = (c(0x13111a), c(0xece8f4));
        (t.border, t.input) = (c(0x2a2536), c(0x3a3349));
        (t.muted, t.muted_foreground) = (c(0x221e2d), c(0x8e86a0));
        (t.primary, t.primary_hover, t.primary_active, t.primary_foreground) = (c(0xff5fa2), c(0xff8cbd), c(0xe04f8d), c(0x1a0d14));
        (t.button_primary, t.button_primary_hover, t.button_primary_active, t.button_primary_foreground) = (c(0xff5fa2), c(0xff8cbd), c(0xe04f8d), c(0x1a0d14));
        (t.secondary, t.secondary_hover, t.secondary_active) = (c(0x221e2d), c(0x2c2739), c(0x3a3349));
        (t.table, t.table_head, t.table_row_border) = (c(0x0d0b12), c(0x13111a), c(0x1a1723));
        (t.title_bar, t.status_bar, t.sidebar) = (c(0x1a1723), c(0x1a1723), c(0x13111a));
        (t.popover, t.tab_bar) = (c(0x1a1723), c(0x13111a));
        (t.table_hover, t.list_hover) = (rgba(0xffffff0a).into(), rgba(0xffffff0a).into());
        (t.table_active, t.list_active) = (rgba(0xff5fa229).into(), rgba(0xff5fa229).into());
        (t.ring, t.progress_bar, t.slider_bar) = (c(0xff5fa2), c(0xff5fa2), c(0xff5fa2));
    });
}

/// A text in the middle of an empty pane.
pub fn message(text: impl Into<gpui::SharedString>, cx: &App) -> Div {
    v_flex().size_full().items_center().justify_center().p_6().text_color(cx.theme().muted_foreground).child(div().max_w(px(460.)).text_center().child(text.into()))
}

/// The row with buttons above a viewer.
pub fn bar(cx: &App) -> Div {
    h_flex().w_full().flex_none().h(px(36.)).px_2().gap_2().border_b_1().border_color(cx.theme().border).text_sm()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_easy_to_read() {
        assert_eq!([count(7), count(1234), count(1_234_567)], ["7", "1,234", "1,234,567"]);
        assert_eq!([size(5), size(2048), size(3 << 30)], ["5 B", "2.0 KB", "3.00 GB"]);
        assert_eq!(time(125.9), "2:05");
        assert_eq!(swap(vec![1, 2, 3, 4]), [3, 2, 1, 4]);
    }
}
