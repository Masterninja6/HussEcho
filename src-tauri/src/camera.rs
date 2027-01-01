//! Your camera in the clip (31 Dec 2026, for Huss): while it is switched on, the camera is recorded beside the game as a picture of its
//! own. It goes into the clip as one more video track, like the other monitors (extramon.rs keeps its last minutes and puts them in), so
//! the player can move it, size it, hide it or take it out later without touching the game's picture.
//!
//! - It is off until the key or the switch turns it on, and off again in privacy mode and after a restart of Echo. While nothing is
//!   recorded the camera is let go, so its light is off.
//! - ffmpeg opens the camera (DirectShow) and encodes it; its FLV comes through a pipe with the time of day each picture was taken.
//! - Nothing here can stop the main recording: a camera that can't be opened is tried again later, and says so once.

use crate::recorder::log_line;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// how its track in the clip starts: "Camera|" and how it looks (`Look`)
pub const TRACK: &str = "Camera|";
/// the same camera with the person cut out: white = the person (camcut.rs)
pub const MASK: &str = "CameraMask|";
/// high enough for a corner of a 1440p clip, and light to encode
const MOST_H: u32 = 720;
const FPS: u32 = 30;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

// ---------- on / off ----------
static ON: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicBool = AtomicBool::new(false);
/// the camera picked in the settings; "" = the first real one
static DEVICE: Mutex<String> = Mutex::new(String::new());
/// how it looks in new clips
static LOOK: Mutex<String> = Mutex::new(String::new());
/// told when it runs (Ok) or can't (Err), once for each time it was switched on
type Say = Box<dyn Fn(Result<(), String>) + Send + Sync>;
static SAY: OnceLock<Say> = OnceLock::new();
static SAID: AtomicBool = AtomicBool::new(false);

pub fn on_news(f: Say) { let _ = SAY.set(f); }
pub(crate) fn news(r: Result<(), String>) {
    if !is_on() || SAID.swap(true, Ordering::AcqRel) { return; }
    if let Some(f) = SAY.get() { f(r); }
}
pub fn set(on: bool) {
    SAID.store(false, Ordering::Release);
    ON.store(on, Ordering::Release);
    if !on { LIVE.store(false, Ordering::Release); }
}
pub fn is_on() -> bool { ON.load(Ordering::Acquire) }
/// pictures are coming in
pub fn is_live() -> bool { is_on() && LIVE.load(Ordering::Acquire) }
pub fn configure(device: &str, look: &str) {
    *lock(&DEVICE) = device.to_string();
    *lock(&LOOK) = look.to_string();
}
pub(crate) fn device() -> String { lock(&DEVICE).clone() }
/// its track's name in the clip being saved
pub(crate) fn track_name() -> String { format!("{TRACK}{}", lock(&LOOK)) }

// ---------- which cameras there are ----------
/// The cameras Windows knows, by name. Programs that only pretend to be one come last.
pub fn devices() -> Vec<String> {
    let Ok(o) = crate::recorder::ffmpeg().args(["-hide_banner", "-f", "dshow", "-list_devices", "true", "-i", "dummy"]).stdin(Stdio::null()).output() else { return vec![] };
    named(&String::from_utf8_lossy(&o.stderr))
}
fn named(t: &str) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for l in t.lines().filter(|l| l.trim_end().ends_with("(video)") && !l.contains("Alternative name")) {
        let Some(n) = l.split('"').nth(1).map(String::from) else { continue };
        if !v.contains(&n) { v.push(n); }
    }
    v.sort_by_key(|n| pretend(n));
    v
}
/// Oculus puts a "camera" there for each headset, OBS and others one that is black until they run
fn pretend(n: &str) -> bool {
    let n = n.to_lowercase();
    ["virtual", "obs", "meta quest", "oculus"].iter().any(|k| n.contains(k))
}

/// one way a camera can send its picture
#[derive(Clone, Debug, PartialEq)]
struct Mode { kind: String, w: u32, h: u32, fps: f64 }

