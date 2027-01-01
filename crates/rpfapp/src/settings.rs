use rpfgame::NameChoice;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

/// What the app remembers for the next time.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// What was open.
    pub open: Vec<PathBuf>,
    /// Install a new version without asking.
    pub updates_itself: bool,
    pub names: NameChoice,
    /// Show what each type of file is, at the top of the preview.
    pub explains: Option<bool>,
    pub better_code: bool,
    pub code_notes: bool,
    /// Long lines of a text go on in the next line.
    pub wraps: bool,
    /// Words in C# code are no links.
    pub no_links: bool,
    /// What the view of a 3D model shows.
    pub looks: crate::render::Looks,
    /// From 0 to 1, for sounds and videos.
    pub volume: Option<f32>,
    pub is_muted: bool,
    /// Videos start again at the end, unless this is off.
    pub loops: Option<bool>,
}

fn file() -> PathBuf {
    rpfgame::data_dir().join("settings.json")
}

static LOCK: Mutex<()> = Mutex::new(());

impl Settings {
    pub fn load() -> Settings {
        std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Changes one thing, and keeps what other parts of the app saved.
    pub fn change(work: impl FnOnce(&mut Settings)) -> Settings {
        let _one = LOCK.lock();
        let mut all = Settings::load();
        work(&mut all);
        // without them the next start only asks again
        let _ = std::fs::create_dir_all(rpfgame::data_dir()).and_then(|()| std::fs::write(file(), serde_json::to_vec_pretty(&all).unwrap_or_default()));
        all
    }
}
