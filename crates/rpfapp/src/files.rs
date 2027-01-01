//! The list of files in the middle.
use crate::ask::{Ask, Target};
use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::Sizable;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use rpfgame::{ArchiveInfo, Game, Item, Kind, Place, natural};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::Arc;

const ROW: f32 = 28.;
const TEXT: &str = " xml meta json txt ini lua csv tsv cfg conf log html htm js mjs ts css yaml yml toml sql md ide ipl sc sch c h cpp hpp cs py sh bat ps1 manifest config props vcxproj nametable list lst srt vtt svg fx hlsl glsl zmt ";

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Name,
    Type,
    Size,
    Stored,
}

/// What is known of a place after it was read.
struct Listing {
    items: Vec<Item>,
    info: Option<ArchiveInfo>,
}

pub struct FileList {
    game: Arc<Game>,
    place: Option<Place>,
    crumbs: Vec<(String, Place)>,
    items: Vec<Item>,
    /// The places in `items` that fit the filter, in the order of the list.
    shown: Vec<usize>,
    filter: Entity<InputState>,
    sort: (Sort, bool),
    picked: BTreeSet<usize>,
    anchor: Option<usize>,
    /// What is open on the right.
    current: Option<usize>,
    info: Option<ArchiveInfo>,
    /// What is wrong with the signature, after someone checked it.
    verified: Option<Vec<String>>,
    is_verifying: bool,
    is_loading: bool,
    error: Option<SharedString>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    task: Option<Task<()>>,
    _filter: Subscription,
}

impl EventEmitter<Ask> for FileList {}

impl Focusable for FileList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub fn kind_icon(item: &Item) -> (&'static str, u32) {
    let ext = item.ext();
    match item.kind {
        Kind::Folder => ("folder", FOLDER),
        Kind::Archive => ("archive", ACCENT),
        Kind::Store => ("store", TEAL),
        Kind::File if item.texture.is_some() => ("texture", TEAL),
        Kind::File => (
            match ext.as_str() {
                "ztd" => "texture",
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "avif" | "ico" => "image",
                e if TEXT.contains(&format!(" {e} ")) => "code",
                _ => "file",
            },
            FG_2,
        ),
    }
}

fn type_of(item: &Item) -> String {
    match item.kind {
        Kind::Folder => "Folder".into(),
        Kind::Archive => "Archive".into(),
        Kind::Store => "Texture store".into(),
        Kind::File => match &item.texture {
            Some(t) => t.format.into(),
            None if item.ext().is_empty() => "File".into(),
            None => item.ext().to_uppercase(),
        },
    }
}

fn stored(item: &Item) -> u64 {
    item.entry.as_ref().map_or(item.size, |e| e.stored)
}

impl FileList {
    pub fn new(game: Arc<Game>, window: &mut Window, cx: &mut Context<Self>) -> FileList {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter this folder"));
        let changed = cx.subscribe(&filter, |this: &mut Self, _, e: &InputEvent, cx| {
            if let InputEvent::Change = e {
                this.arrange(cx);
            }
        });
        FileList {
            game,
            place: None,
            crumbs: Vec::new(),
            items: Vec::new(),
            shown: Vec::new(),
            filter,
            sort: (Sort::Name, true),
            picked: BTreeSet::new(),
            anchor: None,
            current: None,
            info: None,
            verified: None,
            is_verifying: false,
            is_loading: false,
            error: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            task: None,
            _filter: changed,
        }
    }

