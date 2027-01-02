//! The search panel, which takes the place of the list of files.
use crate::ask::{Ask, Spot, Target};
use crate::files::kind_icon;
use crate::preview::ScriptSets;
use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::Sizable;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement;
use rpfgame::{Game, Hit, Item, Match, Place, Progress, Query};
use std::collections::HashSet;
use std::ops::Range;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// More results than this are found and can be saved, but not shown.
const MOST_SHOWN: usize = 20_000;
const MATCHES_SHOWN: usize = 20;
const FILE_MANAGER: &str = if cfg!(windows) {
    "Open in Explorer"
} else if cfg!(target_os = "macos") {
    "Open in Finder"
} else {
    "Open in the file manager"
};

/// One line in the list of results.
#[derive(Clone, Copy)]
enum Line {
    File(usize),
    Match(usize, usize),
    More(usize),
}

pub struct Finder {
    game: Arc<Game>,
    scripts: Arc<ScriptSets>,
    text: Entity<InputState>,
    include: Entity<InputState>,
    exclude: Entity<InputState>,
    most_size: Entity<InputState>,
    query: Query,
    /// Where the search starts. Nothing means everything that is open.
    start: Option<(String, Place)>,
    here: Option<(String, Place)>,
    /// What goes in front of the paths in the results.
    before: String,
    results: Vec<Arc<Hit>>,
    raw: Vec<Arc<Hit>>,
    lines: Vec<Line>,
    /// The paths of the results that only show their name.
    closed: HashSet<String>,
    progress: Option<Arc<Progress>>,
    phase: SharedString,
    counts: (usize, usize),
    failed: usize,
    bytes: u64,
    since: Instant,
    elapsed: Duration,
    error: Option<SharedString>,
    skip: String,
    scroll: UniformListScrollHandle,
    task: Option<Task<()>>,
    _enter: Subscription,
}

impl EventEmitter<Ask> for Finder {}

fn spot_of(found: Option<&Match>) -> Option<Spot> {
    found.and_then(|m| m.at.map(Spot::Code).or((m.line > 0).then_some(Spot::Line(m.line))))
}

