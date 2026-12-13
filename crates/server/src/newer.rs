//! Looks for a newer version of Fileflop: once a day it asks the public registry the image comes from which
//! versions there are, and remembers the newest. Only that question leaves the server (no name, no number of
//! this Fileflop); an admin can switch it off on the Features page. When the registry can't be reached the
//! newest version is simply not known.

use crate::http::App;
use serde_json::Value;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The image's name in the registry, and where its versions are told.
const IMAGE: &str = "pezzking/fileflop";
const REGISTRY: &str = "https://ghcr.io";
const TIMEOUT_SECONDS: u64 = 15;
const EVERY: Duration = Duration::from_secs(24 * 3600);
/// How often the watcher looks whether it is time (and whether the check was switched on meanwhile).
const TICK: Duration = Duration::from_secs(600);

/// The newest version known, never older than this one; `None` while it isn't known.
static NEWEST: Mutex<Option<String>> = Mutex::new(None);

/// A version as three numbers; `None` for anything else ("latest", "1.2", "1.2.3-rc1").
pub fn numbers(version: &str) -> Option<(u64, u64, u64)> {
    let mut parts = version.trim().split('.');
    let mut next = || parts.next().filter(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit())).and_then(|p| p.parse().ok());
    let found = (next()?, next()?, next()?);
    parts.next().is_none().then_some(found)
}

/// The newest of `tags` and `mine`, as text; `mine` when no tag is a newer version.
pub fn newest_of(tags: &[String], mine: &str) -> String {
    let mut best = (numbers(mine).unwrap_or((0, 0, 0)), mine.to_string());
    for t in tags {
        if let Some(n) = numbers(t) {
            if n > best.0 {
                best = (n, t.trim().to_string());
            }
        }
    }
    best.1
}

/// What an admin's page is told: the newest version known (this one when there is none newer), or nothing.
pub fn newest(app: &App) -> Option<String> {
    if !app.settings.lock().unwrap().updates {
        return None;
    }
    #[cfg(feature = "picture")]
    if let Ok(v) = std::env::var("FILEFLOP_SHOT_NEWER") {
        return Some(v);
    }
    NEWEST.lock().unwrap().clone()
}

/// The versions the registry has. Two requests, each with a time limit, no redirect followed.
fn ask() -> Result<Vec<String>, String> {
    let limit = Duration::from_secs(TIMEOUT_SECONDS);
    let agent = ureq::AgentBuilder::new().timeout_connect(limit).timeout(limit).redirects(0).user_agent("Fileflop").build();
    let json = |r: Result<ureq::Response, ureq::Error>| -> Result<Value, String> {
        let r = r.map_err(|e| match e {
            ureq::Error::Status(s, _) => format!("the registry answered {s}"),
            ureq::Error::Transport(t) => format!("the registry can't be reached ({})", t.kind()),
        })?;
        let mut text = String::new();
        r.into_reader().take(1 << 20).read_to_string(&mut text).map_err(|_| "the registry's answer can't be read".to_string())?;
        serde_json::from_str(&text).map_err(|_| "the registry's answer can't be read".to_string())
    };
    // (Anyone may read a public image, but the registry still wants a pass for it.)
    let pass = json(agent.get(&format!("{REGISTRY}/token?scope=repository:{IMAGE}:pull&service=ghcr.io")).call())?;
    let pass = pass.get("token").and_then(Value::as_str).ok_or("the registry gave no pass")?.to_string();
    let list = json(agent.get(&format!("{REGISTRY}/v2/{IMAGE}/tags/list")).set("Authorization", &format!("Bearer {pass}")).call())?;
    let tags = list.get("tags").and_then(Value::as_array).ok_or("the registry gave no list of versions")?;
    Ok(tags.iter().filter_map(Value::as_str).take(10_000).map(str::to_string).collect())
}

/// Starts the watcher: a first look a little after the start, then once a day, while the check is on.
pub fn watch(app: Arc<App>) {
    std::thread::spawn(move || {
        let mut last: Option<std::time::Instant> = None;
        let mut said = false;
        std::thread::sleep(Duration::from_secs(20));
        loop {
            let on = app.settings.lock().unwrap().updates;
            if !on {
                *NEWEST.lock().unwrap() = None;
                last = None;
            } else if last.map(|t| t.elapsed() >= EVERY).unwrap_or(true) {
                last = Some(std::time::Instant::now());
                match ask() {
                    Ok(tags) => {
                        *NEWEST.lock().unwrap() = Some(newest_of(&tags, env!("CARGO_PKG_VERSION")));
                        said = false;
                    }
                    // (Once, not every day: a server without a way out is a normal thing.)
                    Err(why) if !said => {
                        eprintln!("fileflop: looking for a newer version: {why}. The newest version stays not known; the check can be switched off on the Features page.");
                        said = true;
                    }
                    Err(_) => {}
                }
            }
            std::thread::sleep(TICK);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_three_numbers_and_the_newest_wins() {
        assert_eq!(numbers("0.10.2"), Some((0, 10, 2)));
        for odd in ["latest", "1.2", "1.2.3.4", "1.2.x", "v1.2.3", "1.2.3-rc1", "", "1..3", "-1.2.3"] {
            assert_eq!(numbers(odd), None, "{odd}");
        }
        let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // By number, not by letter: 0.10.0 is newer than 0.9.0.
        assert_eq!(newest_of(&tags(&["0.9.0", "latest", "0.10.0", "0.2.0", "sha-abc"]), "0.2.0"), "0.10.0");
        // Never older than this one, and this one when nothing is told.
        assert_eq!(newest_of(&tags(&["0.1.0", "latest"]), "0.2.0"), "0.2.0");
        assert_eq!(newest_of(&[], "0.2.0"), "0.2.0");
    }
}
