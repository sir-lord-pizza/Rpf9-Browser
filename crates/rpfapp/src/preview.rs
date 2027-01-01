//! Shows one file, in the way that fits what it is.
use crate::text_view::{HexView, TextView, language};
use crate::texture_view::{Source, TextureView};
use crate::{model_view, sound_view, ui, video_view};
use anyhow::Result;
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::spinner::Spinner;
use gpui_component::tab::{Tab, TabBar};
use gpui_component::theme::ActiveTheme;
use gpui_component::{Sizable, WindowExt, h_flex, notification::Notification, v_flex};
use rpfgame::rpfcore::view::Part;
use rpfgame::{Code, FileId, Game, Item, Kind, Scripts};
use std::path::Path;
use std::sync::Arc;

const MODELS: [&str; 4] = ["zdr", "zft", "zdd", "zvert"];
/// How much of a file is looked at, to see if it is a text.
const SAMPLE: usize = 4096;

/// What a file turned out to be, read on another thread.
enum Ready {
    Text(&'static str, Arc<str>, &'static str),
    Model(&'static str, model_view::Loaded),
    Textures(Vec<rpfgame::TextureInfo>),
    Images(Vec<(String, u32, u32, Vec<u8>)>),
    Sounds(Vec<sound_view::Line>),
    Video(video_view::Loaded),
}

enum Body {
    Text(Entity<TextView>),
    Hex(Entity<HexView>),
    Model(Entity<model_view::ModelView>),
    Textures(Entity<TextureView>),
    Sounds(Entity<sound_view::SoundView>),
    Video(Entity<video_view::VideoView>),
    Details,
}

struct Open {
    path: SharedString,
    item: Item,
    tabs: Vec<(SharedString, Body)>,
    at: usize,
    error: Option<SharedString>,
    about: Option<(&'static str, &'static str)>,
}

pub struct Preview {
    game: Option<Arc<Game>>,
    open: Option<Open>,
    is_loading: bool,
    task: Option<Task<()>>,
    better: Option<Task<()>>,
    /// The scripts of an archive, and the better code that is ready to be shown.
    scripts: Option<Arc<Scripts>>,
    waiting: Option<Arc<str>>,
    is_improving: bool,
}

fn is_text(data: &[u8]) -> bool {
    let part = &data[..data.len().min(SAMPLE)];
    !part.is_empty() && part.iter().all(|b| *b >= 0x20 || matches!(b, b'\n' | b'\r' | b'\t')) && std::str::from_utf8(part).map_or_else(|e| e.error_len().is_none(), |_| true)
}

fn leak(label: String) -> &'static str {
    match label.as_str() {
        "XML" => "XML",
        "JSON" => "JSON",
        "Facts" => "Facts",
        "Script listing" => "Instructions",
        _ => "Text",
    }
}

fn of_parts(parts: Vec<Part>, ext: &str, out: &mut Vec<Ready>) -> Result<()> {
    let mut images = Vec::new();
    for p in parts {
        match p.kind {
            "text" => out.push(Ready::Text(leak(p.label), String::from_utf8_lossy(&p.bytes).into(), language(p.lang, ext))),
            "model" => out.push(Ready::Model("3D view", model_view::Loaded::read(p.bytes, None)?)),
            "image" => images.extend(ui::read_image(&p.bytes).map(|(w, h, pixels)| (p.label, w, h, pixels))),
            "sounds" => out.push(Ready::Sounds(serde_json::from_slice(&p.bytes)?)),
            _ => {}
        }
    }
    if !images.is_empty() {
        out.insert(0, Ready::Images(images));
    }
    Ok(())
}

