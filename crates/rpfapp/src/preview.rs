//! Shows one file, in the way that fits what it is.
use crate::ask::{Ask, Spot, Target};
use crate::files::kind_icon;
use crate::settings::Settings;
use crate::code_links::Around;
use crate::colors::{Colored, Lang};
use crate::text_view::{Follow, HexView, Places, TextView};
use crate::texture_view::{Source, TextureView};
use crate::ui::{self, *};
use crate::{model_view, sound_view, video_view};
use anyhow::Result;
use gpui::{prelude::*, *};
use rpfgame::rpfcore::view::Part;
use rpfgame::{Code, FileId, Game, Item, Kind, Lists, Place, Scripts};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

const MODELS: [&str; 4] = ["zdr", "zft", "zdd", "zvert"];
/// How much of a file is looked at, to see if it is a text.
const SAMPLE: usize = 8192;
/// Larger files are not read by themselves.
const MOST_READ: u64 = 512 << 20;
const MOST_PLACES: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Preview,
    Details,
    Hex,
}

/// The scripts that were opened, by archive. They share the lists of names.
#[derive(Default)]
pub struct ScriptSets {
    lists: OnceLock<Arc<Lists>>,
    sets: Mutex<HashMap<rpfgame::ArchiveId, Arc<Scripts>>>,
}

impl ScriptSets {
    pub fn lists(&self, game: &Game) -> Arc<Lists> {
        self.lists
            .get_or_init(|| {
                game.load_english();
                Arc::new(Lists::load(&Settings::load().names))
            })
            .clone()
    }

    /// Lets go of the scripts in a folder or file that closes.
    pub fn forget(&self, root: &str) {
        self.sets.lock().unwrap_or_else(|e| e.into_inner()).retain(|id, _| id.disk.split('/').next() != Some(root));
    }

    fn of(&self, game: &Game, file: &FileId) -> Result<(Arc<Scripts>, u32)> {
        let FileId::Entry(id, entry) = file else { anyhow::bail!("A loose script does not have the other scripts that it needs. Open it from its archive to see its C# code.") };
        let lists = self.lists(game);
        let mut sets = self.sets.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(known) = sets.get(id) {
            return Ok((known.clone(), *entry));
        }
        let set = Arc::new(Scripts::open(game, id, lists)?);
        sets.insert(id.clone(), set.clone());
        Ok((set, *entry))
    }
}

