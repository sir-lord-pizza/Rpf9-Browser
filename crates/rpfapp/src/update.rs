//! Looks for a newer version on GitHub, and puts it in the place of the program that runs.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

/// The same number as the website. A version that you build yourself has none, and never updates.
pub const VERSION: &str = match option_env!("APP_VERSION") {
    Some(version) => version,
    None => "0.0.0",
};
const RELEASES: &str = "https://api.github.com/repos/sir-lord-pizza/Rpf9-Browser/releases?per_page=50";
const DOWNLOADS: &str = "https://github.com/sir-lord-pizza/Rpf9-Browser/releases/download/";
/// The names that the release has, see `.github/workflows/pages.yml`.
const FILE: &str = if cfg!(windows) { "rpf9-browser-windows-x64.exe" } else { "rpf9-browser-linux-x64" };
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
    let Some((_, newest)) = new.first() else { return Ok(None) };
    let files = newest["assets"].as_array().context("the release has no files")?;
    let file = files.iter().find(|f| f["name"] == FILE).context("the release has no file for this computer")?;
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
    let bytes = get(&update.url, 600).context("downloading the new version")?;
    ensure!(is_intact(&bytes, &update.sha256), "the download is damaged, so the old version stays");
    replace(&bytes)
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
    fn a_damaged_download_is_seen() {
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(is_intact(b"abc", sum) && !is_intact(b"abd", sum));
    }
}