    /// Shows a place, and selects `name` in it.
    pub fn show(&mut self, place: Option<Place>, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let is_same = self.place == place;
        if !is_same {
            self.filter.update(cx, |f, cx| f.set_value("", window, cx));
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.verified = None;
        }
        (self.place, self.error, self.is_loading) = (place.clone(), None, place.is_some());
        let Some(place) = place else {
            (self.crumbs, self.items, self.info) = Default::default();
            self.arrange(cx);
            return;
        };
        let name = name.or_else(|| self.current.filter(|_| is_same).map(|i| self.items[i].name.clone()));
        let game = self.game.clone();
        let work = cx.background_executor().spawn(async move {
            let crumbs = game.trail(&place);
            let read = || {
                let items = game.list(&place)?;
                let info = match &place {
                    Place::Archive(id, at) if at.is_empty() => Some(game.archive_info(id)?),
                    _ => None,
                };
                Ok(Listing { items, info })
            };
            (crumbs, rpfgame::guard(read))
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let (crumbs, result) = work.await;
            let _ = this.update(cx, |this, cx| {
                (this.is_loading, this.crumbs) = (false, crumbs);
                this.picked.clear();
                this.anchor = None;
                let listing = result.unwrap_or_else(|why| {
                    this.error = Some(format!("{why:#}").into());
                    Listing { items: Vec::new(), info: None }
                });
                (this.items, this.info) = (listing.items, listing.info);
                this.arrange(cx);
                this.select(name.as_deref(), cx);
            });
        }));
        cx.notify();
    }

    /// Marks what is open on the right.
    pub fn select(&mut self, name: Option<&str>, cx: &mut Context<Self>) {
        self.current = name.and_then(|n| self.items.iter().position(|i| i.name == n));
        if let Some(row) = self.current.and_then(|c| self.shown.iter().position(|i| *i == c)) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let text = self.filter.read(cx).value().trim().to_lowercase();
        let items = &self.items;
        let fits = |i: &Item| text.is_empty() || i.name.to_lowercase().contains(&text) || i.entry.as_ref().is_some_and(|e| format!("{:016x}", e.hash).contains(&text));
        self.shown = (0..items.len()).filter(|i| fits(&items[*i])).collect();
        let (key, up) = self.sort;
        self.shown.sort_by(|a, b| {
            let (a, b) = (&items[*a], &items[*b]);
            let order = match key {
                Sort::Name => natural(&a.name, &b.name),
                Sort::Type => natural(&type_of(a), &type_of(b)).then_with(|| natural(&a.name, &b.name)),
                Sort::Size => a.size.cmp(&b.size),
                Sort::Stored => stored(a).cmp(&stored(b)),
            };
            // what can be opened stays on top, and files without a known name at the end
            let hash = if key == Sort::Name { (!a.is_named).cmp(&!b.is_named) } else { Ordering::Equal };
            (a.kind == Kind::File).cmp(&(b.kind == Kind::File)).then(hash).then(if up { order } else { order.reverse() })
        });
        cx.notify();
    }

    fn sort_by(&mut self, key: Sort, cx: &mut Context<Self>) {
        self.sort = if self.sort.0 == key { (key, !self.sort.1) } else { (key, matches!(key, Sort::Name | Sort::Type)) };
        self.arrange(cx);
    }

    fn path_of(&self, item: &Item) -> String {
        self.crumbs.iter().map(|c| c.0.as_str()).chain([item.name.as_str()]).collect::<Vec<_>>().join("/")
    }

    fn preview(&mut self, at: usize, cx: &mut Context<Self>) {
        self.current = Some(at);
        let item = self.items[at].clone();
        cx.emit(Ask::Show(self.path_of(&item), item, None));
        cx.notify();
    }

    fn open(&mut self, at: usize, cx: &mut Context<Self>) {
        match self.items[at].place.clone() {
            Some(place) => cx.emit(Ask::Go(place)),
            None => self.preview(at, cx),
        }
    }

    fn pick(&mut self, list: impl IntoIterator<Item = usize>, is_on: bool) {
        for i in list {
            if is_on { self.picked.insert(i) } else { self.picked.remove(&i) };
        }
    }

    fn pick_range(&mut self, to: usize, is_on: bool) {
        let row = |x: usize| self.shown.iter().position(|i| *i == x);
        let range = match (self.anchor.and_then(row), row(to)) {
            (Some(a), Some(b)) => self.shown[a.min(b)..=a.max(b)].to_vec(),
            _ => vec![to],
        };
        self.pick(range, is_on);
    }

    fn click(&mut self, at: usize, e: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let keys = e.modifiers();
        if keys.shift {
            self.pick_range(at, true);
        } else if keys.secondary(cx) {
            if let Some(open) = self.current.filter(|c| self.picked.is_empty() && *c != at) {
                self.picked.insert(open);
            }
            let is_on = !self.picked.contains(&at);
            self.pick([at], is_on);
        } else if e.click_count() % 2 == 0 {
            return self.open(at, cx);
        } else {
            self.preview(at, cx);
        }
        self.anchor = Some(at);
        cx.notify();
    }

    fn tick(&mut self, at: usize, e: &ClickEvent, cx: &mut Context<Self>) {
        let is_on = !self.picked.contains(&at);
        if e.modifiers().shift { self.pick_range(at, is_on) } else { self.pick([at], is_on) }
        self.anchor = Some(at);
        cx.notify();
    }

    fn up(&self) -> Option<Place> {
        self.crumbs.len().checked_sub(2).map(|i| self.crumbs[i].1.clone())
    }

    fn key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let row = self.current.and_then(|c| self.shown.iter().position(|i| *i == c));
        match e.keystroke.key.as_str() {
            "a" if e.keystroke.modifiers.secondary(cx) => self.pick(self.shown.clone(), true),
            "down" | "up" if !self.shown.is_empty() => {
                let to = match row {
                    None => 0,
                    Some(r) if e.keystroke.key == "down" => (r + 1).min(self.shown.len() - 1),
                    Some(r) => r.saturating_sub(1),
                };
                self.scroll.scroll_to_item(to, ScrollStrategy::Center);
                return self.preview(self.shown[to], cx);
            }
            "enter" => return self.current.into_iter().for_each(|c| self.open(c, cx)),
            "space" => {
                if let Some(c) = self.current {
                    let is_on = !self.picked.contains(&c);
                    self.pick([c], is_on);
                    self.anchor = Some(c);
                }
            }
            "backspace" => return self.up().into_iter().for_each(|p| cx.emit(Ask::Go(p))),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn verify(&mut self, cx: &mut Context<Self>) {
        let Some(Place::Archive(id, _)) = self.place.clone() else { return };
        self.is_verifying = true;
        let game = self.game.clone();
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| game.verify(&id)) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.is_verifying = false;
                this.verified = Some(result.unwrap_or_else(|why| vec![format!("{why:#}")]));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn extract(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.crumbs.last().map(|c| c.0.clone()) else { return };
        let is_filtered = self.is_filtered(cx);
        let list: Vec<usize> = match () {
            _ if !self.picked.is_empty() => self.picked.iter().copied().collect(),
            _ if is_filtered => self.shown.clone(),
            _ => Vec::new(),
        };
        let items: Vec<(String, Item)> = list.iter().map(|i| (self.items[*i].name.clone(), self.items[*i].clone())).collect();
        let label = match &items[..] {
            [] => name.clone(),
            [(one, _)] => one.clone(),
            _ => format!("{} {} items of {name}", ui::count(items.len()), if self.picked.is_empty() { "filtered" } else { "selected" }),
        };
        let place = if items.is_empty() { self.place.clone() } else { None };
        cx.emit(Ask::Extract(Target { name, label, items, place, skip: String::new() }));
    }

    fn is_filtered(&self, cx: &App) -> bool {
        !self.filter.read(cx).value().trim().is_empty()
    }

    fn top(&self, cx: &mut Context<Self>) -> Div {
        let last = self.crumbs.len().saturating_sub(1);
        let crumbs = self.crumbs.iter().enumerate().flat_map(|(i, (name, place))| {
            let place = place.clone();
            let crumb = div()
                .id(("crumb", i))
                .px(px(5.))
                .py(px(3.))
                .rounded(px(4.))
                .max_w(px(260.))
                .truncate()
                .cursor_pointer()
                .text_color(rgb(if i == last { FG } else { FG_2 }))
                .when(i == last, |d| d.font_weight(FontWeight::SEMIBOLD))
                .hover(|d| d.bg(rgba(HOVER)).text_color(rgb(FG)))
                .child(SharedString::from(name.clone()))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Ask::Go(place.clone()))));
            [(i > 0).then(|| div().flex_none().text_color(rgb(FG_3)).child("/").into_any_element()), Some(crumb.into_any_element())].into_iter().flatten()
        });
        let label = match () {
            _ if !self.picked.is_empty() => format!("Extract {} selected", ui::count(self.picked.len())),
            _ if self.is_filtered(cx) => format!("Extract {} shown", ui::count(self.shown.len())),
            _ => "Extract".into(),
        };
        let up = self.up();
        row()
            .flex_none()
            .w_full()
            .gap(px(10.))
            .px(px(10.))
            .py(px(8.))
            .min_h(px(46.))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(row().flex_1().min_w_0().gap(px(2.)).overflow_hidden().child(btn("up", "").icon("up").small().ghost().off(up.is_none()).tip("Up (Backspace)").on_click(cx.listener(move |_, _, _, cx| up.iter().for_each(|p| cx.emit(Ask::Go(p.clone())))))).children(crumbs))
            .child(
                row()
                    .flex_none()
                    .gap(px(6.))
                    .child(div().w(px(170.)).child(Input::new(&self.filter).small().cleanable(true)))
                    .child(btn("search-here", "Search here").icon("search").small().tip("Search inside this folder").on_click(cx.listener(|_, _, _, cx| cx.emit(Ask::SearchHere))))
                    .child(btn("extract", label).icon("download").small().look(if self.picked.is_empty() { Look::Normal } else { Look::Primary }).off(self.items.is_empty() || self.picked.is_empty() && self.shown.is_empty()).on_click(cx.listener(|this, _, _, cx| this.extract(cx)))),
            )
    }

    fn summary(&self, info: &ArchiveInfo, cx: &mut Context<Self>) -> Div {
        let verified = self.verified.as_ref().map(|bad| {
            let text = if bad.is_empty() { "Signature is valid. This archive is unchanged.".to_owned() } else { bad.iter().take(3).cloned().collect::<Vec<_>>().join(" ") };
            let (label, color) = if bad.is_empty() { ("Signature valid", GREEN) } else { ("Signature problem", RED) };
            badge(label, color).id("verified").tooltip(tip(text))
        });
        row()
            .flex_none()
            .w_full()
            .gap(px(10.))
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgb(BG_1))
            .text_size(px(12.))
            .child(badge("RPF9", ACCENT_2))
            .child(if info.crypt != 0 { badge("", AMBER).gap(px(4.)).child(icon("lock", 10.).text_color(rgb(AMBER))).child("Encrypted TOC") } else { badge("Not encrypted", FG_2) })
            .child(muted(format!("{} entries", ui::count(info.entries))))
            .child(muted(ui::bytes(info.size)))
            .child(muted(format!("id {:016x}", info.id)).font_family(MONO))
            .child(grow())
            .children(verified)
            .when(info.is_signed, |d| d.child(btn("verify", "Check signature").icon("shield").small().ghost().busy(self.is_verifying).off(self.is_verifying).on_click(cx.listener(|this, _, _, cx| this.verify(cx)))))
    }

    fn head(&self, widths: f32, cx: &mut Context<Self>) -> Div {
        let (key, up) = self.sort;
        let shown = self.shown.iter().filter(|i| self.picked.contains(i)).count();
        let all = !self.shown.is_empty() && shown == self.shown.len();
        let one = |id: &'static str, label: &'static str, k: Sort, cx: &mut Context<Self>| {
            let arrow = if key != k { "" } else if up { " ↑" } else { " ↓" };
            div().id(id).px(px(6.)).cursor_pointer().hover(|d| d.text_color(rgb(FG_1))).child(format!("{label}{arrow}")).on_click(cx.listener(move |this, _, _, cx| this.sort_by(k, cx)))
        };
        row()
            .flex_none()
            .w_full()
            .h(px(30.))
            .px(px(8.))
            .border_b_1()
            .border_color(rgb(LINE))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(FG_3))
            .child(row().id("all").flex_none().w(px(28.)).h_full().pl(px(6.)).cursor_pointer().tooltip(tip("Select everything in the list (Ctrl+A)")).child(tick(if shown > 0 && !all { None } else { Some(all) })).on_click(cx.listener(move |this, _, _, cx| {
                this.pick(this.shown.clone(), !all);
                cx.notify();
            })))
            .child(one("name", "NAME", Sort::Name, cx).flex_1().min_w_0())
            .child(one("type", "TYPE", Sort::Type, cx).flex_none().w(px(widths)))
            .child(one("size", "SIZE", Sort::Size, cx).flex_none().w(px(100.)).text_right())
            .child(one("stored", "STORED", Sort::Stored, cx).flex_none().w(px(100.)).text_right())
            .child(div().flex_none().w(px(150.)).pl(px(14.)).child("STORAGE"))
    }

    fn line(&self, at: usize, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let item = &self.items[at];
        let (name, color) = kind_icon(item);
        let size = match &item.texture {
            Some(t) => format!("{}×{}", t.width, t.height),
            None if item.kind == Kind::Folder && item.size == 0 => String::new(),
            None => ui::bytes(item.size),
        };
        let entry = item.entry.as_ref();
        let badges = entry.map(|e| {
            row()
                .gap(px(4.))
                .when(e.codec != "none", |d| d.child(badge(e.codec, FG_2)))
                .when(e.encrypted, |d| d.child(badge("", AMBER).id(("lock", at)).tooltip(tip("Encrypted")).child(icon("lock", 10.).text_color(rgb(AMBER)))))
                .when(e.virt > 0, |d| d.child(badge("rsc", TEAL).id(("rsc", at)).tooltip(tip("Resource: virtual and physical memory blocks"))))
        });
        let back = match () {
            _ if self.current == Some(at) => Some(rgba(SELECTED)),
            _ if self.picked.contains(&at) => Some(rgba(0xff5fa21f)),
            _ => None,
        };
        row()
            .id(("row", at))
            .w_full()
            .h(px(ROW))
            .px(px(8.))
            .when_some(back, |d, c| d.bg(c))
            .hover(move |d| if back.is_some() { d } else { d.bg(rgba(HOVER)) })
            .child(row().id(("tick", at)).flex_none().w(px(28.)).h_full().pl(px(6.)).child(tick(Some(self.picked.contains(&at)))).on_click(cx.listener(move |this, e, _, cx| {
                cx.stop_propagation();
                this.tick(at, e, cx);
            })))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .px(px(6.))
                    .gap(px(8.))
                    .child(icon(name, 15.).text_color(rgb(color)))
                    .child(div().id(("name", at)).min_w_0().truncate().when(!item.is_named, |d| d.font_family(MONO).text_size(px(12.)).text_color(rgb(FG_1)).tooltip(tip("The name of this file is not known, so it shows as its name hash"))).child(SharedString::from(item.name.clone()))),
            )
            .child(muted(type_of(item)).flex_none().w(px(width)).px(px(6.)).truncate())
            .child(div().flex_none().w(px(100.)).px(px(6.)).text_right().child(size))
            .child(muted(entry.map_or(String::new(), |e| ui::bytes(e.stored))).flex_none().w(px(100.)).px(px(6.)).text_right())
            .child(div().flex_none().w(px(150.)).pl(px(14.)).children(badges))
            .on_click(cx.listener(move |this, e, window, cx| this.click(at, e, window, cx)))
    }

    fn problem(&self, why: &SharedString, cx: &mut Context<Self>) -> Div {
        let needs_key = ["key", "encrypt", "IV"].iter().any(|w| why.contains(w));
        row().size_full().justify_center().p(px(40.)).child(
            row().items_start().gap(px(12.)).max_w(px(520.)).p(px(16.)).rounded(px(8.)).border_1().border_color(faint(RED, 0.3)).bg(faint(RED, 0.1)).child(icon("alert", 18.).text_color(rgb(RED))).child(
                column()
                    .gap(px(8.))
                    .min_w_0()
                    .child(div().font_weight(FontWeight::BOLD).child("This archive could not be opened."))
                    .child(div().text_color(rgb(FG_1)).child(why.clone()))
                    .when(needs_key, |d| d.child(row().child(btn("keys", "Load keys").icon("key").small().primary().on_click(cx.listener(|_, _, _, cx| cx.emit(Ask::Keys)))))),
            ),
        )
    }
}