/// What a file turned out to be, read on another thread.
enum Ready {
    /// With the end of the name to save it as, or nothing when the file is a text already.
    Text(Arc<Colored>, Option<&'static str>),
    Model(model_view::Loaded),
    Textures(Source, Vec<rpfgame::TextureInfo>),
    Sounds(Vec<sound_view::Line>),
    Video(video_view::Loaded),
    Menu,
    /// Something that this app can not show, with the end of its name.
    Other(Arc<Vec<u8>>, &'static str),
}

enum Body {
    Text(Entity<TextView>),
    Model(Entity<model_view::ModelView>),
    Textures(Entity<TextureView>),
    Sounds(Entity<sound_view::SoundView>),
    Video(Entity<video_view::VideoView>),
    /// It opens in a window of its own.
    Menu,
    Other(Arc<Vec<u8>>, &'static str),
}

/// How far the better version of the code is.
#[derive(Default)]
enum Better {
    #[default]
    None,
    Working,
    Ready(Code, Arc<Colored>),
    Failed(SharedString),
}

#[derive(Default)]
struct Script {
    is_writing: bool,
    error: Option<SharedString>,
    about: Vec<String>,
    notices: Vec<SharedString>,
    better: Better,
    is_help: bool,
}

struct Open {
    path: SharedString,
    item: Item,
    spot: Option<Spot>,
    about: Option<(&'static str, &'static str)>,
    parts: Vec<(SharedString, Body)>,
    /// The label of the part that is on the screen.
    part: SharedString,
    tab: Tab,
    is_loading: bool,
    error: Option<SharedString>,
    data: Option<Arc<Vec<u8>>>,
    hex: Option<Entity<HexView>>,
    details: Vec<Detail>,
    script: Option<Script>,
}

struct Detail {
    name: &'static str,
    value: String,
    is_code: bool,
    hint: &'static str,
}

pub struct Preview {
    game: Arc<Game>,
    scripts: Arc<ScriptSets>,
    /// Where the cursor was in files that were open before.
    places: HashMap<String, Places>,
    open: Option<Open>,
    /// The tabs in the order in which someone likes them.
    order: Vec<Tab>,
    is_explained: bool,
    tasks: Vec<Task<()>>,
}

impl EventEmitter<Ask> for Preview {}

fn is_text(data: &[u8]) -> bool {
    let part = &data[..data.len().min(SAMPLE)];
    let bad = part.iter().filter(|b| **b < 9 || (14..32).contains(*b)).count();
    !part.contains(&0) && bad * 50 < part.len().max(1)
}

fn of_parts(parts: Vec<Part>, ext: &str) -> Result<Vec<(SharedString, Ready)>> {
    let one = |p: Part| {
        let end = match p.lang {
            "xml" => "xml",
            "json" => "json",
            "asm" => "asm",
            _ => "txt",
        };
        let ready = match p.kind {
            "text" => Ready::Text(Colored::new(String::from_utf8_lossy(&p.bytes).into(), Lang::of(p.lang, ext, "")), Some(end)),
            "model" => Ready::Model(model_view::Loaded::read(p.bytes, None)?),
            "image" => {
                let (width, height, _) = ui::read_image(&p.bytes).ok_or_else(|| anyhow::anyhow!("the picture could not be read"))?;
                Ready::Textures(Source::Png(Arc::new(p.bytes)), vec![info(p.label.clone(), width, height)])
            }
            "sounds" => Ready::Sounds(serde_json::from_slice(&p.bytes)?),
            _ => Ready::Other(Arc::new(p.bytes), if p.mime.contains("flash") { "swf" } else { "bin" }),
        };
        Ok((if p.label == "Script listing" { "Instructions".into() } else { p.label.into() }, ready))
    };
    parts.into_iter().map(one).collect()
}

fn info(name: String, width: u32, height: u32) -> rpfgame::TextureInfo {
    rpfgame::TextureInfo { name, width, height, levels: 1, layers: 1, format: "", kind: 1, bytes: 0 }
}

fn read(game: &Game, file: &FileId, item: &Item) -> Result<Vec<(SharedString, Ready)>> {
    let ext = item.ext();
    let is_resource = item.entry.as_ref().is_some_and(|e| e.virt > 0);
    let one = |ready| Ok(vec![("Preview".into(), ready)]);
    match ext.as_str() {
        _ if item.is_menu() => return one(Ready::Menu),
        _ if item.texture.is_some() => return one(Ready::Textures(Source::Game(Arc::new(Game::default()), file.clone()), game.textures(file)?)),
        "ztd" if is_resource => return one(Ready::Textures(Source::Game(Arc::new(Game::default()), file.clone()), game.textures(file)?)),
        e if MODELS.contains(&e) && is_resource => {
            let m = game.model(file)?;
            let wanted = m.textures.iter().filter(|t| !t.placeholder).count();
            return one(Ready::Model(model_view::Loaded::read(m.glb, Some((m.textures.iter().filter(|t| t.found).count(), wanted)))?));
        }
        "bk2" => return one(Ready::Video(video_view::Loaded::read(game.read(file)?)?)),
        "png" | "jpg" | "jpeg" => {
            let data = game.read(file)?;
            if let Some((width, height, _)) = ui::read_image(&data) {
                return one(Ready::Textures(Source::Png(Arc::new(data)), vec![info(item.name.clone(), width, height)]));
            }
        }
        _ => {}
    }
    let parts = of_parts(game.view(file).unwrap_or_default(), &ext)?;
    if !parts.is_empty() {
        return Ok(parts);
    }
    let data = game.read(file)?;
    if !is_text(&data) {
        return Ok(Vec::new());
    }
    let text = String::from_utf8_lossy(data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data));
    let head: String = text.chars().take(256).collect();
    one(Ready::Text(Colored::new(text.as_ref().into(), Lang::of("", &ext, &head)), None))
}

fn details(game: &Game, path: &str, item: &Item) -> Vec<Detail> {
    let row = |name, value: String| Detail { name, value, is_code: false, hint: "" };
    let code = |name, value: String, hint| Detail { name, value, is_code: true, hint };
    let size = |v: u64| format!("{} ({} bytes)", ui::bytes(v), ui::count(v as usize));
    let yes = |v: bool| if v { "Yes" } else { "No" }.to_owned();
    let mut out = vec![row("Path", path.to_owned())];
    if let Some(e) = &item.entry {
        out.extend([
            row("Name", if e.is_named { e.name.to_string() } else { "Not known (not in the name list)".into() }),
            code("Name hash", format!("{:016x}", e.hash), "MurmurHash3 based 64-bit hash of the name, which the archive stores instead of the name"),
            code("JOAAT hash", e.hash32.map_or("None".into(), |h| format!("0x{h:08X} ({h})")), "Jenkins one-at-a-time 32-bit hash of the name"),
            row("Type", e.ty.map_or("Untyped file".into(), |t| format!("{} (type {t})", item.ext()))),
            row("Size", size(e.size)),
            row("Stored size", size(e.stored)),
            row("Ratio", if e.size > 0 { format!("{:.1}%", e.stored as f64 / e.size as f64 * 100.) } else { String::new() }),
            code("Offset", format!("0x{:X} ({})", e.offset, ui::count(e.offset as usize)), ""),
            row("Compression", e.codec.to_owned()),
            row("Chunks", if e.chunks > 0 { format!("{} (format {})", e.chunks, e.chunk_format) } else { "None, stored in one piece".into() }),
            row("Encrypted", if e.encrypted { "Yes, AES-256 CTR".into() } else { "No".into() }),
        ]);
        if e.virt > 0 {
            out.push(Detail { name: "Resource", value: format!("Virtual block {}, physical block {}", ui::bytes(e.virt), ui::bytes(e.size.saturating_sub(e.virt))), is_code: false, hint: "Resources are loaded into memory as two blocks: CPU data and GPU data" });
        }
    } else if item.texture.is_none() {
        out.push(row("Size", size(item.size)));
        out.push(row("Source", if item.kind == Kind::Folder { "A folder".into() } else { "A loose file on your disk".into() }));
    }
    if let Some(Place::Archive(id, at)) = &item.place {
        if let (true, Ok(i)) = (at.is_empty(), game.archive_info(id)) {
            out.extend([
                code("Archive id", format!("{:016x}", i.id), ""),
                row("Entries", ui::count(i.entries)),
                row("Archive size", ui::bytes(i.size)),
                row("TOC encrypted", if i.crypt != 0 { format!("Yes (cipher byte 0x{:02X})", i.crypt) } else { "No".into() }),
                code("TOC size", format!("0x{:X} ({} bytes)", i.toc_size, ui::count(i.toc_size as usize)), ""),
                Detail { name: "Columns", value: i.columns.to_string(), is_code: false, hint: "The table of contents is stored as columns of values, one column per kind of value" },
                row("Signed", if i.is_signed { "Yes, RSA-2048".into() } else { yes(false) }),
                row("Platform", i.platform.to_owned()),
            ]);
        }
    }
    if let Some(t) = &item.texture {
        let slices = match () {
            _ if t.is_cube => format!("{} (cube faces)", t.slices),
            _ if t.is_volume => format!("{} (volume depth)", t.slices),
            _ => t.slices.to_string(),
        };
        out.extend([
            code("Texture hash", format!("{:016x}", t.hash), ""),
            row("Format", format!("{} (DXGI {})", t.format, t.dxgi)),
            row("Size", format!("{}×{}", t.width, t.height)),
            row("Mip levels", t.levels.to_string()),
            row("Slices", slices),
            row("Tile mode", t.tile_mode.to_string()),
        ]);
    }
    out.retain(|d| !d.value.is_empty());
    out
}

impl Preview {
    pub fn new(game: Arc<Game>, scripts: Arc<ScriptSets>) -> Preview {
        Preview { game, scripts, places: HashMap::new(), open: None, order: vec![Tab::Preview, Tab::Details, Tab::Hex], is_explained: Settings::load().explains.unwrap_or(true), tasks: Vec::new() }
    }

    pub fn use_scripts(&mut self, scripts: Arc<ScriptSets>) {
        self.scripts = scripts;
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The video that is on the screen now.
    pub fn video(&self) -> Option<Entity<video_view::VideoView>> {
        let open = self.open.as_ref().filter(|o| o.tab == Tab::Preview)?;
        match &open.parts.iter().find(|p| p.0 == open.part).or(open.parts.first())?.1 {
            Body::Video(v) => Some(v.clone()),
            _ => None,
        }
    }

    pub fn path(&self) -> Option<&str> {
        self.open.as_ref().map(|o| &*o.path)
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tasks.clear();
        if let Some(open) = self.open.take() {
            for (label, body) in open.parts {
                if let Body::Text(text) = &body {
                    // enough for a long walk through many files
                    if self.places.len() >= MOST_PLACES {
                        self.places.clear();
                    }
                    self.places.insert(format!("{} {label}", open.path), text.read(cx).places());
                }
                Self::drop_body(body, window, cx);
            }
        }
        cx.notify();
    }

    fn drop_body(body: Body, window: &mut Window, cx: &mut Context<Self>) {
        match body {
            Body::Model(v) => v.update(cx, |v, cx| v.close(window, cx)),
            Body::Textures(v) => v.update(cx, |v, cx| v.close(window, cx)),
            Body::Video(v) => v.update(cx, |v, cx| v.close(window, cx)),
            Body::Text(_) | Body::Sounds(_) | Body::Menu | Body::Other(..) => {}
        }
    }

    pub fn show(&mut self, path: String, item: Item, spot: Option<Spot>, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.as_ref().is_some_and(|o| *o.path == path) {
            if let Some(open) = &mut self.open {
                open.spot = spot;
            }
            return self.go_to_spot(window, cx);
        }
        self.close(window, cx);
        let about = match item.kind {
            Kind::Folder if matches!(item.place, Some(Place::Archive(..))) => Some(("Folder", "Archives have no real folders. This folder comes from the paths in the names of the files inside it.")),
            Kind::Folder => Some(("Folder", "A folder on your disk.")),
            _ => rpfgame::describe(&item.ext()),
        };
        let is_file = item.kind == Kind::File && item.file.is_some() && item.size <= MOST_READ;
        let script = item.is_script().then(|| Script { is_writing: true, ..Script::default() });
        self.open = Some(Open { path: path.clone().into(), item: item.clone(), spot, about, parts: Vec::new(), part: if item.is_script() { "C#".into() } else { SharedString::default() }, tab: Tab::Details, is_loading: is_file, error: None, data: None, hex: None, details: Vec::new(), script });
        self.choose_tab();
        let (game, one, at) = (self.game.clone(), item.clone(), path.clone());
        let work = cx.background_executor().spawn(async move { details(&game, &at, &one) });
        self.tasks.push(cx.spawn(async move |this, cx| {
            let rows = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(open) = &mut this.open {
                    open.details = rows;
                }
                cx.notify();
            });
        }));
        if let (true, Some(file)) = (is_file, item.file.clone()) {
            if item.is_script() {
                self.write_code(false, window, cx);
            }
            let (game, wanted) = (self.game.clone(), file.clone());
            let work = cx.background_executor().spawn(async move { rpfgame::guard(|| read(&game, &wanted, &item)) });
            self.tasks.push(cx.spawn_in(window, async move |this, cx| {
                let result = work.await;
                let _ = this.update_in(cx, |this, window, cx| this.take(result, &file, window, cx));
            }));
        }
        cx.notify();
    }

    fn take(&mut self, result: Result<Vec<(SharedString, Ready)>>, file: &FileId, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.open.as_ref().map(|o| o.item.name.clone()).unwrap_or_default();
        let bodies = result.map(|list| list.into_iter().map(|(label, r)| (label, self.body(r, file, &name, window, cx))).collect::<Vec<_>>());
        let Some(open) = &mut self.open else { return };
        open.is_loading = false;
        match bodies {
            Ok(list) => open.parts.extend(list),
            Err(why) => open.error = Some(format!("{why:#}").into()),
        }
        self.choose_tab();
        if self.open.as_ref().is_some_and(|o| o.tab == Tab::Hex) {
            self.read_hex(window, cx);
        }
        self.go_to_spot(window, cx);
        cx.notify();
    }

    fn body(&self, ready: Ready, file: &FileId, name: &str, window: &mut Window, cx: &mut Context<Self>) -> Body {
        let game = self.game.clone();
        match ready {
            Ready::Text(text, end) => {
                let name = end.map_or(name.to_owned(), |e| format!("{name}.{e}"));
                Body::Text(cx.new(|cx| TextView::new(text, name, None, window, cx)))
            }
            Ready::Model(loaded) => Body::Model(cx.new(|cx| model_view::ModelView::new(loaded, name.to_owned(), cx))),
            Ready::Textures(source, list) => {
                let source = match source {
                    Source::Game(_, file) => Source::Game(game, file),
                    other => other,
                };
                Body::Textures(cx.new(|cx| TextureView::new(source, name.to_owned(), list, window, cx)))
            }
            Ready::Sounds(list) => Body::Sounds(cx.new(|cx| sound_view::SoundView::new(game, file.clone(), name.to_owned(), list, window, cx))),
            Ready::Video(loaded) => Body::Video(cx.new(|cx| video_view::VideoView::new(loaded, (game, file.clone(), name.to_owned()), window, cx))),
            Ready::Menu => Body::Menu,
            Ready::Other(data, ext) => Body::Other(data, ext),
        }
    }

    fn has_preview(open: &Open) -> bool {
        match open.item.kind {
            Kind::Folder | Kind::Store => false,
            Kind::Archive => true,
            Kind::File => open.is_loading || !open.parts.is_empty() || open.script.is_some() || open.error.is_some(),
        }
    }

    fn choose_tab(&mut self) {
        let Some(open) = &mut self.open else { return };
        let can = |t: &&Tab| match t {
            Tab::Preview => Self::has_preview(open),
            Tab::Hex => matches!(open.item.kind, Kind::File),
            Tab::Details => true,
        };
        open.tab = self.order.iter().find(can).copied().unwrap_or(Tab::Details);
    }

    fn pick_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.order.retain(|t| *t != tab);
        self.order.insert(0, tab);
        if let Some(open) = &mut self.open {
            open.tab = tab;
        }
        if tab == Tab::Hex {
            self.read_hex(window, cx);
        }
        cx.notify();
    }