fn modes(t: &str) -> Vec<Mode> {
    let num = |s: &str| s.parse::<f64>().ok();
    t.lines().filter_map(|l| {
        let kind = l.split_whitespace().find(|w| w.starts_with("vcodec=") || w.starts_with("pixel_format="))?.to_string();
        let most = l.split(" max ").nth(1)?;
        let (w, h) = most.split("s=").nth(1)?.split_whitespace().next()?.split_once('x')?;
        let fps = num(most.split("fps=").nth(1)?.split_whitespace().next()?)?;
        Some(Mode { kind, w: w.parse().ok()?, h: h.parse().ok()?, fps })
    }).collect()
}
/// how a camera was opened last time: asking it takes most of a second
static KNOWN: Mutex<Option<(String, Mode)>> = Mutex::new(None);
fn mode_of(device: &str, input: &str) -> Result<Mode, String> {
    if let Some((_, m)) = lock(&KNOWN).as_ref().filter(|k| k.0 == device) { return Ok(m.clone()); }
    let o = crate::recorder::ffmpeg().args(["-hide_banner", "-f", "dshow", "-list_options", "true", "-i", input]).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    let said = String::from_utf8_lossy(&o.stderr).to_string();
    let m = best(&modes(&said)).ok_or_else(|| format!("{device} isn't there or offers no picture"))?;
    *lock(&KNOWN) = Some((device.to_string(), m.clone()));
    Ok(m)
}
/// the smallest picture that is still 720 high and moves well, else the best there is
fn best(modes: &[Mode]) -> Option<Mode> {
    let smooth = |m: &&Mode| m.fps >= 24.0;
    // nv12 needs the least of the cable and no converting, a packed one costs the processor
    let packed = |m: &Mode| if m.kind.ends_with("=nv12") { 0 } else if m.kind.starts_with("vcodec=") { 2 } else { 1 };
    modes.iter().filter(smooth).filter(|m| m.h >= MOST_H).min_by_key(|m| (m.w * m.h, packed(m)))
        .or_else(|| modes.iter().filter(smooth).max_by_key(|m| m.w * m.h))
        .or_else(|| modes.iter().max_by_key(|m| m.w * m.h)).cloned()
}
/// what it is in the clip: its own shape, 720 high at most
fn sized(w: u32, h: u32) -> (u32, u32) {
    let out = h.min(MOST_H) & !1;
    (((w as f64 * out as f64 / h.max(1) as f64 / 2.0).round() as u32 * 2).max(2), out.max(2))
}