fn read(game: &Game, file: &FileId, item: &Item) -> Result<Vec<Ready>> {
    let ext = item.ext().to_lowercase();
    let mut out = Vec::new();
    if matches!(file, FileId::StoreTexture(..)) || ext == "ztd" {
        out.push(Ready::Textures(game.textures(file)?));
    } else if MODELS.contains(&ext.as_str()) {
        let m = game.model(file)?;
        let wanted = m.textures.iter().filter(|t| !t.placeholder).count();
        out.push(Ready::Model("3D view", model_view::Loaded::read(m.glb, Some((m.textures.iter().filter(|t| t.found).count(), wanted)))?));
    } else if ext == "bk2" {
        out.push(Ready::Video(video_view::Loaded::read(game.read(file)?)?));
    } else if matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
        out.extend(ui::read_image(&game.read(file)?).map(|(w, h, p)| Ready::Images(vec![(item.name.clone(), w, h, p)])));
    } else if item.kind == Kind::File {
        of_parts(game.view(file)?, &ext, &mut out)?;
        if out.is_empty() {
            let data = game.read(file)?;
            if is_text(&data) {
                out.push(Ready::Text("Text", String::from_utf8_lossy(&data).into(), language("", &ext)));
            }
        }
    }
    Ok(out)
}

impl Preview {
    pub fn new() -> Preview {
        Preview { game: None, open: None, is_loading: false, task: None, better: None, scripts: None, waiting: None, is_improving: false }
    }

