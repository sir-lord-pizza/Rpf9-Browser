use crate::colors::{Colored, Painter};
use crate::settings::Settings;
use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::input::{Editor, EditorState, Position};
use gpui_component::scroll::ScrollableElement;
use std::rc::Rc;
use std::sync::Arc;

/// A smaller step than this is reading on, and not going to another place.
const FAR: u32 = 10;
/// The editor keeps room for 3 digits.
const EDITOR_DIGITS: usize = 3;
/// Most files have fewer lines, so their text starts at the same place.
const DIGITS: usize = 5;
const SIZE: Pixels = px(12.5);

/// How many digits are missing before the line numbers of a text.
fn missing_digits(lines: usize) -> usize {
    DIGITS.saturating_sub((lines.max(1).ilog10() as usize + 1).max(EDITOR_DIGITS))
}

/// A text that can be read, searched and copied.
pub struct TextView {
    editor: Entity<EditorState>,
    text: Arc<Colored>,
    /// The name of the file that it can be saved as.
    name: String,
    is_wrapped: bool,
    /// Where the cursor was, for the buttons to go back and forward.
    places: Vec<Position>,
    place: usize,
    _moves: Subscription,
}

impl TextView {
    pub fn new(text: Arc<Colored>, name: String, window: &mut Window, cx: &mut Context<Self>) -> TextView {
        let is_wrapped = Settings::load().wraps;
        let (value, painter) = (SharedString::from(text.text.clone()), text.clone());
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx).language(text.lang.name()).soft_wrap(is_wrapped);
            state.set_highlighter_factory(Rc::new(move |_| Some(Box::new(Painter(painter.clone())))), cx);
            state.set_value(value, window, cx);
            state
        });
        let moves = cx.observe(&editor, |this: &mut Self, editor, cx| this.note(editor.read(cx).cursor_position(), cx));
        TextView { editor, text, name, is_wrapped, places: vec![Position::default()], place: 0, _moves: moves }
    }

    pub fn text(&self) -> &str {
        &self.text.text
    }

    /// How much of what this is, like "92.4 KB of XML".
    pub fn facts(&self) -> String {
        format!("{} of {}", ui::bytes(self.text.text.len() as u64), self.text.lang.name())
    }

    pub fn save_button(&self) -> Btn {
        let (text, name) = (self.text.clone(), self.name.clone());
        let ext = name.rsplit_once('.').map_or("txt", |x| x.1).to_owned();
        btn("save-text", format!("Save as .{ext}")).icon("download").small().on_click(move |_, window, cx| {
            let text = text.clone();
            ui::save_as(&name, move || Ok(text.text.as_bytes().to_vec()), window, cx);
        })
    }

    fn note(&mut self, now: Position, cx: &mut Context<Self>) {
        let was = self.places[self.place];
        if was == now {
            return;
        }
        if was.line.abs_diff(now.line) < FAR {
            self.places[self.place] = now;
            return;
        }
        self.places.truncate(self.place + 1);
        self.places.push(now);
        self.place += 1;
        cx.notify();
    }

    fn travel(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(to) = self.place.checked_add_signed(by).filter(|p| *p < self.places.len()) else { return };
        self.place = to;
        let place = self.places[to];
        self.editor.update(cx, |e, cx| {
            e.set_cursor_position(place, window, cx);
            e.focus(window, cx);
        });
        cx.notify();
    }

    pub fn go_to(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let to = Position { line: line.saturating_sub(1) as u32, character: 0 };
        self.editor.update(cx, |e, cx| e.set_cursor_position(to, window, cx));
    }
}

impl Render for TextView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fonts = window.text_system();
        let digit = fonts.advance(fonts.resolve_font(&font(MONO)), SIZE, '0').map_or(px(0.), |a| a.width);
        let gap = digit * missing_digits(self.text.lines) as f32;
        let key = |text: &'static str| div().px(px(5.)).rounded(px(4.)).border_1().border_color(rgb(LINE_2)).bg(rgb(BG_2)).text_color(rgb(FG_1)).font_family(MONO).text_size(px(11.)).child(text);
        let main = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
        let back = btn("text-back", "").icon("chevron").turned(0.5).small().off(self.place == 0).tip("Back to where the cursor was").on_click(cx.listener(|this, _, window, cx| this.travel(-1, window, cx)));
        let forward = btn("text-forward", "").icon("chevron").small().off(self.place + 1 >= self.places.len()).tip("Forward again").on_click(cx.listener(|this, _, window, cx| this.travel(1, window, cx)));
        column()
            .size_full()
            .child(
                bar()
                    .child(badge(self.text.lang.name(), ACCENT_2))
                    .child(back)
                    .child(forward)
                    .child(row().gap(px(4.)).text_color(rgb(FG_2)).child("Press").child(key(main)).child("+").child(key("F")).child("in the text to search it"))
                    .child(grow())
                    .child(muted(format!("{} lines", ui::count(self.text.lines))))
                    .child(check("wrap", "Wrap lines", self.is_wrapped).on_click(cx.listener(|this, _, window, cx| {
                        this.is_wrapped = !this.is_wrapped;
                        let is_on = this.is_wrapped;
                        Settings::change(|s| s.wraps = is_on);
                        this.editor.update(cx, |e, cx| e.set_soft_wrap(is_on, window, cx));
                        cx.notify();
                    }))),
            )
            .child(div().flex_1().min_h_0().w_full().pl(gap).child(Editor::new(&self.editor).readonly(true).bordered(false).appearance(false).h(relative(1.)).font_family(MONO).text_size(SIZE).line_height(px(19.4))))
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
    fn most_texts_start_at_the_same_place() {
        assert_eq!([1, 954, 1294, 99_999, 233_408].map(missing_digits), [2, 2, 1, 0, 0]);
    }

    #[test]
    fn a_short_row_of_bytes_keeps_its_place() {
        assert_eq!(hex_line(0x10, b"AB\0"), format!("00000010  41 42 00 {}  AB.", " ".repeat(13 * 3)));
    }
}
