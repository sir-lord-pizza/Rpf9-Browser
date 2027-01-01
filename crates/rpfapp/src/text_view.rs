use crate::ui;
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Editor, EditorState, Search};
use gpui_component::theme::ActiveTheme;
use gpui_component::{Sizable, v_flex};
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
    facts: SharedString,
    is_wrapped: bool,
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
    pub fn new(text: Arc<str>, language: &'static str, window: &mut Window, cx: &mut Context<Self>) -> TextView {
        let lines = starts(&text);
        let facts = format!("{} lines, {}", ui::count(lines.len()), ui::size(text.len() as u64)).into();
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
        TextView { body, text, facts, is_wrapped: false }
    }

    pub fn go_to(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Body::Editor(state) = &self.body {
            let to = gpui_component::input::Position { line: line.saturating_sub(1) as u32, character: 0 };
            state.update(cx, |s, cx| s.set_cursor_position(to, window, cx));
        }
    }
}

impl Render for TextView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.body {
            Body::Editor(state) => Editor::new(state).readonly(true).bordered(false).appearance(false).h(relative(1.)).font_family(ui::MONO).text_sm().into_any_element(),
            Body::Lines(text, lines) => {
                let (text, lines) = (text.clone(), lines.clone());
                let color = cx.theme().muted_foreground;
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
                                .child(div().flex_none().w(px(80.)).pr_4().text_right().text_color(color).child((i + 1).to_string()))
                                .child(SharedString::from(line[..cut].replace('\t', "    ")))
                        })
                        .collect::<Vec<_>>()
                })
                .size_full()
                .font_family(ui::MONO)
                .text_sm()
                .into_any_element()
            }
        };
        let is_editor = matches!(self.body, Body::Editor(_));
        v_flex()
            .size_full()
            .child(
                ui::bar(cx)
                    .child(Button::new("copy").small().ghost().label("Copy all").on_click(cx.listener(|this, _, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(this.text.to_string())))))
                    .when(is_editor, |d| {
                        d.child(Button::new("find").small().ghost().label("Find").tooltip("Ctrl+F").on_click(cx.listener(|this, _, window, cx| {
                            if let Body::Editor(state) = &this.body {
                                state.focus_handle(cx).focus(window, cx);
                                window.dispatch_action(Box::new(Search), cx);
                            }
                        })))
                        .child(Button::new("wrap").small().ghost().label(if self.is_wrapped { "Do not wrap" } else { "Wrap lines" }).on_click(cx.listener(|this, _, window, cx| {
                            this.is_wrapped = !this.is_wrapped;
                            if let Body::Editor(state) = &this.body {
                                state.update(cx, |s, cx| s.set_soft_wrap(this.is_wrapped, window, cx));
                            }
                            cx.notify();
                        })))
                    })
                    .child(div().flex_1())
                    .child(div().text_color(cx.theme().muted_foreground).child(self.facts.clone())),
            )
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}

/// The bytes of a file as numbers.
pub struct HexView(pub Arc<Vec<u8>>);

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

impl Render for HexView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = self.0.clone();
        v_flex().size_full().child(ui::bar(cx).text_color(cx.theme().muted_foreground).child(ui::size(data.len() as u64))).child(
            uniform_list("hex", data.len().div_ceil(ROW), move |range, _, _| range.map(|i| div().h(px(19.)).px_3().whitespace_nowrap().child(hex_line(i * ROW, &data[i * ROW..(i * ROW + ROW).min(data.len())]))).collect::<Vec<_>>()).flex_1().min_h_0().font_family(ui::MONO).text_sm(),
        )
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
