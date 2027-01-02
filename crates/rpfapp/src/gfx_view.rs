//! An open menu (`.gfx`), in a window of its own over the rest of the app.
use crate::colors::{Colored, Lang};
use crate::gfx_file::{Menu, kind_name, title};
use crate::gfx_font::FontView;
use crate::gfx_stage::Stage;
use crate::text_view::{Places, TextView};
use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{h_resizable, resizable_panel};
use rpfgame::{FileId, Game, Progress, natural};
use rpfgfx::scene::{plain_text, uses};
use rpfgfx::swf::{Character, Kind, tag_name};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

const ROW: f32 = 26.;
const HIT: f32 = 46.;
const MOST_HITS: usize = 1000;
const MOST_LINKS: usize = 12;

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Info,
    /// The main screen.
    Stage,
    /// The place of a script in the menu.
    Script(usize),
    Item(u32),
    Search,
}

/// What each group of things is called, and whether a thing is in it.
struct Group {
    key: &'static str,
    label: &'static str,
    icon: &'static str,
    holds: fn(&Kind) -> bool,
}

const GROUPS: [Group; 6] = [
    Group { key: "picture", label: "Pictures", icon: "image", holds: |k| matches!(k, Kind::Picture { .. }) },
    Group { key: "sprite", label: "Clips", icon: "store", holds: |k| matches!(k, Kind::Sprite(_)) },
    Group { key: "shape", label: "Shapes", icon: "texture", holds: |k| matches!(k, Kind::Shape { .. }) },
    Group { key: "morph", label: "Morphs", icon: "texture", holds: |k| matches!(k, Kind::Morph { .. }) },
    Group { key: "text", label: "Text fields", icon: "file", holds: |k| matches!(k, Kind::Text(_)) },
    Group { key: "font", label: "Fonts", icon: "tag", holds: |k| matches!(k, Kind::Font(_)) },
];

fn group(c: &Character) -> &'static Group {
    GROUPS.iter().find(|g| (g.holds)(&c.kind)).unwrap_or(&GROUPS[0])
}

