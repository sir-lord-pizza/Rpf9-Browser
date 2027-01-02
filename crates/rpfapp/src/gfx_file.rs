//! One open menu: what is in it, its pictures, and what can be saved of it. Nothing here needs a window.
use crate::ui;
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use rpfgame::{FileId, Game, Progress, mp4};
use rpfgfx::draw::tiny_skia::{Color, ColorU8, Pixmap, Transform};
use rpfgfx::draw::{Gif, Painter};
use rpfgfx::scene::uses;
use rpfgfx::swf::{Character, Kind, Movie, Rect, read_movie};
use rpfgfx::{ScriptFile, abc, class_file};
use std::collections::{HashMap, HashSet};
use std::io::{Seek, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The longest side of a picture that is saved.
const MOST: f64 = 4096.;

pub struct Menu {
    pub name: String,
    pub path: String,
    pub data: Vec<u8>,
    pub movie: Arc<Movie>,
    pub painter: Painter,
    /// By their full name.
    pub scripts: Vec<Arc<ScriptFile>>,
    /// Which things use a thing.
    pub used_by: HashMap<u32, Vec<u32>>,
    problems: Mutex<Vec<String>>,
    game: Arc<Game>,
    textures: OnceLock<Option<(FileId, Vec<String>)>>,
    asked: Mutex<HashSet<u32>>,
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn kind_name(c: &Character) -> &'static str {
    match c.kind {
        Kind::Sprite(_) => "Clip",
        Kind::Shape { .. } => "Shape",
        Kind::Morph { .. } => "Morph",
        Kind::Picture { .. } => "Picture",
        Kind::Text(_) => "Text field",
        Kind::Font(_) => "Font",
    }
}

fn without_end(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |n| n.0)
}

pub fn title(c: &Character) -> String {
    let name = if let Kind::Picture { file, .. } = &c.kind { without_end(file) } else { &c.name };
    if name.is_empty() { format!("{} {}", kind_name(c), c.id) } else { name.to_owned() }
}

/// What to make of an animation.
#[derive(Clone, Copy)]
pub struct Clip {
    pub id: Option<u32>,
    pub frames: usize,
    /// The clips inside play along.
    pub inner: bool,
    pub scale: f64,
    /// Nothing is see through.
    pub back: Option<u32>,
    pub is_gif: bool,
}

/// Video files need sizes that can be divided by two.
pub fn even(side: f64) -> u32 {
    ((side / 2.).ceil() as u32 * 2).max(2)
}

impl Menu {
    /// Reads the menu and all its scripts. Slow, so not for the thread of the window.
    pub fn read(game: Arc<Game>, file: &FileId, name: String, path: String) -> Result<Menu> {
        let data = game.read(file)?;
        let movie = Arc::new(read_movie(&data)?);
        let mut used_by: HashMap<u32, Vec<u32>> = HashMap::new();
        for c in movie.characters.values() {
            uses(c).into_iter().for_each(|u| used_by.entry(u).or_default().push(c.id));
        }
        let mut scripts = Vec::new();
        for (_, code) in &movie.code {
            let abc = abc::read_abc(code)?;
            scripts.par_extend(abc.classes.par_iter().map(|c| Arc::new(class_file(&abc, c))));
        }
        scripts.sort_by_cached_key(|s| (s.full.to_lowercase(), s.full.clone()));
        let problems = Mutex::new(movie.problems.clone());
        Ok(Menu { name, path, data, painter: Painter::new(movie.clone()), movie, scripts, used_by, problems, game, textures: OnceLock::new(), asked: Mutex::default() })
    }

    pub fn stem(&self) -> &str {
        without_end(&self.name)
    }

    pub fn problems(&self) -> Vec<String> {
        open(&self.problems).clone()
    }

    pub fn item(&self, id: u32) -> Option<&Arc<Character>> {
        self.movie.characters.get(&id)
    }

    /// The thing that a script belongs to.
    pub fn item_of(&self, s: &ScriptFile) -> Option<&Arc<Character>> {
        self.item(*self.movie.classes.get(&s.full)?)
    }

    pub fn script(&self, full: &str) -> Option<usize> {
        self.scripts.iter().position(|s| !full.is_empty() && s.full == full)
    }

    pub fn has_picture(&self, id: u32) -> bool {
        open(&self.painter.pictures).contains_key(&id)
    }

    /// Pictures are not in the menu itself. They are textures in the file with the same name next to it.
    fn textures(&self) -> Option<&(FileId, Vec<String>)> {
        let find = || {
            let file = self.game.find(&format!("{}.ztd", without_end(&self.path))).ok()?.1?.file?;
            let names = self.game.textures(&file).ok()?.into_iter().map(|t| t.name.to_lowercase()).collect();
            Some((file, names))
        };
        self.textures.get_or_init(find).as_ref()
    }

