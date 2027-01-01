//! Looks for a newer version on GitHub, and puts it in the place of the program that runs.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The same number as the website. A version that you build yourself has none, and never updates.
pub const VERSION: &str = match option_env!("APP_VERSION") {
    Some(version) => version,
    None => "0.0.0",
};
const RELEASES: &str = "https://api.github.com/repos/sir-lord-pizza/Rpf9-Browser/releases?per_page=50";
const DOWNLOADS: &str = "https://github.com/sir-lord-pizza/Rpf9-Browser/releases/download/";
/// The names that the release has, see `.github/workflows/pages.yml`.
const FILE: &str = if cfg!(windows) { "rpf9-browser-windows-x64.exe" } else if cfg!(target_os = "macos") { "rpf9-browser-macos-arm64.zip" } else { "rpf9-browser-linux-x64" };
/// What is in the zip file for macOS, see `mac/bundle.sh`.
const APP: &str = "RPF9 Browser.app";
const MOST: u64 = 300 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    url: String,
    sha256: String,
    /// What is new in each version after this one, the newest first.
    pub changes: Vec<(String, Vec<String>)>,
}

pub fn is_release() -> bool {
    VERSION != "0.0.0"
}

fn numbers(version: &str) -> Option<Vec<u32>> {
    version.trim_start_matches('v').split('.').map(|n| n.parse().ok()).collect()
}

/// The lines of a release that say what changed, without the links to the commits.
fn changes(text: &str) -> Vec<String> {
    let line = |l: &str| Some(l.trim().strip_prefix("* ")?.split(" ([").next()?.to_owned());
    text.lines().filter_map(line).collect()
}

/// What the newest of these releases on GitHub has for this computer, when it is newer than `current`.
fn newer(releases: &Value, current: &str) -> Result<Option<Update>> {
    let current = numbers(current).unwrap_or_default();
    let version = |r: &Value| numbers(r["tag_name"].as_str()?);
    let mut new: Vec<(Vec<u32>, &Value)> = releases.as_array().context("the list of releases has another form than expected")?.iter().filter(|r| r["draft"] != true && r["prerelease"] != true).filter_map(|r| Some((version(r)?, r))).filter(|r| r.0 > current).collect();
    new.sort_by(|a, b| b.0.cmp(&a.0));
    let name = |r: &Value| r["tag_name"].as_str().unwrap_or_default().trim_start_matches('v').to_owned();
    if new.is_empty() {
        return Ok(None);
    }
    // a release can miss the file of one system, when only that build failed
    let file_of = |r: &Value| r["assets"].as_array()?.iter().find(|f| f["name"] == FILE).cloned();
    let (at, file) = new.iter().enumerate().find_map(|(i, (_, r))| Some((i, file_of(r)?))).context("the release has no file for this computer")?;
    let new = &new[at..];
    let newest = new[0].1;
    let url = file["browser_download_url"].as_str().unwrap_or_default();
    ensure!(url.starts_with(DOWNLOADS), "the file of the release is in another place than expected");
    let sha256 = file["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).context("the release has no checksum")?;
    let changes = new.iter().map(|(_, r)| (name(r), changes(r["body"].as_str().unwrap_or_default()))).collect();
    Ok(Some(Update { version: name(newest), url: url.to_owned(), sha256: sha256.to_lowercase(), changes }))
}

fn get(url: &str, seconds: u64) -> Result<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(seconds))).user_agent("rpf9-browser").https_only(true).build().into();
    Ok(agent.get(url).call()?.body_mut().with_config().limit(MOST).read_to_vec()?)
}

pub fn check() -> Result<Option<Update>> {
    newer(&serde_json::from_slice(&get(RELEASES, 20)?)?, VERSION)
}

fn is_intact(bytes: &[u8], sha256: &str) -> bool {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>() == sha256
}

/// Downloads the new version and puts it in the place of this one. It runs after a restart, from the path that this gives.
pub fn install(update: &Update) -> Result<PathBuf> {
    // before the download, because that is for nothing when the app can not be changed
    let app = if cfg!(target_os = "macos") { Some(app_of(&std::env::current_exe()?)?) } else { None };
    let bytes = get(&update.url, 600).context("downloading the new version")?;
    ensure!(is_intact(&bytes, &update.sha256), "the download is damaged, so the old version stays");
    match app {
        Some(app) => replace_app(&app, |room| unpack(&bytes, room)),
        None => replace(&bytes),
    }
}

