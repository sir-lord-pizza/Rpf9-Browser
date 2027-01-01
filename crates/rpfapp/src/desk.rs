//! The whole window: folders on the left, files in the middle, one file on the right.
use crate::files::{Files, Hits, icon};
use crate::preview::Preview;
use crate::{ui, update};
use anyhow::Result;
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::notification::Notification;
use gpui_component::progress::Progress as Bar;
use gpui_component::spinner::Spinner;
use gpui_component::table::{DataTable, TableEvent, TableState};
use gpui_component::theme::ActiveTheme;
use gpui_component::{Disableable, Icon, IconName, Sizable, TitleBar, WindowExt, h_flex, h_resizable, resizable_panel, v_flex};
use rpfgame::{ArchiveId, FileId, Game, Item, Kind, Lists, NameList, Names, Place, Progress, Query, Scripts, What};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// What the app remembers for the next time.
#[derive(Default, Serialize, Deserialize)]
struct Settings {
    folder: Option<PathBuf>,
    /// Install a new version without asking.
    #[serde(default)]
    updates_itself: bool,
}

fn settings_file() -> PathBuf {
    rpfgame::data_dir().join("settings.json")
}

impl Settings {
    fn load() -> Settings {
        std::fs::read(settings_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self) {
        // without them the next start only asks for the folder again
        let _ = std::fs::create_dir_all(rpfgame::data_dir()).and_then(|()| std::fs::write(settings_file(), serde_json::to_vec(self).unwrap_or_default()));
    }
}

/// How often the app looks for a new version.
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Default)]
enum Updating {
    #[default]
    Nothing,
    Checking,
    Found(update::Update),
    Installing,
    /// The new version is in place, and runs after a restart.
    Ready(update::Update, PathBuf),
}

/// One line of the folders on the left.
struct Branch {
    name: SharedString,
    place: Place,
    kind: Kind,
    depth: usize,
    is_open: bool,
}

/// The scripts that were opened, by archive. They share the lists of names.
#[derive(Default)]
struct ScriptSets {
    lists: OnceLock<Arc<Lists>>,
    sets: Mutex<HashMap<ArchiveId, Arc<Scripts>>>,
}

impl ScriptSets {
    fn lists(&self, game: &Game) -> Arc<Lists> {
        self.lists
            .get_or_init(|| {
                game.load_english();
                Arc::new(Lists::load(&is_on))
            })
            .clone()
    }

    fn of(&self, game: &Game, id: &ArchiveId) -> Result<Arc<Scripts>> {
        let mut sets = self.sets.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(known) = sets.get(id) {
            return Ok(known.clone());
        }
        let set = Arc::new(Scripts::open(game, id, self.lists(game))?);
        sets.insert(id.clone(), set.clone());
        Ok(set)
    }
}

fn is_on(list: &NameList) -> bool {
    !list.optional
}

/// Long work at the bottom of the window.
struct Job {
    name: SharedString,
    progress: Arc<Progress>,
    _task: Task<()>,
}

pub struct Desk {
    settings: Settings,
    updating: Updating,
    is_about: bool,
    _updates: Option<Task<()>>,
    game: Option<Arc<Game>>,
    scripts: Arc<ScriptSets>,
    tree: Vec<Branch>,
    place: Option<Place>,
    /// The places before this one, for the back button.
    before: Vec<Place>,
    files: Entity<TableState<Files>>,
    filter: Entity<InputState>,
    preview: Entity<Preview>,
    is_searching: bool,
    query: Query,
    search_text: Entity<InputState>,
    include: Entity<InputState>,
    exclude: Entity<InputState>,
    path: Entity<InputState>,
    hits: Entity<TableState<Hits>>,
    is_picking: bool,
    status: SharedString,
    job: Option<Job>,
    /// A path to go to when the names are there.
    first: Option<String>,
    opening: Option<Task<()>>,
    listing: Option<Task<()>>,
    _events: Vec<Subscription>,
}