impl Render for FileList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let longest = self.items.iter().filter_map(|i| i.texture.as_ref()).map(|t| t.format.len()).max().unwrap_or(0);
        let width = 110f32.max(longest as f32 * 8. + 20.);
        let hidden = self.picked.iter().filter(|i| !self.shown.contains(i)).take(1000).count();
        let body = match () {
            _ if self.place.is_none() => message("Pick a folder or archive on the left.").into_any_element(),
            _ if self.is_loading && self.items.is_empty() => waiting("Reading the table of contents").into_any_element(),
            _ if self.error.is_some() => {
                let why = self.error.clone().unwrap_or_default();
                self.problem(&why, cx).into_any_element()
            }
            _ => column()
                .size_full()
                .child(self.head(width, cx))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(uniform_list("files", self.shown.len(), cx.processor(move |this, range: std::ops::Range<usize>, _, cx| range.filter_map(|r| this.shown.get(r).copied()).collect::<Vec<_>>().into_iter().map(|at| this.line(at, width, cx)).collect::<Vec<_>>())).track_scroll(&self.scroll).size_full())
                        .when(self.shown.is_empty(), |d| d.child(div().absolute().size_full().child(message(if self.is_filtered(cx) { "Nothing matches this filter." } else { "This folder is empty." }))))
                        .vertical_scrollbar(&self.scroll),
                )
                .child(
                    foot()
                        .child(format!("{} items{}", ui::count(self.shown.len()), if self.is_filtered(cx) { format!(" match \"{}\"", self.filter.read(cx).value()) } else { String::new() }))
                        .when(!self.picked.is_empty(), |d| {
                            let more = if hidden > 0 { format!(", {} hidden by the filter", ui::count(hidden)) } else { String::new() };
                            d.child(div().text_color(rgb(FG_1)).child(format!("{} selected{more}", ui::count(self.picked.len())))).child(btn("clear", "Clear selection").small().ghost().on_click(cx.listener(|this, _, _, cx| {
                                this.picked.clear();
                                cx.notify();
                            })))
                        }),
                )
                .into_any_element(),
        };
        column()
            .size_full()
            .track_focus(&self.focus)
            .key_context("FileList")
            .on_key_down(cx.listener(|this, e, _, cx| this.key(e, cx)))
            .child(self.top(cx))
            .children(self.info.clone().map(|i| self.summary(&i, cx)))
            .child(div().flex_1().min_h_0().w_full().child(body))
    }
}