fn short(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// One line of the list on the left.
#[derive(Clone)]
struct Row {
    key: String,
    label: SharedString,
    icon: &'static str,
    level: usize,
    note: SharedString,
    /// Nothing for a folder.
    pick: Option<Pick>,
}

struct Hit {
    script: usize,
    line: usize,
    text: SharedString,
}

enum State {
    Loading,
    Failed(SharedString),
    Ready(Arc<Menu>),
}

enum Body {
    None,
    Stage(Entity<Stage>),
    Font(Entity<FontView>),
    Code(Entity<TextView>),
}

pub struct Close;

pub struct GfxView {
    name: SharedString,
    path: SharedString,
    state: State,
    picked: Pick,
    /// The folder that the arrow keys are on, if they are on one.
    folder: Option<String>,
    unfolded: HashSet<String>,
    rows: Vec<Row>,
    filter: Entity<InputState>,
    query: Entity<InputState>,
    hits: Vec<Hit>,
    as_instructions: bool,
    body: Body,
    /// Where the cursor was in scripts that were open before.
    places: HashMap<String, Places>,
    saving: Option<Arc<Progress>>,
    /// Asks if the menu should close.
    is_asking: bool,
    list: UniformListScrollHandle,
    hit_list: UniformListScrollHandle,
    focus: FocusHandle,
    _task: Task<()>,
    _events: [Subscription; 2],
}

impl EventEmitter<Close> for GfxView {}

impl GfxView {
    pub fn new(game: Arc<Game>, file: FileId, name: String, path: String, window: &mut Window, cx: &mut Context<Self>) -> GfxView {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by name or number"));
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search in the code of all scripts"));
        let events = [
            cx.subscribe(&filter, |this: &mut Self, _, e: &InputEvent, cx| {
                if let InputEvent::Change = e {
                    this.arrange(cx);
                }
            }),
            cx.subscribe(&query, |this: &mut Self, _, e: &InputEvent, cx| {
                if let InputEvent::Change = e {
                    this.search(cx);
                }
            }),
        ];
        let (label, at) = (name.clone(), path.clone());
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| Menu::read(game, &file, label, at)) });
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(menu) => this.start(menu, window, cx),
                Err(why) => {
                    this.state = State::Failed(format!("{why:#}").into());
                    cx.notify();
                }
            });
        });
        GfxView {
            name: name.into(),
            path: path.into(),
            state: State::Loading,
            picked: Pick::Info,
            folder: None,
            unfolded: HashSet::from(["scripts".to_owned()]),
            rows: Vec::new(),
            filter,
            query,
            hits: Vec::new(),
            as_instructions: false,
            body: Body::None,
            places: HashMap::new(),
            saving: None,
            is_asking: false,
            list: UniformListScrollHandle::new(),
            hit_list: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            _task: task,
            _events: events,
        }
    }

    fn start(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let main = menu.script(&menu.movie.main_class);
        self.state = State::Ready(Arc::new(menu));
        self.show(main.map_or(Pick::Info, Pick::Script), window, cx);
    }

    fn menu(&self) -> Option<Arc<Menu>> {
        if let State::Ready(menu) = &self.state { Some(menu.clone()) } else { None }
    }

    /// Takes the keys. The window calls this when the menu comes on the screen.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_asking = false;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn hide(&mut self, cx: &mut Context<Self>) {
        if let Body::Stage(stage) = &self.body {
            stage.update(cx, |s, cx| s.pause(cx));
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saving.iter().for_each(|s| s.stop());
        self.leave(window, cx);
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.body, Body::None) {
            Body::None => {}
            Body::Stage(v) => v.update(cx, |v, cx| v.close(window, cx)),
            Body::Font(v) => v.update(cx, |v, cx| v.close(window, cx)),
            Body::Code(v) => {
                let places = v.read(cx).places();
                self.code_key().into_iter().for_each(|k| drop(self.places.insert(k, places.clone())));
            }
        }
    }

    /// The name that the places of the open script are kept under.
    fn code_key(&self) -> Option<String> {
        let (Pick::Script(i), Some(menu)) = (self.picked, self.menu()) else { return None };
        Some(format!("{} {}", menu.scripts[i].full, self.as_instructions))
    }

    fn pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        self.folder = None;
        cx.notify();
        if pick == self.picked && !matches!(self.body, Body::None) {
            return;
        }
        self.leave(window, cx);
        self.picked = pick;
        self.fill(window, cx);
    }

    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu() else { return };
        let stage = |id, window: &mut Window, cx: &mut Context<Self>| Body::Stage(cx.new(|cx| Stage::new(menu.clone(), id, window, cx)));
        self.body = match self.picked {
            Pick::Info => Body::None,
            Pick::Search => {
                self.query.update(cx, |q, cx| q.focus(window, cx));
                Body::None
            }
            Pick::Stage => stage(None, window, cx),
            Pick::Item(id) => match menu.item(id).map(|c| &c.kind) {
                Some(Kind::Font(_)) => Body::Font(cx.new(|cx| FontView::new(menu.clone(), id, window, cx))),
                _ => stage(Some(id), window, cx),
            },
            Pick::Script(i) => {
                let s = &menu.scripts[i];
                let (text, lang) = if self.as_instructions { (&s.instructions, Lang::Plain) } else { (&s.text, Lang::Flash) };
                let text = Colored::new(text.as_str().into(), lang);
                let places = self.code_key().and_then(|k| self.places.remove(&k));
                Body::Code(cx.new(|cx| {
                    let mut view = TextView::new(text, format!("{}.as", s.name), None, window, cx);
                    places.into_iter().for_each(|p| view.go_back_to(p, window, cx));
                    view
                }))
            }
        };
    }

    /// Picks something from another place than the list, and opens the folders around it.
    fn show(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu() else { return };
        match pick {
            Pick::Script(i) => self.unfolded.extend(["scripts".to_owned(), format!("package:{}", menu.scripts[i].folder)]),
            Pick::Item(id) => self.unfolded.extend(menu.item(id).map(|c| group(c).key.to_owned())),
            _ => {}
        }
        self.pick(pick, window, cx);
        self.arrange(cx);
        self.reveal(ScrollStrategy::Center);
    }

    fn use_instructions(&mut self, is_on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.as_instructions != is_on {
            self.leave(window, cx);
            self.as_instructions = is_on;
            self.fill(window, cx);
            cx.notify();
        }
    }

    // the list on the left

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.menu() else { return };
        let find = self.filter.read(cx).value().trim().to_lowercase();
        self.rows = rows(&menu, &find, &self.unfolded);
        cx.notify();
    }

    fn here(&self) -> Option<usize> {
        self.rows.iter().position(|r| match &self.folder {
            Some(key) => r.key == *key,
            None => r.pick == Some(self.picked),
        })
    }

    fn reveal(&self, how: ScrollStrategy) {
        self.here().into_iter().for_each(|i| self.list.scroll_to_item(i, how));
    }

    fn click(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(i).cloned() else { return };
        if let Some(pick) = row.pick {
            return self.pick(pick, window, cx);
        }
        if !self.unfolded.remove(&row.key) {
            self.unfolded.insert(row.key.clone());
        }
        self.folder = Some(row.key);
        self.arrange(cx);
    }

    fn go_to(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(i).cloned() else { return };
        match row.pick {
            Some(pick) => self.pick(pick, window, cx),
            None => self.folder = Some(row.key),
        }
        self.reveal(ScrollStrategy::Nearest);
        cx.notify();
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.here().map_or(Some(0), |i| i.checked_add_signed(by));
        to.into_iter().for_each(|i| self.go_to(i, window, cx));
    }

    /// Left and right open and close a folder, or go to the one that something is in.
    fn fold(&mut self, is_open: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.here() else { return };
        let (is_folder, level) = (self.rows[i].pick.is_none(), self.rows[i].level);
        if is_folder && self.unfolded.contains(&self.rows[i].key) != is_open {
            self.click(i, window, cx);
        } else if is_open {
            self.step(1, window, cx);
        } else if let Some(up) = self.rows[..i].iter().rposition(|r| r.level < level) {
            self.go_to(up, window, cx);
        }
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &e.keystroke;
        let (is_here, is_filter) = (self.focus.is_focused(window), self.filter.read(cx).focus_handle(cx).is_focused(window));
        if self.is_asking || keys.modifiers.secondary(cx) || keys.modifiers.alt || !(is_here || is_filter) {
            return;
        }
        match keys.key.as_str() {
            "down" => self.step(1, window, cx),
            "up" => self.step(-1, window, cx),
            "left" if is_here => self.fold(false, window, cx),
            "right" if is_here => self.fold(true, window, cx),
            "enter" if is_here => match (&self.folder, self.here()) {
                (Some(_), Some(i)) => self.click(i, window, cx),
                _ => return,
            },
            "space" if is_here => match &self.body {
                Body::Stage(stage) if !e.is_held => stage.update(cx, |s, cx| s.play(cx)),
                _ => return,
            },
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Asks before it closes. A second time means to stay.
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_asking = !self.is_asking;
        self.focus.focus(window, cx);
        cx.notify();
    }

    // searching

    pub fn start_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(Pick::Search, window, cx);
        self.query.update(cx, |q, cx| q.focus(window, cx));
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let (Some(menu), query) = (self.menu(), self.query.read(cx).value().to_lowercase()) else { return };
        self.hits = if query.chars().count() < 2 { Vec::new() } else { find(&menu, &query) };
        self.hit_list.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn open_hit(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Hit { script, line, .. }) = self.hits.get(i) else { return };
        let (script, line) = (*script, *line);
        self.use_instructions(false, window, cx);
        self.show(Pick::Script(script), window, cx);
        if let Body::Code(text) = &self.body {
            text.update(cx, |t, cx| t.go_to(line, window, cx));
        }
    }

    // saving

    fn save_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu() else { return };
        let progress = Arc::new(Progress::default());
        let (view, done, started) = (cx.entity().downgrade(), cx.entity().downgrade(), progress.clone());
        let set = |view: WeakEntity<Self>, to: Option<Arc<Progress>>, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.saving = to;
                cx.notify();
            });
        };
        let name = format!("{}_everything.zip", menu.stem());
        ui::save_to(&name, move |_, cx| set(view, Some(started), cx), move |to| menu.save_all(to, &progress), move |cx| set(done, None, cx), window, cx);
    }

    fn save_scripts(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu() else { return };
        ui::save_to(&format!("{}_scripts.zip", menu.stem()), |_, _| {}, move |to| menu.save_scripts(to), |_| {}, window, cx);
    }

    fn save_swf(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu() else { return };
        ui::save_as(&format!("{}.swf", menu.stem()), move || Ok(menu.swf()), window, cx);
    }

    // drawing

    fn head(&self, cx: &mut Context<Self>) -> Div {
        let menu = self.menu();
        row()
            .flex_none()
            .w_full()
            .gap(px(8.))
            .px(px(14.))
            .py(px(10.))
            .bg(rgb(BG_1))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(icon("store", 18.).text_color(rgb(ACCENT)))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::BOLD).child(self.name.clone()))
                    .child(muted(self.path.clone()).truncate().text_size(px(11.5))),
            )
            .when_some(menu, |d, menu| {
                let all = match &self.saving {
                    None => btn("save-everything", "Everything").icon("download").tip("Scripts, pictures, shapes and one picture of each clip, in one zip").on_click(cx.listener(|this, _, window, cx| this.save_all(window, cx))),
                    Some(progress) => {
                        let progress = progress.clone();
                        btn("save-everything", "Stop").busy(true).on_click(move |_, _, _| progress.stop())
                    }
                };
                d.child(btn("search-scripts", "Search scripts").icon("search").small().tip(format!("Search in all scripts ({CTRL}+Shift+F)")).on_click(cx.listener(|this, _, window, cx| this.start_search(window, cx))))
                    .child(btn("save-scripts", "Scripts").icon("download").small().off(menu.scripts.is_empty()).on_click(cx.listener(|this, _, window, cx| this.save_scripts(window, cx))))
                    .child(all.small())
                    .child(btn("save-swf", "SWF").icon("download").small().tip("The menu as a file that Flash tools can open").on_click(cx.listener(|this, _, window, cx| this.save_swf(window, cx))))
            })
            .child(btn("close-menu", "").icon("x").small().ghost().tip("Close").on_click(cx.listener(|_, _, _, cx| cx.emit(Close))))
    }

    fn row(&self, i: usize, is_filtered: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let r = &self.rows[i];
        let is_on = match &self.folder {
            Some(key) => r.key == *key,
            None => r.pick == Some(self.picked),
        };
        let is_open = is_filtered || self.unfolded.contains(&r.key);
        row()
            .id(("menu-row", i))
            .w_full()
            .h(px(ROW))
            .gap(px(7.))
            .pl(px(10. + 14. * r.level as f32))
            .pr(px(14.))
            .cursor_pointer()
            .text_color(rgb(if is_on { FG } else { FG_1 }))
            .map(|d| if is_on { d.bg(rgba(SELECTED)) } else { d.hover(|d| d.bg(rgba(HOVER))) })
            .child(div().flex_none().w(px(11.)).when(r.pick.is_none(), |d| d.child(icon("chevron", 11.).text_color(rgb(FG_3)).with_transformation(Transformation::rotate(percentage(if is_open { 0.25 } else { 0. }))))))
            .child(icon(r.icon, 14.))
            .child(div().id(("menu-name", i)).flex_1().min_w_0().truncate().tooltip(tip(r.label.clone())).child(r.label.clone()))
            .child(div().flex_none().text_size(px(11.)).text_color(rgb(FG_3)).child(r.note.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus.focus(window, cx);
                this.click(i, window, cx);
            }))
    }

    fn nav(&self, cx: &mut Context<Self>) -> Div {
        let is_filtered = !self.filter.read(cx).value().trim().is_empty();
        let draw = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| range.filter(|i| *i < this.rows.len()).map(|i| this.row(i, is_filtered, cx)).collect::<Vec<_>>());
        column()
            .size_full()
            .bg(rgb(BG_1))
            .child(div().flex_none().p(px(8.)).child(Input::new(&self.filter).cleanable(true)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(uniform_list("menu-rows", self.rows.len(), draw).track_scroll(&self.list).size_full())
                    .when(self.rows.is_empty(), |d| d.child(muted("Nothing has this name.").absolute().top_0().px(px(14.))))
                    .vertical_scrollbar(&self.list),
            )
    }

    fn link(&self, id: impl Into<ElementId>, name: &'static str, label: String, to: Pick, cx: &mut Context<Self>) -> Stateful<Div> {
        chip(id, name, label).on_click(cx.listener(move |this, _, window, cx| this.show(to, window, cx)))
    }

    fn links(&self, menu: &Menu, title_: &'static str, ids: Vec<u32>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if ids.is_empty() {
            return Vec::new();
        }
        let mut out = vec![muted(title_).into_any_element()];
        for c in ids.iter().take(MOST_LINKS).filter_map(|i| menu.item(*i)) {
            out.push(self.link((title_, c.id as usize), group(c).icon, short(&title(c)).to_owned(), Pick::Item(c.id), cx).into_any_element());
        }
        if ids.len() > MOST_LINKS {
            out.push(muted(format!("and {} more", ui::count(ids.len() - MOST_LINKS))).into_any_element());
        }
        out
    }

    fn script(&self, menu: &Menu, i: usize, cx: &mut Context<Self>) -> Div {
        let s = &menu.scripts[i];
        let name = s.name.clone();
        let script = s.clone();
        let small = |id: &'static str, label: &'static str, is_on: bool| mode(id, label, is_on).h(px(20.)).px(px(9.));
        bar()
            .child(div().min_w_0().truncate().font_weight(FontWeight::BOLD).child(s.full.clone()))
            .when(s.listed > 0, |d| d.child(div().id("listed").child(badge(format!("{} not decompiled", s.listed), AMBER)).tooltip(tip("These functions could not be turned into code, so they show as instructions"))))
            .children(menu.script(&s.base).map(|base| row().gap(px(8.)).child(muted("builds on")).child(self.link("base", "code", menu.scripts[base].name.clone(), Pick::Script(base), cx))))
            .children(menu.item_of(s).map(|c| row().gap(px(8.)).child(muted("belongs to")).child(self.link("owner", group(c).icon, format!("{} {}", kind_name(c), c.id), Pick::Item(c.id), cx))))
            .child(grow())
            .child(
                modes()
                    .child(small("as-code", "Code", !self.as_instructions).on_click(cx.listener(|this, _, window, cx| this.use_instructions(false, window, cx))))
                    .child(small("as-instructions", "Instructions", self.as_instructions).on_click(cx.listener(|this, _, window, cx| this.use_instructions(true, window, cx)))),
            )
            .child(btn("save-script", "Save").icon("download").small().on_click(move |_, window, cx| {
                let script = script.clone();
                ui::save_as(&format!("{name}.as"), move || Ok(script.text.clone().into_bytes()), window, cx);
            }))
    }

    fn item(&self, menu: &Menu, id: u32, cx: &mut Context<Self>) -> Div {
        let Some(c) = menu.item(id) else { return column() };
        let script = menu.script(&c.name);
        let facts = match &c.kind {
            Kind::Text(t) => {
                let text = plain_text(t);
                let named = t.font.strip_prefix('#').and_then(|n| n.parse().ok()).and_then(|n| menu.item(n)).map(|f| f.name.clone());
                let font = named.or_else(|| (!t.font.starts_with('#')).then(|| t.font.clone())).filter(|f| !f.is_empty()).unwrap_or("None".into());
                vec![("Text", if text.is_empty() { "Empty. A script fills it.".into() } else { text }), ("Font", format!("{font}, size {}", t.height))]
            }
            Kind::Picture { file, .. } if !menu.has_picture(id) => {
                let start = format!("Picture {id}:");
                vec![("File", file.clone()), ("Note", menu.problems().into_iter().find(|p| p.starts_with(&start)).unwrap_or("Loading the texture".into()))]
            }
            _ => Vec::new(),
        };
        column()
            .flex_none()
            .w_full()
            .child(
                bar()
                    .child(div().min_w_0().truncate().font_weight(FontWeight::BOLD).child(title(c)))
                    .child(badge(format!("{} {id}", kind_name(c)), FG_2))
                    .children(script.map(|i| self.link("script", "code", "Script".into(), Pick::Script(i), cx)))
                    .children(self.links(menu, "Uses", uses(c).into_iter().collect(), cx))
                    .children(self.links(menu, "Used in", menu.used_by.get(&id).cloned().unwrap_or_default(), cx)),
            )
            .when(!facts.is_empty(), |d| d.child(div().id("item-facts").px(px(12.)).py(px(8.)).max_h(px(160.)).overflow_y_scroll().child(table(facts))))
    }

    fn info(&self, menu: &Menu) -> impl IntoElement {
        let m = &menu.movie;
        let head = |text: &'static str| div().mt(px(16.)).mb(px(8.)).text_size(px(14.)).font_weight(FontWeight::BOLD).child(text);
        let mut facts = vec![
            ("Screen", format!("{} × {}, {} frames a second", m.stage.w.round(), m.stage.h.round(), (m.rate * 100.).round() / 100.)),
            ("File size", ui::bytes(menu.data.len() as u64)),
            ("Main script", if m.main_class.is_empty() { "None".into() } else { m.main_class.clone() }),
            ("Scripts", ui::count(menu.scripts.len())),
        ];
        facts.extend(GROUPS.iter().map(|g| (g.label, ui::count(m.characters.values().filter(|c| (g.holds)(&c.kind)).count()))));
        let problems = menu.problems();
        let others = m.others.iter().enumerate().map(|(i, o)| {
            let id = o.id.map_or(String::new(), |i| format!(" {i}"));
            let whole = self.menu();
            let name = format!("{}_tag{}_{}.bin", menu.stem(), o.kind, o.index);
            row().gap(px(12.)).child(format!("{}{id}", tag_name(o.kind))).child(muted(ui::bytes(o.data.len() as u64))).child(btn(("other", i), "Save").small().ghost().on_click(move |_, window, cx| {
                let Some(menu) = whole.clone() else { return };
                ui::save_as(&name, move || Ok(menu.movie.others[i].data.clone()), window, cx);
            }))
        });
        div().id("menu-info").size_full().overflow_y_scroll().px(px(20.)).pb(px(20.)).child(
            column()
                .w_full()
                .child(head("About this menu"))
                .child(table(facts))
                .when(!problems.is_empty(), |d| d.child(head("Problems")).children(problems.into_iter().map(|p| row().items_start().gap(px(8.)).child("•").child(div().flex_1().min_w_0().child(p)))))
                .when(!m.others.is_empty(), |d| d.child(head("Other data")).child(muted("Parts of the file that this app does not show. You can save them as they are.").mb(px(6.))).children(others)),
        )
    }

    fn results(&self, cx: &mut Context<Self>) -> Div {
        let (count, can) = (self.hits.len(), self.query.read(cx).value().chars().count() > 1);
        let more = if count >= MOST_HITS { " or more" } else { "" };
        let draw = cx.processor(|this: &mut Self, range: Range<usize>, _, cx| {
            let Some(menu) = this.menu() else { return Vec::new() };
            let one = |i: usize| {
                let hit = this.hits.get(i)?;
                let place = format!("{}:{}", menu.scripts[hit.script].full, hit.line);
                Some(
                    column()
                        .id(("hit", i))
                        .w_full()
                        .h(px(HIT))
                        .px(px(14.))
                        .justify_center()
                        .cursor_pointer()
                        .hover(|d| d.bg(rgba(HOVER)))
                        .child(muted(place).text_size(px(11.)).truncate())
                        .child(div().font_family(MONO).text_size(px(12.)).truncate().child(hit.text.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| this.open_hit(i, window, cx))),
                )
            };
            range.filter_map(one).collect::<Vec<_>>()
        });
        column()
            .size_full()
            .child(bar().child(div().flex_1().child(Input::new(&self.query).cleanable(true))).children(can.then(|| muted(format!("{}{more} found", ui::count(count))))))
            .child(div().relative().flex_1().min_h_0().child(uniform_list("hits", count, draw).track_scroll(&self.hit_list).size_full()).vertical_scrollbar(&self.hit_list))
    }

    fn section(&self, menu: &Menu, cx: &mut Context<Self>) -> Div {
        let out = column().size_full().min_w_0();
        let out = match self.picked {
            Pick::Info => return out.child(self.info(menu)),
            Pick::Search => return out.child(self.results(cx)),
            Pick::Stage => out.child(bar().child(div().font_weight(FontWeight::BOLD).child("Main screen")).child(muted("What the menu holds before its scripts run. Most menus are built by their scripts, so this is often empty."))),
            Pick::Script(i) => out.child(self.script(menu, i, cx)),
            Pick::Item(id) => out.child(self.item(menu, id, cx)),
        };
        let fill = || div().flex().flex_col().flex_1().min_h_0().w_full();
        match &self.body {
            Body::None => out,
            Body::Stage(v) => out.child(fill().child(v.clone())),
            Body::Font(v) => out.child(fill().child(v.clone())),
            Body::Code(v) => out.child(fill().child(v.clone())),
        }
    }

    fn ask(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        div().id("ask").absolute().top_0().left_0().size_full().occlude().flex().items_center().justify_center().bg(rgba(0x06040a99)).child(
            column()
                .px(px(24.))
                .py(px(20.))
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(LINE_2))
                .bg(rgb(BG_2))
                .child(div().font_weight(FontWeight::BOLD).child("Close this menu?"))
                .child(div().mt(px(6.)).mb(px(16.)).text_color(rgb(FG_1)).child("Press Escape again to stay here."))
                .child(row().justify_end().gap(px(8.)).child(btn("really-close", "Close the menu").on_click(cx.listener(|_, _, _, cx| cx.emit(Close)))).child(btn("stay", "Stay here").primary().on_click(cx.listener(|this, _, window, cx| this.take_focus(window, cx))))),
        )
    }
}

