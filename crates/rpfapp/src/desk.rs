//! The whole window: folders on the left, files in the middle, one file on the right.
use crate::ask::{Ask, Spot};
use crate::dialogs::{Dialog, ExtractChoice, ModelChoice};
use crate::files::{FileList, kind_icon};
use crate::finder::Finder;
use crate::gfx_view::{Close, GfxView};
use crate::preview::{Preview, ScriptSets};
use crate::settings::Settings;
use crate::ui::{self, *};
use crate::video_view::FullVideo;
use crate::update;
use gpui::{prelude::*, *};
use gpui_component::input::{GoToDefinition, InputEvent, InputState};
use gpui_component::notification::Notification;
use gpui_component::scroll::ScrollableElement;
use gpui_component::{TitleBar, WindowExt, h_resizable, resizable_panel};
use rpfgame::{Again, Game, Item, Kind, Names, Place, Progress};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

actions!(desk, [GoTo, SearchAll, Escape, Back, Forward, OpenFiles, OpenFolder, About, CloseWindow]);

/// How often the app looks for a new version.
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// So many menus stay as they were, for when they open again.
const MOST_MENUS: usize = 8;
const TREE_ROW: f32 = 26.;
/// The height of the bar at the top.
pub const BAR: f32 = 52.;
const HOME: &str = "https://github.com/sir-lord-pizza/Rpf9-Browser";

pub fn bind_keys(cx: &mut App) {
    let (go_to, search, back, forward) = if cfg!(target_os = "macos") { ("cmd-g", "cmd-shift-f", "cmd-[", "cmd-]") } else { ("ctrl-g", "ctrl-shift-f", "alt-left", "alt-right") };
    cx.bind_keys([
        KeyBinding::new(go_to, GoTo, None),
        KeyBinding::new(search, SearchAll, None),
        KeyBinding::new("escape", Escape, None),
        KeyBinding::new("f12", GoToDefinition, Some("Input")),
        KeyBinding::new(back, Back, None),
        KeyBinding::new(forward, Forward, None),
    ]);
}

#[derive(Default)]
pub enum Updating {
    #[default]
    Nothing,
    Checking,
    Found(update::Update),
    Installing,
    /// The new version is in place, and runs after a restart.
    Ready(update::Update, PathBuf),
}

pub enum NameState {
    Waiting,
    Loading,
    /// The number of file names and of hash names.
    Ready(usize, usize),
}

/// Long work that the user started.
pub struct Job {
    pub name: SharedString,
    pub progress: Arc<Progress>,
    _task: Task<()>,
}

/// One line of the folders on the left.
struct Line {
    item: Item,
    place: Option<Place>,
    depth: usize,
    is_open: bool,
    is_loading: bool,
    can_open: bool,
}

/// What was open at some moment, for the way back.
#[derive(Clone, Default, PartialEq)]
struct Visit {
    place: Option<Place>,
    path: Option<String>,
    is_searching: bool,
    /// The menu that was open over the rest.
    menu: Option<String>,
}

pub struct Desk {
    pub game: Arc<Game>,
    pub scripts: Arc<ScriptSets>,
    pub settings: Settings,
    roots: Vec<Item>,
    kids: HashMap<Place, Option<Vec<Item>>>,
    unfolded: HashSet<Place>,
    tree_scroll: UniformListScrollHandle,
    place: Option<Place>,
    visits: Vec<Visit>,
    visit: usize,
    files: Entity<FileList>,
    finder: Entity<Finder>,
    preview: Entity<Preview>,
    is_searching: bool,
    /// The menus that were opened, by their path.
    menus: Vec<(String, Entity<GfxView>)>,
    menu: Option<String>,
    pub dialog: Option<Dialog>,
    pub names: NameState,
    pub job: Option<Job>,
    pub updating: Updating,
    pub path: Entity<InputState>,
    pub url: Entity<InputState>,
    pub path_error: Option<SharedString>,
    pub extract: ExtractChoice,
    pub models: ModelChoice,
    pub names_changed: bool,
    /// Paths that wait for an answer, because something with the same name is open.
    pub waiting: Vec<PathBuf>,
    first: Option<String>,
    focus: FocusHandle,
    /// The video fills the whole screen.
    is_full: bool,
    opening: Option<Task<()>>,
    naming: Option<Task<()>>,
    /// How often names were loaded.
    names_asked: Arc<AtomicUsize>,
    _updates: Option<Task<()>>,
    _events: Vec<Subscription>,
}

