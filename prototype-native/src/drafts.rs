//! Edits that save themselves: what is open in the editor goes to <clips>/.thumbs/drafts/<clip>.json every few seconds and
//! when the editor closes. Opening the clip again offers to go on with it; Home and the Editor page show it under "Keep
//! editing". An export of the whole edit ends its draft: the exported video has the project from then on.

use crate::AppWindow;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// how many are offered
pub const MOST: usize = 20;

#[derive(Default)]
struct Now {
    clip: PathBuf,
    /// the edit as it was opened: nothing to keep while it still looks like this
    first: String,
    /// what is in the file
    kept: Option<String>,
}

thread_local! {
    static NOW: RefCell<Option<Now>> = const { RefCell::new(None) };
    static TICK: slint::Timer = slint::Timer::default();
}

fn dir() -> PathBuf {
    crate::edui::proj_dir().join("drafts")
}

fn file(dir: &Path, clip: &Path) -> PathBuf {
    dir.join(format!("{}.json", clip.file_stem().unwrap_or_default().to_string_lossy()))
}

/// the editor is open on `clip`, `json` = its project. `kept` = it was opened with its draft
pub fn opened(clip: &Path, json: String, kept: bool) {
    NOW.with(|n| *n.borrow_mut() = Some(Now { clip: clip.to_path_buf(), kept: kept.then(|| json.clone()), first: json }));
    TICK.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_secs(8), || drop(keep())));
}

/// Saves what is open now when it changed. Err = it couldn't be written
pub fn keep() -> Result<bool, String> {
    let Some((clip, json)) = crate::edui::project_now() else { return Ok(false) };
    NOW.with(|n| match n.borrow_mut().as_mut().filter(|n| n.clip == clip) {
        Some(n) => put(&dir(), n, json),
        None => Ok(false),
    })
}

fn put(dir: &Path, n: &mut Now, json: String) -> Result<bool, String> {
    let to = file(dir, &n.clip);
    if n.kept.as_ref() == Some(&json) {
        return Ok(true);
    }
    if json == n.first {
        // everything was undone again: like a clip nobody edited
        if n.kept.take().is_some() {
            let _ = std::fs::remove_file(&to);
        }
        return Ok(false);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    crate::library::write_atomic(&to, &json)?;
    n.kept = Some(json);
    Ok(true)
}

/// the editor closed
pub fn closed() {
    TICK.with(|t| t.stop());
    NOW.with(|n| *n.borrow_mut() = None);
}

/// the edit of this clip was exported, or started over
pub fn gone(clip: &Path) {
    let _ = std::fs::remove_file(file(&dir(), clip));
}

/// the edit somebody left open on this clip
pub fn of(clip: &Path) -> Option<serde_json::Value> {
    read(&file(&dir(), clip), clip)
}

fn read(f: &Path, clip: &Path) -> Option<serde_json::Value> {
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok()?;
    // another clip with the same name in another folder: it's that one's
    let of = PathBuf::from(v["clip"].as_str().unwrap_or_default());
    if of != clip && of.is_file() {
        return None;
    }
    v.get("state")?;
    v["draft"] = true.into();
    Some(v)
}

/// the clips with an edit that was left open, the last one first
pub fn list(lib: &crate::library::LibModel) -> Vec<(std::rc::Rc<crate::library::Clip>, serde_json::Value, SystemTime)> {
    let mut all: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if all.is_empty() {
        return vec![];
    }
    all.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    let clips = lib.all();
    let hit = |f: &Path| clips.iter().filter(|c| c.path.file_stem() == f.file_stem()).find_map(|c| Some((c.clone(), read(f, &c.path)?)));
    all.iter().filter_map(|(t, f)| hit(f).map(|(c, v)| (c, v, *t))).take(MOST).collect()
}

/// Leaving the editor: the edit is kept, and a note says so. False = it couldn't be written, so the question comes
pub fn leave(a: &AppWindow) -> bool {
    match keep() {
        Ok(kept) => {
            if kept {
                crate::toast(a, "Your edit is saved. Open the clip in the editor again to go on.");
            }
            true
        }
        Err(e) => {
            crate::edui::elog(format!("editor: couldn't keep the edit: {e}"));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_is_kept_only_while_there_is_one() {
        let d = std::env::temp_dir().join(format!("echo-drafts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let clip = d.join("Ace 1.5.mp4");
        let js = |n: i32| serde_json::json!({ "clip": clip, "state": { "n": n } }).to_string();
        let mut n = Now { clip: clip.clone(), first: js(0), kept: None };
        let to = file(&d.join("drafts"), &clip);
        assert_eq!(to.file_name().unwrap(), "Ace 1.5.json");
        assert_eq!(put(&d.join("drafts"), &mut n, js(0)), Ok(false));
        assert!(!to.exists(), "only looked at");
        assert_eq!(put(&d.join("drafts"), &mut n, js(1)), Ok(true));
        assert_eq!(read(&to, &clip).unwrap()["state"]["n"], 1);
        assert!(read(&to, &d.join("moved").join("Ace 1.5.mp4")).is_some(), "the clip was moved");
        std::fs::write(&clip, "x").unwrap();
        assert!(read(&to, &d.join("moved").join("Ace 1.5.mp4")).is_none(), "another clip with that name");
        assert_eq!(put(&d.join("drafts"), &mut n, js(0)), Ok(false));
        assert!(!to.exists(), "all undone");
        let _ = std::fs::remove_dir_all(&d);
    }
}