    fn read_hex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref().filter(|o| o.hex.is_none() && o.item.kind == Kind::File) else { return };
        let (Some(file), game) = (open.item.file.clone(), self.game.clone()) else { return };
        let work = cx.background_executor().spawn(async move { rpfgame::guard(|| game.read(&file)) });
        self.tasks.push(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let Some(open) = &mut this.open else { return };
                match result {
                    Ok(data) => {
                        let data = Arc::new(data);
                        open.data = Some(data.clone());
                        open.hex = Some(cx.new(|_| HexView::new(data)));
                    }
                    Err(why) => open.error = Some(format!("{why:#}").into()),
                }
                cx.notify();
            });
        }));
    }

    /// Writes the script as C#. The better version takes longer, and waits until someone asks for it.
    fn write_code(&mut self, better: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.open.as_ref().and_then(|o| o.item.file.clone()) else { return };
        let (game, sets) = (self.game.clone(), self.scripts.clone());
        let work = cx.background_executor().spawn(async move {
            rpfgame::guard(|| {
                let (scripts, entry) = sets.of(&game, &file)?;
                if better {
                    scripts.improve(&game, &Default::default())?;
                }
                let mut code = scripts.code(&game, entry)?;
                let text = Colored::new(std::mem::take(&mut code.text).into(), Lang::CSharp);
                Ok((code, text))
            })
        });
        self.tasks.push(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(script) = this.open.as_mut().and_then(|o| o.script.as_mut()) else { return };
                script.is_writing = false;
                match result {
                    Ok((code, text)) if better => script.better = Better::Ready(code, text),
                    Ok((code, text)) => {
                        let is_better = code.is_better;
                        script.better = if is_better { Better::None } else { Better::Working };
                        this.use_code(code, text, window, cx);
                        if !is_better {
                            this.write_code(true, window, cx);
                        }
                    }
                    Err(why) if better => script.better = Better::Failed(format!("{why:#}").into()),
                    Err(why) => script.error = Some(format!("{why:#}").into()),
                }
                cx.notify();
            });
        }));
    }

    fn use_code(&mut self, code: Code, text: Arc<Colored>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        let name = format!("{}.cs", open.item.name);
        let around = Arc::new(Around { modules: code.modules, types: code.types, lists: self.scripts.lists(&self.game) });
        let problems = around.lists.problems.clone();
        let view = cx.new(|cx| TextView::new(text, name, Some(around), window, cx));
        cx.subscribe(&view, |this, _, Follow(file, spot): &Follow, cx| {
            if let Some((path, item)) = this.game.item(file) {
                cx.emit(Ask::Show(path, item, Some(spot.clone())));
            }
        })
        .detach();
        let view = Body::Text(view);
        if let Some(script) = &mut open.script {
            script.about = code.about;
            let failed = (code.failed > 0).then(|| format!("{} could not be written as C#. A comment in the code says which. The tab Instructions shows what they do, step by step.", if code.failed == 1 { "One function".into() } else { format!("{} functions", ui::count(code.failed)) }));
            script.notices = failed.into_iter().chain(problems).map(SharedString::from).collect();
        }
        match open.parts.iter_mut().find(|p| p.0 == "C#") {
            Some(part) => part.1 = view,
            None => open.parts.insert(0, ("C#".into(), view)),
        }
        self.go_to_spot(window, cx);
    }

    fn show_better(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(script) = self.open.as_mut().and_then(|o| o.script.as_mut()) else { return };
        if let Better::Ready(code, text) = std::mem::take(&mut script.better) {
            self.use_code(code, text, window, cx);
        }
        cx.notify();
    }

    /// Puts the cursor of each text where it was the last time.
    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        for (label, body) in &open.parts {
            if let (Body::Text(text), Some(places)) = (body, self.places.remove(&format!("{} {label}", open.path))) {
                text.update(cx, |t, cx| t.go_back_to(places, window, cx));
            }
        }
    }

    /// Goes to what someone clicked in a list of results, when the text is there.
    fn go_to_spot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        let Some(spot) = open.spot.clone() else { return self.go_back(window, cx) };
        let wanted = if let Spot::Line(_) = spot { "" } else { "C#" };
        let Some(i) = open.parts.iter().position(|p| matches!(p.1, Body::Text(_)) && (wanted.is_empty() || p.0 == wanted)) else { return };
        let Body::Text(text) = &open.parts[i].1 else { return };
        let text = text.clone();
        (open.part, open.spot, open.tab) = (open.parts[i].0.clone(), None, Tab::Preview);
        text.update(cx, |t, cx| {
            let line = match spot {
                Spot::Line(line) => Some(line),
                Spot::Code(at) => return t.open_code(at, window, cx),
                Spot::Link(link) => return t.open_link(&link, window, cx),
            };
            line.into_iter().for_each(|l| t.go_to(l, window, cx));
        });
        cx.notify();
    }

    fn head(&self, open: &Open, cx: &mut Context<Self>) -> Div {
        let (name, color) = kind_icon(&open.item);
        let path = open.path.clone();
        let file = open.item.file.clone();
        let is_file = open.item.kind == Kind::File;
        let save = |button: Btn, is_raw: bool| {
            let (game, file, name) = (self.game.clone(), file.clone(), open.item.name.clone());
            button.on_click(move |_, window, cx| {
                let (Some(file), game) = (file.clone(), game.clone()) else { return };
                let name = if is_raw { format!("{name}.raw") } else { name.clone() };
                ui::save_as(&name, move || if is_raw { game.read_raw(&file) } else { game.read(&file) }, window, cx);
            })
        };
        let target = Target { name: open.item.name.clone(), label: open.item.name.clone(), items: Vec::new(), place: open.item.place.clone(), skip: String::new() };
        row()
            .flex_none()
            .w_full()
            .gap(px(10.))
            .px(px(12.))
            .min_h(px(54.))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(icon(name, 18.).text_color(rgb(color)))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(div().id("open-name").truncate().font_weight(FontWeight::SEMIBOLD).tooltip(tip(open.item.name.clone())).child(SharedString::from(open.item.name.clone())))
                    .child(div().id("open-path").truncate().text_size(px(11.5)).text_color(rgb(FG_2)).tooltip(tip(path.clone())).child(path.clone())),
            )
            .child(
                row()
                    .flex_none()
                    .gap(px(6.))
                    .child(btn("copy-path", "").icon("copy").small().ghost().tip("Copy path").on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(path.to_string()))))
                    .when(is_file && open.item.entry.is_some(), |d| d.child(save(btn("raw", "Raw").small().ghost().tip("The bytes as stored in the archive, still compressed and encrypted"), true)))
                    .map(|d| if is_file { d.child(save(btn("download", "Download").icon("download").small(), false)) } else { d.child(btn("extract-open", "Extract").icon("download").small().on_click(cx.listener(move |_, _, _, cx| cx.emit(Ask::Extract(target.clone()))))) })
                    .child(btn("close-file", "").icon("x").small().ghost().tip("Close (Esc)").on_click(cx.listener(|_, _, _, cx| cx.emit(Ask::Unselect)))),
            )
    }

    fn about(&self, (title, text): (&'static str, &'static str), cx: &mut Context<Self>) -> Div {
        let is_open = self.is_explained;
        let turn = if is_open { 0.25 } else { 0. };
        column()
            .flex_none()
            .w_full()
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(linear_gradient(180., linear_color_stop(faint(ACCENT, 0.05), 0.), linear_color_stop(faint(ACCENT, 0.), 1.)))
            .child(
                row()
                    .id("about")
                    .w_full()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .cursor_pointer()
                    .child(icon("info", 14.).text_color(rgb(ACCENT_2)))
                    .child(div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(muted(if is_open { "Hide" } else { "What is this?" }).flex_1().text_size(px(11.5)))
                    .child(icon("chevron", 12.).text_color(rgb(FG_3)).with_transformation(Transformation::rotate(percentage(turn))))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.is_explained = !this.is_explained;
                        Settings::change(|s| s.explains = Some(this.is_explained));
                        cx.notify();
                    })),
            )
            .when(is_open, |d| d.child(div().id("about-text").pl(px(34.)).pr(px(14.)).pb(px(11.)).max_h(px(180.)).overflow_y_scroll().text_size(px(12.5)).line_height(px(19.)).text_color(rgb(FG_1)).child(text)))
    }

    fn tabs(&self, open: &Open, cx: &mut Context<Self>) -> Div {
        let one = |tab: Tab, label: &'static str, cx: &mut Context<Self>| {
            let is_on = open.tab == tab;
            div()
                .id(label)
                .px(px(10.))
                .py(px(8.))
                .border_b_2()
                .border_color(if is_on { rgb(ACCENT).into() } else { transparent_black() })
                .text_color(rgb(if is_on { FG } else { FG_2 }))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(|d| d.text_color(rgb(FG)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.pick_tab(tab, window, cx)))
        };
        row()
            .flex_none()
            .w_full()
            .gap(px(2.))
            .px(px(10.))
            .border_b_1()
            .border_color(rgb(LINE))
            .when(Self::has_preview(open), |d| d.child(one(Tab::Preview, "Preview", cx)))
            .child(one(Tab::Details, "Details", cx))
            .when(open.item.kind == Kind::File, |d| d.child(one(Tab::Hex, "Hex", cx)))
    }

    fn details(&self, open: &Open) -> impl IntoElement {
        let rows = open.details.iter().enumerate().map(|(i, d)| {
            let hint = d.hint;
            row()
                .w_full()
                .items_start()
                .py(px(7.))
                .border_b_1()
                .border_color(rgb(LINE))
                .child(row().flex_none().w(px(140.)).gap(px(5.)).text_color(rgb(FG_2)).font_weight(FontWeight::MEDIUM).child(d.name).when(!hint.is_empty(), |r| r.child(div().id(("hint", i)).flex().items_center().justify_center().size(px(13.)).rounded_full().bg(rgb(BG_3)).text_size(px(9.)).tooltip(tip(hint)).child("?"))))
                .child(div().flex_1().min_w_0().when(d.is_code, |c| c.font_family(MONO).text_size(px(12.))).child(d.value.clone()))
        });
        div().id("details").size_full().overflow_y_scroll().px(px(14.)).py(px(10.)).child(column().w_full().children(rows))
    }

    fn notice(&self, name: &'static str, color: u32, text: impl Into<SharedString>) -> Div {
        row().flex_none().w_full().gap(px(8.)).px(px(12.)).py(px(6.)).border_b_1().border_color(rgb(LINE)).bg(if color == AMBER { faint(AMBER, 0.1) } else { rgb(BG_2).into() }).text_color(rgb(color)).text_size(px(12.)).child(if name == "spinner" { spinner(13.).into_any_element() } else { icon(name, 13.).text_color(rgb(color)).into_any_element() }).child(div().flex_1().min_w_0().child(text.into()))
    }

    fn script(&self, script: &Script, cx: &mut Context<Self>) -> Div {
        let better = match &script.better {
            Better::None => None,
            Better::Working => Some(self.notice("spinner", FG_1, "Making a better version of this code in the background. The first time, that takes about a minute for each archive. You can read on.")),
            Better::Ready(..) => Some(self.notice("check", FG_1, "A better version of this code is ready. The place where you are reading can move.").child(btn("better", "Show the better version").small().on_click(cx.listener(|this, _, window, cx| this.show_better(window, cx))))),
            Better::Failed(why) => Some(self.notice("info", FG_1, format!("The better version of this code could not be made. This version still works. ({why})"))),
        };
        let help = script.is_help.then(|| {
            div().id("help").flex_none().w_full().max_h(px(300.)).overflow_y_scroll().px(px(16.)).py(px(10.)).border_b_1().border_color(rgb(LINE)).bg(rgb(BG_2)).text_size(px(12.)).text_color(rgb(FG_1)).child(
                column().gap(px(5.)).child("The game does not keep everything of its original code. These are the notes of the decompiler of OpenRage on how to read this script.").children(script.about.iter().map(|l| row().items_start().gap(px(8.)).child("•").child(div().flex_1().min_w_0().child(l.clone())))),
            )
        });
        column().flex_none().w_full().children(script.notices.iter().map(|n| self.notice("alert", AMBER, n.clone()))).children(better).children(help)
    }

    fn preview(&self, open: &Open, cx: &mut Context<Self>) -> AnyElement {
        if let (Kind::Archive, Some(place)) = (open.item.kind, open.item.place.clone()) {
            return message("").child(icon("archive", 28.).text_color(rgb(FG_3))).child(if open.item.entry.is_some() { "This is a nested archive." } else { "This is an archive." }).child(btn("open-archive", "Open it").icon("open").primary().on_click(cx.listener(move |_, _, _, cx| cx.emit(Ask::Go(place.clone()))))).into_any_element();
        }
        let is_code = open.script.is_some() && open.part == "C#";
        let part = open.parts.iter().find(|p| p.0 == open.part).or(open.parts.first().filter(|_| !is_code));
        let writing = open.script.as_ref().filter(|s| is_code && (s.is_writing || s.error.is_some()));
        let body = match (writing, part.map(|p| &p.1)) {
            (Some(Script { error: Some(why), .. }), _) => message("").child(icon("alert", 24.).text_color(rgb(FG_3))).child(why.clone()).into_any_element(),
            (Some(_), _) => waiting("Writing the code").into_any_element(),
            _ if open.is_loading => waiting(format!("Reading {}", ui::bytes(open.item.size))).into_any_element(),
            (_, Some(Body::Text(v))) => v.clone().into_any_element(),
            (_, Some(Body::Model(v))) => v.clone().into_any_element(),
            (_, Some(Body::Textures(v))) => v.clone().into_any_element(),
            (_, Some(Body::Sounds(v))) => v.clone().into_any_element(),
            (_, Some(Body::Video(v))) => v.clone().into_any_element(),
            (_, Some(Body::Menu)) => {
                let (path, item) = (open.path.to_string(), open.item.clone());
                message("")
                    .child(icon("store", 28.).text_color(rgb(FG_3)))
                    .child("This is a menu. Open it to see its scripts, pictures, clips, shapes and fonts.")
                    .child(btn("open-menu", "Open the menu").icon("open").primary().on_click(cx.listener(move |_, _, _, cx| cx.emit(Ask::Menu(path.clone(), item.clone())))))
                    .child(muted("You can also double click it in the list."))
                    .into_any_element()
            }
            (_, Some(Body::Other(data, ext))) => {
                let (data, name) = (data.clone(), format!("{}.{ext}", open.item.name));
                message("").child(icon("file", 28.).text_color(rgb(FG_3))).child(format!("{}: {}", if *ext == "swf" { "Flash movie" } else { "Data" }, ui::bytes(data.len() as u64))).child(muted("This app cannot show this format yet. Save it and open it with a program that knows it.")).child(btn("save-other", format!("Save as .{ext}")).icon("download").primary().on_click(move |_, window, cx| {
                    let data = data.clone();
                    ui::save_as(&name, move || Ok(data.to_vec()), window, cx);
                })).into_any_element()
            }
            (_, None) => message(open.error.clone().unwrap_or_default()).into_any_element(),
        };
        // the code of a script comes later than its instructions, but it goes first
        let waits = open.script.is_some() && !open.parts.iter().any(|p| p.0 == "C#");
        let labels = waits.then(|| SharedString::from("C#")).into_iter().chain(open.parts.iter().map(|p| p.0.clone())).collect::<Vec<_>>();
        let now = if is_code { Some(open.part.clone()) } else { part.map(|p| p.0.clone()) };
        // a file that is a text already has the download button at the top
        let text = part.filter(|p| p.0 != "Preview").and_then(|p| if let Body::Text(t) = &p.1 { Some(t.read(cx)) } else { None }).map(|t| (t.facts(), t.save_button()));
        let has_pills = labels.len() > 1;
        let pills = (has_pills || text.is_some()).then(|| {
            let help = open.script.as_ref().filter(|s| is_code && !s.about.is_empty());
            bar()
                .gap(px(4.))
                .children(labels.into_iter().enumerate().filter(|_| has_pills).map(|(i, label)| {
                    let is_on = now.as_ref() == Some(&label);
                    pill(("part", i), label.clone(), is_on).on_click(cx.listener(move |this, _, _, cx| {
                        this.open.iter_mut().for_each(|o| o.part = label.clone());
                        cx.notify();
                    }))
                }))
                .children(text.as_ref().map(|t| muted(t.0.clone()).px(px(6.))))
                .child(grow())
                .when(help.is_some(), |d| {
                    d.child(btn("explain", "Explain").icon("info").small().tip("What the words in this code mean").on_click(cx.listener(|this, _, _, cx| {
                        if let Some(script) = this.open.as_mut().and_then(|o| o.script.as_mut()) {
                            script.is_help = !script.is_help;
                        }
                        cx.notify();
                    })))
                })
                .children(text.map(|t| t.1))
        });
        column().size_full().children(pills).children(open.script.as_ref().filter(|_| is_code).map(|s| self.script(s, cx))).child(div().flex_1().min_h_0().w_full().child(body)).into_any_element()
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(open) = self.open.take() else { return column().size_full().bg(rgb(BG_1)).child(message("Select a file to see it here.")) };
        let body = match open.tab {
            Tab::Details => self.details(&open).into_any_element(),
            Tab::Preview => self.preview(&open, cx),
            Tab::Hex => match (&open.hex, &open.error) {
                (Some(hex), _) => hex.clone().into_any_element(),
                (None, Some(why)) => message(why.clone()).into_any_element(),
                (None, None) => waiting(format!("Reading {}", ui::bytes(open.item.size))).into_any_element(),
            },
        };
        let bytes = open.data.as_ref().map_or_else(|| ui::bytes(open.item.size), |d| format!("{} bytes", ui::count(d.len())));
        let out = column().size_full().bg(rgb(BG_1)).child(self.head(&open, cx)).children(open.about.map(|a| self.about(a, cx))).child(self.tabs(&open, cx)).child(div().flex_1().min_h_0().w_full().overflow_hidden().child(body)).child(foot().child(bytes));
        self.open = Some(open);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has one of its own
    use core::prelude::v1::test;

    #[test]
    fn a_text_is_told_from_other_data() {
        assert!(is_text(b"<a>\r\n\tb</a>") && is_text("é".repeat(5000).as_bytes()) && is_text(b""));
        assert!(!is_text(b"RSC\0\x01") && !is_text(&[1, 2, 3, 4, b'a']));
    }
}