/// The `.app` folder that a program for macOS is in.
fn app_of(program: &Path) -> Result<PathBuf> {
    if program.components().any(|c| c.as_os_str() == "AppTranslocation") {
        bail!("macOS runs the app from a temporary place where it can not be changed. Close the app, use Finder to move it to another folder, such as Applications, and open it there");
    }
    let app = program.parent().filter(|p| p.ends_with("Contents/MacOS")).and_then(|p| p.ancestors().nth(2)).filter(|p| p.extension().is_some_and(|e| e == "app"));
    Ok(app.with_context(|| format!("{} is not in an app that can be changed. Download the new version yourself", program.display()))?.to_owned())
}

fn run(program: &str, args: &[&Path]) -> Result<()> {
    let done = Command::new(program).args(args).output()?;
    ensure!(done.status.success(), "{program} said: {}", String::from_utf8_lossy(&done.stderr).trim());
    Ok(())
}

/// Uses the tools of macOS, because they keep the signature of the app in order.
fn unpack(zip: &[u8], room: &Path) -> Result<PathBuf> {
    let (file, new) = (room.join("new.zip"), room.join("new"));
    std::fs::write(&file, zip)?;
    run("/usr/bin/ditto", &["-x".as_ref(), "-k".as_ref(), &file, &new])?;
    let app = new.join(APP);
    run("/usr/bin/codesign", &["--verify".as_ref(), "--strict".as_ref(), &app])?;
    Ok(app)
}

/// Gets the new app ready next to the old one, so that the last step is only a change of names.
fn replace_app(app: &Path, unpack: impl FnOnce(&Path) -> Result<PathBuf>) -> Result<PathBuf> {
    let room = app.with_extension(format!("new{}", std::process::id()));
    std::fs::create_dir(&room).with_context(|| format!("{} can not be changed. Move the app to a folder of your own, or download the new version yourself", app.display()))?;
    let result = unpack(&room).context("the new version could not be unpacked, so the old version stays").and_then(|new| swap(app, &new, &room.join("old.app")));
    // when it went wrong in the middle, the only good version is still in there
    if app.exists() {
        let _ = std::fs::remove_dir_all(&room);
    }
    result.map(|()| app.to_owned())
}

fn swap(app: &Path, new: &Path, old: &Path) -> Result<()> {
    std::fs::rename(app, old).with_context(|| format!("{} can not be changed. Move the app to a folder of your own, or download the new version yourself", app.display()))?;
    if let Err(why) = std::fs::rename(new, app) {
        std::fs::rename(old, app).with_context(|| format!("the old version could not be put back, and is now at {}", old.display()))?;
        return Err(why).context("the new version could not be put in place, so the old version stays");
    }
    Ok(())
}

