//! Headless end-to-end test of recording every monitor at once (extramon.rs): the real recorder, the real screens.
//!
//!   monitors_test <clips folder> <seconds to run> <clip seconds> [settings as JSON]
//!
//! Run it with TEMP and APPDATA pointing to a test folder, so it touches nothing of an installed Echo.

#[cfg(windows)]
fn main() {
    use echo_core::{extramon, monmap, recorder::Recorder, settings::Settings};
    use std::time::{Duration, Instant};
    let a: Vec<String> = std::env::args().collect();
    let (run, clip): (u64, u32) = (a[2].parse().expect("seconds"), a[3].parse().expect("clip seconds"));
    let mut cfg: Settings = a.get(4).map(|j| serde_json::from_str(j).expect("settings")).unwrap_or_default();
    cfg.clips_dir = a[1].clone();
    for m in monmap::now() { println!("{m:?}"); }
    let r = Recorder::new(cfg);
    println!("start {:?}", r.start());
    for i in 1..=run {
        std::thread::sleep(Duration::from_secs(1));
        if i % 5 == 0 { println!("{i} s: {} other monitors", extramon::filming()); }
    }
    let t = Instant::now();
    println!("save {:?} in {} ms", r.save(Some(clip)), t.elapsed().as_millis());
    r.stop();
    println!("after the stop: {} other monitors", extramon::filming());
}

#[cfg(not(windows))]
fn main() {}