fn place_name(game: &Game, place: &Place) -> String {
    let (disk, inside) = match place {
        Place::Folder(at) => (at.clone(), String::new()),
        Place::Store(disk) => (disk.to_string(), String::new()),
        Place::Archive(id, at) => {
            let mut path = id.disk.to_string();
            let mut parent = ArchiveId { disk: id.disk.clone(), chain: Vec::new() };
            for i in &id.chain {
                if let Some(e) = game.entries(&parent).ok().and_then(|l| l.get(*i as usize).cloned()) {
                    path = format!("{path}/{}", e.name);
                }
                parent.chain.push(*i);
            }
            (path, at.clone())
        }
    };
    [game.name(), disk, inside].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/")
}

impl Desk {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Desk {
        let input = |text: &'static str, window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).placeholder(text));
        let files = cx.new(|cx| TableState::new(Files::new(), window, cx).col_movable(false).col_selectable(false));
        let hits = cx.new(|cx| TableState::new(Hits(Vec::new()), window, cx).col_movable(false).col_selectable(false));
        let filter = input("Filter this folder", window, cx);
        let search_text = input("Text, name, hash or native", window, cx);
        let path = input("Go to a path, like levels.rpf/levels", window, cx);
        let events = vec![
            cx.subscribe_in(&path, window, |this, input, e: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    let path = input.read(cx).value().to_string();
                    this.go_to(path, window, cx);
                }
            }),
            cx.subscribe_in(&files, window, |this, _, e: &TableEvent, window, cx| match e {
                TableEvent::SelectRow(row) => this.pick(*row, false, window, cx),
                TableEvent::DoubleClickedRow(row) => this.pick(*row, true, window, cx),
                _ => {}
            }),
            cx.subscribe_in(&hits, window, |this, _, e: &TableEvent, window, cx| {
                if let TableEvent::SelectRow(row) = e {
                    this.show_hit(*row, window, cx);
                }
            }),
            cx.subscribe_in(&filter, window, |this, input, e: &InputEvent, _, cx| {
                if let InputEvent::Change = e {
                    let text = input.read(cx).value();
                    this.files.update(cx, |t, cx| {
                        t.delegate_mut().set_filter(&text);
                        cx.notify();
                    });
                    cx.notify();
                }
            }),
            cx.subscribe_in(&search_text, window, |this, _, e: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = e {
                    this.search(window, cx);
                }
            }),
        ];
        let mut this = Desk {
            settings: Settings::load(),
            updating: Updating::Nothing,
            is_about: false,
            _updates: None,
            game: None,
            scripts: Arc::default(),
            tree: Vec::new(),
            place: None,
            before: Vec::new(),
            files,
            filter,
            preview: cx.new(|_| Preview::new()),
            is_searching: false,
            query: Query { in_files: true, most_per_file: 50, ..Default::default() },
            search_text,
            include: input("Only these, like *.meta", window, cx),
            exclude: input("Not these", window, cx),
            path,
            hits,
            is_picking: false,
            status: "No game folder is open".into(),
            job: None,
            first: std::env::args().nth(2),
            opening: None,
            listing: None,
            _events: events,
        };
        let folder = std::env::args_os().nth(1).map(PathBuf::from).or(this.settings.folder.clone());
        if update::is_release() {
            this._updates = Some(cx.spawn_in(window, async move |this, cx| {
                while this.update_in(cx, |this, window, cx| this.check_update(false, window, cx)).is_ok() {
                    cx.background_executor().timer(UPDATE_EVERY).await;
                }
            }));
        }
        if let Some(folder) = folder.filter(|f| f.is_dir()) {
            this.open(folder, window, cx);
        }
        this
    }

    /// A failed check is only worth a message when someone asked for it.
    fn check_update(&mut self, is_asked: bool, window: &mut Window, cx: &mut Context<Self>) {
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
                    Ok(None) if is_asked => window.push_notification(Notification::success("You have the newest version."), cx),
                    Err(why) if is_asked => window.push_notification(Notification::error(format!("The check for a new version failed: {why:#}")), cx),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                        window.push_notification(Notification::error(format!("The update failed: {why:#}.")), cx);
                        Updating::Found(back)
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The button that shows what can be done about a new version.
    fn update_button(&self, cx: &mut Context<Self>) -> Button {
        let button = |label: String| Button::new("update").xsmall().label(label);
        let about = |button: Button, cx: &mut Context<Self>| {
            button.on_click(cx.listener(|this, _, _, cx| {
                this.is_about = true;
                cx.notify();
            }))
        };
        match &self.updating {
            Updating::Nothing => about(button(if update::is_release() { format!("Version {}", update::VERSION) } else { "Own build".into() }).ghost(), cx),
            Updating::Checking => button("Looking for a new version".into()).ghost().disabled(true),
            Updating::Found(found) => about(button(format!("Version {} is available", found.version)).primary(), cx),
            Updating::Installing => button("Downloading the new version".into()).ghost().loading(true),
            Updating::Ready(new, _) => about(button(format!("Version {} is ready", new.version)).primary(), cx),
        }
    }

    fn about(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let text = if update::is_release() { format!("Version {}, the same number as the website.", update::VERSION) } else { "You built this version yourself, so it does not update.".into() };
        let new = match &self.updating {
            Updating::Found(new) => Some((new, Button::new("install").small().primary().label("Update now").on_click(cx.listener(|this, _, window, cx| {
                this.is_about = false;
                this.install_update(window, cx);
            })))),
            Updating::Ready(new, program) => {
                let program = program.clone();
                let restart = Button::new("restart").small().primary().label("Restart now").on_click(move |_, _, cx| {
                    cx.set_restart_path(program.clone());
                    cx.restart();
                });
                Some((new, restart))
            }
            _ => None,
        };
        let changes = new.map(|(new, button)| {
            let lines = new.changes.iter().map(|(version, lines)| {
                v_flex().gap_1().child(div().font_weight(FontWeight::SEMIBOLD).child(format!("Version {version}"))).children(lines.iter().map(|l| h_flex().items_start().gap_2().text_color(muted).child("•").child(div().flex_1().min_w_0().child(l.clone()))))
            });
            v_flex()
                .gap_3()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("What is new in version {}", new.version)))
                .child(div().id("changes").max_h(px(360.)).overflow_y_scroll().p_3().rounded_md().bg(cx.theme().background).text_sm().child(v_flex().gap_4().children(lines)))
                .child(h_flex().child(button))
        });
        let is_new = changes.is_some();
        let box_ = v_flex()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("RPF9 Browser"))
            .child(div().text_sm().text_color(muted).child(text))
            .children(changes)
            .when(update::is_release(), |d| {
                d.child(Checkbox::new("updates-itself").label("Install new versions by itself").checked(self.settings.updates_itself).on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.settings.updates_itself = *on;
                    this.settings.save();
                    cx.notify();
                })))
                .child(div().text_sm().text_color(muted).child("The app looks for a new version on GitHub when it starts, and every 6 hours. It never restarts by itself."))
                .when(!is_new, |d| {
                    d.child(h_flex().child(Button::new("check").small().primary().label("Look for a new version").on_click(cx.listener(|this, _, window, cx| {
                        this.is_about = false;
                        this.check_update(true, window, cx);
                    }))))
                })
            });
        self.scrim(box_, cx)
    }

    /// A box in the middle of the window, which closes when you click next to it.
    fn scrim(&self, content: Div, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("scrim")
            .absolute()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x05030ab0))
            .on_click(cx.listener(|this, _, _, cx| {
                (this.is_picking, this.is_about) = (false, false);
                cx.notify();
            }))
            .child(content.id("box").occlude().w(px(520.)).p_5().gap_3().rounded_lg().border_1().border_color(cx.theme().input).bg(cx.theme().popover).on_click(|_, _, cx| cx.stop_propagation()))
    }

    fn ask_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open the game folder".into()) };
        let asked = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = asked.await {
                if let Some(folder) = paths.pop() {
                    let _ = this.update_in(cx, |this, window, cx| this.open(folder, window, cx));
                }
            }
        })
        .detach();
    }

    fn open(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.status = "Reading the keys of the game".into();
        let path = folder.clone();
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| Game::open(&path)) });
        self.opening = Some(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let Ok(Some(game)) = this.update_in(cx, |this, window, cx| match result {
                Ok(game) => {
                    this.settings.folder = Some(folder);
                    this.settings.save();
                    let game = Arc::new(game);
                    (this.game, this.scripts) = (Some(game.clone()), Arc::default());
                    this.preview.update(cx, |p, cx| p.use_game(game.clone(), window, cx));
                    let top = Place::Folder(String::new());
                    this.tree = vec![Branch { name: game.name().into(), place: top.clone(), kind: Kind::Folder, depth: 0, is_open: false }];
                    this.before.clear();
                    this.unfold(0, window, cx);
                    this.go(top, false, window, cx);
                    this.status = "Loading names".into();
                    cx.notify();
                    Some(game)
                }
                Err(why) => {
                    this.status = "No game folder is open".into();
                    window.push_notification(Notification::error(format!("{why:#}")), cx);
                    cx.notify();
                    None
                }
            }) else {
                return;
            };
            let names = cx
                .background_executor()
                .spawn(async move {
                    let names = Names::load(&is_on);
                    let (files, hashes, problems) = (names.files, names.hashes, names.problems);
                    game.take_names(names.engine);
                    (files, hashes, problems)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (files, hashes, problems) = names;
                this.status = format!("{} file names and {} hash names", ui::count(files), ui::count(hashes)).into();
                for p in problems {
                    window.push_notification(Notification::warning(p), cx);
                }
                // what was shown before has hashes in place of names
                if let Some(place) = this.place.clone() {
                    this.go(place, false, window, cx);
                }
                this.fold_archives();
                if let Some(path) = this.first.take() {
                    this.go_to(path, window, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fold_archives(&mut self) {
        let mut inside = None;
        self.tree.retain_mut(|b| {
            if inside.is_some_and(|depth| b.depth > depth) {
                return false;
            }
            inside = matches!(b.place, Place::Archive(..)).then_some(b.depth);
            b.is_open &= inside.is_none();
            true
        });
    }

    fn unfold(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(game), Some(branch)) = (self.game.clone(), self.tree.get_mut(at)) else { return };
        if branch.is_open {
            branch.is_open = false;
            let depth = branch.depth;
            let count = self.tree[at + 1..].iter().take_while(|b| b.depth > depth).count();
            self.tree.drain(at + 1..at + 1 + count);
            return cx.notify();
        }
        branch.is_open = true;
        let (place, depth) = (branch.place.clone(), branch.depth + 1);
        let wanted = place.clone();
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| game.list(&wanted)) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // the tree can be another one by now
                let Some(at) = this.tree.iter().position(|b| b.place == place && b.is_open) else { return };
                match result {
                    Ok(items) => {
                        let has_children = this.tree.get(at + 1).is_some_and(|b| b.depth == depth);
                        let new = items.into_iter().filter_map(|x| Some(Branch { name: x.name.into(), place: x.place?, kind: x.kind, depth, is_open: false }));
                        if !has_children {
                            this.tree.splice(at + 1..at + 1, new);
                        }
                    }
                    Err(why) => {
                        this.tree[at].is_open = false;
                        window.push_notification(Notification::error(format!("{why:#}")), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn go(&mut self, place: Place, is_new: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.game.clone() else { return };
        if is_new {
            self.before.extend(self.place.take().filter(|p| *p != place));
            self.filter.update(cx, |f, cx| f.set_value("", window, cx));
            self.files.update(cx, |t, _| t.delegate_mut().set_filter(""));
        }
        self.is_searching = false;
        self.place = Some(place.clone());
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| game.list(&place)) });
        self.listing = Some(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let items = result.unwrap_or_else(|why| {
                    window.push_notification(Notification::error(format!("{why:#}")), cx);
                    Vec::new()
                });
                this.files.update(cx, |t, cx| {
                    t.delegate_mut().set(items);
                    t.clear_selection(cx);
                    t.scroll_to_row(0, cx);
                    t.refresh(cx);
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn go_to(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.game.clone() else { return };
        let wanted = path.clone();
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| game.find(&wanted)) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok((place, item)) => {
                    this.go(place, true, window, cx);
                    if let Some(item) = item {
                        this.show(path, item, None, window, cx);
                    }
                }
                Err(why) => window.push_notification(Notification::error(format!("{why:#}")), cx),
            });
        })
        .detach();
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(place) = self.before.pop() {
            self.place = None;
            self.go(place, false, window, cx);
        }
    }

    fn pick(&mut self, row: usize, is_double: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.files.read(cx).delegate().get(row).cloned() else { return };
        match (&item.place, is_double) {
            (Some(place), true) => self.go(place.clone(), true, window, cx),
            (Some(_), false) => {}
            (None, _) => {
                let at = self.game.as_ref().zip(self.place.as_ref()).map(|(g, p)| place_name(g, p)).unwrap_or_default();
                self.show(format!("{at}/{}", item.name), item, None, window, cx);
            }
        }
    }

    fn show(&mut self, path: String, item: Item, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(game), Some(file)) = (self.game.clone(), item.file.clone()) else { return };
        let sets = self.scripts.clone();
        let scripts: Arc<dyn Fn() -> Result<Arc<Scripts>> + Send + Sync> = Arc::new(move || match &file {
            FileId::Entry(id, _) => sets.of(&game, id),
            _ => anyhow::bail!("a script needs its archive"),
        });
        self.preview.update(cx, |p, cx| p.show(path, item, line, Some(scripts), window, cx));
    }

    fn show_hit(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.read(cx).delegate().0.get(row).cloned() else { return };
        match &hit.item.place {
            Some(place) => self.go(place.clone(), true, window, cx),
            None => self.show(hit.path.clone(), hit.item.clone(), hit.matches.first().map(|m| m.line).filter(|l| *l > 0), window, cx),
        }
    }

    /// Runs `work` on other threads, and `done` in the window after that. Only one of these runs at a time.
    fn run<T: Send + 'static>(&mut self, name: &str, work: impl FnOnce(&Progress) -> T + Send + 'static, done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) -> Arc<Progress> {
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
        self.job = Some(Job { name: name.to_owned().into(), progress: progress.clone(), _task: task });
        cx.spawn(async move |this, cx| {
            while this.update(cx, |this, cx| {
                cx.notify();
                this.job.is_some()
            }).is_ok_and(|is_busy| is_busy)
            {
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
        cx.notify();
        progress
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.game.clone().filter(|_| self.job.is_none()) else { return };
        let text = |input: &Entity<InputState>, cx: &App| input.read(cx).value().to_string();
        let query = Query { text: text(&self.search_text, cx), include: text(&self.include, cx), exclude: text(&self.exclude, cx), ..self.query.clone() };
        if query.text.trim().is_empty() {
            return;
        }
        self.hits.update(cx, |t, cx| {
            t.delegate_mut().0.clear();
            t.refresh(cx);
        });
        let place = self.place.clone().unwrap_or(Place::Folder(String::new()));
        let (sets, found) = (self.scripts.clone(), Arc::new(Mutex::new(Vec::new())));
        let (list, shown) = (found.clone(), found);
        let start = place_name(&game, &place);
        let progress = self.run(
            "Searching",
            move |progress| {
                progress.say("Listing the files");
                let files: Vec<(String, Item)> = game.walk(&place, true, &|| progress.is_stopped()).into_iter().map(|(path, item)| (format!("{start}/{path}"), item)).collect();
                let lists = (query.in_files && files.iter().any(|f| f.1.is_script())).then(|| sets.lists(&game));
                progress.say("");
                rpfgame::search(&game, &files, &query, lists.as_deref(), progress, &|hit| list.lock().unwrap().push(Arc::new(hit)))
            },
            |_, result, window, cx| {
                if let Err(why) = result {
                    window.push_notification(Notification::error(format!("{why:#}")), cx);
                }
            },
            window,
            cx,
        );
        // the list fills while the search goes on
        cx.spawn(async move |this, cx| {
            loop {
                let is_busy = this.update(cx, |this, cx| {
                    let new: Vec<_> = shown.lock().unwrap().drain(..).collect();
                    let is_busy = this.job.as_ref().is_some_and(|j| Arc::ptr_eq(&j.progress, &progress));
                    if !new.is_empty() || !is_busy {
                        this.hits.update(cx, |t, cx| {
                            let hits = &mut t.delegate_mut().0;
                            hits.extend(new);
                            if !is_busy {
                                hits.sort_by(|a, b| a.path.cmp(&b.path));
                            }
                            cx.notify();
                        });
                    }
                    is_busy
                });
                if !is_busy.unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(150)).await;
            }
        })
        .detach();
    }

    fn extract(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        self.is_picking = false;
        let (Some(game), None) = (self.game.clone(), &self.job) else { return };
        let Some(place) = self.place.clone() else { return };
        // a filter or a search means that only those files are wanted
        let some: Option<Vec<Item>> = if self.is_searching {
            Some(self.hits.read(cx).delegate().0.iter().map(|h| h.item.clone()).collect())
        } else {
            let files = self.files.read(cx).delegate();
            let (shown, all) = files.counts();
            (shown < all).then(|| files.shown())
        };
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Save here".into()) };
        let asked = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = asked.await else { return };
            let Some(to) = paths.pop() else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let sets = this.scripts.clone();
                let folder = to.join(place_name(&game, &place).rsplit('/').next().unwrap_or("files"));
                let shown = folder.display().to_string();
                let work = move |progress: &Progress| {
                    progress.say("Listing the files");
                    let stop = || progress.is_stopped();
                    let files = match some {
                        None => game.walk(&place, true, &stop),
                        Some(items) => items
                            .into_iter()
                            .flat_map(|item| match &item.place {
                                Some(place) if item.kind != Kind::Store => game.walk(place, true, &stop).into_iter().map(|(path, x)| (format!("{}/{path}", item.name), x)).collect(),
                                _ => vec![(item.name.clone(), item)],
                            })
                            .collect(),
                    };
                    progress.say("");
                    game.extract(&files, what, &folder, &|| sets.lists(&game), progress)
                };
                this.run(
                    "Extracting",
                    work,
                    move |_, result, window, cx| {
                        window.push_notification(
                            match result {
                                Ok(r) if r.failed.is_empty() => Notification::success(format!("Saved {} files in {shown}.", ui::count(r.saved))),
                                Ok(r) => Notification::warning(format!("Saved {} files in {shown}. {} failed, like {}", ui::count(r.saved), ui::count(r.failed.len()), r.failed[0])),
                                Err(why) => Notification::error(format!("Nothing was extracted: {why:#}")),
                            },
                            cx,
                        );
                    },
                    window,
                    cx,
                );
            });
        })
        .detach();
        cx.notify();
    }

    fn tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        uniform_list(
            "tree",
            self.tree.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let b = &this.tree[i];
                        let is_here = this.place.as_ref() == Some(&b.place);
                        h_flex()
                            .id(i)
                            .h(px(26.))
                            .pl(px(6. + 14. * b.depth as f32))
                            .pr_2()
                            .gap_1()
                            .text_sm()
                            .cursor_pointer()
                            .when(is_here, |d| d.bg(cx.theme().list_active))
                            .hover(|d| d.bg(cx.theme().list_hover))
                            .child(
                                div()
                                    .id(("fold", i))
                                    .flex_none()
                                    .w(px(16.))
                                    .when(b.kind != Kind::Store, |d| d.child(Icon::new(if b.is_open { IconName::ChevronDown } else { IconName::ChevronRight }).xsmall().text_color(cx.theme().muted_foreground)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.unfold(i, window, cx);
                                    })),
                            )
                            .child(icon(b.kind, "").small().text_color(cx.theme().primary))
                            .child(div().min_w_0().truncate().child(b.name.clone()))
                            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                                let Some(place) = this.tree.get(i).map(|b| b.place.clone()) else { return };
                                if e.click_count() > 1 || !this.tree[i].is_open {
                                    this.unfold(i, window, cx);
                                }
                                this.go(place, true, window, cx);
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
    }

    fn middle(&self, cx: &mut Context<Self>) -> Div {
        let at = self.game.as_ref().zip(self.place.as_ref()).map(|(g, p)| place_name(g, p)).unwrap_or_default();
        let bar = ui::bar(cx)
            .child(Button::new("back").small().ghost().icon(IconName::ArrowLeft).tooltip("Back").disabled(self.before.is_empty()).on_click(cx.listener(|this, _, window, cx| this.back(window, cx))))
            .child(div().flex_1().min_w_0().truncate().child(SharedString::from(if self.is_searching { format!("Search in {at}") } else { at })));
        if !self.is_searching {
            return v_flex().size_full().child(bar.child(div().w(px(170.)).child(Input::new(&self.filter).small().cleanable(true)))).child(div().flex_1().min_h_0().w_full().child(DataTable::new(&self.files).bordered(false).small()));
        }
        let check = |id: &'static str, label: &'static str, is_on: bool, set: fn(&mut Query, bool), cx: &mut Context<Self>| {
            Checkbox::new(id).label(label).checked(is_on).on_change(cx.listener(move |this, on: &bool, _, cx| {
                set(&mut this.query, *on);
                cx.notify();
            }))
        };
        let q = &self.query;
        v_flex()
            .size_full()
            .child(bar)
            .child(
                v_flex()
                    .flex_none()
                    .w_full()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(h_flex().gap_2().child(div().flex_1().child(Input::new(&self.search_text).small())).child(Button::new("search-now").small().primary().label("Search").disabled(self.job.is_some()).on_click(cx.listener(|this, _, window, cx| this.search(window, cx)))))
                    .child(h_flex().gap_2().child(div().flex_1().child(Input::new(&self.include).small())).child(div().flex_1().child(Input::new(&self.exclude).small())))
                    .child(
                        h_flex()
                            .gap_4()
                            .text_sm()
                            .child(check("in-files", "Look inside files", q.in_files, |q, on| q.in_files = on, cx))
                            .child(check("case", "Match case", q.match_case, |q, on| q.match_case = on, cx))
                            .child(check("regex", "Regular expression", q.is_regex, |q, on| q.is_regex = on, cx)),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(DataTable::new(&self.hits).bordered(false).small()))
    }

    fn bottom(&self, cx: &mut Context<Self>) -> Div {
        let (shown, all) = self.files.read(cx).delegate().counts();
        let count = match () {
            _ if self.is_searching => format!("{} files found", ui::count(self.hits.read(cx).delegate().0.len())),
            _ if shown == all => format!("{} items", ui::count(all)),
            _ => format!("{} of {} items", ui::count(shown), ui::count(all)),
        };
        h_flex()
            .flex_none()
            .w_full()
            .h(px(28.))
            .px_3()
            .gap_4()
            .text_xs()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().status_bar)
            .text_color(cx.theme().muted_foreground)
            .child(count)
            .child(div().flex_1())
            .children(self.job.as_ref().map(|job| {
                let (done, total) = job.progress.counts();
                let step = job.progress.step();
                h_flex()
                    .gap_2()
                    .child(Spinner::new().xsmall())
                    .child(if step.is_empty() { job.name.clone() } else { step.into() })
                    .when(total > 0, |d| d.child(format!("{} of {}", ui::count(done), ui::count(total))).child(div().w(px(160.)).child(Bar::new("job").value(done as f32 / total.max(1) as f32 * 100.))))
                    .child(Button::new("stop").xsmall().ghost().label("Stop").on_click(cx.listener(|this, _, _, _| {
                        if let Some(job) = &this.job {
                            job.progress.stop();
                        }
                    })))
            }))
            .child(self.status.clone())
            .child(self.update_button(cx))
    }

    fn choices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let choice = |id: &'static str, title: &'static str, text: &'static str, what: What, cx: &mut Context<Self>| {
            v_flex()
                .id(id)
                .w_full()
                .p_3()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .cursor_pointer()
                .hover(|d| d.bg(cx.theme().secondary))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_sm().text_color(cx.theme().muted_foreground).child(text))
                .on_click(cx.listener(move |this, _, window, cx| this.extract(what, window, cx)))
        };
        let from = match () {
            _ if self.is_searching => "Everything that the search found is saved.",
            _ if self.files.read(cx).delegate().counts().0 < self.files.read(cx).delegate().counts().1 => "Only the files that the filter shows are saved.",
            _ => "Everything in this folder is saved, with all folders and archives in it.",
        };
        let box_ = v_flex()
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Extract"))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(from))
            .child(choice("all", "Every file", "As it is in the game.", What::Files, cx))
            .child(choice("sounds", "Only sounds", "Converted, so that normal players can play them.", What::Sounds, cx))
            .child(choice("code", "Only scripts", "As C#, in the better version. This uses as many processor threads and as much free memory as it can.", What::Scripts, cx));
        self.scrim(box_, cx)
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_game = self.game.is_some();
        let top = TitleBar::new().child(
            h_flex()
                .w_full()
                .gap_2()
                .child(div().px_2().font_weight(FontWeight::SEMIBOLD).child("RPF9 Browser"))
                .child(Button::new("open").small().primary().label("Open game folder").on_click(cx.listener(|this, _, window, cx| this.ask_folder(window, cx))))
                .child(Button::new("search").small().ghost().icon(IconName::Search).label(if self.is_searching { "Files" } else { "Search" }).disabled(!has_game).on_click(cx.listener(|this, _, window, cx| {
                    this.is_searching = !this.is_searching;
                    if this.is_searching {
                        this.search_text.update(cx, |s, cx| s.focus(window, cx));
                    }
                    cx.notify();
                })))
                .child(Button::new("extract").small().ghost().icon(Icon::default().path("icons/download.svg")).label("Extract").disabled(!has_game || self.job.is_some()).on_click(cx.listener(|this, _, _, cx| {
                    this.is_picking = true;
                    cx.notify();
                })))
                .child(div().w(px(330.)).child(Input::new(&self.path).small().cleanable(true))),
        );
        let panes = h_resizable("panes")
            .child(resizable_panel().size(px(260.)).child(div().size_full().bg(cx.theme().sidebar).child(self.tree(cx))))
            .child(resizable_panel().size(px(560.)).child(self.middle(cx)))
            .child(resizable_panel().child(self.preview.clone()));
        v_flex()
            .relative()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(top)
            .child(div().flex_1().min_h_0().w_full().child(panes))
            .child(self.bottom(cx))
            .when(self.is_picking, |d| d.child(self.choices(cx)))
            .when(self.is_about, |d| d.child(self.about(cx)))
    }
}