impl Desk {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Desk {
        let settings = Settings::load();
        let (game, scripts) = (Arc::new(Game::new()), Arc::<ScriptSets>::default());
        let files = cx.new(|cx| FileList::new(game.clone(), window, cx));
        let finder = cx.new(|cx| Finder::new(game.clone(), scripts.clone(), window, cx));
        let preview = cx.new(|_| Preview::new(game.clone(), scripts.clone()));
        let path = cx.new(|cx| InputState::new(window, cx).placeholder("levels.rpf/levels/americas/vehicles/vehicles_cars_pickup.rpf/kamacho.zft"));
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("Add a list by address (https://...)"));
        let events = vec![
            cx.subscribe_in(&files, window, |this, _, e, window, cx| this.answer(e, window, cx)),
            cx.subscribe_in(&finder, window, |this, _, e, window, cx| this.answer(e, window, cx)),
            cx.subscribe_in(&preview, window, |this, _, e, window, cx| this.answer(e, window, cx)),
            cx.subscribe_in(&path, window, |this, _, e: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.go_to_typed(window, cx);
                }
            }),
        ];
        let mut args = std::env::args_os().skip(1);
        let given = args.next().map(PathBuf::from);
        let mut this = Desk {
            extract: ExtractChoice::new(&settings),
            game,
            scripts,
            roots: Vec::new(),
            kids: HashMap::new(),
            unfolded: HashSet::new(),
            tree_scroll: UniformListScrollHandle::new(),
            place: None,
            visits: vec![Visit::default()],
            visit: 0,
            files,
            finder,
            preview,
            is_searching: false,
            menus: Vec::new(),
            menu: None,
            dialog: None,
            names: NameState::Waiting,
            job: None,
            updating: Updating::Nothing,
            path,
            url,
            path_error: None,
            models: ModelChoice::default(),
            names_changed: false,
            waiting: Vec::new(),
            first: args.next().map(|a| a.to_string_lossy().into_owned()),
            focus: cx.focus_handle(),
            is_full: false,
            opening: None,
            naming: None,
            names_asked: Arc::default(),
            _updates: None,
            _events: events,
            settings,
        };
        this.focus.focus(window, cx);
        if update::is_release() {
            this._updates = Some(cx.spawn_in(window, async move |this, cx| {
                while this.update_in(cx, |this, window, cx| this.check_update(false, window, cx)).is_ok() {
                    cx.background_executor().timer(UPDATE_EVERY).await;
                }
            }));
        }
        let last = given.map_or_else(|| this.settings.open.clone(), |g| vec![g]);
        let last: Vec<PathBuf> = last.into_iter().filter(|p| p.exists()).collect();
        if !last.is_empty() {
            // nothing is open yet, so only files with the same name as another one become a copy
            this.open(last, Some((Again::Copy, true)), window, cx);
        }
        this
    }

    fn answer(&mut self, ask: &Ask, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            Ask::Go(place) => self.go(place.clone(), window, cx),
            Ask::Show(path, item, spot) => self.show(path.clone(), item.clone(), spot.clone(), window, cx),
            Ask::Browse(path, item, spot) => self.browse(path.clone(), item.clone(), spot.clone(), window, cx),
            Ask::Menu(path, item) => self.open_menu(path.clone(), item, window, cx),
            Ask::Unselect => self.unselect(window, cx),
            Ask::Extract(target) => self.dialog = Some(Dialog::Extract(target.clone())),
            Ask::SearchHere => {
                self.finder.update(cx, |f, cx| f.start_here(cx));
                self.set_searching(true, window, cx);
            }
            Ask::Keys => self.dialog = Some(Dialog::Keys),
        }
        cx.notify();
    }

    pub fn say(&self, note: Notification, window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(note, cx);
    }

    // opening and closing

    pub fn ask_open(&mut self, is_folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: !is_folder, directories: is_folder, multiple: true, prompt: Some("Open".into()) };
        let asked = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => this.open(paths, None, window, cx),
                Ok(Err(why)) => this.say(Notification::error(format!("The window to pick something did not open: {why:#}")), window, cx),
                _ => {}
            });
        })
        .detach();
    }

    /// Opens these, one after the other. Without `again` it asks what to do with a name that is open already.
    pub fn open(&mut self, mut paths: Vec<PathBuf>, again: Option<(Again, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        let mut ready: Vec<(PathBuf, Again)> = Vec::new();
        let mut once = again;
        while !paths.is_empty() {
            let how = match once {
                _ if !self.game.is_open(&paths[0]) && !ready.iter().any(|r| r.0.file_name() == paths[0].file_name()) => Again::Skip,
                Some((how, for_all)) => {
                    once = once.filter(|_| for_all);
                    how
                }
                None => break,
            };
            ready.push((paths.remove(0), how));
        }
        self.dialog = None;
        if let Some(name) = paths.first().map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()) {
            self.dialog = Some(Dialog::Again(name, paths.len() - 1, false));
        }
        self.waiting = paths;
        // where the ones are that will be replaced
        let replaced = ready.iter().filter(|r| matches!(r.1, Again::Replace)).filter_map(|r| self.roots.iter().find(|x| Some(x.name.as_ref()) == r.0.file_name()));
        let replaced: Vec<(String, PathBuf)> = replaced.map(|r| (r.name.clone(), self.game.on_disk(r))).collect();
        let (game, before) = (self.game.clone(), self.opening.take());
        let had_keys = game.keys().is_some();
        self.opening = Some(cx.spawn_in(window, async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            let work = cx.background_executor().spawn(async move {
                let list: Vec<_> = ready.into_iter().map(|(path, how)| (path.clone(), rpfgame::guard(|| game.open(&path, how)))).collect();
                (list, game.list(&Place::Folder(String::new())).unwrap_or_default())
            });
            let (list, roots) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                for (name, path) in replaced {
                    this.forget_root(&name, window, cx);
                    this.settings = Settings::change(|s| s.open.retain(|p| *p != path));
                }
                let mut first = None;
                for (path, result) in list {
                    match result {
                        Ok(Some(name)) => {
                            first = first.or(Some(name));
                            let path = std::path::absolute(&path).unwrap_or(path);
                            this.settings = Settings::change(|s| {
                                s.open.retain(|p| *p != path);
                                s.open.push(path);
                            });
                        }
                        Ok(None) => {}
                        Err(why) => this.say(Notification::error(format!("{} could not be opened: {why:#}", path.display())), window, cx),
                    }
                }
                this.roots = roots;
                if !had_keys && this.game.keys().is_some() {
                    this.say(Notification::success("Keys loaded from the game executable. They are saved on this computer."), window, cx);
                }
                let opened = first.and_then(|n| this.roots.iter().find(|r| r.name == n).cloned());
                match opened.map(|r| (r.place.clone(), r)) {
                    Some((Some(place), _)) => this.go(place, window, cx),
                    Some((None, item)) => this.show(item.name.clone(), item, None, window, cx),
                    None => {}
                }
                if matches!(this.names, NameState::Waiting) && !this.roots.is_empty() {
                    this.load_names(window, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Lets go of everything that is shown or kept of a folder or file.
    fn forget_root(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_root = |path: &str| path.split('/').next() == Some(name);
        let is_in = |place: &Place| match place {
            Place::Folder(at) => is_root(at),
            Place::Archive(id, _) => is_root(&id.disk),
            Place::Store(disk) => is_root(disk),
        };
        self.roots.retain(|r| r.name != name);
        self.kids.retain(|p, _| !is_in(p));
        self.unfolded.retain(|p| !is_in(p));
        self.visits = vec![Visit::default()];
        self.visit = 0;
        self.finder.update(cx, |f, cx| f.clear(cx));
        let (gone, left) = std::mem::take(&mut self.menus).into_iter().partition(|m| is_root(&m.0));
        self.menus = left;
        gone.iter().for_each(|m: &(String, Entity<GfxView>)| m.1.update(cx, |v, cx| v.close(window, cx)));
        if self.preview.read(cx).path().is_some_and(is_root) {
            self.preview.update(cx, |p, cx| p.close(window, cx));
        }
        if self.place.as_ref().is_some_and(is_in) {
            self.place = None;
            self.files.update(cx, |f, cx| f.show(None, None, window, cx));
        }
        self.scripts.forget(name);
        cx.notify();
    }

    fn close_root(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.roots.iter().find(|r| r.name == name).map(|r| self.game.on_disk(r)) {
            self.settings = Settings::change(|s| s.open.retain(|p| *p != path));
        }
        self.forget_root(&name, window, cx);
        let game = self.game.clone();
        cx.background_executor().spawn(async move { game.close(&name) }).detach();
        cx.notify();
    }

    pub fn load_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.names = NameState::Loading;
        let (game, choice) = (self.game.clone(), self.settings.names.clone());
        let latest = self.names_asked.clone();
        let asked = latest.fetch_add(1, Ordering::Relaxed) + 1;
        let work = cx.background_executor().spawn(async move {
            let names = Names::load(&choice);
            let found = (names.files, names.hashes, names.problems);
            // someone can have chosen other lists in the meantime
            if latest.load(Ordering::Relaxed) == asked {
                game.take_names(names.engine);
            }
            found
        });
        self.naming = Some(cx.spawn_in(window, async move |this, cx| {
            let (files, hashes, problems) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.names = NameState::Ready(files, hashes);
                problems.into_iter().for_each(|p| this.say(Notification::warning(p), window, cx));
                // what was shown before has hashes in place of names
                this.scripts = Arc::default();
                let sets = this.scripts.clone();
                this.preview.update(cx, |p, _| p.use_scripts(sets.clone()));
                this.finder.update(cx, |f, _| f.use_scripts(sets));
                this.refresh(window, cx);
                if let Some(path) = this.first.take() {
                    this.go_to(path, window, cx);
                }
            });
        }));
        cx.notify();
    }

    /// Reads the folders and the list again, after new names or keys.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.kids.retain(|p, _| !matches!(p, Place::Archive(..)));
        // a folder in an archive can have another name now
        self.unfolded.retain(|p| !matches!(p, Place::Archive(_, at) if !at.is_empty()));
        self.unfolded.clone().into_iter().for_each(|p| self.load_kids(p, cx));
        if let Some(place) = self.place.clone() {
            self.files.update(cx, |f, cx| f.show(Some(place), None, window, cx));
        }
        cx.notify();
    }

    // moving around

    pub fn go(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.place = Some(place.clone());
        self.is_searching = false;
        self.reveal(place.clone(), cx);
        self.files.update(cx, |f, cx| f.show(Some(place), None, window, cx));
        self.note(cx);
        cx.notify();
    }

    /// Opens the folders on the way to a place.
    fn reveal(&mut self, place: Place, cx: &mut Context<Self>) {
        let (game, wanted) = (self.game.clone(), place.clone());
        let work = cx.background_executor().spawn(async move { game.trail(&wanted) });
        cx.spawn(async move |this, cx| {
            let trail = work.await;
            let _ = this.update(cx, |this, cx| {
                let path = trail.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join("/");
                if this.place.as_ref() == Some(&place) {
                    this.finder.update(cx, |f, _| f.set_here(Some((path, place))));
                }
                for (_, p) in trail {
                    if this.unfolded.insert(p.clone()) || !this.kids.contains_key(&p) {
                        this.load_kids(p, cx);
                    }
                }
                let lines = this.lines();
                if let Some(at) = lines.iter().position(|l| l.place.is_some() && l.place == this.place) {
                    this.tree_scroll.scroll_to_item(at, ScrollStrategy::Center);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_kids(&mut self, place: Place, cx: &mut Context<Self>) {
        self.kids.entry(place.clone()).or_insert(None);
        let (game, wanted) = (self.game.clone(), place.clone());
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| Ok((game.list(&wanted)?, game.leaves(&wanted)))) });
        cx.spawn(async move |this, cx| {
            // the list in the middle says why it can not be read
            let (list, leaves) = work.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                for leaf in leaves {
                    this.kids.entry(leaf).or_insert(Some(Vec::new()));
                }
                this.kids.insert(place, Some(list.into_iter().filter(|i| i.kind != Kind::File).collect()));
                cx.notify();
            });
        })
        .detach();
    }

    fn fold(&mut self, place: &Place, cx: &mut Context<Self>) {
        if !self.unfolded.remove(place) {
            self.unfolded.insert(place.clone());
            if !self.kids.contains_key(place) {
                self.load_kids(place.clone(), cx);
            }
        }
        cx.notify();
    }

    pub fn show(&mut self, path: String, item: Item, spot: Option<Spot>, window: &mut Window, cx: &mut Context<Self>) {
        let is_link = matches!(spot, Some(Spot::Link(_)));
        self.preview.update(cx, |p, cx| p.show(path.clone(), item, spot, window, cx));
        if is_link || self.is_searching || self.place.is_none() {
            self.follow(path, window, cx);
        }
        self.note(cx);
        cx.notify();
    }

    /// Opens a search result in its folder.
    fn browse(&mut self, path: String, item: Item, spot: Option<Spot>, window: &mut Window, cx: &mut Context<Self>) {
        self.is_searching = false;
        self.preview.update(cx, |p, cx| p.show(path.clone(), item, spot, window, cx));
        self.follow(path, window, cx);
        self.note(cx);
        cx.notify();
    }

    /// Shows the folder of a file in the list, without leaving the search.
    fn follow(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let game = self.game.clone();
        let (folder, name) = path.rsplit_once('/').map_or((String::new(), path.clone()), |p| (p.0.to_owned(), p.1.to_owned()));
        let work = cx.background_executor().spawn(async move { game.find(&folder).ok() });
        cx.spawn_in(window, async move |this, cx| {
            let Some((place, None)) = work.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.preview.read(cx).path() != Some(&path) {
                    return;
                }
                this.place = Some(place.clone());
                this.visits[this.visit].place = Some(place.clone());
                this.reveal(place.clone(), cx);
                this.files.update(cx, |f, cx| f.show(Some(place), Some(name), window, cx));
            });
        })
        .detach();
    }

    fn open_menu(&mut self, path: String, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = item.file.clone() else { return };
        // the one that was open last goes to the end
        match self.menus.iter().position(|m| m.0 == path) {
            Some(i) => {
                let known = self.menus.remove(i);
                self.menus.push(known);
            }
            None => {
                let view = cx.new(|cx| GfxView::new(self.game.clone(), file, item.name.clone(), path.clone(), window, cx));
                cx.subscribe_in(&view, window, |this, _, _: &Close, window, cx| this.close_menu(window, cx)).detach();
                self.menus.push((path.clone(), view));
                if self.menus.len() > MOST_MENUS {
                    self.menus.remove(0).1.update(cx, |v, cx| v.close(window, cx));
                }
            }
        }
        self.set_menu(Some(path), window, cx);
        self.note(cx);
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_menu(None, window, cx);
        self.note(cx);
    }

    fn set_menu(&mut self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.open_one() {
            old.update(cx, |v, cx| v.hide(cx));
        }
        self.menu = path;
        match self.open_one() {
            Some(new) => new.update(cx, |v, cx| v.take_focus(window, cx)),
            None => {
                self.menu = None;
                self.files.read(cx).focus_handle(cx).focus(window, cx);
            }
        }
        cx.notify();
    }

    /// The menu that is over the rest now.
    fn open_one(&self) -> Option<Entity<GfxView>> {
        self.menus.iter().find(|m| Some(&m.0) == self.menu.as_ref()).map(|m| m.1.clone())
    }

    fn unselect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preview.update(cx, |p, cx| p.close(window, cx));
        self.files.update(cx, |f, cx| f.select(None, cx));
        self.note(cx);
    }

    fn set_searching(&mut self, is_on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.is_searching = is_on;
        if is_on {
            self.finder.update(cx, |f, cx| f.focus(window, cx));
        }
        self.note(cx);
        cx.notify();
    }

    pub fn go_to_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.read(cx).value().trim().to_owned();
        if !path.is_empty() {
            self.go_to(path, window, cx);
        }
    }

    fn go_to(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let game = self.game.clone();
        let work = cx.background_executor().spawn(async move {
            rpfgame::guard(|| {
                let (place, item) = game.find(&path)?;
                Ok((game.path(&place), place, item))
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((at, place, item)) => {
                        (this.dialog, this.path_error) = (None, None);
                        this.place = Some(place.clone());
                        this.is_searching = false;
                        this.reveal(place.clone(), cx);
                        let name = item.as_ref().map(|i| i.name.clone());
                        this.files.update(cx, |f, cx| f.show(Some(place), name, window, cx));
                        match item {
                            Some(item) => {
                                let path = format!("{at}/{}", item.name);
                                this.show(path.clone(), item.clone(), None, window, cx);
                                if item.is_menu() {
                                    this.open_menu(path, &item, window, cx);
                                }
                            }
                            None => this.note(cx),
                        }
                    }
                    Err(why) if this.dialog.is_some() => this.path_error = Some(format!("{why:#}.").into()),
                    Err(why) => this.say(Notification::error(format!("{why:#}.")), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Remembers this moment for the way back.
    fn note(&mut self, cx: &mut Context<Self>) {
        let now = Visit { place: self.place.clone(), path: self.preview.read(cx).path().map(str::to_owned), is_searching: self.is_searching, menu: self.menu.clone() };
        if self.visits[self.visit] != now {
            self.visits.truncate(self.visit + 1);
            self.visits.push(now);
            self.visit += 1;
        }
    }

    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.visit.checked_add_signed(by).filter(|a| *a < self.visits.len() && (*a > 0 || self.visits[0].place.is_some())) else { return };
        if self.is_full {
            self.set_full(false, window, cx);
        }
        self.visit = at;
        let Visit { place, path, is_searching, menu } = self.visits[at].clone();
        if menu != self.menu {
            self.set_menu(menu, window, cx);
        }
        self.is_searching = is_searching;
        let Some(place) = place else { return cx.notify() };
        self.place = Some(place.clone());
        self.reveal(place.clone(), cx);
        let name = path.as_ref().and_then(|p| p.rsplit('/').next()).map(str::to_owned);
        self.files.update(cx, |f, cx| f.show(Some(place), name, window, cx));
        let game = self.game.clone();
        let Some(path) = path else {
            self.preview.update(cx, |p, cx| p.close(window, cx));
            return cx.notify();
        };
        let wanted = path.clone();
        let work = cx.background_executor().spawn(async move { game.find(&wanted).ok() });
        cx.spawn_in(window, async move |this, cx| {
            if let Some((_, Some(item))) = work.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    // the way back can be further by now
                    if this.visit == at {
                        this.preview.update(cx, |p, cx| p.show(path, item, None, window, cx));
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    // long work

    /// Runs `work` on other threads, and `done` in the window after that. Only one of these runs at a time.
    pub fn run<T: Send + 'static>(&mut self, name: &str, work: impl FnOnce(&Progress) -> T + Send + 'static, done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let progress = Arc::new(Progress::default());
        let thread = progress.clone();
        let work = cx.background_executor().spawn(async move { work(&thread) });
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.job = None;
                done(this, result, window, cx);
                cx.notify();
            });
        });
        self.job = Some(Job { name: name.to_owned().into(), progress, _task: task });
        cx.spawn(async move |this, cx| {
            let is_busy = |this: &mut Self, cx: &mut Context<Self>| {
                cx.notify();
                this.job.is_some()
            };
            while this.update(cx, is_busy).is_ok_and(|b| b) {
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
        cx.notify();
    }

    /// A failed check is only worth a message when someone asked for it.
    pub fn check_update(&mut self, is_asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.updating, Updating::Nothing) {
            return;
        }
        self.updating = Updating::Checking;
        let work = cx.background_executor().spawn(async { update::check() });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updating = Updating::Nothing;
                match result {
                    Ok(Some(found)) => {
                        this.updating = Updating::Found(found);
                        if this.settings.updates_itself {
                            this.install_update(window, cx);
                        }
                    }
                    Ok(None) if is_asked => this.say(Notification::success("You have the newest version."), window, cx),
                    Err(why) if is_asked => this.say(Notification::error(format!("The check for a new version failed: {why:#}")), window, cx),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Updating::Found(found) = &self.updating else { return };
        let (found, back) = (found.clone(), found.clone());
        self.updating = Updating::Installing;
        let work = cx.background_executor().spawn(async move { update::install(&found) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updating = match result {
                    Ok(program) => Updating::Ready(back, program),
                    Err(why) => {
                        this.say(Notification::error(format!("The update failed: {why:#}.")), window, cx);
                        Updating::Found(back)
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_full(&mut self, is_full: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.is_full = is_full;
        if window.is_fullscreen() != is_full {
            window.toggle_fullscreen();
        }
        // the list is not on the screen, so it can not get the keys
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The keys of a video work everywhere, except where you type.
    fn video_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &e.keystroke;
        let Some(video) = self.preview.read(cx).video() else { return };
        if self.dialog.is_some() || self.menu.is_some() || keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform || window.context_stack().iter().any(|c| c.contains("Input")) {
            return;
        }
        if keys.key == "f" {
            if !e.is_held {
                self.set_full(!self.is_full, window, cx);
            }
        } else if !video.update(cx, |v, cx| v.key(&keys.key, e.is_held, window, cx)) {
            return;
        }
        cx.stop_propagation();
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_full {
            return self.set_full(false, window, cx);
        }
        if self.dialog.is_some() {
            self.close_dialog(window, cx);
        } else if let Some(menu) = self.open_one() {
            menu.update(cx, |m, cx| m.escape(window, cx));
        } else if self.preview.read(cx).is_open() {
            self.unselect(window, cx);
        }
        cx.notify();
    }

    pub fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Dialog::Again(..)) = self.dialog {
            let paths = std::mem::take(&mut self.waiting);
            return self.open(paths, Some((Again::Skip, false)), window, cx);
        }
        self.dialog = None;
        cx.notify();
    }

    fn ask(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        if let Dialog::GoTo = dialog {
            self.path_error = None;
            self.path.update(cx, |p, cx| p.focus(window, cx));
        }
        self.dialog = Some(dialog);
        cx.notify();
    }

    // drawing

    fn lines(&self) -> Vec<Line> {
        fn add(desk: &Desk, item: &Item, depth: usize, out: &mut Vec<Line>) {
            let kids = item.place.as_ref().and_then(|p| desk.kids.get(p));
            let is_open = item.place.as_ref().is_some_and(|p| desk.unfolded.contains(p));
            let can_open = item.place.is_some() && item.kind != Kind::Store && !matches!(kids, Some(Some(list)) if list.is_empty());
            out.push(Line { item: item.clone(), place: item.place.clone(), depth, is_open, is_loading: matches!(kids, Some(None)), can_open });
            if let (true, Some(Some(list))) = (is_open, kids) {
                list.iter().for_each(|k| add(desk, k, depth + 1, out));
            }
        }
        let mut out = Vec::new();
        self.roots.iter().for_each(|r| add(self, r, 0, &mut out));
        out
    }

    fn tree(&self, cx: &mut Context<Self>) -> Div {
        let lines = self.lines();
        let count = lines.len();
        let draw = cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| range.filter_map(|i| lines.get(i).map(|l| this.tree_line(i, l, cx))).collect::<Vec<_>>());
        div().relative().size_full().py(px(6.)).bg(rgb(BG_1)).child(uniform_list("tree", count, draw).track_scroll(&self.tree_scroll).size_full()).vertical_scrollbar(&self.tree_scroll)
    }

    fn tree_line(&self, i: usize, line: &Line, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, color) = kind_icon(&line.item);
        let is_here = match &line.place {
            Some(p) => self.place.as_ref() == Some(p),
            None => self.preview.read(cx).path() == Some(&line.item.name),
        };
        let (place, twist, item) = (line.place.clone(), line.place.clone(), line.item.clone());
        let can_open = line.can_open;
        let root = (line.depth == 0).then(|| line.item.name.clone());
        row()
            .id(("tree", i))
            .group("tree")
            .relative()
            .w_full()
            .h(px(TREE_ROW))
            .gap(px(6.))
            .pl(px(8. + 14. * line.depth as f32))
            .pr(px(8.))
            .cursor_pointer()
            .text_color(rgb(if is_here { FG } else { FG_1 }))
            .when(is_here, |d| d.bg(rgba(SELECTED)).child(div().absolute().left_0().top(px(4.)).bottom(px(4.)).w(px(2.)).rounded(px(2.)).bg(rgb(ACCENT))))
            .when(!is_here, |d| d.hover(|d| d.bg(rgba(HOVER))))
            .child(div().id(("twist", i)).flex().flex_none().items_center().justify_center().size(px(16.)).rounded(px(3.)).when(can_open, |d| {
                d.hover(|d| d.bg(rgb(BG_4))).child(icon("chevron", 12.).text_color(rgb(FG_3)).with_transformation(Transformation::rotate(percentage(if line.is_open { 0.25 } else { 0. })))).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    twist.iter().for_each(|p| this.fold(p, cx));
                }))
            }))
            .child(icon(name, 15.).text_color(rgb(color)))
            .child(div().flex_1().min_w_0().truncate().child(SharedString::from(line.item.name.clone())))
            .when(line.is_loading, |d| d.child(spinner(12.)))
            .children(root.map(|name| {
                div().id(("close", i)).opacity(0.).group_hover("tree", |d| d.opacity(1.)).p(px(3.)).rounded(px(4.)).hover(|d| d.bg(rgb(BG_4))).tooltip(tip("Close")).child(icon("x", 12.)).on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_root(name.clone(), window, cx);
                }))
            }))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| match &place {
                Some(p) if e.click_count() > 1 => {
                    if can_open {
                        this.fold(p, cx);
                    }
                }
                Some(p) => this.go(p.clone(), window, cx),
                None => this.show(item.name.clone(), item.clone(), None, window, cx),
            }))
    }

    /// `width` is the one of the window.
    fn header(&self, width: f32, cx: &mut Context<Self>) -> TitleBar {
        let (is_narrow, is_small) = (width < 1260., width < 1130.);
        let has_roots = !self.roots.is_empty();
        let logo = div().flex().flex_none().items_center().justify_center().size(px(28.)).rounded(px(7.)).bg(linear_gradient(135., linear_color_stop(rgb(ACCENT), 0.), linear_color_stop(rgb(0xb25cff), 1.))).text_color(rgb(0x160a12)).text_size(px(12.)).font_weight(FontWeight::EXTRA_BOLD).child("R9");
        let pill = |id: &'static str, name: &'static str, text: String, is_good: bool, is_busy: bool| {
            let color = if is_good { GREEN } else { FG_2 };
            row().id(id).flex_none().gap(px(6.)).h(px(28.)).px(px(11.)).rounded(px(20.)).border_1().border_color(if is_good { faint(GREEN, 0.3) } else { rgb(LINE_2).into() }).bg(rgb(BG_2)).text_color(rgb(color)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).cursor_pointer().map(|d| if is_busy { d.child(spinner(13.)) } else { d.child(icon(name, 13.).text_color(rgb(color))) }).child(text)
        };
        let (names, is_ready) = match &self.names {
            NameState::Waiting => ("Names".to_owned(), false),
            NameState::Loading => ("Loading names".to_owned(), false),
            NameState::Ready(files, _) => (format!("{} names", ui::count(*files)), true),
        };
        let has_keys = self.game.keys().is_some();
        let actions = row()
            // Windows moves the window with every part of this bar that does not do this
            .occlude()
            .flex_none()
            .gap(px(8.))
            .child(btn("open-files", "Open files").icon("filePlus").primary().short(is_small).on_click(cx.listener(|this, _, window, cx| this.ask_open(false, window, cx))))
            .child(btn("open-folder", "Open folder").icon("folderPlus").short(is_small).on_click(cx.listener(|this, _, window, cx| this.ask_open(true, window, cx))))
            .child(btn("go-to", "Go to").icon("open").off(!has_roots).tip(format!("Go to a path ({CTRL}+G)")).short(is_narrow).on_click(cx.listener(|this, _, window, cx| this.ask(Dialog::GoTo, window, cx))))
            .child(btn("models", "Model lists").icon("download").off(!has_roots).tip("Model lists: save lists of vehicles, peds, weapons and objects")
                .short(is_narrow).on_click(cx.listener(|this, _, window, cx| this.ask(Dialog::Models, window, cx))))
            .child(
                modes()
                    .ml(px(8.))
                    .child(mode("browse", "Browse", !self.is_searching).on_click(cx.listener(|this, _, window, cx| this.set_searching(false, window, cx))))
                    .child(mode("search", "Search", self.is_searching).flex_row_reverse().child(icon("search", 13.).text_color(rgb(if self.is_searching { FG } else { FG_2 }))).tooltip(tip(format!("{CTRL}+Shift+F"))).on_click(cx.listener(|this, _, window, cx| this.set_searching(true, window, cx)))),
            );
        let status = row()
            .occlude()
            .flex_none()
            .gap(px(6.))
            .child(pill("keys", "key", if has_keys { "Keys loaded".into() } else { "No keys".into() }, has_keys, false).on_click(cx.listener(|this, _, window, cx| this.ask(Dialog::Keys, window, cx))))
            .child(pill("names", "tag", names, is_ready, matches!(self.names, NameState::Loading)).on_click(cx.listener(|this, _, window, cx| this.ask(Dialog::Names, window, cx))))
            .child(btn("about", "").icon("help").small().ghost().tip("About").on_click(cx.listener(|this, _, window, cx| this.ask(Dialog::About, window, cx))))
            .child(btn("source", "").icon("github").small().ghost().tip("Source code on GitHub").on_click(|_, _, cx| cx.open_url(HOME)));
        TitleBar::new().h(px(BAR)).child(row().w_full().h_full().gap(px(18.)).pr(px(10.)).child(row().flex_none().gap(px(10.)).child(logo).child(div().text_size(px(14.)).font_weight(FontWeight::BOLD).child("RPF9 Browser"))).child(actions).child(grow()).child(status))
    }

    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let has_keys = self.game.keys().is_some();
        let step = |id: &'static str, number: AnyElement, title: &'static str, text: &'static str, is_done: bool| {
            let color = if is_done { GREEN } else { ACCENT_2 };
            row().id(id).flex_1().min_w_0().items_start().gap(px(12.)).p(px(14.)).rounded(px(10.)).border_1().border_color(rgb(LINE_2)).bg(rgb(BG_2)).cursor_pointer().hover(|d| d.border_color(faint(ACCENT, 0.35))).child(div().flex().flex_none().items_center().justify_center().size(px(24.)).rounded_full().bg(faint(color, 0.12)).text_color(rgb(color)).text_size(px(12.)).font_weight(FontWeight::BOLD).child(number)).child(column().gap(px(3.)).min_w_0().child(div().font_weight(FontWeight::BOLD).child(title)).child(muted(text).text_size(px(12.))))
        };
        let first = if has_keys { icon("check", 14.).text_color(rgb(GREEN)).into_any_element() } else { "1".into_any_element() };
        column().size_full().items_center().justify_center().p(px(30.)).child(
            column()
                .w_full()
                .max_w(px(760.))
                .items_start()
                .child(badge("Everything stays on your computer", ACCENT_2))
                .child(div().mt(px(14.)).mb(px(12.)).text_size(px(34.)).line_height(px(40.)).font_weight(FontWeight::BOLD).child("Open GTA VI archives."))
                .child(div().mb(px(26.)).text_size(px(15.)).text_color(rgb(FG_1)).child("Browse RPF9 archives and nested archives, read text files and scripts, view textures and 3D models, search names and contents, and extract what you need."))
                .child(
                    row()
                        .w_full()
                        .items_stretch()
                        .gap(px(10.))
                        .child(step("step-keys", first, "Load the keys", if has_keys { "Done. They are saved on this computer." } else { "Pick game_scarlett_master.exe once." }, has_keys).on_click(cx.listener(|this, _, window, cx| this.ask(Dialog::Keys, window, cx))))
                        .child(step("step-files", "2".into_any_element(), "Open archives", "Pick .rpf or .ttpf files, or drop them here.", false).on_click(cx.listener(|this, _, window, cx| this.ask_open(false, window, cx))))
                        .child(step("step-folder", icon("folder", 14.).text_color(rgb(ACCENT_2)).into_any_element(), "Or open the game folder", "Every archive shows in one tree. The keys load by themselves.", false).on_click(cx.listener(|this, _, window, cx| this.ask_open(true, window, cx)))),
                ),
        )
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let job = self.job.as_ref().map(|job| {
            let (done, total) = job.progress.counts();
            let (step, stop) = (job.progress.step(), job.progress.clone());
            let part = if total > 0 { done as f32 / total as f32 } else { 0. };
            row()
                .gap(px(8.))
                .child(spinner(11.))
                .child(if step.is_empty() { job.name.clone() } else { step.into() })
                .when(total > 0, |d| d.child(format!("{} of {}", ui::count(done), ui::count(total))).child(div().w(px(140.)).h(px(4.)).rounded(px(4.)).bg(rgb(BG_4)).child(div().h_full().rounded(px(4.)).w(relative(part)).bg(rgb(ACCENT)))))
                .child(div().id("stop-job").cursor_pointer().text_color(rgb(ACCENT_2)).child("Stop").on_click(move |_, _, _| stop.stop()))
        });
        let version = match &self.updating {
            _ if !update::is_release() => ("Own build".to_owned(), false),
            Updating::Nothing => (format!("Version {}", update::VERSION), false),
            Updating::Checking => ("Looking for a new version".into(), false),
            Updating::Found(new) => (format!("Version {} is available", new.version), true),
            Updating::Installing => ("Downloading the new version".into(), false),
            Updating::Ready(new, _) => (format!("Version {} is ready", new.version), true),
        };
        row()
            .flex_none()
            .w_full()
            .h(px(24.))
            .px(px(14.))
            .border_t_1()
            .border_color(rgb(LINE))
            .bg(rgb(BG_1))
            .text_size(px(11.))
            .text_color(rgb(FG_2))
            .children(job)
            .child(grow())
            .child(div().id("version").cursor_pointer().when(version.1, |d| d.px(px(8.)).rounded(px(4.)).bg(rgb(ACCENT)).text_color(rgb(0x1a0b13)).font_weight(FontWeight::SEMIBOLD)).child(version.0).on_click(cx.listener(|this, _, window, cx| this.ask(Dialog::About, window, cx))))
    }
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let video = self.preview.read(cx).video().filter(|_| self.is_full);
        let body = if let Some(video) = &video {
            video.clone().into_any_element()
        } else if self.roots.is_empty() {
            self.welcome(cx).into_any_element()
        } else {
            let middle = if self.is_searching { self.finder.clone().into_any_element() } else { self.files.clone().into_any_element() };
            let is_open = self.preview.read(cx).is_open();
            // the panes keep their own sizes with and without a file on the right
            h_resizable(if is_open { "panes-with-file" } else { "panes" })
                .child(resizable_panel().size(px(270.)).size_range(px(180.)..px(600.)).child(self.tree(cx)))
                .child(resizable_panel().size(px(if is_open { 760. } else { 1330. })).size_range(px(380.)..Pixels::MAX).child(div().size_full().bg(rgb(BG)).child(middle)))
                .children(is_open.then(|| resizable_panel().size(px(570.)).size_range(px(380.)..Pixels::MAX).child(self.preview.clone())))
                .into_any_element()
        };
        let menu = self.open_one().map(|menu| {
            // the bar at the top stays free, because it has the buttons of the window
            div().id("menu-scrim").absolute().top(px(BAR)).left_0().right_0().bottom_0().occlude().p(px(20.)).bg(rgba(0x06040ab3)).child(menu)
        });
        let dialog = self.dialog.take();
        let over = dialog.as_ref().map(|d| self.draw_dialog(d, cx));
        self.dialog = dialog;
        column()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .text_size(px(13.))
            .line_height(px(19.))
            .on_action(cx.listener(|this, _: &GoTo, window, cx| {
                if !this.roots.is_empty() && this.menu.is_none() {
                    this.ask(Dialog::GoTo, window, cx);
                }
            }))
            .capture_key_down(cx.listener(|this, e, window, cx| this.video_key(e, window, cx)))
            .on_action(cx.listener(|this, _: &FullVideo, window, cx| this.set_full(!this.is_full, window, cx)))
            .on_action(cx.listener(|this, _: &SearchAll, window, cx| match this.open_one() {
                Some(menu) => menu.update(cx, |m, cx| m.start_search(window, cx)),
                None => this.set_searching(true, window, cx),
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &OpenFiles, window, cx| this.ask_open(false, window, cx)))
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| this.ask_open(true, window, cx)))
            .on_action(cx.listener(|this, _: &About, window, cx| this.ask(Dialog::About, window, cx)))
            .on_action(cx.listener(|_, _: &CloseWindow, window, _| window.remove_window()))
            .on_action(cx.listener(|this, _: &Back, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &Forward, window, cx| this.step(1, window, cx)))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|this, _, window, cx| this.step(-1, window, cx)))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Forward), cx.listener(|this, _, window, cx| this.step(1, window, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| this.open(paths.0.to_vec(), None, window, cx)))
            .drag_over::<ExternalPaths>(|d, _, _, _| d.bg(faint(ACCENT, 0.12)))
            .children(video.is_none().then(|| self.header(width, cx)))
            .child(div().flex_1().min_h_0().w_full().child(body))
            .children(video.is_none().then(|| self.footer(cx)))
            .children(menu)
            .children(over)
    }
}

