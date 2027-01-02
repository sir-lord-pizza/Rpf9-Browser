use crate::ask::Spot;
use crate::code_links::{Around, Helper};
use crate::colors::{Colored, Painter};
use crate::settings::Settings;
use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::WindowExt;
use gpui_component::input::{Editor, EditorState, Position, RopeExt};
use gpui_component::notification::Notification;
use gpui_component::scroll::ScrollableElement;
use rpfgame::FileId;
use rpfgame::links::{self, Link};
use std::cell::Cell;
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

/// Goes to a link in another script.
pub struct Follow(pub FileId, pub Spot);

/// The places that change a value, to choose one of.
struct Choices {
    at: Point<Pixels>,
    name: String,
    /// The place of the word that was clicked.
    from: usize,
    /// The place, the number and the text of each line.
    list: Vec<(usize, usize, SharedString)>,
}

/// Where the cursor was in a file, and where it is now.
pub type Places = (Vec<Position>, usize);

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
    /// Only for the C# code of a script.
    around: Option<Arc<Around>>,
    has_links: Rc<Cell<bool>>,
    choices: Option<Choices>,
    _moves: Subscription,
}

impl EventEmitter<Follow> for TextView {}

impl TextView {
    pub fn new(text: Arc<Colored>, name: String, around: Option<Arc<Around>>, window: &mut Window, cx: &mut Context<Self>) -> TextView {
        let settings = Settings::load();
        let (is_wrapped, has_links) = (settings.wraps, Rc::new(Cell::new(!settings.no_links)));
        let (value, painted, lists) = (SharedString::from(text.text.clone()), text.clone(), around.as_ref().map(|a| a.lists.clone()));
        let helper = around.clone().map(|around| Rc::new(Helper { text: text.clone(), around, is_on: has_links.clone(), found: Rc::default() }));
        let view = cx.entity().downgrade();
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx).language(text.lang.name()).soft_wrap(is_wrapped);
            state.set_highlighter_factory(Rc::new(move |_| Some(Box::new(Painter { text: painted.clone(), lists: lists.clone() }))), cx);
            state.set_value(value, window, cx);
            if let Some(helper) = helper {
                let (lsp, found) = (state.lsp_mut(), helper.found.clone());
                lsp.hover_provider = Some(helper.clone());
                lsp.definition_provider = Some(helper);
                lsp.show_document = Some(Rc::new(move |_, window, cx| {
                    if let Some((link, at)) = found.borrow().clone() {
                        let view = view.clone();
                        // the editor is still busy with the click
                        window.defer(cx, move |window, cx| drop(view.update(cx, |this, cx| this.follow(link, at, window, cx))));
                    }
                    true
                }));
            }
            state
        });
        let moves = cx.observe(&editor, |this: &mut Self, editor, cx| this.note(editor.read(cx).cursor_position(), cx));
        TextView { editor, text, name, is_wrapped, places: vec![Position::default()], place: 0, around, has_links, choices: None, _moves: moves }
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

    fn say(text: String, window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(Notification::info(text), cx);
    }

    fn position(&self, at: usize, cx: &App) -> Position {
        self.editor.read(cx).text().offset_to_position(at)
    }

    /// Goes from one place in the text to another, so that the way back is known.
    fn jump(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (from, to) = (self.position(from, cx), self.position(to, cx));
        self.places.truncate(self.place + 1);
        self.places[self.place] = from;
        self.places.push(to);
        self.place += 1;
        self.choices = None;
        self.editor.update(cx, |e, cx| {
            e.set_cursor_position(to, window, cx);
            e.focus(window, cx);
        });
        cx.notify();
    }

    fn follow(&mut self, link: Link, from: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (text, Some(around)) = (self.text.text.clone(), self.around.clone()) else { return };
        self.choices = None;
        let script = match &link {
            Link::Type { name } => match links::type_place(&text, name) {
                Some(to) => return self.jump(from, to, window, cx),
                None => match around.types.get(name) {
                    Some(file) => return cx.emit(Follow(file.clone(), Spot::Link(link))),
                    None => return Self::say(format!("The code of {name} is not in this script or in the scripts it uses."), window, cx),
                },
            },
            Link::Function { script, .. } | Link::Value { script, .. } => script,
        };
        if !script.is_empty() {
            return match around.modules.get(script) {
                Some(file) => cx.emit(Follow(file.clone(), Spot::Link(link))),
                None => Self::say(format!("The script \"{script}\" is not in this archive."), window, cx),
            };
        }
        match &link {
            Link::Function { at, .. } => match links::function_place(&text, *at) {
                Some(to) => self.jump(from, to, window, cx),
                None => Self::say("This function is not in the code of this script.".into(), window, cx),
            },
            Link::Value { name, .. } => {
                let word = self.text.text[..from].bytes().rev().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
                let places: Vec<usize> = links::value_places(&text, name, from).into_iter().filter(|at| *at != from - word).collect();
                match places[..] {
                    [] => Self::say(format!("This is the only place that shows where {name} comes from."), window, cx),
                    [to] => self.jump(from, to, window, cx),
                    _ => {
                        let line = |at: usize| {
                            let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                            let all = text[start..].lines().next().unwrap_or_default().trim();
                            (at, text.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() + 1, all.chars().take(160).collect::<String>().into())
                        };
                        self.choices = Some(Choices { at: window.mouse_position(), name: name.clone(), from, list: places.into_iter().map(line).collect() });
                        cx.notify();
                    }
                }
            }
            Link::Type { .. } => {}
        }
    }

    /// Goes to the function that holds an instruction.
    pub fn open_code(&mut self, at: u32, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, place)) = links::function_around(&self.text.text, at) {
            let to = self.position(place.start, cx);
            self.editor.update(cx, |e, cx| e.set_cursor_position(to, window, cx));
        }
    }

    /// Goes to what a link in another script points to.
    pub fn open_link(&mut self, link: &Link, window: &mut Window, cx: &mut Context<Self>) {
        let text = &self.text.text;
        let (place, what) = match link {
            Link::Function { at, .. } => (links::function_place(text, *at), "This function"),
            Link::Type { name } => (links::type_place(text, name), "This type"),
            Link::Value { name, .. } => (links::value_places(text, name, 0).first().copied(), "This value"),
        };
        match place {
            Some(to) => {
                let to = self.position(to, cx);
                self.editor.update(cx, |e, cx| e.set_cursor_position(to, window, cx));
            }
            None => Self::say(format!("{what} is not in the code of this script."), window, cx),
        }
    }

    pub fn places(&self) -> Places {
        (self.places.clone(), self.place)
    }

    /// Goes back to where the cursor was the last time that this file was open.
    pub fn go_back_to(&mut self, (places, place): Places, window: &mut Window, cx: &mut Context<Self>) {
        let Some(to) = places.get(place).copied() else { return };
        (self.places, self.place) = (places, place);
        self.editor.update(cx, |e, cx| e.set_cursor_position(to, window, cx));
    }

    fn choose(&self, choices: &Choices, cx: &mut Context<Self>) -> impl IntoElement {
        let from = choices.from;
        let close = cx.listener(|this, _: &MouseDownEvent, _, cx| {
            this.choices = None;
            cx.notify();
        });
        let lines = choices.list.iter().enumerate().map(|(i, (to, number, text))| {
            let to = *to;
            row()
                .id(("choice", i))
                .gap(px(10.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|d| d.bg(rgba(HOVER)))
                .child(muted(number.to_string()).flex_none().w(px(50.)).text_right())
                .child(div().min_w_0().truncate().font_family(MONO).child(text.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.jump(from, to, window, cx)))
        });
        let menu = column()
            .id("choices")
            .occlude()
            .w(px(500.))
            .max_h(px(300.))
            .overflow_y_scroll()
            .p(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(LINE_2))
            .bg(rgb(BG_2))
            .shadow_lg()
            .text_size(px(12.))
            .on_mouse_down_out(close)
            .child(muted(format!("Places that give {} a value", choices.name)).px(px(8.)).py(px(4.)))
            .children(lines);
        deferred(anchored().position(choices.at + point(px(0.), px(14.))).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(1)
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
        let back = btn("text-back", "").icon("chevron").turned(0.5).small().off(self.place == 0).tip("Back to where the cursor was").on_click(cx.listener(|this, _, window, cx| this.travel(-1, window, cx)));
        let forward = btn("text-forward", "").icon("chevron").small().off(self.place + 1 >= self.places.len()).tip("Forward again").on_click(cx.listener(|this, _, window, cx| this.travel(1, window, cx)));
        column()
            .size_full()
            .child(
                bar()
                    .child(badge(self.text.lang.name(), ACCENT_2))
                    .child(back)
                    .child(forward)
                    .child(row().gap(px(4.)).text_color(rgb(FG_2)).child("Press").child(key(CTRL)).child("+").child(key("F")).child("in the text to search it"))
                    .child(grow())
                    .child(muted(format!("{} lines", ui::count(self.text.lines))))
                    .children(self.around.is_some().then(|| {
                        let hint = format!("Hold {CTRL} and click a function or a value to go to where it comes from, or press F12 on it");
                        check("links", "Links", self.has_links.get()).tooltip(tip(hint)).on_click(cx.listener(|this, _, _, cx| {
                            let is_on = !this.has_links.get();
                            this.has_links.set(is_on);
                            Settings::change(|s| s.no_links = !is_on);
                            cx.notify();
                        }))
                    }))
                    .child(check("wrap", "Wrap lines", self.is_wrapped).on_click(cx.listener(|this, _, window, cx| {
                        this.is_wrapped = !this.is_wrapped;
                        let is_on = this.is_wrapped;
                        Settings::change(|s| s.wraps = is_on);
                        this.editor.update(cx, |e, cx| e.set_soft_wrap(is_on, window, cx));
                        cx.notify();
                    }))),
            )
            .child(div().flex_1().min_h_0().w_full().pl(gap).child(Editor::new(&self.editor).readonly(true).bordered(false).appearance(false).h(relative(1.)).font_family(MONO).text_size(SIZE).line_height(px(19.4))))
            .children(self.choices.as_ref().map(|c| self.choose(c, cx)))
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
