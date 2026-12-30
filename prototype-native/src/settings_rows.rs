//! Rows of the Settings page that have a file of their own: Echo with administrator rights (Windows), Echo Clip It.
use super::*;

impl Store {
    /// Settings > App Settings: run as administrator, always, only once a game needs it, or never (adminrun.rs). One choice since
    /// 28 Dec 2026; the settings file still has the two switches it was
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn admin_rows(&self) -> Vec<R> {
        let value = if self.b("run_as_admin") { "always" } else if self.b("auto_elevate") { "needed" } else { "never" };
        let opts = vec![
            opth("always", "Always", "Your clip keys work in every game. Windows asks once, when you turn it on."),
            opth("needed", "When a game needs it", "Echo can't hear your keys in a game that runs as administrator. When you play one, Echo restarts with admin rights and stays in the tray. Windows asks first. The minutes before the restart can't be saved."),
            opth("never", "Never", "Your clip keys don't work in a game that runs as administrator."),
        ];
        let sub = opts.iter().find(|o| o.0 == value).map(|o| o.2.clone()).unwrap_or_default();
        vec![R { kind: "seg", key: "admin_when".into(), label: "Run as administrator".into(), sub, value: value.into(), opts, col: true, ..Default::default() }]
    }

    /// Settings > Games "What Echo records" (the setup asks it too). With the buffer in memory nothing is written to the
    /// drive all the time, so those words go.
    pub(super) fn rec_when_opts(&self) -> Vec<(String, String, String)> {
        let memory = self.s("buffer_in") == "memory";
        let say = |drive: &'static str, mem: &'static str| if memory { mem } else { drive };
        let mut all = say(
            "Always ready to clip. Your desktop is recorded too, and Echo writes to your drive the whole time.",
            "Always ready to clip. Your desktop is recorded too.",
        ).to_string();
        // the other way, and what it costs: nobody should be surprised by Echo's memory after picking it
        let (_, size, room) = self.buffer_size();
        if room && !memory {
            all = crate::i18n::tr_all(&[all, " ".into(), format!("Memory instead of the drive is under Settings › Quality. Echo then uses about {size} more RAM.")]);
        }
        vec![
            opth("all", "Desktop + games", &all),
            opth("calls", "Games + voice calls", say(
                "Only while a game is open or you're in a voice call (Discord, TeamSpeak, Teams, WhatsApp…). The desktop alone isn't recorded, and less is written to your drive.",
                "Only while a game is open or you're in a voice call (Discord, TeamSpeak, Teams, WhatsApp…). The desktop alone isn't recorded.",
            )),
            opth("games", "Games only", say(
                "Only while a game is open, so less is written to your drive. Starts a few seconds after the game appears.",
                "Only while a game is open. Starts a few seconds after the game appears.",
            )),
        ]
    }

    /// The replay buffer for the longest clip key: its seconds, its size in words, and whether this PC has the memory for it.
    /// The size goes by the average on Windows (smart bitrate) and by the full bitrate on Linux, like the size of a clip; the
    /// memory has to be enough for the highest bitrate.
    fn buffer_size(&self) -> (u32, String, bool) {
        let secs = self.hotkeys().iter().filter_map(|h| h["seconds"].as_u64()).max().unwrap_or(30).clamp(10, 1800) as u32;
        let (mbps, tracks, codec) = (self.n("bitrate_mbps"), if self.b("app_tracks") { 7 } else { 3 }, self.s("codec"));
        let need = echo_core::diskcheck::buffer_need(secs, mbps as u32, tracks, &codec);
        let room = echo_core::recorder::membuf::ram().is_some_and(|(total, _)| echo_core::recorder::membuf::fits(need, total));
        let size = if room { echo_core::diskcheck::buffer_size(secs, mbps * self.smart_pct(), tracks, &codec) } else { need };
        (secs, format!("{:.1} GB", (size as f64 / 1e9).max(0.1)), room)
    }

    /// Settings > Quality "Keep the replay buffer in" (22 Dec 2026): the drive, or memory with the size it takes for the
    /// longest clip key. A PC without the room for it sees why it can't pick memory.
    pub(super) fn buffer_row(&self) -> R {
        let (secs, size, room) = self.buffer_size();
        let len = crate::library::fmt_len(secs as u64);
        let mut r = self.seg("buffer_in", "Keep the replay buffer in", vec![
            opth("drive", "Drive", "Echo writes to your drive while it records and deletes what's too old for a clip."),
            opth("memory", "Memory", "Writes to your drive only when you save a clip."),
        ]);
        if room {
            r.sub = crate::i18n::tr_all(&[r.sub.clone(), " ".into(), format!("With Memory, Echo uses about {size} more RAM while it records, at this quality and for your longest clip key ({len}).")]);
        } else {
            r.value = "drive".into();
            r.dep = true;
            r.why = format!("This PC doesn't have the {size} of memory it needs to spare");
        }
        r
    }