impl Finder {
    pub fn new(game: Arc<Game>, scripts: Arc<ScriptSets>, window: &mut Window, cx: &mut Context<Self>) -> Finder {
        let input = |text: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(text));
        let text = input("Part of a name or path, for example vehicles.meta", window, cx);
        let most_size = input("", window, cx);
        most_size.update(cx, |m, cx| m.set_value("64", window, cx));
        let enter = cx.subscribe(&text, |this: &mut Self, _, e: &InputEvent, cx| {
            if let InputEvent::PressEnter { .. } = e {
                this.search(cx);
            }
        });
        Finder {
            game,
            scripts,
            text,
            include: input("*.xml, *.meta, data/**", window, cx),
            exclude: input("*.zbn, audio/**", window, cx),
            most_size,
            query: Query { most_per_file: 50, deep: true, nested: true, ..Query::default() },
            start: None,
            here: None,
            before: String::new(),
            results: Vec::new(),
            raw: Vec::new(),
            lines: Vec::new(),
            closed: HashSet::new(),
            progress: None,
            phase: SharedString::default(),
            counts: (0, 0),
            failed: 0,
            bytes: 0,
            since: Instant::now(),
            elapsed: Duration::ZERO,
            error: None,
            skip: String::new(),
            scroll: UniformListScrollHandle::new(),
            task: None,
            _enter: enter,
        }
    }

    pub fn use_scripts(&mut self, scripts: Arc<ScriptSets>) {
        self.scripts = scripts;
    }

    pub fn set_here(&mut self, here: Option<(String, Place)>) {
        self.here = here;
    }

    pub fn start_here(&mut self, cx: &mut Context<Self>) {
        self.start = self.here.clone();
        cx.notify();
    }

    /// Forgets results of something that is not open any more.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.stop();
        (self.task, self.progress, self.start) = (None, None, None);
        (self.results, self.raw, self.lines) = Default::default();
        self.phase = SharedString::default();
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |t, cx| t.focus(window, cx));
    }

    fn stop(&self) {
        self.progress.iter().for_each(|p| p.stop());
    }

    fn set_in_files(&mut self, is_on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.query.in_files = is_on;
        let text = if is_on { "Text, hash or native to find inside files, for example 0x0EE2DFB2" } else { "Part of a name or path, for example vehicles.meta" };
        self.text.update(cx, |t, cx| t.set_placeholder(text, window, cx));
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.stop();
        let value = |i: &Entity<InputState>, cx: &App| i.read(cx).value().to_string();
        let (include, exclude) = (value(&self.include, cx), value(&self.exclude, cx));
        let is_filtered = !include.trim().is_empty() || !exclude.trim().is_empty();
        let size: f64 = value(&self.most_size, cx).trim().parse().unwrap_or(0.);
        let query = Query { text: value(&self.text, cx), include, exclude: exclude.clone(), most_size: (size * 1_048_576.) as u64, ..self.query.clone() };
        (self.error, self.skip) = (None, exclude);
        if query.text.is_empty() && (query.in_files || !is_filtered) {
            self.error = Some(if is_filtered { "Type something to search for, or choose \"In file names\" to list every file that your filters let through." } else { "Type something to search for." }.into());
            return cx.notify();
        }
        (self.results, self.raw, self.lines, self.closed) = Default::default();
        (self.counts, self.failed, self.bytes) = ((0, 0), 0, 0);
        (self.since, self.phase) = (Instant::now(), "Collecting files".into());
        let progress = Arc::new(Progress::default());
        self.progress = Some(progress.clone());
        self.before = self.start.as_ref().and_then(|s| s.0.rsplit_once('/')).map_or(String::new(), |s| format!("{}/", s.0));
        let place = self.start.as_ref().map(|s| s.1.clone());
        let found = Arc::new(Mutex::new(Vec::new()));
        let (game, sets, thread, list) = (self.game.clone(), self.scripts.clone(), progress.clone(), found.clone());
        let work = cx.background_executor().spawn(async move {
            rpfgame::guard(|| {
                let files = rpfgame::collect(&game, place.as_ref(), &query, &thread)?;
                let lists = (query.in_files && files.iter().any(|f| f.1.is_script())).then(|| {
                    thread.say("Loading the names of natives");
                    sets.lists(&game)
                });
                thread.say("Searching");
                rpfgame::search(&game, &files, &query, lists.as_deref(), &thread, &|hit| list.lock().unwrap().push(Arc::new(hit)))
            })
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let mut work = std::pin::pin!(work);
            loop {
                // the list fills while the search goes on
                let result = futures_lite::future::or(async { Some(work.as_mut().await) }, async {
                    cx.background_executor().timer(Duration::from_millis(120)).await;
                    None
                })
                .await;
                let is_done = result.is_some();
                let is_gone = this.update(cx, |this, cx| {
                    let (raw, hits): (Vec<_>, Vec<_>) = found.lock().unwrap().drain(..).partition(|h: &Arc<Hit>| h.is_raw);
                    this.raw.extend(raw);
                    this.results.extend(hits);
                    if is_done {
                        this.results.sort_by(|a, b| rpfgame::natural(&a.path, &b.path));
                    }
                    (this.counts, this.failed) = (progress.counts(), progress.failed.load(Ordering::Relaxed));
                    (this.bytes, this.elapsed) = (progress.bytes.load(Ordering::Relaxed), this.since.elapsed());
                    let step = progress.step();
                    if !step.is_empty() {
                        this.phase = step.into();
                    }
                    if let Some(result) = result {
                        this.phase = if progress.is_stopped() { "Stopped" } else { "Done" }.into();
                        this.progress = None;
                        this.error = result.err().map(|why| format!("{why:#}").into());
                    }
                    this.arrange();
                    cx.notify();
                });
                if is_done || is_gone.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn arrange(&mut self) {
        self.lines.clear();
        for (i, hit) in self.results.iter().enumerate().take(MOST_SHOWN) {
            self.lines.push(Line::File(i));
            if self.closed.contains(&hit.path) {
                continue;
            }
            self.lines.extend((0..hit.matches.len().min(MATCHES_SHOWN)).map(|m| Line::Match(i, m)));
            if hit.matches.len() > MATCHES_SHOWN {
                self.lines.push(Line::More(i));
            }
        }
    }

    fn open(&self, hit: &Hit, found: Option<&Match>, cx: &mut Context<Self>) {
        let spot = spot_of(found);
        match &hit.item.place {
            Some(place) if spot.is_none() => cx.emit(Ask::Go(place.clone())),
            _ => cx.emit(Ask::Show(self.full(&hit.path), hit.item.clone(), spot)),
        }
    }

    /// What a right click on a result shows.
    fn menu(&self, hit: &Arc<Hit>, found: Option<&Match>, cx: &mut Context<Self>) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let (view, hit, found) = (cx.entity(), hit.clone(), found.cloned());
        move |menu, _, _| {
            let item = |label: &'static str, run: fn(&Finder, &Hit, Option<&Match>, &mut Context<Finder>)| {
                let (view, hit, found) = (view.clone(), hit.clone(), found.clone());
                PopupMenuItem::new(label).on_click(move |_, _, cx| view.update(cx, |this, cx| run(this, &hit, found.as_ref(), cx)))
            };
            menu.when(hit.item.place.is_none(), |m| m.item(item("Open", |this, hit, found, cx| this.open(hit, found, cx))))
                .item(item("Open in Browse", |this, hit, found, cx| match &hit.item.place {
                    Some(place) => cx.emit(Ask::Go(place.clone())),
                    None => cx.emit(Ask::Browse(this.full(&hit.path), hit.item.clone(), spot_of(found))),
                }))
                .item(item(FILE_MANAGER, |this, hit, _, cx| cx.reveal_path(&this.game.on_disk(&hit.item))))
        }
    }

    /// A path in the results starts at the place of the search.
    fn full(&self, path: &str) -> String {
        format!("{}{path}", self.before)
    }

    /// A found folder with found files in it stands for those files, not for everything in it.
    fn extract(&self, cx: &mut Context<Self>) {
        let partly: HashSet<&str> = self.results.iter().filter(|h| h.item.place.is_none()).flat_map(|h| h.path.match_indices('/').map(|(i, _)| &h.path[..i])).collect();
        let items: Vec<(String, Item)> = self.results.iter().filter(|h| !partly.contains(h.path.as_str())).map(|h| (h.path.clone(), h.item.clone())).collect();
        cx.emit(Ask::Extract(Target { name: "search_results".into(), label: "the search results".into(), items, place: None, skip: self.skip.clone() }));
    }

    fn form(&self, cx: &mut Context<Self>) -> Div {
        let q = &self.query;
        let start = self.start.as_ref().map(|s| s.0.clone());
        let label = start.clone().unwrap_or("Everything that is open".into());
        let is_here = self.here.as_ref().map(|h| &h.0) == start.as_ref();
        let field = |label: &'static str, input: &Entity<InputState>| column().flex_1().min_w(px(150.)).gap(px(4.)).text_size(px(11.5)).text_color(rgb(FG_2)).child(label).child(Input::new(input).small());
        let switch = |id: &'static str, label: &'static str, tip_: &'static str, is_on: bool, set: fn(&mut Query), cx: &mut Context<Self>| {
            check(id, label, is_on).when(!tip_.is_empty(), |d| d.tooltip(tip(tip_))).on_click(cx.listener(move |this, _, _, cx| {
                set(&mut this.query);
                cx.notify();
            }))
        };
        column()
            .flex_none()
            .w_full()
            .px(px(14.))
            .py(px(12.))
            .gap(px(10.))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(12.))
                    .text_size(px(12.))
                    .child(
                        modes()
                            .child(mode("names", "In file names", !q.in_files).on_click(cx.listener(|this, _, window, cx| this.set_in_files(false, window, cx))))
                            .child(mode("contents", "In file contents", q.in_files).on_click(cx.listener(|this, _, window, cx| this.set_in_files(true, window, cx)))),
                    )
                    .child(
                        row()
                            .min_w_0()
                            .gap(px(6.))
                            .child(muted("Search in"))
                            .child(badge("", ACCENT_2).id("start").max_w(px(340.)).tooltip(tip(label.clone())).child(div().truncate().child(label)))
                            .when(start.is_some(), |d| {
                                d.child(btn("everything", "Use everything").small().ghost().on_click(cx.listener(|this, _, _, cx| {
                                    this.start = None;
                                    cx.notify();
                                })))
                            })
                            .when(!is_here && self.here.is_some(), |d| d.child(btn("here", "Use current folder").small().ghost().on_click(cx.listener(|this, _, _, cx| this.start_here(cx))))),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .h(px(40.))
                    .gap(px(10.))
                    .pl(px(12.))
                    .pr(px(6.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(LINE_2))
                    .bg(rgb(BG_1))
                    .child(icon("search", 16.))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.text).appearance(false).bordered(false)))
                    .child(switch("case", "Aa", "Match upper and lower case exactly", q.match_case, |q| q.match_case = !q.match_case, cx).font_family(MONO).text_size(px(12.)))
                    .child(switch("regex", ".*", "Regular expression", q.is_regex, |q| q.is_regex = !q.is_regex, cx).font_family(MONO).text_size(px(12.)))
                    .child(match &self.progress {
                        Some(_) => btn("stop", "Stop").icon("x").on_click(cx.listener(|this, _, _, _| this.stop())),
                        None => btn("go", "Search").primary().on_click(cx.listener(|this, _, _, cx| this.search(cx))),
                    }),
            )
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .items_end()
                    .gap(px(10.))
                    .child(field("Files to include", &self.include))
                    .child(field("Files or folders to leave out", &self.exclude))
                    .when(q.in_files, |d| d.child(field("Max file size (MB)", &self.most_size).flex_none().w(px(120.))))
                    .child(
                        column()
                            .flex_none()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .child(switch("deep", "Include subfolders", "", q.deep, |q| q.deep = !q.deep, cx))
                            .child(switch("nested", "Look inside nested archives", "", q.nested, |q| q.nested = !q.nested, cx)),
                    ),
            )
    }

    fn status(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.phase.is_empty() {
            return None;
        }
        let (done, total) = self.counts;
        let is_busy = self.progress.is_some();
        let matches: usize = self.results.iter().map(|h| h.matches.len()).sum();
        let found = self.results.len();
        let bold = |n: usize| div().font_weight(FontWeight::BOLD).child(ui::count(n));
        let line = row()
            .w_full()
            .flex_wrap()
            .gap_x(px(12.))
            .gap_y(px(4.))
            .px(px(14.))
            .py(px(7.))
            .bg(rgb(BG_1))
            .text_size(px(12.))
            .when(is_busy, |d| d.child(spinner(13.)))
            .child(self.phase.clone())
            .when(total > 0, |d| d.child(muted(format!("{} of {} files", ui::count(done), ui::count(total)))))
            .when(self.bytes > 0, |d| d.child(muted(format!("{} read", ui::bytes(self.bytes)))))
            .child(muted(ui::duration(self.elapsed)))
            .child(grow())
            .child(row().gap(px(4.)).child(bold(found)).child(if self.query.in_files { "files," } else { "results" }).when(self.query.in_files, |d| d.child(bold(matches)).child("matches")))
            .when(self.failed > 0, |d| d.child(badge(format!("{} unreadable", ui::count(self.failed)), RED)))
            .when(found > MOST_SHOWN, |d| d.child(badge(format!("The list shows the first {}", ui::count(MOST_SHOWN)), AMBER)))
            .when(!is_busy && found > 0, |d| d.child(btn("extract-found", "Extract results").icon("download").small().tip("Save everything that was found").on_click(cx.listener(|this, _, _, cx| this.extract(cx)))));
        let part = if total > 0 { done as f32 / total as f32 } else { 0. };
        Some(column().flex_none().w_full().border_b_1().border_color(rgb(LINE)).child(line).when(is_busy && total > 0, |d| d.child(div().w_full().h(px(2.)).bg(rgb(BG_3)).child(div().h_full().w(relative(part)).bg(rgb(ACCENT))))))
    }

    fn line(&self, line: Line, cx: &mut Context<Self>) -> AnyElement {
        match line {
            Line::File(i) => {
                let hit = self.results[i].clone();
                let (name, color) = kind_icon(&hit.item);
                let has_matches = !hit.matches.is_empty();
                let turn = if self.closed.contains(&hit.path) { 0. } else { 0.25 };
                let menu = self.menu(&hit, None, cx);
                let folder = hit.path.rsplit_once('/').map_or("", |p| p.0).to_owned();
                let (one, two) = (hit.clone(), hit.clone());
                row()
                    .id(("hit", i))
                    .group("hit")
                    .w_full()
                    .h(px(26.))
                    .gap(px(7.))
                    .px(px(14.))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgba(HOVER)))
                    .when(has_matches, |d| d.child(icon("chevron", 11.).text_color(rgb(FG_3)).with_transformation(Transformation::rotate(percentage(turn)))))
                    .child(icon(name, 14.).text_color(rgb(color)))
                    .child(div().flex_none().max_w(px(420.)).truncate().font_weight(FontWeight::MEDIUM).child(SharedString::from(hit.item.name.clone())))
                    .child(muted(folder).flex_1().min_w_0().truncate().text_size(px(11.5)))
                    .when(has_matches, |d| d.child(badge(format!("{}{}", hit.matches.len(), if hit.more { "+" } else { "" }), FG_2)))
                    .child(div().opacity(0.).group_hover("hit", |d| d.opacity(1.)).child(btn(("open-hit", i), "Open").small().ghost().on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open(&one, None, cx);
                    }))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !has_matches {
                            return this.open(&two, None, cx);
                        }
                        if !this.closed.remove(&two.path) {
                            this.closed.insert(two.path.clone());
                        }
                        this.arrange();
                        cx.notify();
                    }))
                    .context_menu(menu)
                    .into_any_element()
            }
            Line::Match(i, m) => {
                let hit = self.results[i].clone();
                let found = hit.matches[m].clone();
                let menu = self.menu(&hit, Some(&found), cx);
                let text = StyledText::new(found.preview.clone()).with_highlights([(Range { start: found.span.start, end: found.span.end }, HighlightStyle { background_color: Some(faint(AMBER, 0.3)), color: Some(rgb(FG).into()), ..HighlightStyle::default() })].into_iter().filter(|h| h.0.start < h.0.end));
                row()
                    .id(("match", i * 1000 + m))
                    .w_full()
                    .h(px(26.))
                    .gap(px(12.))
                    .pl(px(46.))
                    .pr(px(14.))
                    .cursor_pointer()
                    .text_color(rgb(FG_1))
                    .font_family(MONO)
                    .text_size(px(12.))
                    .hover(|d| d.bg(rgba(HOVER)))
                    .child(div().flex_none().w(px(44.)).text_right().text_color(rgb(FG_3)).child(if found.at.is_none() && found.line > 0 { found.line.to_string() } else { String::new() }))
                    .child(div().flex_1().min_w_0().truncate().child(text))
                    .on_click(cx.listener(move |this, _, _, cx| this.open(&hit, Some(&found), cx)))
                    .context_menu(menu)
                    .into_any_element()
            }
            Line::More(i) => {
                let hit = &self.results[i];
                muted(format!("{}{} more matches. Open the file to see them all.", hit.matches.len() - MATCHES_SHOWN, if hit.more { "+" } else { "" })).h(px(26.)).pl(px(46.)).text_size(px(11.5)).into_any_element()
            }
        }
    }

    fn empty(&self) -> Div {
        if !self.phase.is_empty() {
            return message(if self.progress.is_some() { "" } else { "Nothing found." });
        }
        column().w_full().px(px(20.)).py(px(30.)).gap(px(10.)).text_color(rgb(FG_2))
            .child("Search the names or the contents of every file in the open archives, nested archives included.")
            .child("To list files by the include and leave out patterns alone, choose In file names and keep the search text empty. Everything that is found can be extracted at once.")
            .child("Patterns: * is any text within one folder, ** is any number of folders, ? is one character. A pattern without / checks only the file name.")
    }
}