/// Windows does not allow to write over a program that runs, so the old one moves away first.
pub fn replace(bytes: &[u8]) -> Result<PathBuf> {
    let program = std::env::current_exe()?;
    let new = program.with_extension(format!("new{}", std::process::id()));
    let result = std::fs::write(&new, bytes).and_then(|()| self_replace::self_replace(&new));
    let _ = std::fs::remove_file(&new);
    result.with_context(|| format!("{} can not be changed. Move the program to a folder of your own, or download the new version yourself", program.display()))?;
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(version: &str, url: &str, digest: Value) -> Value {
        json!({ "tag_name": version, "body": format!("* feat(a): {version} ([abc](https://x))\n\nother\n"), "assets": [{ "name": "other" }, { "name": FILE, "browser_download_url": url, "digest": digest }] })
    }

    #[test]
    fn only_a_newer_version_is_an_update() {
        let url = |v: &str| format!("{DOWNLOADS}{v}/{FILE}");
        let all: Value = ["v0.0.9", "v0.0.10", "v0.0.8"].iter().map(|v| release(v, &url(v), json!("sha256:AB"))).collect();
        let of = |current| newer(&all, current).unwrap();
        let found = of("0.0.8").unwrap();
        assert_eq!((found.version.as_str(), &found.url, found.sha256.as_str()), ("0.0.10", &url("v0.0.10"), "ab"));
        assert_eq!(found.changes, [("0.0.10".to_owned(), vec!["feat(a): v0.0.10".to_owned()]), ("0.0.9".to_owned(), vec!["feat(a): v0.0.9".to_owned()])]);
        assert!(of("0.0.10").is_none() && of("0.0.11").is_none() && of("0.1.0").is_none());
        assert!(newer(&json!([]), "0.0.1").unwrap().is_none() && newer(&json!({ "message": "slow down" }), "0.0.1").is_err());
    }

    #[test]
    fn a_strange_release_is_refused() {
        let good = format!("{DOWNLOADS}v1/{FILE}");
        let of = |r: Value| newer(&json!([r]), "0.0.1");
        assert!(of(release("v0.0.2", "https://example.com/a.exe", json!("sha256:ab"))).is_err());
        assert!(of(release("v0.0.2", &good, Value::Null)).is_err());
        assert!(of(json!({ "tag_name": "v0.0.2", "assets": [] })).is_err());
        assert!(of(release("latest", &good, json!("sha256:ab"))).unwrap().is_none());
    }

    #[test]
    fn a_release_without_the_file_of_this_system_is_skipped() {
        let all = json!([{ "tag_name": "v0.0.4", "body": "* b", "assets": [{ "name": "other" }] }, release("v0.0.3", &format!("{DOWNLOADS}v0.0.3/{FILE}"), json!("sha256:ab"))]);
        let found = newer(&all, "0.0.2").unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.changes.len()), ("0.0.3", 1));
        assert!(newer(&all, "0.0.3").is_err());
    }

    #[test]
    fn the_app_around_a_program_is_found() {
        let of = |path: &str| app_of(Path::new(path));
        assert_eq!(of("/Applications/My R9.app/Contents/MacOS/rpf9-browser").unwrap(), Path::new("/Applications/My R9.app"));
        assert!(of("/Users/a/target/desktop/rpf9-browser").is_err() && of("/a/Contents/MacOS/rpf9-browser").is_err() && of("rpf9-browser").is_err());
        let moved = of("/private/var/folders/x/T/AppTranslocation/1234/d/RPF9 Browser.app/Contents/MacOS/rpf9-browser");
        assert!(moved.unwrap_err().to_string().contains("Finder"));
    }

    /// A folder with an old app, and how many things are in it after the work.
    fn with_app(name: &str, work: impl FnOnce(&Path)) -> (String, usize) {
        let folder = std::env::temp_dir().join(format!("rpf9-update-{name}-{}", std::process::id()));
        let app = folder.join(APP);
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("version"), "old").unwrap();
        work(&app);
        let after = (std::fs::read_to_string(app.join("version")).unwrap(), std::fs::read_dir(&folder).unwrap().count());
        std::fs::remove_dir_all(&folder).unwrap();
        after
    }

    #[test]
    fn a_new_app_takes_the_place_of_the_old_one() {
        let after = with_app("good", |app| {
            let made = replace_app(app, |room| {
                let new = room.join("new").join(APP);
                std::fs::create_dir_all(&new)?;
                std::fs::write(new.join("version"), "new")?;
                Ok(new)
            });
            assert_eq!(made.unwrap(), app);
        });
        assert_eq!(after, ("new".to_owned(), 1));
    }

    #[test]
    fn the_old_app_stays_when_something_goes_wrong() {
        let unpacked = with_app("unpack", |app| assert!(replace_app(app, |_| bail!("no")).is_err()));
        let swapped = with_app("swap", |app| assert!(replace_app(app, |room| Ok(room.join("nothing"))).is_err()));
        assert_eq!([unpacked, swapped], [("old".to_owned(), 1), ("old".to_owned(), 1)]);
    }

    #[test]
    fn a_damaged_download_is_seen() {
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(is_intact(b"abc", sum) && !is_intact(b"abd", sum));
    }
}