    pub fn use_game(&mut self, game: Arc<Game>, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        self.game = Some(game);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.task, self.better, self.waiting, self.is_improving) = (None, None, None, false);
        for (_, body) in self.open.take().into_iter().flat_map(|o| o.tabs) {
            match body {
                Body::Model(v) => v.update(cx, |v, cx| v.close(window, cx)),
                Body::Textures(v) => v.update(cx, |v, cx| v.close(window, cx)),
                Body::Video(v) => v.update(cx, |v, cx| v.close(window, cx)),
                Body::Text(_) | Body::Hex(_) | Body::Sounds(_) | Body::Details => {}
            }
        }
    }

    /// `scripts` gives the scripts of its archive, which is slow the first time.
    pub fn show(&mut self, path: String, item: Item, line: Option<usize>, scripts: Option<Arc<dyn Fn() -> Result<Arc<Scripts>> + Send + Sync>>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(game), Some(file)) = (self.game.clone(), item.file.clone()) else { return };
        self.close(window, cx);
        let about = rpfgame::describe(item.ext());
        self.open = Some(Open { path: path.into(), item: item.clone(), tabs: vec![("Details".into(), Body::Details)], at: 0, error: None, about });
        self.is_loading = true;
        let (thread, wanted) = (game.clone(), file.clone());
        let work = cx.background_executor().spawn(async move {
            let code = scripts.filter(|_| item.is_script()).map(|scripts| {
                let scripts = scripts()?;
                let FileId::Entry(_, entry) = &wanted else { anyhow::bail!("a script needs its archive") };
                let code = scripts.code(&thread, *entry)?;
                anyhow::Ok((scripts, code))
            });
            let ready = rpfgame::guard(|| read(&thread, &wanted, &item));
            // large files are only shown in part, which is enough to see what they are
            let hex = if item.size < 256 << 20 && item.kind == Kind::File { thread.read(&wanted).ok() } else { None };
            (code, ready, hex)
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let (code, ready, hex) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_loading = false;
                let mut tabs: Vec<(SharedString, Body)> = Vec::new();
                let mut error = None;
                match code {
                    Some(Ok((scripts, code))) => {
                        let is_better = code.is_better;
                        tabs.push(("C#".into(), Body::Text(cx.new(|cx| TextView::new(code_text(code), "csharp", window, cx)))));
                        this.scripts = Some(scripts);
                        if !is_better {
                            this.improve(&file, window, cx);
                        }
                    }
                    Some(Err(why)) => error = Some(format!("This script could not be written as C#: {why:#}").into()),
                    None => {}
                }
                match ready {
                    Ok(list) => tabs.extend(list.into_iter().map(|r| this.body(r, &game, &file, window, cx))),
                    Err(why) => error = Some(format!("{why:#}").into()),
                }
                if let (Some(line), Some((_, Body::Text(text)))) = (line, tabs.first()) {
                    text.update(cx, |t, cx| t.go_to(line, window, cx));
                }
                if let Some(data) = hex {
                    tabs.push(("Hex".into(), Body::Hex(cx.new(|_| HexView(Arc::new(data))))));
                }
                tabs.push(("Details".into(), Body::Details));
                if let Some(open) = &mut this.open {
                    (open.tabs, open.error, open.at) = (tabs, error, 0);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn body(&self, ready: Ready, game: &Arc<Game>, file: &FileId, window: &mut Window, cx: &mut Context<Self>) -> (SharedString, Body) {
        match ready {
            Ready::Text(label, text, language) => (label.into(), Body::Text(cx.new(|cx| TextView::new(text, language, window, cx)))),
            Ready::Model(label, loaded) => (label.into(), Body::Model(cx.new(|cx| model_view::ModelView::new(loaded, cx)))),
            Ready::Textures(list) => ("Textures".into(), Body::Textures(cx.new(|cx| TextureView::new(Source::Game(game.clone(), file.clone()), list, window, cx)))),
            Ready::Sounds(list) => ("Sounds".into(), Body::Sounds(cx.new(|cx| sound_view::SoundView::new(game.clone(), file.clone(), list, window, cx)))),
            Ready::Video(loaded) => ("Video".into(), Body::Video(cx.new(|cx| video_view::VideoView::new(loaded, window, cx)))),
            Ready::Images(images) => {
                let (mut list, mut ready) = (Vec::new(), Vec::new());
                for (name, width, height, pixels) in images {
                    if let Some(p) = ui::picture(width, height, pixels) {
                        list.push(rpfgame::TextureInfo { name, width, height, levels: 1, layers: 1, format: "" });
                        ready.push(p);
                    }
                }
                ("Picture".into(), Body::Textures(cx.new(|cx| TextureView::new(Source::Ready(ready), list, window, cx))))
            }
        }
    }

    /// Makes the better code in the background. The text never changes while someone reads it, so a button shows it.
    fn improve(&mut self, file: &FileId, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(game), Some(scripts), FileId::Entry(_, entry)) = (self.game.clone(), self.scripts.clone(), file) else { return };
        let entry = *entry;
        self.is_improving = true;
        let work = cx.background_executor().spawn(async move {
            scripts.improve(&game, &Default::default())?;
            scripts.code(&game, entry)
        });
        self.better = Some(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.is_improving = false;
                // without it, the quick code is still good code
                this.waiting = result.ok().filter(|c| c.is_better).map(code_text);
                cx.notify();
            });
        }));
    }

    fn show_better(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(text), Some(open)) = (self.waiting.take(), &mut self.open) else { return };
        if let Some((_, body)) = open.tabs.iter_mut().find(|t| t.0 == "C#") {
            *body = Body::Text(cx.new(|cx| TextView::new(text, "csharp", window, cx)));
        }
        cx.notify();
    }

    fn save(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(game), Some(open)) = (self.game.clone(), &self.open) else { return };
        let Some(file) = open.item.file.clone() else { return };
        let name = open.item.name.rsplit('/').next().unwrap_or(&open.item.name).to_owned();
        let name = if matches!(file, FileId::StoreTexture(..)) { format!("{name}.dds") } else { name };
        let to = cx.prompt_for_new_path(Path::new(""), Some(&name));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(to))) = to.await else { return };
            let result = cx.background_executor().spawn(async move { anyhow::Ok(std::fs::write(&to, game.read(&file)?)?) }).await;
            let _ = cx.update(|window, cx| {
                window.push_notification(match result {
                    Ok(()) => Notification::success(format!("Saved {name}.")),
                    Err(why) => Notification::error(format!("{name} could not be saved: {why:#}")),
                }, cx)
            });
        })
        .detach();
    }

    fn details(&self, open: &Open, cx: &App) -> Div {
        let mut rows = vec![("Path", open.path.to_string()), ("Size", format!("{} ({} bytes)", ui::size(open.item.size), ui::count(open.item.size as usize)))];
        if let Some(e) = &open.item.entry {
            rows.extend([
                ("Size in the archive", ui::size(e.stored)),
                ("Compression", e.codec.to_owned()),
                ("Encrypted", if e.encrypted { "Yes" } else { "No" }.to_owned()),
                ("Hash of the name", format!("0x{:016X}", e.hash)),
                ("Number in the archive", e.index.to_string()),
            ]);
            if e.virt > 0 {
                rows.push(("Virtual part", ui::size(e.virt)));
            }
        }
        let muted = cx.theme().muted_foreground;
        v_flex()
            .p_4()
            .gap_2()
            .text_sm()
            .children(open.about.map(|(title, text)| v_flex().gap_1().pb_3().child(div().font_weight(FontWeight::SEMIBOLD).child(title)).child(div().text_color(muted).child(text))))
            .children(rows.into_iter().map(|(name, value)| h_flex().items_start().gap_4().child(div().w(px(170.)).flex_none().text_color(muted).child(name)).child(div().flex_1().min_w_0().child(value))))
    }
}

