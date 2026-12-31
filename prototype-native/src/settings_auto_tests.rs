//! Every switch in Settings is saved, also the one that isn't in defaults(): Community.
use super::*;

fn store() -> Store {
    let file = std::env::temp_dir().join(format!("echo-auto-test-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let Value::Object(v) = defaults() else { panic!() };
    Store { file, v, found: false, listening: String::new(), sec: "hotkeys".into(), query: String::new(), games: vec![], usage: vec![], total: 0, monitors: vec![], mics: vec![], mic_test: String::new(), voice_test: String::new(), mic_default: String::new(), outs: Default::default() }
}

/// each switch the pages draw, clicked on and off again: set() used to say "unknown setting" to one without a default
#[test]
fn every_switch_saves() {
    let src = [include_str!("settings.rs"), include_str!("settings_rec.rs"), include_str!("settings_clips.rs"), include_str!("settings_echo.rs"), include_str!("settings_rows.rs")].concat();
    let keys: std::collections::BTreeSet<&str> = src.split("self.sw(\"").skip(1).filter_map(|x| x.split('"').next()).collect();
    assert!(keys.len() > 20 && keys.contains("community"), "{keys:?}");
    let mut s = store();
    s.file.set_extension("all.json");
    let failed: Vec<String> = keys.iter().flat_map(|k| ["true", "false"].map(|v| s.set(k, v))).flatten().collect();
    let _ = std::fs::remove_file(&s.file);
    assert!(failed.is_empty(), "{failed:#?}");
    assert_eq!(s.v["community"], json!(false));
}

#[test]
fn a_found_box_without_a_title_has_no_dot_after_its_page() {
    let mut s = store();
    s.query = if echo_core::net::ORIGINAL { "show community" } else { "discord limits" }.into();
    let titles: Vec<String> = s.page().2.iter().map(|b| b.0.to_string()).collect();
    assert_eq!(titles, [if echo_core::net::ORIGINAL { "COMMUNITY" } else { "COPYING" }]);
}

/// Short on purpose: five at most, the last one only when old clips were found
#[test]
fn the_setup_has_five_steps_at_most() {
    let mut s = store();
    s.file.set_extension("steps.json");
    let mut steps = s.titles_of("setup");
    steps.retain(|t| t != "Old clips");
    assert_eq!(steps, ["Look", "First page", "Save key", "Mic and quality"]);
    let bare: Vec<_> = steps.iter().chain([&"Old clips".to_string()]).filter(|t| crate::setup::step_text(t).icon.is_empty()).cloned().collect();
    assert!(bare.is_empty(), "steps without an icon: {bare:?}");
    assert_eq!(s.set("start_page", "library"), None);
    let _ = std::fs::remove_file(&s.file);
}