// ---------- recording it ----------
/// the encoders worth trying, the one this PC has is found once
fn encoder() -> &'static [&'static str] {
    static FOUND: OnceLock<&'static [&'static str]> = OnceLock::new();
    const ALL: [&[&str]; 4] = [
        &["-c:v", "h264_nvenc", "-preset", "p4", "-tune", "ll", "-zerolatency", "1", "-rc", "vbr", "-b:v", "4M", "-maxrate", "6M"],
        &["-c:v", "h264_amf", "-usage", "lowlatency", "-b:v", "4M", "-maxrate", "6M"],
        &["-c:v", "h264_qsv", "-async_depth", "1", "-b:v", "4M", "-maxrate", "6M"],
        &["-c:v", "libx264", "-preset", "veryfast", "-tune", "zerolatency", "-crf", "23", "-maxrate", "6M", "-bufsize", "6M"],
    ];
    FOUND.get_or_init(|| {
        let works = |e: &&&[&str]| crate::recorder::ffmpeg().args(["-v", "error", "-f", "lavfi", "-i", "color=s=1280x720:r=30:d=0.1", "-pix_fmt", "yuv420p"]).args(**e)
            .args(["-f", "null", "-"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        ALL.iter().find(works).copied().unwrap_or(ALL[3])
    })
}

fn command(device: &str, epoch_us: i64) -> Result<(Command, (u32, u32)), String> {
    let mut c = crate::recorder::ffmpeg();
    c.args(["-hide_banner", "-loglevel", "error"]);
    // pictures with the time they came in, counted from `epoch_us`
    let clock = ["-use_wallclock_as_timestamps", "1", "-copyts"];
    let size = if let Some(test) = device.strip_prefix("test:") {
        // no camera: a moving picture made by ffmpeg (tests)
        c.args(clock).args(["-f", "lavfi", "-i", test]);
        (1280, 720)
    } else {
        let input = format!("video={device}");
        let m = mode_of(device, &input)?;
        c.args(["-f", "dshow", "-rtbufsize", "200M"]).args(clock).args(["-video_size", &format!("{}x{}", m.w, m.h), "-framerate", &format!("{}", m.fps.min(FPS as f64))]);
        if let Some((k, v)) = m.kind.split_once('=') { c.args([&format!("-{k}"), v]); }
        c.args(["-i", &input]);
        (m.w, m.h)
    };
    let (w, h) = sized(size.0, size.1);
    c.args(["-an", "-vf", &format!("setpts=PTS-{epoch_us}/(TB*1000000),scale={w}:{h},setsar=1,format=yuv420p"), "-enc_time_base", "1/1000"])
        .args(encoder())
        // a clip starts with the next key frame: a quarter second at most
        .args(["-g", "8", "-bf", "0", "-fps_mode", "passthrough", "-flush_packets", "1", "-flvflags", "no_duration_filesize", "-f", "flv", "pipe:1"])
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok((c, (w, h)))
}

/// The camera until `stop`: `size` is told its picture's size, `push` gets each picture (time of day in us, H.264 with start codes).
pub(crate) fn film(stop: &AtomicBool, mut size: impl FnMut(u32, u32), mut push: impl FnMut(i64, &[u8])) -> Result<u64, String> {
    let device = Some(device()).filter(|d| !d.is_empty()).or_else(|| devices().into_iter().next()).ok_or("no camera is connected")?;
    let epoch = crate::framepipe::now_us();
    let (mut c, (w, h)) = command(&device, epoch)?;
    if stop.load(Ordering::Acquire) { return Ok(0); }
    let mut ch = c.spawn().map_err(|e| e.to_string())?;
    let _job = crate::recorder::jobname::started(ch.id(), "camera");
    let out = ch.stdout.take().ok_or("no pipe")?;
    let err = ch.stderr.take().map(|mut e| std::thread::spawn(move || { let mut t = String::new(); let _ = e.read_to_string(&mut t); t }));
    let (child, last, over) = (Mutex::new(ch), AtomicI64::new(epoch), AtomicBool::new(false));
    let (mut n, mut before) = (0u64, i64::MIN);
    let stalled = std::thread::scope(|s| {
        // reading waits for the camera, so somebody else has to end it
        let guard = s.spawn(|| loop {
            let quiet = crate::framepipe::now_us() - last.load(Ordering::Acquire);
            let (done, stalled) = (over.load(Ordering::Acquire), quiet > 10_000_000);
            if done || stalled || stop.load(Ordering::Acquire) { end(&mut lock(&child)); return stalled && !done; }
            std::thread::sleep(Duration::from_millis(40));
        });
        let _ = read_flv(std::io::BufReader::with_capacity(1 << 18, out), |ms, pic| {
            if stop.load(Ordering::Acquire) { return false; }
            last.store(crate::framepipe::now_us(), Ordering::Release);
            if n == 0 {
                size(w, h);
                LIVE.store(true, Ordering::Release);
                log_line(&format!("camera: {device} is recorded, {w}x{h}"));
                news(Ok(()));
            }
            n += 1;
            // a busy PC hands over several at once: never two pictures with one time
            before = (epoch + ms * 1000).max(before.saturating_add(1000));
            push(before, pic);
            true
        });
        over.store(true, Ordering::Release);
        guard.join().unwrap_or(false)
    });
    LIVE.store(false, Ordering::Release);
    let said = err.and_then(|e| e.join().ok()).unwrap_or_default();
    if stop.load(Ordering::Acquire) { return Ok(n); }
    lock(&KNOWN).take(); // it may offer something else now
    if stalled { return Err("it sent no picture for 10 seconds".into()); }
    Err(why(&said))
}
fn end(c: &mut Child) {
    let _ = c.kill();
    let _ = c.wait();
}
/// ffmpeg's words for a person
fn why(said: &str) -> String {
    let l = said.to_lowercase();
    if l.contains("already in use") || l.contains("could not run graph") { return "another program is using it".into(); }
    if l.contains("could not find video device") || l.contains("i/o error") { return "it isn't connected".into(); }
    said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it stopped").trim().to_string()
}

/// FLV's video packets: (ms, the picture as H.264 with start codes, its settings in front of each key frame). `f` = false ends it.
fn read_flv(mut r: impl Read, mut f: impl FnMut(i64, &[u8]) -> bool) -> std::io::Result<()> {
    let mut head = [0u8; 13]; // the file's head and the first "size of the one before"
    r.read_exact(&mut head)?;
    if &head[..3] != b"FLV" { return Err(std::io::ErrorKind::InvalidData.into()); }
    let (mut sets, mut body, mut out) = (vec![], vec![], vec![]);
    loop {
        let mut t = [0u8; 11];
        r.read_exact(&mut t)?;
        let len = u32::from_be_bytes([0, t[1], t[2], t[3]]) as usize;
        let ms = u32::from_be_bytes([t[7], t[4], t[5], t[6]]) as i64;
        body.resize(len + 4, 0);
        r.read_exact(&mut body)?;
        let b = &body[..len];
        if t[0] != 9 || len < 5 || b[0] & 15 != 7 { continue; }
        match b[1] {
            0 => sets = param_sets(&b[5..]),
            1 => {
                out.clear();
                if b[0] >> 4 == 1 { out.extend_from_slice(&sets); }
                let mut at = 5;
                while let Some(n) = b.get(at..at + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as usize) {
                    let Some(nal) = b.get(at + 4..at + 4 + n) else { break };
                    // (the settings a key frame brings itself would be there twice)
                    if !nal.is_empty() && !matches!(nal[0] & 31, 7..=9) { out.extend_from_slice(&[0, 0, 0, 1]); out.extend_from_slice(nal); }
                    at += 4 + n;
                }
                if !out.is_empty() && !f(ms, &out) { return Ok(()); }
            }
            _ => {}
        }
    }
}
/// SPS and PPS out of an avcC box, with start codes
fn param_sets(b: &[u8]) -> Vec<u8> {
    let mut v = vec![];
    let mut at = 6;
    let mut take = |n: usize, at: &mut usize| for _ in 0..n {
        let Some(l) = b.get(*at..*at + 2).map(|x| u16::from_be_bytes([x[0], x[1]]) as usize) else { return };
        let Some(set) = b.get(*at + 2..*at + 2 + l) else { return };
        v.extend_from_slice(&[0, 0, 0, 1]);
        v.extend_from_slice(set);
        *at += 2 + l;
    };
    take(b.get(5).map_or(0, |n| (n & 31) as usize), &mut at);
    let pps = b.get(at).copied().unwrap_or(0) as usize;
    at += 1;
    take(pps, &mut at);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_cameras_come_before_the_pretend_ones() {
        let t = "[in#0 @ 1] \"OBS Virtual Camera\" (video)\n[in#0 @ 1]   Alternative name \"@device_sw\"\n[in#0 @ 1] \"EMEET SmartCam C60E 4K\" (video)\n[in#0 @ 1] \"Microphone (EMEET)\" (audio)\n[in#0 @ 1] \"Meta Quest 3\" (video)";
        assert_eq!(named(t), ["EMEET SmartCam C60E 4K", "OBS Virtual Camera", "Meta Quest 3"]);
    }

    #[test]
    fn the_smallest_sharp_mode_is_taken() {
        let t = "  pixel_format=yuyv422  min s=640x480 fps=30 max s=640x480 fps=30\n  vcodec=mjpeg  min s=1280x720 fps=5 max s=1280x720 fps=30\n  pixel_format=nv12  min s=1280x720 fps=5 max s=1280x720 fps=10\n  vcodec=mjpeg  min s=3840x2160 fps=30 max s=3840x2160 fps=30";
        assert_eq!(best(&modes(t)), Some(Mode { kind: "vcodec=mjpeg".into(), w: 1280, h: 720, fps: 30.0 }));
        assert_eq!(best(&modes("  pixel_format=nv12  min s=640x480 fps=30 max s=640x480 fps=30")).unwrap().h, 480, "a small camera still works");
        assert_eq!(best(&modes("no camera")), None);
        assert_eq!((sized(2560, 1440), sized(640, 480), sized(1080, 1920)), ((1280, 720), (640, 480), (406, 720)));
    }

    #[test]
    fn a_made_up_camera_comes_through_with_the_time_of_day() {
        if crate::recorder::ffmpeg().arg("-version").output().is_err() { return; }
        configure("test:testsrc2=s=1280x720:r=30,realtime", "");
        let (stop, t0) = (AtomicBool::new(false), crate::framepipe::now_us());
        let (mut got, mut px) = (vec![], (0, 0));
        film(&stop, |w, h| px = (w, h), |pts, b| {
            got.push((pts, crate::extramon::is_key("h264", b), b.windows(5).any(|w| w[..4] == [0, 0, 0, 1] && w[4] & 31 == 7)));
            if got.len() == 60 { stop.store(true, Ordering::Release); }
        }).unwrap();
        configure("", "");
        assert_eq!(px, (1280, 720));
        assert!(got[0].1 && got[0].2, "it starts with a key frame and its settings");
        assert!(got.iter().filter(|g| g.1).all(|g| g.2) && got.iter().filter(|g| g.1).count() >= 7, "every key frame can start a clip");
        assert!(got.windows(2).all(|w| w[1].0 > w[0].0), "each later than the one before");
        let now = crate::framepipe::now_us();
        assert!(got[0].0 >= t0 && got[59].0 <= now + 20_000 && now - got[59].0 < 700_000, "the time of day: {} us ago", now - got[59].0);
        let long = (got[59].0 - got[9].0) as f64 / 50.0;
        assert!((long - 33_333.0).abs() < 3_000.0, "30 a second: {long} us each");
    }

    #[test]
    fn nv12_before_the_others_of_its_size() {
        let t = "  pixel_format=yuyv422  min s=2560x1440 fps=30 max s=2560x1440 fps=30\n  pixel_format=nv12  min s=2560x1440 fps=30 max s=2560x1440 fps=30";
        assert_eq!(best(&modes(t)).unwrap().kind, "pixel_format=nv12");
    }

    /// ECHO_CAM_REAL = where the real camera's picture goes (6 s of it; only with Huss's yes)
    #[test]
    fn the_real_camera() {
        let Some(to) = std::env::var_os("ECHO_CAM_REAL") else { return };
        println!("cameras: {:?}", devices());
        let t = std::time::Instant::now();
        encoder();
        println!("encoder found in {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let c = command(&devices()[0], 0).unwrap();
        println!("asked in {:?}: {:?}", t.elapsed(), c.0);
        let (stop, t0) = (AtomicBool::new(false), std::time::Instant::now());
        let (mut all, mut px, mut at, mut first) = (vec![], (0, 0), vec![], None);
        let r = film(&stop, |w, h| px = (w, h), |pts, b| {
            first.get_or_insert(t0.elapsed());
            at.push(pts);
            all.extend_from_slice(&crate::framepipe::frame_head(b.len(), pts - at[0]));
            all.extend_from_slice(b);
            if t0.elapsed() - first.unwrap() >= Duration::from_secs(6) { stop.store(true, Ordering::Release); }
        });
        let mut f = crate::framepipe::header("h264", px.0, px.1).to_vec();
        f.extend(all);
        std::fs::write(to, f).unwrap();
        let mut gaps: Vec<i64> = at.windows(2).map(|w| w[1] - w[0]).collect();
        gaps.sort();
        println!("{r:?}, {px:?}, first picture after {first:?}, gaps min {:?} middle {:?} max {:?} us", gaps.first(), gaps.get(gaps.len() / 2), gaps.last());
        assert!(r.is_ok() && at.len() > 60);
    }
}