    fn picture(&self, id: u32) -> Result<Option<Pixmap>> {
        let Some(c) = self.item(id) else { return Ok(None) };
        let Kind::Picture { file, .. } = &c.kind else { return Ok(None) };
        let store = format!("{}.ztd", self.stem());
        let (found, list) = self.textures().with_context(|| format!("the texture file {store} is not next to the menu"))?;
        let names: Vec<String> = [file, &c.name].iter().map(|n| without_end(n).to_lowercase()).filter(|n| !n.is_empty()).collect();
        let at = list.iter().position(|t| names.iter().any(|n| n == t.strip_suffix(".dds").unwrap_or(t)));
        let at = at.with_context(|| format!("the texture \"{}\" is not in {store}", names.first().map_or("", |n| n)))?;
        let p = rpfgame::guard(|| self.game.texture(found, at as u32, 0, 0))?;
        let (width, height, rgba) = if p.is_png {
            let (width, height, bgra) = ui::read_image(&p.bytes).context("the picture could not be read")?;
            (width, height, ui::swap(bgra))
        } else {
            (p.width, p.height, p.bytes)
        };
        let mut out = Pixmap::new(width, height).context("the picture has a strange size")?;
        for (to, c) in out.pixels_mut().iter_mut().zip(rgba.chunks_exact(4)) {
            *to = ColorU8::from_rgba(c[0], c[1], c[2], c[3]).premultiply();
        }
        Ok(Some(out))
    }

    /// Reads the pictures that a thing needs, each only once. `true` when there are new ones.
    pub fn load_pictures(&self, id: Option<u32>) -> bool {
        // who comes second has to wait until the pictures are there
        let mut asked = open(&self.asked);
        let new: Vec<u32> = self.painter.needs(id).into_iter().filter(|i| asked.insert(*i)).collect();
        let read: Vec<_> = new.par_iter().map(|i| (*i, self.picture(*i))).collect();
        for (i, result) in read {
            match result {
                Ok(Some(p)) => drop(open(&self.painter.pictures).insert(i, Arc::new(p))),
                Ok(None) => {}
                Err(why) => open(&self.problems).push(format!("Picture {i}: {why:#}")),
            }
        }
        !new.is_empty()
    }

    /// One frame at its own size, as a PNG.
    pub fn png(&self, id: Option<u32>, frame: usize) -> Result<Vec<u8>> {
        self.load_pictures(id);
        if let Some(own) = id.and_then(|i| open(&self.painter.pictures).get(&i).cloned()) {
            return Ok(own.encode_png()?);
        }
        let b = self.painter.all_bounds(id, false, false).context("there is nothing to draw")?;
        let scale = (MOST / b.w.max(b.h).max(1.)).min(2.);
        let side = |v: f64| (v * scale).ceil().max(1.) as u32 + 4;
        let mut out = Pixmap::new(side(b.w), side(b.h)).context("the picture is too large")?;
        self.painter.draw(&mut out, at(&b, scale, 2.), id, frame, None);
        Ok(out.encode_png()?)
    }

    pub fn svg(&self, id: u32, frame: usize) -> Result<Vec<u8>> {
        self.load_pictures(Some(id));
        Ok(self.painter.svg(id, frame as f64 / 100.).context("this can not be saved as SVG")?.into_bytes())
    }

    /// The menu with the first letters that Flash tools expect.
    pub fn swf(&self) -> Vec<u8> {
        let mut out = self.data.clone();
        if let Some((first, rest)) = out.split_first_mut().filter(|d| d.1.len() > 2) {
            if *first != b'C' {
                *first = b'F';
            }
            rest[..2].copy_from_slice(b"WS");
        }
        out
    }

    fn add_scripts(&self, zip: &mut Zip<impl Write + Seek>) -> Result<()> {
        self.scripts.iter().try_for_each(|s| zip.add(&format!("scripts/{}.as", s.full.replace('.', "/")), s.text.as_bytes()))
    }

    pub fn save_scripts(&self, to: &Path) -> Result<()> {
        let mut zip = Zip::new(std::io::BufWriter::new(std::fs::File::create(to)?));
        self.add_scripts(&mut zip)?;
        zip.end()
    }

    /// The scripts, pictures and shapes, and one picture of each clip.
    pub fn save_all(&self, to: &Path, progress: &Progress) -> Result<()> {
        let mut zip = Zip::new(std::io::BufWriter::new(std::fs::File::create(to)?));
        self.add_scripts(&mut zip)?;
        progress.total.store(self.movie.characters.len(), Ordering::Relaxed);
        for c in self.movie.characters.values() {
            ensure!(!progress.is_stopped(), "stopped");
            let name = ui::file_name(&format!("{}_{}", c.id, title(c).replace('/', "_")));
            let (folder, end, made) = match &c.kind {
                Kind::Picture { .. } => ("pictures", "png", self.png(Some(c.id), 0)),
                Kind::Shape { .. } => ("shapes", "svg", self.svg(c.id, 0)),
                Kind::Sprite(_) if self.painter.all_bounds(Some(c.id), false, false).is_some() => ("clips", "png", self.png(Some(c.id), self.painter.first_frame(Some(c.id)))),
                _ => {
                    progress.add_done();
                    continue;
                }
            };
            match made {
                Ok(data) => zip.add(&format!("{folder}/{name}.{end}"), &data)?,
                Err(why) => zip.add(&format!("{}_{name}_failed.txt", kind_name(c).to_lowercase()), format!("{why:#}").as_bytes())?,
            }
            progress.add_done();
        }
        zip.end()
    }