impl Render for Finder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let raw = (!self.raw.is_empty()).then(|| {
            let n = self.raw.len();
            let text = format!("{} {}{} the same bytes somewhere, but the app cannot show the hash in there. That is often a coincidence.", ui::count(n), if self.results.is_empty() { "" } else { "more " }, if n == 1 { "file has" } else { "files have" });
            row().flex_none().w_full().gap(px(10.)).px(px(14.)).py(px(6.)).border_b_1().border_color(rgb(LINE)).text_size(px(12.)).child(muted(text).flex_1().min_w_0()).child(btn("show-raw", "Show them").small().on_click(cx.listener(|this, _, _, cx| {
                this.results.append(&mut this.raw);
                this.arrange();
                cx.notify();
            })))
        });
        let list = uniform_list("results", self.lines.len(), cx.processor(|this, range: Range<usize>, _, cx| range.filter_map(|i| this.lines.get(i).copied()).collect::<Vec<_>>().into_iter().map(|l| this.line(l, cx)).collect::<Vec<_>>())).track_scroll(&self.scroll).size_full();
        column()
            .size_full()
            .child(self.form(cx))
            .children(self.error.clone().map(|e| row().flex_none().w_full().gap(px(8.)).px(px(14.)).py(px(8.)).bg(faint(RED, 0.1)).text_color(rgb(RED)).child(icon("alert", 14.).text_color(rgb(RED))).child(e)))
            .children(self.status(cx))
            .children(raw)
            .child(div().relative().flex_1().min_h_0().w_full().child(if self.lines.is_empty() { self.empty().into_any_element() } else { list.into_any_element() }).vertical_scrollbar(&self.scroll))
    }
}

