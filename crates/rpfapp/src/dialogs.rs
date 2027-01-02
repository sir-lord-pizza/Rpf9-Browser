//! The windows that open over the app, with the texts of the website.
use crate::ask::Target;
use crate::desk::{Desk, NameState, Updating};
use crate::settings::Settings;
use crate::ui::{self, *};
use crate::update;
use gpui::{prelude::*, *};
use gpui_component::input::Input;
use gpui_component::notification::Notification;
use gpui_component::scroll::ScrollableElement;
use rpfgame::{Again, GROUPS, Group, NAME_LISTS, What};
use std::path::PathBuf;

pub enum Dialog {
    Keys,
    Names,
    GoTo,
    Models,
    About,
    Extract(Target),
    /// A name that is open already, how many more wait, and whether the answer is for all of them.
    Again(String, usize, bool),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    All,
    SoundFiles,
    Sounds,
    Scripts,
}

pub struct ExtractChoice {
    kind: Kind,
    unpack: bool,
    pub better: bool,
    pub notes: bool,
}

impl ExtractChoice {
    pub fn new(settings: &Settings) -> ExtractChoice {
        ExtractChoice { kind: Kind::All, unpack: true, better: settings.better_code, notes: settings.code_notes }
    }
}

pub struct ModelChoice {
    groups: Vec<Group>,
    with_files: bool,
}

impl Default for ModelChoice {
    fn default() -> Self {
        ModelChoice { groups: vec![Group::Vehicles, Group::Peds, Group::Weapons, Group::Attachments], with_files: false }
    }
}

fn title(name: &'static str, text: &'static str) -> Div {
    row().gap(px(10.)).mb(px(12.)).text_size(px(17.)).font_weight(FontWeight::BOLD).child(icon(name, 18.).text_color(rgb(ACCENT))).child(text)
}

fn text(text: impl Into<SharedString>) -> Div {
    div().mb(px(10.)).text_color(rgb(FG_1)).child(text.into())
}

fn small(words: impl Into<SharedString>) -> Div {
    text(words).text_size(px(12.)).text_color(rgb(FG_2))
}

fn choice(id: &'static str, name: &'static str, title: &'static str, words: &'static str) -> Stateful<Div> {
    column().id(id).flex_1().min_w_0().items_start().gap(px(6.)).p(px(14.)).rounded(px(8.)).border_1().border_color(rgb(LINE_2)).bg(rgb(BG_1)).cursor_pointer().hover(|d| d.border_color(faint(ACCENT, 0.35)).bg(faint(ACCENT, 0.12))).child(icon(name, 20.).text_color(rgb(ACCENT))).child(div().font_weight(FontWeight::BOLD).child(title)).child(muted(words).text_size(px(12.)))
}

fn note(color: u32, name: &'static str, words: impl Into<SharedString>) -> Div {
    row().w_full().gap(px(8.)).mb(px(10.)).px(px(12.)).py(px(8.)).rounded(px(6.)).bg(faint(color, 0.1)).text_color(rgb(color)).child(icon(name, 15.).text_color(rgb(color))).child(div().flex_1().min_w_0().child(words.into()))
}

/// Opens a window to pick files, and gives them to `work`.
fn pick(what: &'static str, is_folder: bool, window: &mut Window, cx: &mut Context<Desk>, work: impl FnOnce(&mut Desk, Vec<PathBuf>, &mut Window, &mut Context<Desk>) + 'static) {
    let asked = cx.prompt_for_paths(PathPromptOptions { files: !is_folder, directories: is_folder, multiple: false, prompt: Some(what.into()) });
    cx.spawn_in(window, async move |this, cx| {
        let answer = asked.await;
        let _ = this.update_in(cx, |this, window, cx| match answer {
            Ok(Ok(Some(paths))) => work(this, paths, window, cx),
            Ok(Err(why)) => this.say(Notification::error(format!("The window to pick something did not open: {why:#}")), window, cx),
            _ => {}
        });
    })
    .detach();
}