    /// Writes an animation as a GIF or an MP4.
    pub fn save_clip(self: &Arc<Self>, clip: Clip, to: &Path, progress: &Progress) -> Result<()> {
        self.load_pictures(clip.id);
        let b = self.painter.all_bounds(clip.id, clip.inner, true).context("there is nothing to draw")?;
        let (own, rate) = (self.painter.frames(clip.id).max(1), self.movie.rate.max(1.));
        let size = (even(b.w * clip.scale), even(b.h * clip.scale));
        let menu = self.clone();
        let draw = move |frame: usize| -> Result<Pixmap> {
            let mut out = Pixmap::new(size.0, size.1).context("the picture is too large")?;
            if let Some(c) = clip.back {
                out.fill(Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255));
            }
            menu.painter.draw(&mut out, at(&b, clip.scale, 0.), clip.id, frame % own, clip.inner.then_some(frame));
            Ok(out)
        };
        if !clip.is_gif {
            ensure!(clip.back.is_some(), "a video needs a background");
            return mp4::save_drawings(clip.frames, rate, size, move |n| Ok(draw(n)?.take()), to, progress);
        }
        progress.total.store(clip.frames, Ordering::Relaxed);
        let result = (|| {
            let mut gif = Gif::new(std::io::BufWriter::new(std::fs::File::create(to)?), size.0, size.1)?;
            // programs play a GIF that is faster than 50 frames a second much too slow
            let step = (rate / 50.).ceil() as usize;
            for frame in (0..clip.frames).step_by(step) {
                if progress.is_stopped() {
                    bail!("stopped");
                }
                gif.add(&draw(frame)?, step.min(clip.frames - frame) as f64 / rate)?;
                progress.done.store(frame + 1, Ordering::Relaxed);
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(to);
        }
        result
    }
}

/// Puts the corner of `b` at `edge`.
fn at(b: &Rect, scale: f64, edge: f64) -> Transform {
    Transform::from_row(scale as f32, 0., 0., scale as f32, (edge - b.x * scale) as f32, (edge - b.y * scale) as f32)
}

struct Zip<W: Write + Seek>(zip::ZipWriter<W>);

impl<W: Write + Seek> Zip<W> {
    fn new(to: W) -> Zip<W> {
        Zip(zip::ZipWriter::new(to))
    }

    fn add(&mut self, name: &str, data: &[u8]) -> Result<()> {
        self.0.start_file(name, zip::write::SimpleFileOptions::default())?;
        Ok(self.0.write_all(data)?)
    }

    fn end(self) -> Result<()> {
        Ok(self.0.finish()?.flush()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Menu {
        let empty = Arc::new(Movie { stage: Rect { x: 0., y: 0., w: 20., h: 10. }, rate: 30., ..Movie::default() });
        Menu { name: "a.gfx".into(), path: "x/a.gfx".into(), data: b"GFX\x08rest".to_vec(), painter: Painter::new(empty.clone()), movie: empty, scripts: Vec::new(), used_by: HashMap::new(), problems: Mutex::default(), game: Arc::new(Game::new()), textures: OnceLock::new(), asked: Mutex::default() }
    }

    #[test]
    fn a_menu_becomes_a_flash_file() {
        let mut m = menu();
        assert_eq!((m.swf(), m.stem()), (b"FWS\x08rest".to_vec(), "a"));
        m.data = b"CFX\x08".to_vec();
        assert_eq!(m.swf(), b"CWS\x08");
        m.data = b"G".to_vec();
        assert_eq!(m.swf(), b"G");
    }

    #[test]
    fn a_screen_can_be_saved() {
        let m = Arc::new(menu());
        let p = Pixmap::decode_png(&m.png(None, 0).unwrap()).unwrap();
        assert_eq!((p.width(), p.height()), (44, 24));
        let to = std::env::temp_dir().join(format!("clip{}.gif", std::process::id()));
        let progress = Progress::default();
        m.save_clip(Clip { id: None, frames: 3, inner: true, scale: 1., back: None, is_gif: true }, &to, &progress).unwrap();
        let gif = std::fs::read(&to).unwrap();
        progress.stop();
        assert!(gif.starts_with(b"GIF89a") && m.save_clip(Clip { id: None, frames: 3, inner: true, scale: 1., back: None, is_gif: true }, &to, &progress).is_err() && !to.exists());
        assert_eq!([even(1.), even(3.), even(4.)], [2, 4, 4]);
    }
}
