//! What the server switched on or off in the app: the update answer's "flags" list ("community", "off:clip_check"), kept in flags.json so it
//! holds offline too. crashmark::off asks here for the "off:" ones. (It lived with the auto-clips until 30 Dec 2026, when those went.)
use std::sync::Mutex;

static FLAGS: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn flags_file() -> std::path::PathBuf {
    echo_core::recorder::app_dir_pub().join("flags.json")
}

/// which Echo got the list: it goes along in it, "for:2.0.66"
fn mark(version: &str) -> String {
    format!("for:{version}")
}

/// The saved list, as Echo `version` may use it. The server's switch for one version ("off:gsr_times@2.0.65") arrives without the "@2.0.65",
/// so after an update it also held for the first run of the new Echo, which has the fix: the recorder starts before the first update check
/// (26 Dec 2026). Only this one goes: any other switch rather stays on for half a minute too long.
fn kept(text: &str, version: &str) -> Vec<String> {
    let mut l: Vec<String> = serde_json::from_str(text).unwrap_or_default();
    if !l.contains(&mark(version)) {
        l.retain(|x| x != "off:gsr_times" && !x.starts_with("for:"));
    }
    l
}

/// is this flag switched on by the server?
pub fn allowed(flag: &str) -> bool {
    let mut f = FLAGS.lock().unwrap();
    let list = f.get_or_insert_with(|| kept(&std::fs::read_to_string(flags_file()).unwrap_or_default(), &crate::lib_set::app_version()));
    list.iter().any(|x| x == flag)
}

/// the update check's answer
pub fn set_flags(mut list: Vec<String>) {
    list.push(mark(&crate::lib_set::app_version()));
    let mut f = FLAGS.lock().unwrap();
    if f.as_ref() == Some(&list) {
        return;
    }
    let _ = std::fs::write(flags_file(), serde_json::to_string(&list).unwrap_or_default());
    *f = Some(list);
    drop(f); // the recorder's switches read the list again
    crate::recswitches::set();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_for_the_version_before_ends_with_the_update() {
        let old = r#"["valorant","off:gsr_times","off:auto_shout"]"#;
        assert_eq!(kept(old, "2.0.66"), ["valorant", "off:auto_shout"], "2.0.65 wrote no version");
        assert_eq!(kept(r#"["off:gsr_times","for:2.0.66"]"#, "2.0.66"), ["off:gsr_times", "for:2.0.66"], "its own list counts");
        assert_eq!(kept(r#"["off:gsr_times","for:2.0.66"]"#, "2.0.67"), Vec::<String>::new());
        assert!(kept("", "2.0.66").is_empty() && kept("not json", "2.0.66").is_empty());
    }
}
