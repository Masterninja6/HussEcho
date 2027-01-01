//! Your camera in clips (31 Dec 2026, for Huss): its key, which camera it is, and what Echo says about it. The recording is
//! echo-core's camera.rs, moving it around in the player pl_cam.rs.
use echo_core::recorder::{self, Sound};
use echo_core::settings::Settings;
use std::sync::Mutex;

/// hotkey id (beyond seconds, next to rec_core's BOOKMARK ... PRIVACY)
pub const CAMERA: u32 = u32::MAX - 5;

/// the cameras of this PC, asked when Settings is made (the list alone doesn't switch one on)
static FOUND: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// what the settings say, now and after each change
pub fn configure(cfg: &Settings) {
    #[cfg(windows)]
    echo_core::camera::configure(&cfg.camera_device, &cfg.cam_look);
    let _ = cfg;
}

/// what a camera that runs, or can't, gets said (it takes a second or two to start)
pub fn start() {
    #[cfg(windows)]
    echo_core::camera::on_news(Box::new(|r| if let Err(e) = r {
        crate::rec_core::toast("Your camera didn't start", &format!("{}. Echo keeps trying until you press the key again.", capital(&e)), false);
    }));
}
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// it is switched on
pub fn on() -> bool {
    #[cfg(windows)]
    return echo_core::camera::is_on();
    #[cfg(not(windows))]
    false
}
/// the switches in the recording menu and on Settings > Hotkeys follow it, whatever turned it on or off
pub fn show(a: &crate::AppWindow) {
    let g = slint::ComponentHandle::global::<crate::MyCam>(a);
    g.set_can_record(cfg!(windows));
    g.set_recording(on());
}
/// one of those switches: no message and no sound, you see it. True = it was one
pub fn set(a: &crate::AppWindow, k: &str, v: &str, private: bool) -> bool {
    if k != "camera_on" { return false }
    #[cfg(windows)]
    {
        let want = v == "true";
        if want && private {
            crate::toast(a, "Your camera stays off in privacy mode");
        } else if want != on() {
            echo_core::camera::set(want);
            recorder::log_line(if want { "camera: switched on" } else { "camera: switched off" });
        }
    }
    let _ = (v, private);
    show(a);
    true
}

/// The key: on, and off again
#[cfg(windows)]
pub fn toggle(private: bool) {
    let Some(r) = crate::rec_core::rec() else { return };
    let on = !echo_core::camera::is_on();
    if on && private {
        return crate::rec_core::toast("Your camera stays off", "Privacy mode is on", false);
    }
    echo_core::camera::set(on);
    recorder::log_line(if on { "camera: switched on" } else { "camera: switched off" });
    recorder::play_sound(if on { Sound::Saved } else { Sound::Mark }, &r.settings(), false);
    crate::rec_core::toast(if on { "Camera on" } else { "Camera off" }, if !on { "New clips are without it" } else if r.pause_reason().is_empty() { "You are in your clips from now on" } else { "It starts when Echo records" }, on);
}
#[cfg(not(windows))]
pub fn toggle(_: bool) {}

/// privacy mode: no camera, until the key is pressed again
pub fn off() {
    #[cfg(windows)]
    if echo_core::camera::is_on() {
        echo_core::camera::set(false);
        recorder::log_line("camera: off with privacy mode");
    }
}

/// Settings > Quality > Camera, filled in when Windows has answered
pub fn fill(redraw: impl Fn() + 'static) {
    #[cfg(windows)]
    crate::lib_net::bg(echo_core::camera::devices, move |v| {
        let new = { let mut f = FOUND.lock().unwrap_or_else(|e| e.into_inner()); let n = *f != v; *f = v; n };
        if new { redraw(); }
    });
    let _ = redraw;
}

/// its choices: (name in the file, what is shown)
pub fn choices(picked: &str) -> Vec<(String, String)> {
    of(&FOUND.lock().unwrap_or_else(|e| e.into_inner()), picked)
}
fn of(list: &[String], picked: &str) -> Vec<(String, String)> {
    let first = list.first().map_or("The first one".to_string(), |n| format!("The first one ({n})"));
    let mut v = vec![(String::new(), first)];
    v.extend(list.iter().map(|n| (n.clone(), n.clone())));
    if !v.iter().any(|m| m.0 == picked) {
        v.push((picked.into(), if list.is_empty() { picked.into() } else { format!("{picked} (not connected)") }));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_camera_stays_in_the_list_when_it_is_unplugged() {
        let two = ["EMEET".to_string(), "Virtual".to_string()];
        assert_eq!(of(&two, "")[0].1, "The first one (EMEET)");
        assert_eq!(of(&two, "Old one").pop().unwrap().1, "Old one (not connected)");
        assert_eq!((of(&two, "EMEET").len(), of(&[], "").len()), (3, 1));
    }

    #[test]
    fn its_hotkey_id_is_free() {
        assert!(!(0..5).any(|n| u32::MAX - n == CAMERA) && crate::showkey::SHOW != CAMERA);
    }
}
