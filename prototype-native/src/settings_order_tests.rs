use super::*;

/// a Store with the settings of a new install (the tests of the pages use it too)
pub(in super::super) fn store(name: &str) -> Store {
    let file = std::env::temp_dir().join(format!("echo-order-{name}-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let Value::Object(v) = defaults() else { panic!() };
    Store {
        file,
        v,
        found: false,
        listening: String::new(),
        sec: "hotkeys".into(),
        query: String::new(),
        games: vec!["Minecraft".into()],
        usage: vec![],
        total: 0,
        monitors: vec![],
        mics: vec![],
        mic_test: String::new(),
        voice_test: String::new(),
        mic_default: String::new(),
        outs: Default::default(),
    }
}

/// everything a page can change or start: the keys of its rows, their second control, typed fields and buttons
fn does(s: &Store, sec: &str) -> Vec<String> {
    let page = s.section(sec);
    let mut all: Vec<String> = page.2.iter().map(|b| b.act.clone()).collect();
    for r in page.2.into_iter().flat_map(|b| b.rows) {
        if matches!(r.kind, "numbers" | "colors" | "buttons") {
            all.extend(r.opts.iter().map(|o| o.0.clone()));
        }
        all.extend([r.key, r.key2, r.act, r.act2]);
    }
    all.retain(|x| !x.is_empty());
    all
}

/// Each setting and button the pages had before 26 Dec 2026, when they got their new order: on one page, and on no second one.
/// A setting that is taken out on purpose leaves this list in the same commit.
#[test]
fn nothing_got_lost_and_nothing_is_there_twice() {
    let mut s = store("all");
    s.v.insert("theme".into(), json!("custom"));
    s.v.insert("auto_clips".into(), json!(true));
    s.v.insert("auto_cs2".into(), json!(true));
    let here: [(&str, &[&str]); 11] = [
        ("hotkeys", &["hk:0", "hk_secs:0", "hkdel:0", "hkadd", "shot", "mark", "long", "mute", "show", "privacy", "voice_clip", "voicetest", "pad", "pad_seconds", "keys_on_clips", "keys_look"]),
        ("audio", &["desktop_volume", "desktop_audio", "desktop_device", "mic_volume", "mic", "mic_device", "mic_denoise", "mic_mono", "app_tracks", "mix_mode", "vol_game", "mix_game", "vol_discord", "mix_discord", "vol_browser", "mix_browser", "vol_music", "mix_music", "voice_device", "appadd"]),
        ("games", &["rec_when", "idle_pause_min", "clear_after_clip", "fullscreen_games", "gameadd", "Minecraft", "gameremove:Minecraft"]),
        ("auto", &["auto_clips", "auto_do", "auto_before", "auto_after", "auto_gap", "auto_pause", "auto_max", "auto_skip_own", "auto_tag", "auto_cs2", "auto_cs2_do"]),
        ("storage", &["clips_dir", "openclips", "pickclips", "max_storage_gb", "cleanup_days", "cleannow", "shrink_days", "shrink_old", "name_by_game", "game_folders", "sortclips", "import"]),
        ("sharing", &["copy_default", "discord_free_mb", "discord_basic_mb", "discord_nitro_mb", "discord_custom_mb"]),
        ("cloud", &["cloud:filen", "cloud:gdrive", "cloud:mega", "cloud:pcloud", "cloud:own"]),
        ("appearance", &["langpick", "theme_accent", "theme_bg", "theme_hi", "themereset", "bgfx", "bgfx_still", "motion", "ui_scale", "lib_cols", "on_this_day", "hover_play"]),
        ("notify", &["show_overlay", "auto_popup", "sound_volume", "sound_on_save", "sound:saved", "snd:saved", "sound_on_fail", "sound_on_mark", "sound_on_shot", "sound_on_stop", "auto_sound_on", "snd:auto", "sound:auto", "auto_volume"]),
        ("app", &["start_with_windows", "start_minimized", "close_to_tray", "open_maximized", "caption_model", "caption_lang"]),
        ("help", &["play_cpu", "selftest", "sendlog", "restartrec", "tour", "welcome"]),
    ];
    let pages: Vec<(&str, Vec<String>)> = here.iter().map(|(p, _)| (*p, does(&s, p))).collect();
    let wrong: Vec<String> = here
        .iter()
        .flat_map(|(p, keys)| keys.iter().map(move |k| (*p, *k)))
        .filter_map(|(p, k)| {
            let on: Vec<&str> = pages.iter().flat_map(|(q, all)| all.iter().filter(|x| x.as_str() == k).map(move |_| *q)).collect();
            (on != [p]).then(|| format!("{k} belongs on {p}, it is on {on:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    // push-to-talk is a key: with all other keys, and nowhere else
    assert_eq!(["hotkeys", "audio"].map(|p| does(&s, p).iter().any(|k| k == "push_to_talk")), [true, false]);
    #[cfg(windows)]
    assert!(does(&s, "app").iter().any(|k| k == "admin_when") && does(&s, "help").iter().any(|k| k == "fpstest") && does(&s, "games").iter().any(|k| k == "capture"));
}

/// what does nothing while its switch is off isn't on the page, and the search finds it with the reason
#[test]
fn what_does_nothing_is_only_in_the_search() {
    let mut s = store("off");
    s.sec = "auto".into();
    let rows = |s: &Store| s.page().2.into_iter().flat_map(|b| b.3).collect::<Vec<_>>();
    assert!(rows(&s).iter().all(|r| r.key == "auto_clips" || crate::autoclip::SOURCES.iter().any(|x| r.key == x.key)));
    s.query = "most clips per game".into();
    let found = rows(&s);
    assert_eq!((found.len(), found[0].key.as_str(), found[0].dep, found[0].why.as_str()), (1, "auto_max", true, "Auto-clips are off"));
    // one game that saves is enough for the lengths to count, also when all others only mark
    s.query.clear();
    s.v.extend([("auto_clips".to_string(), json!(true)), ("auto_do".into(), json!("mark")), ("auto_steam".into(), json!(true))]);
    let has = |s: &Store, k: &str| rows(s).iter().any(|r| r.key == k);
    assert!(has(&s, "auto_do") && !has(&s, "auto_before"));
    s.v.insert("auto_steam_do".into(), json!("clip"));
    assert!(has(&s, "auto_before") && has(&s, "auto_max"));
}

#[test]
fn add_an_app_stays_when_the_tracks_are_off() {
    let mut s = store("addapp");
    for on in [true, false] {
        s.v.insert("app_tracks".into(), json!(on));
        assert!(s.section("audio").2.iter().any(|b| b.act == "appadd" && !b.btn.is_empty()), "One track per app: {on}");
    }
}

#[test]
fn the_search_knows_the_old_names_and_shows_a_key_once() {
    let mut s = store("old");
    let mut find = |q: &str| {
        s.query = q.into();
        s.page().2.into_iter().flat_map(|b| b.3).map(|r| r.key.to_string()).collect::<Vec<_>>()
    };
    let old = [
        ("capture hotkeys", "hk:0"),
        ("clips & storage", "clips_dir"),
        ("per-app tracks", "app_tracks"),
        ("auto-delete", "cleanup_days"),
        ("how big echo looks", "ui_scale"),
        ("notice in the corner", "auto_popup"),
    ];
    for (old, key) in old {
        assert!(find(old).iter().any(|k| k == key), "{old}");
    }
    assert_eq!(find("push-to-talk").iter().filter(|k| *k == "ptt").count(), 1);
}

#[test]
fn a_sounds_list_picks_the_built_in_one_or_asks_for_a_file() {
    let mut s = store("snd");
    assert_eq!(s.sound_pick("max_storage_gb", "25"), None);
    assert_eq!(s.sound_pick("snd:saved", "pick").as_deref(), Some("soundpick:saved"));
    assert_eq!(s.sound_pick("snd:saved", "").as_deref(), Some("soundreset:saved"));
    assert_eq!(s.sound_pick("snd:saved", "own").as_deref(), Some(""));
    assert_eq!((s.sound_pick("snd:auto", "saved").as_deref(), s.s("auto_sound")), (Some(""), "saved".into()));
    assert_eq!((s.set("auto_sound_on", "false"), s.s("auto_sound")), (None, "off".into()));
    assert_eq!((s.set("auto_sound_on", "true"), s.s("auto_sound")), (None, "auto".into()));
    let _ = std::fs::remove_file(&s.file);
}

/// a heading above each group, a page behind each name, and App Settings keeps the name people know
#[test]
fn the_list_of_pages_has_its_three_headings() {
    let heads: Vec<&str> = NAV.iter().filter(|n| !n.2.is_empty()).map(|n| n.2).collect();
    assert_eq!(heads, ["RECORDING", "CLIPS", "APP"]);
    assert_eq!(NAV.iter().find(|n| n.0 == "app").map(|n| n.1), Some("App Settings"));
    let s = store("nav");
    for n in NAV {
        assert!(!s.section(n.0).0.is_empty(), "{} has no page", n.0);
    }
}

/// This is one person's own app: no page names the original's cloud, server, community, mail or rules. Also what only the search shows
#[test]
fn nothing_of_the_originals_is_on_a_page() {
    const THEIRS: [&str; 13] = [
        "echo cloud", "echoclip", "community", "feedback", "share link", "share page", "premium", "join the discord", "guidelines", "profile", "send log",
        "person who makes", "sign in to",
    ];
    let s = store("own");
    let mut bad = vec![];
    for n in NAV.iter().filter(|n| here(n.0)) {
        let (title, sub, boxes, note) = s.section(n.0);
        let mut texts = vec![n.1.to_string(), title, sub, note];
        for b in boxes {
            texts.extend([b.title, b.btn]);
            for r in b.rows {
                texts.extend([r.label, r.sub, r.btn, r.btn2, r.why]);
                texts.extend(r.opts.into_iter().flat_map(|o| [o.1, o.2]));
            }
        }
        bad.extend(texts.into_iter().filter(|t| THEIRS.iter().any(|w| t.to_lowercase().contains(w))).map(|t| format!("{}: {t}", n.0)));
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