    /// Settings > Hotkeys, Echo Clip It: the switch with its test (voicetest.rs), which says here what Echo heard
    pub(super) fn voice_row(&self) -> R {
        let mut r = self.sw(
            "voice_clip",
            "Clip by voice",
            "Say \"Echo clip it\" or \"Echo clip that\" to save a clip, also in VR. Works even if your voice isn't in your clips. The first time, Echo downloads a small speech model (~45 MB).",
        );
        (r.btn, r.act) = ("Test".into(), "voicetest".into());
        if !self.voice_test.is_empty() {
            r.sub = self.voice_test.clone();
        }
        r
    }

    /// The setup's Auto-clips step: a switch per game (autopick.rs)
    pub(super) fn auto_pick_rows(&self) -> Vec<R> {
        let all = self.b("auto_clips");
        let mut rows: Vec<R> = crate::autopick::offered()
            .map(|s| {
                let on = all && self.b(s.key);
                R { key: format!("{}{}", crate::autopick::PRE, s.key), icon: game_icon_file(s.name), on, ..self.sw(s.key, s.name, &source_sub(s, on)) }
            })
            .collect();
        rows.push(R { kind: "qnote", sub: "You can choose which moments are saved, and how long the clips are, in Settings › Auto-clips.".into(), ..Default::default() });
        rows
    }

    /// The setup's Microphone step: game sound and mic together, only the problems in red, or one green line. The Flatpak records only
    /// once the setup is done (one question of the desktop at a time), there the test would say "Not recording".
    pub(super) fn sound_test_row(&self) -> Option<R> {
        #[cfg(target_os = "linux")]
        if echo_core::linuxutil::in_flatpak() && !echo_core::linuxutil::flatpak_may_record() {
            return None;
        }
        let mut test = self.button("Self-test", "A short check that game sound and your mic get recorded.", "Run self-test", "selftest");
        self_test_row(&mut test, true);
        Some(test)
    }
}

/// what stands under a game of the auto-clips: how Echo finds out, and before it what is missing or going on once it's switched on
pub(super) fn source_sub(s: &crate::autoclip::Source, on: bool) -> String {
    let st = if on { crate::autoclip::status(s.src) } else { String::new() };
    if st.is_empty() { crate::i18n::tr(s.sub) } else { format!("{} · {}", crate::i18n::tr(&st), crate::i18n::tr(s.sub)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// memory costs RAM: the size stands at the choice itself, and next to "writes to your drive" (the setup and Settings > Games)
    #[test]
    fn the_buffer_in_memory_says_how_much_ram_it_takes() {
        let mut s = store();
        let (_, size, room) = s.buffer_size();
        assert!(size.ends_with(" GB") && size != "0.0 GB", "{size}");
        let said = format!("about {size} more RAM");
        let all = |s: &Store| s.rec_when_opts()[0].2.clone();
        assert_eq!((s.buffer_row().sub.contains(&said), all(&s).contains(&said)), (room, room));
        s.v.insert("buffer_in".into(), Value::String("memory".into()));
        assert_eq!((s.buffer_row().sub.contains(&said), all(&s).contains("drive")), (room, false));
    }

    fn store() -> Store {
        let file = std::env::temp_dir().join(format!("echo-rows-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let Value::Object(v) = defaults() else { panic!() };
        Store { file, v, found: false, listening: String::new(), sec: "app".into(), query: String::new(), games: vec![], usage: vec![], total: 0, monitors: vec![], mics: vec![], mic_test: String::new(), voice_test: String::new(), mic_default: String::new(), outs: Default::default() }
    }

    #[test]
    fn the_admin_choice_stands_for_the_two_switches() {
        let mut s = store();
        s.file.set_extension("admin.json");
        assert_eq!(s.admin_rows()[0].value, "never");
        for (pick, always, needed) in [("needed", false, true), ("always", true, true), ("never", false, false), ("always", true, false)] {
            assert_eq!(s.set("admin_when", pick), None);
            assert_eq!((s.admin_rows()[0].value.as_str(), s.b("run_as_admin"), s.b("auto_elevate")), (pick, always, needed));
        }
        let _ = std::fs::remove_file(&s.file);
    }

    #[test]
    fn echo_clip_it_is_off_and_the_test_says_what_it_heard() {
        let mut s = store();
        assert!(!s.voice_row().on);
        s.voice_test = "× Heard nothing".into();
        assert_eq!(s.voice_row().sub.as_str(), "× Heard nothing");
    }
}
