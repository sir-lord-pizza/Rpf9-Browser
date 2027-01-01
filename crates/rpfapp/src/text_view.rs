use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::input::{Editor, EditorState, Search};
use gpui_component::scroll::ScrollableElement;
use std::sync::Arc;

/// Longer texts get a simple list of lines, because an editor needs a lot of memory for them.
const MOST_IN_EDITOR: usize = 6 << 20;
const LONGEST_LINE: usize = 2000;

enum Body {
    Editor(Entity<EditorState>),
    Lines(Arc<str>, Arc<Vec<u32>>),
}

/// A text that can be read, searched and copied.
pub struct TextView {
    body: Body,
    text: Arc<str>,
    /// The name of the file that it can be saved as.
    name: String,
    facts: SharedString,
    is_wrapped: bool,
    scroll: UniformListScrollHandle,
}

pub fn language(lang: &str, ext: &str) -> &'static str {
    match (lang, ext) {
        ("csharp", _) | (_, "cs") => "csharp",
        ("json", _) | (_, "json") => "json",
        ("xml", _) | (_, "xml" | "meta" | "html" | "htm") => "html",
        _ => "text",
    }
}

fn starts(text: &str) -> Vec<u32> {
    std::iter::once(0).chain(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i as u32 + 1)).collect()
}

impl TextView {
    pub fn new(text: Arc<str>, language: &'static str, name: String, window: &mut Window, cx: &mut Context<Self>) -> TextView {
        let lines = starts(&text);
        let facts = format!("{} lines, {}", ui::count(lines.len()), ui::bytes(text.len() as u64)).into();
        let body = if text.len() <= MOST_IN_EDITOR {
            let value = SharedString::from(text.clone());
            Body::Editor(cx.new(|cx| {
                let mut state = EditorState::new(window, cx).language(language).soft_wrap(false);
                state.set_value(value, window, cx);
                state
            }))
        } else {
            Body::Lines(text.clone(), Arc::new(lines))
        };
        TextView { body, text, name, facts, is_wrapped: false, scroll: UniformListScrollHandle::new() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn go_to(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Body::Lines(..) = &self.body {
            self.scroll.scroll_to_item(line.saturating_sub(1), ScrollStrategy::Center);
        }
        if let Body::Editor(state) = &self.body {
            let to = gpui_component::input::Position { line: line.saturating_sub(1) as u32, character: 0 };
            state.update(cx, |s, cx| s.set_cursor_position(to, window, cx));
        }
    }
}

impl Render for TextView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.body {
            Body::Editor(state) => Editor::new(state).readonly(true).bordered(false).appearance(false).h(relative(1.)).font_family(ui::MONO).text_size(px(12.5)).into_any_element(),
            Body::Lines(text, lines) => {
                let (text, lines) = (text.clone(), lines.clone());
                uniform_list("lines", lines.len(), move |range, _, _| {
                    range
                        .map(|i| {
                            let end = lines.get(i + 1).map_or(text.len(), |e| *e as usize);
                            let line = text[lines[i] as usize..end].trim_end();
                            let cut = (0..=line.len().min(LONGEST_LINE)).rev().find(|c| line.is_char_boundary(*c)).unwrap_or(0);
                            div()
                                .flex()
                                .h(px(19.))
                                .whitespace_nowrap()
                                .child(div().flex_none().w(px(80.)).pr_4().text_right().text_color(rgb(FG_3)).child((i + 1).to_string()))
                                .child(SharedString::from(line[..cut].replace('\t', "    ")))
                        })
                        .collect::<Vec<_>>()
                })
                .size_full()
                .track_scroll(&self.scroll)
                .font_family(ui::MONO)
                .text_size(px(12.5))
                .into_any_element()
            }
        };
        let is_editor = matches!(self.body, Body::Editor(_));
        let (name, text, all) = (self.name.clone(), self.text.clone(), self.text.clone());
        let ext = name.rsplit_once('.').map_or("txt", |x| x.1).to_owned();
        column()
            .size_full()
            .child(
                bar()
                    .child(muted(self.facts.clone()))
                    .child(grow())
                    .when(is_editor, |d| {
                        d.child(btn("find", "Find").icon("search").small().ghost().tip("Ctrl+F").on_click(cx.listener(|this, _, window, cx| {
                            if let Body::Editor(state) = &this.body {
                                state.focus_handle(cx).focus(window, cx);
                                window.dispatch_action(Box::new(Search), cx);
                            }
                        })))
                        .child(btn("wrap", if self.is_wrapped { "Do not wrap" } else { "Wrap lines" }).small().ghost().on_click(cx.listener(|this, _, window, cx| {
                            this.is_wrapped = !this.is_wrapped;
                            if let Body::Editor(state) = &this.body {
                                state.update(cx, |s, cx| s.set_soft_wrap(this.is_wrapped, window, cx));
                            }
                            cx.notify();
                        })))
                    })
                    .child(btn("copy", "").icon("copy").small().ghost().tip("Copy everything").on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(all.to_string()))))
                    .child(btn("save-text", format!("Save as .{ext}")).icon("download").small().on_click(move |_, window, cx| {
                        let text = text.clone();
                        ui::save_as(&name, move || Ok(text.as_bytes().to_vec()), window, cx);
                    })),
            )
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}

/// The bytes of a file as numbers.
pub struct HexView {
    data: Arc<Vec<u8>>,
    scroll: UniformListScrollHandle,
}

const ROW: usize = 16;

fn hex_line(at: usize, row: &[u8]) -> String {
    let mut out = format!("{at:08X}  ");
    for i in 0..ROW {
        out += &row.get(i).map_or("   ".to_owned(), |b| format!("{b:02X} "));
        if i == 7 {
            out.push(' ');
        }
    }
    out.push(' ');
    out.extend(row.iter().map(|b| if (0x20..0x7F).contains(b) { *b as char } else { '.' }));
    out
}

impl HexView {
    pub fn new(data: Arc<Vec<u8>>) -> HexView {
        HexView { data, scroll: UniformListScrollHandle::new() }
    }
}

impl Render for HexView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let data = self.data.clone();
        let lines = move |range: std::ops::Range<usize>, _: &mut Window, _: &mut App| range.map(|i| div().h(px(19.)).px(px(12.)).whitespace_nowrap().child(hex_line(i * ROW, &data[i * ROW..(i * ROW + ROW).min(data.len())]))).collect::<Vec<_>>();
        div().relative().size_full().pt(px(6.)).child(uniform_list("hex", self.data.len().div_ceil(ROW), lines).track_scroll(&self.scroll).size_full().font_family(ui::MONO).text_size(px(12.5))).vertical_scrollbar(&self.scroll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has one of its own
    use core::prelude::v1::test;

    #[test]
    fn a_short_row_of_bytes_keeps_its_place() {
        assert_eq!(hex_line(0x10, b"AB\0"), format!("00000010  41 42 00 {}  AB.", " ".repeat(13 * 3)));
        assert_eq!(starts("a\nb\n"), [0, 2, 4]);
    }
}