/// The explanation of the words does not belong in the text, because most people know them after one time.
fn code_text(code: Code) -> Arc<str> {
    code.text.into()
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(open) = &self.open else { return v_flex().size_full().child(ui::message("Click a file to see what is in it.", cx)) };
        let name = open.item.name.rsplit('/').next().unwrap_or(&open.item.name).to_owned();
        let body = match open.tabs.get(open.at).map(|t| &t.1) {
            _ if self.is_loading => h_flex().size_full().justify_center().gap_3().text_color(cx.theme().muted_foreground).child(Spinner::new()).child(if open.item.is_script() { "Writing the code" } else { "Reading the file" }).into_any_element(),
            Some(Body::Text(v)) => v.clone().into_any_element(),
            Some(Body::Hex(v)) => v.clone().into_any_element(),
            Some(Body::Model(v)) => v.clone().into_any_element(),
            Some(Body::Textures(v)) => v.clone().into_any_element(),
            Some(Body::Sounds(v)) => v.clone().into_any_element(),
            Some(Body::Video(v)) => v.clone().into_any_element(),
            Some(Body::Details) => div().id("details").size_full().overflow_y_scroll().child(self.details(open, cx)).into_any_element(),
            None => div().into_any_element(),
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .h(px(40.))
                    .px_3()
                    .gap_3()
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
                    .children(self.is_improving.then(|| h_flex().gap_2().text_xs().text_color(cx.theme().muted_foreground).child(Spinner::new().xsmall()).child("Making better code")))
                    .children(self.waiting.as_ref().map(|_| Button::new("better").small().primary().label("Show the better version").on_click(cx.listener(|this, _, window, cx| this.show_better(window, cx)))))
                    .children(open.item.file.as_ref().map(|_| Button::new("save").small().ghost().label("Save").on_click(cx.listener(|this, _, window, cx| this.save(window, cx))))),
            )
            .child(div().flex_none().w_full().px_2().child(
                TabBar::new("tabs").underline().small().selected_index(open.at).children(open.tabs.iter().map(|t| Tab::new().label(t.0.clone())).collect::<Vec<_>>()).on_click(cx.listener(|this, at: &usize, _, cx| {
                    if let Some(open) = &mut this.open {
                        open.at = *at;
                    }
                    cx.notify();
                })),
            ))
            .children(open.error.clone().map(|e| div().flex_none().w_full().px_3().py_2().text_sm().text_color(cx.theme().danger).child(e)))
            .child(div().flex_1().min_h_0().w_full().overflow_hidden().child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has one of its own
    use core::prelude::v1::test;

    #[test]
    fn a_text_is_told_from_other_data() {
        assert!(is_text(b"<a>\r\n\tb</a>") && is_text("é".repeat(5000).as_bytes()));
        assert!(!is_text(b"") && !is_text(b"RSC\0\x01") && !is_text(&[0xFF, 0xFE, b'a']));
    }
}