/// Rows with a name on the left.
fn table(facts: Vec<(&'static str, String)>) -> Div {
    column().w_full().gap(px(5.)).text_size(px(12.5)).children(facts.into_iter().map(|(name, value)| row().items_start().gap(px(12.)).child(muted(name).flex_none().w(px(110.))).child(div().flex_1().min_w_0().child(value))))
}

fn rows(menu: &Menu, find: &str, unfolded: &HashSet<String>) -> Vec<Row> {
    let is_open = |key: &str| !find.is_empty() || unfolded.contains(key);
    let folder = |key: &str, label: &str, icon, level, count: usize| Row { key: key.into(), label: label.to_owned().into(), icon, level, note: ui::count(count).into(), pick: None };
    let mut out = Vec::new();
    if find.is_empty() {
        let one = |label: &'static str, icon, pick| Row { key: label.into(), label: label.into(), icon, level: 0, note: "".into(), pick: Some(pick) };
        out.extend([one("About this menu", "info", Pick::Info), one("Main screen", "eye", Pick::Stage)]);
    }
    let mut found: Vec<usize> = (0..menu.scripts.len()).filter(|i| menu.scripts[*i].full.to_lowercase().contains(find)).collect();
    found.sort_by_cached_key(|i| (menu.scripts[*i].folder.to_lowercase(), menu.scripts[*i].name.to_lowercase()));
    if !found.is_empty() {
        out.push(folder("scripts", "Scripts", "code", 0, found.len()));
        for list in found.chunk_by(|a, b| menu.scripts[*a].folder == menu.scripts[*b].folder).filter(|_| is_open("scripts")) {
            let name = &menu.scripts[list[0]].folder;
            let key = format!("package:{name}");
            out.push(folder(&key, if name.is_empty() { "No package" } else { name }, "folder", 1, list.len()));
            out.extend(list.iter().filter(|_| is_open(&key)).map(|i| {
                let s = &menu.scripts[*i];
                Row { key: format!("script:{}", s.full), label: s.name.clone().into(), icon: "code", level: 2, note: if s.full == menu.movie.main_class { "main" } else { "" }.into(), pick: Some(Pick::Script(*i)) }
            }));
        }
    }
    for g in &GROUPS {
        let fits = |c: &&Arc<Character>| (g.holds)(&c.kind) && (title(c).to_lowercase().contains(find) || c.id.to_string() == find);
        let mut list: Vec<(String, &Arc<Character>)> = menu.movie.characters.values().filter(fits).map(|c| (title(c), c)).collect();
        if list.is_empty() {
            continue;
        }
        out.push(folder(g.key, g.label, g.icon, 0, list.len()));
        if is_open(g.key) {
            list.sort_by(|a, b| a.1.name.is_empty().cmp(&b.1.name.is_empty()).then_with(|| natural(&a.0, &b.0)));
            out.extend(list.into_iter().map(|(name, c)| Row { key: format!("item:{}", c.id), label: short(&name).to_owned().into(), icon: g.icon, level: 1, note: format!("#{}", c.id).into(), pick: Some(Pick::Item(c.id)) }));
        }
    }
    out
}

/// The lines of all scripts that hold `query`, which is in lower case.
fn find(menu: &Menu, query: &str) -> Vec<Hit> {
    let lines = menu.scripts.iter().enumerate().flat_map(|(script, s)| s.text.lines().enumerate().map(move |(i, text)| (script, i + 1, text)));
    lines.filter(|l| l.2.to_lowercase().contains(query)).take(MOST_HITS).map(|(script, line, text)| Hit { script, line, text: text.trim().chars().take(300).collect::<String>().into() }).collect()
}

impl Render for GfxView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.saving.is_some() {
            window.request_animation_frame();
        }
        let body = match &self.state {
            State::Loading => waiting("Reading the menu and its scripts").into_any_element(),
            State::Failed(why) => message("").child(icon("alert", 24.)).child(div().font_weight(FontWeight::BOLD).child("This menu could not be opened.")).child(why.clone()).into_any_element(),
            State::Ready(menu) => {
                let menu = menu.clone();
                h_resizable("menu-panes")
                    .child(resizable_panel().size(px(290.)).size_range(px(180.)..px(900.)).child(self.nav(cx)))
                    .child(resizable_panel().size_range(px(400.)..Pixels::MAX).child(self.section(&menu, cx)))
                    .into_any_element()
            }
        };
        column()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .overflow_hidden()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(LINE_2))
            .bg(rgb(BG))
            .shadow_lg()
            .on_key_down(cx.listener(|this, e, window, cx| this.key(e, window, cx)))
            .child(self.head(cx))
            .child(div().flex_1().min_h_0().w_full().child(body))
            .when(self.is_asking, |d| d.child(self.ask(cx)))
    }
}