impl Desk {
    pub fn draw_dialog(&self, dialog: &Dialog, cx: &mut Context<Self>) -> AnyElement {
        let content = match dialog {
            Dialog::Keys => self.draw_keys(cx),
            Dialog::Names => self.draw_names(cx),
            Dialog::GoTo => self.draw_go_to(cx),
            Dialog::Models => self.draw_models(cx),
            Dialog::About => self.draw_about(cx),
            Dialog::Extract(target) => self.draw_extract(target, cx),
            Dialog::Again(name, left, for_all) => self.draw_again(name, *left, *for_all, cx),
        };
        let close = div().absolute().top(px(12.)).right(px(12.)).child(btn("close-dialog", "").icon("x").small().ghost().on_click(cx.listener(|this, _, window, cx| this.close_dialog(window, cx))));
        div()
            .id("scrim")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(20.))
            .bg(rgba(0x05030aa6))
            .on_click(cx.listener(|this, _, window, cx| this.close_dialog(window, cx)))
            .child(
                div()
                    .id("dialog")
                    .relative()
                    .flex()
                    .flex_col()
                    .occlude()
                    .w(px(620.))
                    .max_h_full()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(LINE_2))
                    .bg(rgb(BG_2))
                    .shadow_lg()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(div().max_h(px(780.)).px(px(24.)).py(px(22.)).child(content).overflow_y_scrollbar())
                    .child(close),
            )
            .into_any_element()
    }

    fn take_keys(&mut self, is_exe: bool, window: &mut Window, cx: &mut Context<Self>) {
        pick("Load", false, window, cx, move |this, paths, window, cx| {
            let (Some(path), game) = (paths.into_iter().next(), this.game.clone()) else { return };
            let work = cx.background_executor().spawn(async move { rpfgame::guard(|| if is_exe { game.load_exe(&path) } else { game.load_key_file(&path) }) });
            cx.spawn_in(window, async move |this, cx| {
                let result = work.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    match result {
                        Ok(()) => {
                            this.dialog = None;
                            this.say(Notification::success("Keys loaded. They are saved on this computer."), window, cx);
                            this.refresh(window, cx);
                        }
                        Err(why) => this.say(Notification::error(format!("This file has no keys: {why:#}")), window, cx),
                    }
                    cx.notify();
                });
            })
            .detach();
        });
    }

    fn draw_keys(&self, cx: &mut Context<Self>) -> Div {
        let keys = self.game.keys();
        let has_keys = keys.is_some();
        column()
            .child(title("key", "Encryption keys"))
            .child(text("Most archives are encrypted. The keys are in your own copy of the game, and you load them once."))
            .child(text("They are saved on this computer, and never leave it.").text_color(rgb(FG_2)))
            .children(keys.map(|k| note(GREEN, "check", format!("Keys are loaded ({k})."))))
            .child(
                row()
                    .items_stretch()
                    .gap(px(10.))
                    .my(px(14.))
                    .child(choice("from-exe", "upload", "Load from the game executable", "Pick game_scarlett_master.exe from the game folder.").on_click(cx.listener(|this, _, window, cx| this.take_keys(true, window, cx))))
                    .child(choice("from-file", "key", "Load a key file", "A .vrpfkey file that you exported here before.").on_click(cx.listener(|this, _, window, cx| this.take_keys(false, window, cx)))),
            )
            .when(has_keys, |d| {
                let game = self.game.clone();
                d.child(row().gap(px(10.)).my(px(8.)).child(btn("export-keys", "Export key file").icon("download").on_click(move |_, window, cx| {
                    let game = game.clone();
                    ui::save_as("rpf9-keys.vrpfkey", move || game.engine().key_file(), window, cx);
                })).child(grow()).child(btn("forget-keys", "Forget keys").icon("trash").ghost().on_click(cx.listener(|this, _, window, cx| {
                    this.game.forget_keys();
                    this.say(Notification::success("The saved keys are gone. This window still has them until you close it."), window, cx);
                }))))
                .child(small("Do not share the key file publicly."))
            })
            .child(small("Archives that are not encrypted open without keys."))
    }

    fn change_names(&mut self, cx: &mut Context<Self>, work: impl FnOnce(&mut rpfgame::NameChoice)) {
        self.settings = Settings::change(|s| work(&mut s.names));
        self.names_changed = true;
        cx.notify();
    }

    fn draw_names(&self, cx: &mut Context<Self>) -> Div {
        let status = match &self.names {
            NameState::Waiting => "Not loaded yet. Lists load when you open an archive.".to_owned(),
            NameState::Loading => "Loading".to_owned(),
            NameState::Ready(files, hashes) => format!("{} file names and {} hash names loaded", ui::count(*files), ui::count(*hashes)),
        };
        let lists = NAME_LISTS.iter().enumerate().map(|(i, x)| {
            let is_on = self.settings.names.is_on(x);
            let (edge, back) = if x.unconfirmed { (faint(AMBER, 0.45), faint(AMBER, 0.1)) } else { (rgb(LINE_2).into(), rgb(BG_1).into()) };
            let home = x.homepage.clone();
            row()
                .id(("list", i))
                .w_full()
                .gap(px(10.))
                .px(px(11.))
                .py(px(9.))
                .rounded(px(8.))
                .border_1()
                .border_color(edge)
                .bg(back)
                .cursor_pointer()
                .when(!is_on, |d| d.opacity(0.55))
                .child(tick(Some(is_on)))
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(row().gap(px(6.)).child(div().font_weight(FontWeight::BOLD).when(x.unconfirmed, |d| d.text_color(rgb(AMBER))).child(x.label.clone())).when(x.unconfirmed, |d| d.child(badge("Not confirmed", AMBER))).child(badge(x.size.clone(), FG_2)).when(x.urls.len() > 1, |d| d.child(badge(format!("{} files", x.urls.len()), FG_2))))
                        .child(muted(x.description.clone()).text_size(px(12.))),
                )
                .child(btn(("source", i), "Source").small().ghost().on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&home);
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.change_names(cx, |n| n.set(&NAME_LISTS[i], !is_on))))
        });
        let lists: Vec<_> = lists.collect();
        let own = |id: &'static str, i: usize, label: String, about: &'static str, is_url: bool, cx: &mut Context<Self>| {
            row().w_full().gap(px(10.)).px(px(11.)).py(px(9.)).rounded(px(8.)).border_1().border_color(rgb(LINE_2)).bg(rgb(BG_1)).child(icon("file", 14.)).child(column().flex_1().min_w_0().child(div().truncate().font_weight(FontWeight::BOLD).child(label)).child(muted(about).text_size(px(12.)))).child(btn((id, i), "").icon("trash").small().ghost().tip("Remove").on_click(cx.listener(move |this, _, _, cx| {
                this.change_names(cx, |n| if is_url { drop(n.urls.remove(i)) } else { drop(n.files.remove(i)) })
            })))
        };
        let urls: Vec<Div> = self.settings.names.urls.iter().enumerate().map(|(i, u)| own("remove-url", i, u.clone(), "Your own address", true, cx)).collect();
        let files: Vec<Div> = self.settings.names.files.iter().enumerate().map(|(i, f)| own("remove-file", i, f.display().to_string(), "Your own file", false, cx)).collect();
        column()
            .child(title("tag", "Names"))
            .child(text("The game only stores a hash of each name, which is a number calculated from it. These lists turn the hashes back into names."))
            .child(small("Downloaded from the projects on GitHub, and kept for a day."))
            .child(small(status))
            .child(column().gap(px(6.)).mb(px(12.)).children(lists).children(urls).children(files))
            .child(
                row()
                    .gap(px(8.))
                    .mb(px(10.))
                    .child(div().flex_1().child(Input::new(&self.url)))
                    .child(btn("add-url", "Add").icon("plus").on_click(cx.listener(|this, _, window, cx| {
                        let url = this.url.read(cx).value().trim().to_owned();
                        if !url.starts_with("https://") {
                            return this.say(Notification::error("An address starts with https://"), window, cx);
                        }
                        this.url.update(cx, |u, cx| u.set_value("", window, cx));
                        this.change_names(cx, |n| n.urls.push(url));
                    })))
                    .child(btn("add-file", "Add a file").icon("upload").on_click(cx.listener(|_, _, window, cx| pick("Add", false, window, cx, |this, paths, _, cx| this.change_names(cx, |n| n.files.extend(paths)))))),
            )
            .child(small("A list can be paths or names (one a line), a table of hash and name, or JSON. It can be a gzip file."))
            .child(row().child(grow()).child(btn("apply-names", "Apply and reload names").primary().off(!self.names_changed && matches!(self.names, NameState::Ready(..))).on_click(cx.listener(|this, _, window, cx| {
                (this.dialog, this.names_changed) = (None, false);
                this.load_names(window, cx);
            }))))
    }

    fn draw_go_to(&self, cx: &mut Context<Self>) -> Div {
        column()
            .child(title("open", "Go to"))
            .child(text("Paste the path of a file, folder or archive. Copy path in the preview gives one."))
            .child(row().gap(px(8.)).mb(px(10.)).child(div().flex_1().child(Input::new(&self.path))).child(btn("go-there", "Go").primary().on_click(cx.listener(|this, _, window, cx| this.go_to_typed(window, cx)))))
            .children(self.path_error.clone().map(|e| note(RED, "alert", e)))
    }

    fn progress(&self) -> Option<Div> {
        let job = self.job.as_ref()?;
        let (done, total) = job.progress.counts();
        let part = if total > 0 { done as f32 / total as f32 } else { 0. };
        let (step, stop) = (job.progress.step(), job.progress.clone());
        let step = if step.is_empty() { job.name.to_string() } else { step };
        Some(
            column()
                .my(px(14.))
                .gap(px(6.))
                .child(div().w_full().h(px(6.)).rounded(px(6.)).bg(rgb(BG_4)).child(div().h_full().rounded(px(6.)).w(relative(part)).bg(rgb(ACCENT))))
                .child(muted(if total > 0 { format!("{step}: {} of {}", ui::count(done), ui::count(total)) } else { step }).text_size(px(12.)))
                .child(muted("You can close this window, the work goes on.").text_size(px(12.)))
                .child(row().child(grow()).child(btn("stop-work", "Stop").on_click(move |_, _, _| stop.stop()))),
        )
    }

    fn draw_models(&self, cx: &mut Context<Self>) -> Div {
        let groups: Vec<_> = GROUPS
            .iter()
            .map(|(group, id, label, about)| {
                let is_on = self.models.groups.contains(group);
                check(*id, row().gap(px(6.)).child(*label).child(muted(*about).text_size(px(12.))), is_on).on_click(cx.listener(move |this, _, _, cx| {
                    if is_on {
                        this.models.groups.retain(|g| g != group);
                    } else {
                        this.models.groups.push(*group);
                    }
                    cx.notify();
                }))
            })
            .collect();
        column()
            .child(title("download", "Model lists"))
            .child(text("Save the hash and the names of all models, in one .json file for each kind."))
            .child(column().gap(px(4.)).mb(px(12.)).children(groups))
            .child(check("with-files", "Also list the model files of each one", self.models.with_files).mb(px(6.)).on_click(cx.listener(|this, _, _, cx| {
                this.models.with_files = !this.models.with_files;
                cx.notify();
            })))
            .child(small("This makes the lists much bigger."))
            .map(|d| match self.progress() {
                Some(progress) => d.child(progress),
                None => d.child(row().child(grow()).child(btn("save-models", "Save").icon("download").primary().off(self.models.groups.is_empty()).on_click(cx.listener(|_, _, window, cx| pick("Save here", true, window, cx, Desk::save_models))))),
            })
    }

    fn save_models(&mut self, folders: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(folder), None) = (folders.into_iter().next(), &self.job) else { return };
        let (game, groups, with_files) = (self.game.clone(), self.models.groups.clone(), self.models.with_files);
        let place = folder.clone();
        let work = move |progress: &rpfgame::Progress| {
            let lists = rpfgame::guard(|| rpfgame::model_lists(&game, &groups, with_files, progress))?;
            for (name, json) in &lists.files {
                std::fs::write(folder.join(format!("{name}.json")), json)?;
            }
            anyhow::Ok(lists)
        };
        let done = move |this: &mut Self, result: anyhow::Result<rpfgame::ModelLists>, window: &mut Window, cx: &mut Context<Self>| {
            let lists = match result {
                Ok(lists) => lists,
                Err(why) => return this.say(Notification::error(format!("The lists could not be made: {why:#}")), window, cx),
            };
            let skipped = if lists.skipped > 0 { format!(" {} files could not be read, so something may be missing.", ui::count(lists.skipped)) } else { String::new() };
            let left = if lists.left_out > 0 { format!(" {} vehicles are left out, because their name is needed to calculate the hash.", ui::count(lists.left_out)) } else { String::new() };
            if !lists.files.is_empty() {
                let note = Notification::success(format!("Saved {} models in {} lists.{skipped}{left}", ui::count(lists.models), lists.files.len()));
                let place = if let [(name, _)] = &lists.files[..] { place.join(format!("{name}.json")) } else { place };
                this.say(ui::with_place(note, place), window, cx);
            }
            if let Some(Dialog::Models) = this.dialog {
                this.dialog = None;
            }
            lists.failed.into_iter().for_each(|f| this.say(Notification::error(f), window, cx));
        };
        self.run("Making the lists", work, done, window, cx);
    }

    fn draw_extract(&self, target: &Target, cx: &mut Context<Self>) -> Div {
        let e = &self.extract;
        let is_busy = self.job.is_some();
        let one = |id: &'static str, label: &'static str, kind: Kind, cx: &mut Context<Self>| {
            radio(id, label, e.kind == kind).on_click(cx.listener(move |this, _, _, cx| {
                this.extract.kind = kind;
                cx.notify();
            }))
        };
        let switch = |id: &'static str, label: &'static str, is_on: bool, set: fn(&mut ExtractChoice), cx: &mut Context<Self>| {
            check(id, label, is_on).mb(px(6.)).on_click(cx.listener(move |this, _, _, cx| {
                set(&mut this.extract);
                cx.notify();
            }))
        };
        let more = match e.kind {
            Kind::All => column().child(switch("unpack", "Unpack nested archives into folders", e.unpack, |e| e.unpack = !e.unpack, cx)).child(small("Or keep them as .rpf files.")),
            Kind::Scripts => column()
                .child(switch("better", "Better version of the C# code", e.better, |e| e.better = !e.better, cx))
                .child(small(if e.better { "More names and types. All scripts of the story take about 3 minutes on a fast computer, and one minute more the first time." } else { "The quick version, with fewer names and types." }))
                .child(switch("notes", "Explain words and natives in a comment at the top of each file", e.notes, |e| e.notes = !e.notes, cx))
                .child(small("Also finds scripts in nested archives. All scripts of the story are more than 500 MB.")),
            Kind::Sounds => column().child(small("Also finds sounds in nested archives. You get a folder for each sound file, with .opus and .wav files.")),
            Kind::SoundFiles => column().child(small("Also finds sounds in nested archives.")),
        };
        column()
            .child(title("download", "Extract"))
            .child(text(format!("Extract files from {}.", target.label)))
            .child(
                column()
                    .gap(px(4.))
                    .mb(px(10.))
                    .child(one("all-files", "Every file", Kind::All, cx))
                    .child(one("sound-files", "Only sound files, as they are (.awc)", Kind::SoundFiles, cx))
                    .child(one("sounds", "Only sound files, converted so normal players can play them", Kind::Sounds, cx))
                    .child(one("scripts", "Only scripts, as C# (.cs)", Kind::Scripts, cx)),
            )
            .child(more)
            .map(|d| match self.progress().filter(|_| is_busy) {
                Some(progress) => d.child(progress),
                None => {
                    let target = target.clone();
                    d.child(row().mt(px(10.)).child(grow()).child(btn("save-folder", "Save to a folder").icon("folder").primary().on_click(cx.listener(move |_, _, window, cx| {
                        let target = target.clone();
                        pick("Save here", true, window, cx, move |this, folders, window, cx| this.extract_to(target, folders, window, cx));
                    }))))
                }
            })
    }

    fn extract_to(&mut self, target: Target, folders: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(folder), None) = (folders.into_iter().next(), &self.job) else { return };
        let (e, game, sets) = (&self.extract, self.game.clone(), self.scripts.clone());
        let (better, notes) = (e.better, e.notes);
        self.settings = Settings::change(|s| (s.better_code, s.code_notes) = (better, notes));
        let what = match e.kind {
            Kind::All => What::Files,
            Kind::SoundFiles => What::SoundFiles,
            Kind::Sounds => What::Sounds,
            Kind::Scripts => What::Scripts { better, notes },
        };
        let unpack = e.unpack || what != What::Files;
        let to = folder.join(ui::file_name(&target.name));
        let (shown, place) = (to.display().to_string(), to.clone());
        let work = move |progress: &rpfgame::Progress| {
            progress.say("Listing the files");
            let files = game.files_of(&target, unpack, progress);
            progress.say("");
            rpfgame::guard(|| game.extract(&files, what, &to, &|| sets.lists(&game), progress)).map(|r| (r, progress.is_stopped()))
        };
        let done = move |this: &mut Self, result: anyhow::Result<(rpfgame::Extract, bool)>, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(Dialog::Extract(_)) = this.dialog {
                this.dialog = None;
            }
            let has_files = result.as_ref().is_ok_and(|r| r.0.saved > 0);
            let note = match result {
                Ok((r, true)) => Notification::info(format!("Stopped. {} files were saved in {shown}.", ui::count(r.saved))),
                Ok((r, _)) if r.failed.is_empty() && r.saved == 0 => Notification::info("No files of this kind were found."),
                Ok((r, _)) => {
                    let quick = if r.quick > 0 { format!(" {} of them have the quick version, because the better one could not be made.", ui::count(r.quick)) } else { String::new() };
                    let text = format!("Saved {} files in {shown}.{quick}", ui::count(r.saved));
                    match r.failed.first() {
                        None => Notification::success(text),
                        Some(one) => Notification::warning(format!("{text} {} failed, like {one}", ui::count(r.failed.len()))),
                    }
                }
                Err(why) if why.to_string() == "stopped" => Notification::info("Stopped."),
                Err(why) => Notification::error(format!("Nothing was extracted: {why:#}")),
            };
            let note = if has_files { ui::with_place(note, place) } else { note };
            this.say(note, window, cx);
        };
        self.run("Extracting", work, done, window, cx);
    }

    fn draw_again(&self, name: &str, left: usize, for_all: bool, cx: &mut Context<Self>) -> Div {
        let answer = |choice: Stateful<Div>, how: Again, cx: &mut Context<Self>| {
            choice.on_click(cx.listener(move |this, _, window, cx| {
                let paths = std::mem::take(&mut this.waiting);
                this.open(paths, Some((how, for_all)), window, cx);
            }))
        };
        column()
            .child(title("copy", "Already open"))
            .child(text(format!("{name} is already open. What do you want to do?")))
            .child(
                row()
                    .items_stretch()
                    .gap(px(10.))
                    .my(px(14.))
                    .child(answer(choice("replace", "open", "Replace", "Close the open one."), Again::Replace, cx))
                    .child(answer(choice("skip", "x", "Skip", "Keep the open one."), Again::Skip, cx))
                    .child(answer(choice("copy", "plus", "Open as copy", "Keep both."), Again::Copy, cx)),
            )
            .when(left > 0, |d| {
                d.child(check("for-all", format!("Do this for the other {left} that are already open"), for_all).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(Dialog::Again(_, _, all)) = &mut this.dialog {
                        *all = !*all;
                    }
                    cx.notify();
                })))
            })
    }

    fn draw_about(&self, cx: &mut Context<Self>) -> Div {
        let new = match &self.updating {
            Updating::Found(new) => Some((new, btn("install", "Update now").primary().on_click(cx.listener(|this, _, window, cx| {
                this.dialog = None;
                this.install_update(window, cx);
            })))),
            Updating::Ready(new, program) => {
                let program = program.clone();
                Some((new, btn("restart", "Restart now").primary().on_click(move |_, _, cx| {
                    cx.set_restart_path(program.clone());
                    cx.restart();
                })))
            }
            _ => None,
        };
        let changes = new.map(|(new, button)| {
            let lines = new.changes.iter().map(|(version, lines)| column().gap(px(4.)).child(div().font_weight(FontWeight::SEMIBOLD).child(format!("Version {version}"))).children(lines.iter().map(|l| row().items_start().gap(px(8.)).text_color(rgb(FG_1)).child("•").child(div().flex_1().min_w_0().child(l.clone())))));
            column()
                .gap(px(10.))
                .mb(px(14.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("What is new in version {}", new.version)))
                // both boxes must be of this kind, else the window around it takes the scroll
                .child(div().rounded(px(6.)).bg(rgb(BG_1)).child(div().max_h(px(300.)).p(px(12.)).child(column().gap(px(14.)).children(lines)).overflow_y_scrollbar()))
                .child(row().child(button))
        });
        let is_new = changes.is_some();
        let version = if update::is_release() { format!("Version {}, the same number as the website.", update::VERSION) } else { "You built this version yourself, so it does not update.".into() };
        let link = |id: &'static str, label: &'static str, url: &'static str| div().id(id).cursor_pointer().text_color(rgb(ACCENT_2)).child(label).on_click(move |_, _, cx| cx.open_url(url));
        let head = |words: &'static str| div().mt(px(14.)).mb(px(6.)).font_weight(FontWeight::BOLD).child(words);
        column()
            .child(title("help", "About this app"))
            .child(text("View, search and extract the game archives of GTA VI. Your files never leave your computer."))
            .child(small(version))
            .children(changes)
            .when(update::is_release(), |d| {
                d.child(check("updates-itself", "Install new versions by itself", self.settings.updates_itself).mb(px(6.)).on_click(cx.listener(|this, _, _, cx| {
                    this.settings = Settings::change(|s| s.updates_itself = !s.updates_itself);
                    cx.notify();
                })))
                .child(small("It looks every 6 hours, and never restarts by itself."))
                .when(!is_new, |d| {
                    d.child(row().child(btn("check-update", "Look for a new version").small().on_click(cx.listener(|this, _, window, cx| {
                        this.dialog = None;
                        this.check_update(true, window, cx);
                    }))))
                })
            })
            .child(head("How to use it"))
            .child(small("1. Open the game folder. The keys load by themselves. You can also open single .rpf or .ttpf files, or drop them on the window."))
            .child(small("2. Browse the folders. Click a file to see it, and double click a folder or archive to open it. Use Search to look through names or contents."))
            .child(small(format!("3. Tick files to extract only those. Hold Shift to tick a range, and press {CTRL}+A for all of them.")))
            .child(head("Credits"))
            .child(small("Archive reading, decryption and texture decoding come from vicerpf (MIT) and bcpack-rs (MIT or Apache 2.0). The C# decompiler comes from OpenRage (MIT). The window is made with GPUI and GPUI Kit (Apache 2.0). Menus are drawn with tiny-skia (BSD), and videos are saved with OpenH264 from Cisco (BSD) and oxideav (MIT). Many file names come from the GTA6-StringsDatabase by OpenVI-CE. Not affiliated with Rockstar Games."))
            .child(row().flex_wrap().gap_x(px(16.)).text_size(px(12.)).child(link("vicerpf", "vicerpf", "https://github.com/0x000NULL/vicerpf")).child(link("bcpack", "bcpack-rs", "https://github.com/Ahmet-Dedeler/bcpack-rs")).child(link("openrage", "OpenRage", "https://github.com/ragetools/openrage")).child(link("strings", "GTA6-StringsDatabase", "https://github.com/OpenVI-CE-Team/GTA6-StringsDatabase")).child(link("gpui", "GPUI", "https://gpui.rs")).child(link("kit", "GPUI Kit", "https://github.com/longbridge/gpui-kit")))
    }
}
