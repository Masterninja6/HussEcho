//! The other monitors, recorded next to the main one the whole time (27 Dec 2026): something funny on the second screen is in the clip
//! without having picked it before. Every ticked monitor besides the one the recorder films gets its own thread, capture and encoder;
//! what comes out is kept for as long as the replay buffer goes back. A save adds it to the finished clip as further video tracks, the
//! main one stays the first. The player shows one or several of them.
//!
//! - ffmpeg isn't part of it while recording, and nothing here can stop or slow the main recording: a monitor that can't be filmed is
//!   tried again later, and a clip that can't get its extra tracks stays as it is.
//! - The pieces ("chunks", one key frame and what follows, ~2 s) are in memory, or as files when the buffer is on the drive.
//! - Key frames come in step with the main recording (`KEYS`), and the clip's first picture is found again by its last bytes
//!   (`MAIN`): the tracks start at the same moment without guessing.
//! - Monitors that are plugged in, moved or unplugged are noticed within two seconds (monmap.rs).

use crate::monmap::{self, Mon};
use crate::recorder::log_line;
use std::cell::Cell;
use crate::settings::MonQuality;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// kept longer than the buffer: a save takes a few seconds, and it reaches back from the key press
const SPARE_US: i64 = 60_000_000;
/// most memory for one monitor when the buffer is in memory
const MEM_CAP: usize = 1_200_000_000;
/// the recorder restarts for a new microphone and the like: the monitors go on meanwhile
const AWAY: Duration = Duration::from_secs(12);
const TAIL: usize = 48;

thread_local! {
    static HERE: Cell<bool> = const { Cell::new(false) };
    static PICS: Cell<u64> = const { Cell::new(0) };
}
/// this thread films an extra monitor: the main recording's counters aren't for it
pub fn here() -> bool { HERE.with(|h| h.get()) }
/// from now on this thread films an extra monitor
pub fn mark_thread() { HERE.with(|h| h.set(true)); }
/// a new picture of the extra monitor came in
pub fn new_pic() { PICS.with(|p| p.set(p.get() + 1)); }
pub fn pics() -> u64 { PICS.with(|p| p.get()) }

/// goes up with each key frame the main recording asks for
pub static KEYS: AtomicU64 = AtomicU64::new(0);

/// the main recording's key frames: when, how they end, and which run
struct MainKeys { run: u64, keys: VecDeque<(i64, Vec<u8>, u64)> }
static MAIN: Mutex<MainKeys> = Mutex::new(MainKeys { run: 0, keys: VecDeque::new() });

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

fn tail(b: &[u8]) -> Vec<u8> {
    let end = b.iter().rposition(|x| *x != 0).map_or(0, |i| i + 1);
    b[end.saturating_sub(TAIL)..end].to_vec()
}

/// one packet of the main recording (after it went to ffmpeg)
pub fn main_packet(first: bool, pts: i64, codec: &str, data: &[u8]) {
    if !first && !is_key(codec, data) { return; }
    let mut m = lock(&MAIN);
    if private() { return; }
    if first { m.run += 1; }
    let run = m.run;
    m.keys.push_back((pts, tail(data), run));
    while m.keys.len() > 4096 { m.keys.pop_front(); }
}

/// Does this packet start with a key frame? Stops at the first picture part, so a long packet costs nothing.
pub fn is_key(codec: &str, b: &[u8]) -> bool {
    if codec == "av1" {
        // temporal delimiter (2 bytes), then the sequence header comes only with a key frame
        let kind = |i: usize| b.get(i).map(|x| (x >> 3) & 15);
        return kind(0) == Some(1) || (kind(0) == Some(2) && kind(2) == Some(1));
    }
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] != 0 || b[i + 1] != 0 || b[i + 2] != 1 { i += 1; continue; }
        let h = b[i + 3];
        if codec == "hevc" {
            let t = (h >> 1) & 63;
            if t < 32 { return (16..=21).contains(&t); }
        } else if (1..=5).contains(&(h & 31)) {
            return h & 31 == 5;
        }
        i += 3;
    }
    false
}

/// the settings a key frame needs in front (SPS, PPS, VPS): everything before the first picture part
fn heads(codec: &str, b: &[u8]) -> Vec<u8> {
    if codec == "av1" { return vec![]; }
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] != 0 || b[i + 1] != 0 || b[i + 2] != 1 { i += 1; continue; }
        let h = b[i + 3];
        let picture = if codec == "hevc" { (h >> 1) & 63 < 32 } else { (1..=5).contains(&(h & 31)) };
        if picture {
            let start = if i > 0 && b[i - 1] == 0 { i - 1 } else { i };
            let has_sps = nal_in(codec, &b[..start]);
            return if has_sps { b[..start].to_vec() } else { vec![] };
        }
        i += 3;
    }
    vec![]
}
fn nal_in(codec: &str, b: &[u8]) -> bool {
    b.windows(4).any(|w| w[..3] == [0, 0, 1] && if codec == "hevc" { (w[3] >> 1) & 63 == 33 } else { w[3] & 31 == 7 })
}

/// a file of the buffer: gone with the last one who needs it
struct Piece(PathBuf);
impl Drop for Piece {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); }
}
#[derive(Clone)]
enum Data { Mem(Arc<Vec<u8>>), File(Arc<Piece>) }

/// one key frame and the frames after it
#[derive(Clone)]
struct Chunk { pkts: Vec<(i64, usize)>, bytes: usize, data: Data }
impl Chunk {
    fn first(&self) -> i64 { self.pkts.first().map_or(0, |p| p.0) }
    fn last(&self) -> i64 { self.pkts.last().map_or(0, |p| p.0) }
}

#[derive(Default)]
struct Store { ram: usize, chunks: VecDeque<Chunk>, open: Vec<(i64, usize)>, buf: Vec<u8>, head: Vec<u8>, dropped: bool }

/// one monitor, one stretch of filming it
struct Ring {
    mon: Mon,
    codec: String,
    opts: Key,
    size: Mutex<(u32, u32)>,
    store: Mutex<Store>,
    stop: AtomicBool,
    done: AtomicBool,
}

impl Ring {
    fn new(mon: Mon, codec: &str, opts: Key) -> Self {
        Ring { mon, codec: codec.into(), opts, size: Mutex::new((0, 0)), store: Mutex::default(), stop: AtomicBool::new(false), done: AtomicBool::new(false) }
    }
    fn push(&self, pts: i64, data: &[u8]) {
        let key = is_key(&self.codec, data);
        let mut s = lock(&self.store);
        if self.stop.load(Ordering::Acquire) { return; }
        if key { close(&mut s); }
        // Include the open GOP and any repeated codec headers, even if disk I/O is stalled.
        let extra = data.len().saturating_add(if key { s.head.len() } else { 0 });
        if !room(&mut s, extra, MEM_CAP) { return; }
        if key {
            let h = heads(&self.codec, data);
            if !h.is_empty() { s.head = h; }
            else if !s.head.is_empty() {
                // the encoder sends them only once: every piece can be the start of a clip
                let (h, n) = (s.head.clone(), s.head.len() + data.len());
                s.buf.extend(h);
                s.buf.extend(data);
                s.open.push((pts, n));
                return;
            }
        } else if s.open.is_empty() { return } // nothing can play it
        s.buf.extend(data);
        s.open.push((pts, data.len()));
    }
    /// old pieces go; the finished ones move to the drive
    fn tidy(&self, oldest: i64, dir: Option<&Path>) {
        let mut s = lock(&self.store);
        while s.chunks.front().is_some_and(|c| c.last() < oldest) {
            let c = s.chunks.pop_front().unwrap();
            if matches!(c.data, Data::Mem(_)) { s.ram -= c.bytes; }
        }
        drop(s);
        let Some(dir) = dir else { return };
        loop {
            let next = lock(&self.store).chunks.iter().find_map(|c| match &c.data {
                Data::Mem(m) => Some((c.first(), m.clone())),
                _ => None,
            });
            let Some((first, m)) = next else { break };
            let to = dir.join(format!("{}_{first}.part", self.mon.id.replace(|c: char| !c.is_ascii_alphanumeric(), "-")));
            if std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&to, &m[..])).is_err() {
                let _ = std::fs::remove_file(&to);
                break;
            }
            let file = Data::File(Arc::new(Piece(to)));
            let mut s = lock(&self.store);
            if let Some(c) = s.chunks.iter_mut().find(|c| c.first() == first) {
                c.data = file;
                s.ram -= m.len();
            }
        }
    }
    /// everything there is now, the unfinished piece too
    fn all(&self) -> Vec<Chunk> {
        let s = lock(&self.store);
        let mut v: Vec<Chunk> = s.chunks.iter().cloned().collect();
        if !s.open.is_empty() {
            v.push(Chunk { pkts: s.open.clone(), bytes: s.buf.len(), data: Data::Mem(Arc::new(s.buf.clone())) });
        }
        v
    }
    fn empty(&self) -> bool { let s = lock(&self.store); s.chunks.is_empty() }
}

fn room(s: &mut Store, extra: usize, cap: usize) -> bool {
    let mut used = s.buf.len().saturating_add(extra).saturating_add(s.ram);
    while used > cap {
        s.dropped = true;
        if let Some(c) = s.chunks.pop_front() {
            if matches!(c.data, Data::Mem(_)) {
                s.ram -= c.bytes;
                used -= c.bytes;
            }
        } else {
            s.buf.clear();
            s.open.clear();
            return false;
        }
    }
    true
}

fn close(s: &mut Store) {
    if s.open.is_empty() { return; }
    let room = s.buf.len();
    let data = std::mem::replace(&mut s.buf, Vec::with_capacity(room));
    let c = Chunk { pkts: std::mem::take(&mut s.open), bytes: data.len(), data: Data::Mem(Arc::new(data)) };
    s.ram += c.bytes;
    s.chunks.push_back(c);
}

/// The camera's place among the monitors: no monitor's id, and after all of them (camera.rs)
const CAMERA: &str = "camera";
fn camera_mon(device: String) -> Mon { Mon { id: CAMERA.into(), gdi: device, model: "Camera".into(), number: u32::MAX, ..Default::default() } }

/// what a running monitor was started with: anything else means a new start
type Key = (u32, u32, u32, u32, String, bool, u32, bool);
fn key_of(o: &crate::gpucap::Opts) -> Key {
    (o.fps, o.bitrate_mbps, o.gop, o.target_h, o.codec.clone(), o.smart_bitrate, o.smart_quality, o.cursor)
}

struct Want {
    opts: crate::gpucap::Opts,
    secs: u32,
    dir: Option<PathBuf>,
    /// monitors that aren't ticked (monmap ids)
    off: Vec<String>,
    /// what was picked for one of them alone
    quality: BTreeMap<String, MonQuality>,
    /// the main recording stopped then
    gone: Option<Instant>,
}
// Fence watcher snapshots while a privacy purge drains in-flight disk writes.
static DISK: Mutex<()> = Mutex::new(());
static WATCH_STEP: Mutex<()> = Mutex::new(());
static PRIVATE: AtomicBool = AtomicBool::new(false);

pub fn private() -> bool { PRIVATE.load(Ordering::Acquire) }
pub fn privacy(on: bool) {
    PRIVATE.store(on, Ordering::Release);
    if on {
        lock(&WANT).take();
        for r in lock(&RINGS).iter() { r.stop.store(true, Ordering::Release); }
    }
}

fn clear_ring(r: &Ring) {
    r.stop.store(true, Ordering::Release);
    *lock(&r.store) = Store::default();
}

/// Called after the main stop, with saves excluded. A late encoder callback cannot refill the ring.
pub fn purge(buffer: &Path) -> bool {
    let _step = lock(&WATCH_STEP);
    lock(&WANT).take();
    let _disk = lock(&DISK);
    let rings = std::mem::take(&mut *lock(&RINGS));
    for r in &rings { clear_ring(r); }
    lock(&MAIN).keys.clear();
    lock(&MAIN_ID).clear();
    lock(&MAIN_NAME).clear();
    let until = Instant::now() + Duration::from_secs(2);
    while rings.iter().any(|r| !r.done.load(Ordering::Acquire)) {
        if Instant::now() >= until { break; }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut dir = buffer.as_os_str().to_owned();
    dir.push("-monitors");
    let gone = match std::fs::remove_dir_all(dir) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    gone && rings.iter().all(|r| r.done.load(Ordering::Acquire))
}

static WANT: Mutex<Option<Want>> = Mutex::new(None);
static RINGS: Mutex<Vec<Arc<Ring>>> = Mutex::new(Vec::new());
/// what the main recording films, as its track is called; "" = can't be told
static MAIN_NAME: Mutex<String> = Mutex::new(String::new());
static MAIN_ID: Mutex<String> = Mutex::new(String::new());

/// The main recording runs with `opts`: the other ticked monitors go with it. `dir` = where the buffer's files go (None = memory).
pub fn started(opts: crate::gpucap::Opts, secs: u32, dir: Option<PathBuf>, off: Vec<String>, quality: BTreeMap<String, MonQuality>) {
    static RUNNING: Mutex<bool> = Mutex::new(false);
    let clean = dir.clone();
    *lock(&WANT) = Some(Want { opts, secs, dir, off, quality, gone: None });
    let mut running = lock(&RUNNING);
    if !*running {
        if let Some(d) = clean { let _ = std::fs::remove_dir_all(d); } // what a killed Echo left behind
        match std::thread::Builder::new().name("monitors".into()).spawn(watch) {
            // Failure leaves RUNNING false, so the next call can retry.
            Ok(_) => *running = true,
            Err(e) => log_line(&format!("monitors: watcher could not start: {e}")),
        }
    }
}
pub fn stop_now() {
    let _step = lock(&WATCH_STEP);
    lock(&WANT).take();
    for r in lock(&RINGS).iter() { r.stop.store(true, Ordering::Release); }
}
/// the main recording stopped (it may be back in a moment)
pub fn stopped() {
    if let Some(w) = lock(&WANT).as_mut() { w.gone.get_or_insert_with(Instant::now); }
}
/// other monitors were ticked, or one has another quality
pub fn picked(off: &[String], quality: &BTreeMap<String, MonQuality>) {
    if let Some(w) = lock(&WANT).as_mut() { (w.off, w.quality) = (off.to_vec(), quality.clone()); }
}
/// the main recording's options with what was picked for this monitor alone
fn with(mut o: crate::gpucap::Opts, q: Option<&MonQuality>) -> crate::gpucap::Opts {
    let Some(q) = q else { return o };
    if !q.resolution.is_empty() { o.target_h = q.resolution.parse().unwrap_or(0); } // "native" = 0
    if q.fps > 0 {
        let secs = (o.gop / o.fps.max(1)).max(1); // key frames as often as the main recording's
        o.fps = q.fps.clamp(10, 360);
        o.gop = o.fps * secs;
    }
    if q.mbps > 0 {
        // smart bitrate: the encoder is told the most, the average is a part of it (gpucap.rs)
        let part = match (o.smart_bitrate, o.smart_quality) { (false, _) => 100, (_, n) if n <= 72 => 60, (_, n) if n <= 82 => 75, _ => 90 };
        o.bitrate_mbps = ((q.mbps * 100 + part / 2) / part).clamp(1, 200);
    }
    o
}
pub fn stalled(quiet: Duration) -> bool { quiet >= Duration::from_secs(10) }

#[test]
fn a_silent_encoder_times_out() {
    assert!(!stalled(Duration::from_millis(9999)));
    assert!(stalled(Duration::from_secs(10)));
}

/// how many extra monitors are being filmed right now
pub fn filming() -> usize {
    lock(&RINGS).iter().filter(|r| r.mon.id != CAMERA && !r.done.load(Ordering::Relaxed) && lock(&r.size).0 > 0).count()
}

/// `|` parts the name from the rest in the clip
pub fn track_name(m: &Mon, title: &str) -> String {
    format!("{title}|{}|{},{},{},{}", m.model.replace('|', " "), m.x, m.y, m.w, m.h)
}

fn expired_at(gone: Option<Instant>, now: Instant) -> bool {
    gone.is_some_and(|t| now.saturating_duration_since(t) >= AWAY)
}

#[test]
fn an_active_or_recent_restart_is_not_expired() {
    let t = Instant::now();
    assert!(!expired_at(None, t));
    assert!(!expired_at(Some(t), t + AWAY - Duration::from_millis(1)));
    assert!(expired_at(Some(t), t + AWAY));
}

fn watch() {
    // Queue only weak references, never payloads. A full queue defers the flush until
    // the next tick, with the same RAM cap enforced by push in either mode.
    type Batch = (Vec<std::sync::Weak<Ring>>, PathBuf);
    let (tx, rx) = std::sync::mpsc::sync_channel::<Batch>(1);
    let _writer = std::thread::Builder::new().name("monitor-files".into()).spawn(move || {
        for (batch, dir) in rx {
            for weak in batch {
                let _disk = lock(&DISK);
                if private() { break; }
                if let Some(r) = weak.upgrade() { r.tidy(i64::MIN, Some(&dir)); }
            }
        }
    });
    let mut fails: HashMap<String, (u32, Instant)> = HashMap::new();
    loop {
        std::thread::sleep(Duration::from_millis(1000));
        let _step = lock(&WATCH_STEP);
        if private() { continue; }
        let now = crate::framepipe::now_us();
        let mut rings: Vec<Arc<Ring>> = lock(&RINGS).clone();
        let mut want = lock(&WANT);
        let expired = expired_at(want.as_ref().and_then(|w| w.gone), Instant::now());
        if expired { want.take(); }
        let plan = want.as_ref().map(|w| (w.opts.clone(), w.secs, w.dir.clone(), w.off.clone(), w.quality.clone(), w.gone.is_some()));
        drop(want);
        let Some((opts, secs, dir, off, quality, away)) = plan else {
            if expired {
                for r in &rings { r.stop.store(true, Ordering::Relaxed); }
                log_line("monitors: the recording stopped, the other monitors too");
            }
            // a clip can still be saved for a while after a game closed
            for r in &rings { r.tidy(now - SPARE_US - 600_000_000, None); }
            lock(&RINGS).retain(|r| !(r.done.load(Ordering::Relaxed) && r.empty()));
            continue;
        };
        let list = monmap::now();
        if !away {
            let on_main = if opts.window != 0 { monmap::of_window(opts.window) } else { opts.monitor.clone() };
            let main = list.iter().find(|m| m.gdi == on_main).or_else(|| list.iter().find(|m| m.primary));
            if let Some(m) = main {
                *lock(&MAIN_NAME) = track_name(m, &if opts.window != 0 { "Game".to_string() } else { m.title() });
                *lock(&MAIN_ID) = m.id.clone();
            }
        }
        let main_id = lock(&MAIN_ID).clone();
        let targets: Vec<(&Mon, crate::gpucap::Opts)> = list.iter().filter(|m| m.id != main_id && !off.contains(&m.id)).map(|m| {
            let mut o = with(opts.clone(), quality.get(&m.id));
            (o.monitor, o.window, o.timed) = (m.gdi.clone(), 0, true);
            // "1080p" of a monitor that stands upright: 1080 wide, not 608
            if o.target_h > 0 && m.h > m.w { o.target_h = (o.target_h as u64 * m.h as u64 / m.w.max(1) as u64) as u32 & !1; }
            (m, o)
        }).collect();
        for r in rings.iter().filter(|r| r.mon.id != CAMERA && !r.done.load(Ordering::Relaxed)) {
            // numbers and names can change on the way, the picture can't
            let same = targets.iter().any(|(m, o)| m.id == r.mon.id && m.gdi == r.mon.gdi && (m.x, m.y, m.w, m.h) == (r.mon.x, r.mon.y, r.mon.w, r.mon.h) && key_of(o) == r.opts);
            if !same && !r.stop.swap(true, Ordering::Relaxed) { log_line(&format!("monitors: {} stops", r.mon.title())); }
        }
        for (m, o) in targets {
            if rings.iter().any(|r| r.mon.id == m.id && !r.done.load(Ordering::Relaxed)) { continue; }
            if fails.get(&m.id).is_some_and(|(n, t)| t.elapsed() < Duration::from_secs((5 * *n as u64).min(60))) { continue; }
            let r = Arc::new(Ring::new(m.clone(), &o.codec, key_of(&o)));
            let mut active = lock(&RINGS);
            if private() { break; }
            let worker = r.clone();
            let n = fails.get(&m.id).map_or(0, |f| f.0);
            fails.insert(m.id.clone(), (n + 1, Instant::now()));
            match std::thread::Builder::new().name("monitor".into()).spawn(move || film(worker, o)) {
                Ok(_) => {
                    active.push(r.clone());
                    rings.push(r);
                }
                Err(e) => log_line(&format!("monitors: no thread: {e}")),
            }
        }
        // the camera, while it's switched on
        let cam = camera_mon(crate::camera::device());
        for r in rings.iter().filter(|r| r.mon.id == CAMERA && (!crate::camera::is_on() || r.mon.gdi != cam.gdi)) { r.stop.store(true, Ordering::Release); }
        let waits = fails.get(CAMERA).is_some_and(|(n, t)| t.elapsed() < Duration::from_secs((5 * *n as u64).min(60)));
        if !crate::camera::is_on() {
            fails.remove(CAMERA);
        } else if !waits && !rings.iter().any(|r| r.mon.id == CAMERA && !r.done.load(Ordering::Relaxed)) {
            let r = Arc::new(Ring::new(cam, "h264", key_of(&crate::gpucap::Opts::default())));
            let mut active = lock(&RINGS);
            if private() { continue; }
            let worker = r.clone();
            let n = fails.get(CAMERA).map_or(0, |f| f.0);
            fails.insert(CAMERA.into(), (n + 1, Instant::now()));
            match std::thread::Builder::new().name("camera".into()).spawn(move || film_camera(worker)) {
                Ok(_) => { active.push(r.clone()); rings.push(r); }
                Err(e) => log_line(&format!("camera: no thread: {e}")),
            }
        }
        // one that has run for a minute counts as fine again
        fails.retain(|id, f| !(f.1.elapsed() > Duration::from_secs(60) && rings.iter().any(|r| r.mon.id == *id && !r.done.load(Ordering::Relaxed))));
        for r in &rings { r.tidy(now - secs as i64 * 1_000_000 - SPARE_US, None); }
        if let Some(dir) = dir {
            let _ = tx.try_send((rings.iter().map(Arc::downgrade).collect(), dir));
        }
        lock(&RINGS).retain(|r| !(r.done.load(Ordering::Relaxed) && r.empty()));
    }
}

fn film(r: Arc<Ring>, o: crate::gpucap::Opts) {
    let t0 = Instant::now();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::gpucap::run_extra(&r.stop, &o, log_line, |w, h| {
        *lock(&r.size) = (w, h);
        log_line(&format!("monitors: {} ({}) is recorded too, {w}x{h}", r.mon.title(), r.mon.model));
    }, |pts, data| r.push(pts, data))));
    close(&mut lock(&r.store));
    r.done.store(true, Ordering::Release);
    match res {
        Ok(Ok(n)) => log_line(&format!("monitors: {} ended after {} s, {n} frames", r.mon.title(), t0.elapsed().as_secs())),
        Ok(Err(e)) => log_line(&format!("monitors: {} can't be recorded now, trying again: {e}", r.mon.title())),
        Err(_) => log_line(&format!("monitors: {} broke off, trying again", r.mon.title())),
    }
}

fn film_camera(r: Arc<Ring>) {
    let t0 = Instant::now();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::camera::film(&r.stop, |w, h| *lock(&r.size) = (w, h), |pts, data| r.push(pts, data))));
    close(&mut lock(&r.store));
    r.done.store(true, Ordering::Release);
    match res {
        Ok(Ok(n)) => log_line(&format!("camera: ended after {} s, {n} frames", t0.elapsed().as_secs())),
        Ok(Err(e)) => {
            log_line(&format!("camera: can't be recorded now, trying again: {e}"));
            crate::camera::news(Err(e));
        }
        Err(_) => log_line("camera: broke off, trying again"),
    }
}

/// Which moments of the clip are which moments of the evening: (clip time, time of day) in us, each up to the next
type Map = Vec<(i64, i64)>;

/// From the clip's first picture: `last` = how it ends, `guess` = when it should be from its length, `dur` = the clip's length
fn when(last: &[u8], guess: i64, dur: i64, keys: &VecDeque<(i64, Vec<u8>, u64)>, ends: &[i64]) -> (Map, bool) {
    let hit = keys.iter().filter(|k| last.len() >= 8 && k.1 == last).min_by_key(|k| (k.0 - guess).abs());
    let Some(hit) = hit else { return (vec![(0, guess)], false) };
    let mut map = vec![(0, hit.0)];
    // the recorder was restarted within the clip: it jumps there (oldruns.rs). The end is where it was expected.
    let end = guess + dur;
    // Work backwards from the segment actually saved. Each earlier run stops where
    // its retained last piece closed, even if a later restart happened during saving.
    let mut later = Vec::new();
    let mut previous = hit.2;
    for k in keys.iter().filter(|k| k.0 >= hit.0 && k.0 < end) {
        if k.2 > previous { later.push(k.0); previous = k.2; }
    }
    let (mut at, mut until) = (dur, end);
    for &first in later.iter().rev() {
        at -= until - first;
        if at <= 0 { break; }
        map.insert(1, (at, first));
        let Some(&closed) = ends.iter().rev().find(|&&t| t <= first && t > hit.0) else { break };
        until = closed;
    }
    (map, true)
}

/// The packets for a clip `dur` long: (clip time, chunk, offset, bytes). Starts with a key frame, also after a jump.
fn cut(chunks: &[Chunk], map: &Map, dur: i64) -> Vec<(i64, usize, usize, usize)> {
    let mut v = vec![];
    for (i, &(at, real)) in map.iter().enumerate() {
        let until = map.get(i + 1).map_or(dur, |n| n.0);
        // a key frame of the main recording and ours are a frame or two apart
        let Some(from) = chunks.iter().position(|c| c.first() >= real - 20_000) else { continue };
        for (n, c) in chunks.iter().enumerate().skip(from) {
            let mut off = 0;
            for &(pts, len) in &c.pkts {
                let t = at + pts - real;
                if t < until { v.push((t, n, off, len)); }
                off += len;
            }
            if at + c.last() - real >= until { break; }
        }
    }
    // each later than the one before
    let mut last = i64::MIN;
    for p in v.iter_mut() { p.0 = p.0.max(last.saturating_add(1)); last = p.0; }
    v
}

/// Ticked monitors that aren't in the clip saved last, as they are called ("Monitor 2"). 29 Dec 2026: a monitor that didn't get in was
/// only a line in the log, and the clip said "saved" like every other. Read once, by whoever tells the user.
static MISSED: Mutex<Vec<String>> = Mutex::new(Vec::new());
pub fn take_missed() -> Vec<String> { std::mem::take(&mut *lock(&MISSED)) }

/// `wanted` = (id, title) of every monitor that should be in, `inside` = the ids that are
fn missed(wanted: &[(String, String)], inside: &[String]) -> Vec<String> {
    wanted.iter().filter(|w| !inside.contains(&w.0)).map(|w| w.1.clone()).collect()
}

/// the monitors the watcher films: plugged in, ticked, and not the main recording's own (as in `watch`)
fn wanted() -> Vec<(String, String)> {
    let Some(off) = lock(&WANT).as_ref().map(|w| w.off.clone()) else { return vec![] };
    let main = lock(&MAIN_ID).clone();
    if main.is_empty() { return vec![]; } // which one the main recording films can't be told: nobody is blamed
    monmap::now().into_iter().filter(|m| m.id != main && !off.contains(&m.id)).map(|m| (m.id.clone(), m.title())).collect()
}

/// The recording's other monitors into the finished clip `clip` (not under its name yet): `end` = when it ends (time of day, s).
/// Ok(how many went in); the clip is untouched when that's 0 or it didn't work.
pub fn add_to(clip: &Path, end: f64, run_ends: &[std::time::SystemTime], ffmpeg: impl Fn() -> std::process::Command) -> Result<usize, String> {
    let r = add_in(clip, end, run_ends, ffmpeg);
    let mut gone = missed(&wanted(), r.as_deref().unwrap_or(&[]));
    if crate::camera::is_live() && !r.as_ref().is_ok_and(|v| v.iter().any(|i| i == CAMERA)) { gone.push("Your camera".into()); }
    if !gone.is_empty() { log_line(&format!("monitors: not in this clip: {}", gone.join(", "))); }
    *lock(&MISSED) = gone;
    r.map(|v| v.len())
}

/// Ok(the monitors that went in, by their ids)
fn add_in(clip: &Path, end: f64, run_ends: &[std::time::SystemTime], ffmpeg: impl Fn() -> std::process::Command) -> Result<Vec<String>, String> {
    let rings: Vec<Arc<Ring>> = lock(&RINGS).iter().filter(|r| lock(&r.size).0 > 0).cloned().collect();
    if rings.is_empty() { return Ok(vec![]); }
    let t0 = Instant::now();
    let beside = |what: &str| { let mut n = clip.as_os_str().to_owned(); n.push(what); PathBuf::from(n) };
    // the clip's first picture, and where it stands in it
    let shot = beside(".first.tmp");
    let _gone = Piece(shot.clone());
    let asked = || { let o = ffmpeg().args(["-y", "-v", "error", "-i"]).arg(clip)
        .args(["-map", "0:v:0", "-c", "copy", "-frames:v", "1", "-f", "data"]).arg(&shot)
        .args(["-map", "0:v:0", "-c", "copy", "-f", "framecrc", "-"]).output().map_err(|e| e.to_string())?;
    let (first, dur) = times(&String::from_utf8_lossy(&o.stdout)).ok_or("the clip's times can't be read")?;
    Ok::<_, String>((first, dur, tail(&std::fs::read(&shot).unwrap_or_default()))) };
    let (first, dur, last) = match first_picture(clip) { Some(f) => f, None => asked()? };
    let ends: Vec<_> = run_ends.iter().filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_micros() as i64)).collect();
    let (map, exact) = when(&last, (end * 1e6) as i64 - dur, dur, &lock(&MAIN).keys, &ends);
    if !exact { log_line("monitors: the clip's first picture wasn't found, the other monitors go in by the clock"); }
    let main_id = lock(&MAIN_ID).clone();
    // one track for a monitor, from the stretch that has most of the clip (in time: they can have other frame rates)
    let long = |p: &[(i64, usize, usize, usize)]| p.last().map_or(0, |l| l.0 - p[0].0);
    let mut best: Vec<(Arc<Ring>, Vec<Chunk>, Vec<(i64, usize, usize, usize)>)> = vec![];
    for r in rings.into_iter().filter(|r| r.mon.id != main_id) {
        let chunks = r.all();
        let pkts = cut(&chunks, &map, dur);
        if pkts.len() < 2 { continue; }
        match best.iter_mut().find(|b| b.0.mon.id == r.mon.id) {
            Some(b) if long(&b.2) >= long(&pkts) => {}
            Some(b) => *b = (r, chunks, pkts),
            None => best.push((r, chunks, pkts)),
        }
    }
    if best.is_empty() { return Ok(vec![]); }
    best.sort_by_key(|b| b.0.mon.number);
    let mut files = vec![];
    let mut c = ffmpeg();
    c.args(["-y", "-v", "error", "-i"]).arg(clip);
    for (i, (r, chunks, pkts)) in best.iter().enumerate() {
        let to = beside(&format!(".m{i}.tmp"));
        files.push(Piece(to.clone()));
        write_ivf(&to, r, chunks, pkts).map_err(|e| format!("{}: {e}", to.display()))?;
        // up to 0.1 s late is only the key frame a frame or two later: it starts with the clip
        let late = if pkts[0].0 < 100_000 { 0 } else { pkts[0].0 };
        c.args(["-itsoffset", &format!("{:.6}", (first + late) as f64 / 1e6)]);
        if r.codec == "hevc" { c.args(["-c:v", "hevc"]); }
        c.args(["-probesize", "100000000", "-f", "ivf", "-i"]).arg(&to);
    }
    c.args(["-map", "0"]);
    for i in 0..best.len() { c.args(["-map", &format!("{}:v", i + 1)]); }
    c.args(["-c", "copy", "-map_metadata", "0"]);
    // (by track: the camera is H.264 beside whatever the monitors are)
    for (i, b) in best.iter().enumerate().filter(|b| b.1.0.codec == "hevc") {
        if i == 0 { c.args(["-tag:v:0", "hvc1"]); }
        c.args([&format!("-tag:v:{}", i + 1), "hvc1"]);
    }
    // what the player's monitor map is made from
    let named = |i: usize, n: &str| [format!("-metadata:s:v:{i}"), format!("handler_name={n}")];
    c.args(named(0, &lock(&MAIN_NAME))).args(["-disposition:v:0", "default"]);
    for (i, b) in best.iter().enumerate() {
        if b.0.mon.id == CAMERA {
            c.args(named(i + 1, &crate::camera::track_name())).args([format!("-disposition:v:{}", i + 1), "0".into()]);
            continue;
        }
        // the number it has now: it may have been changed since the monitor was started
        let m = monmap::now().into_iter().find(|m| m.id == b.0.mon.id).unwrap_or_else(|| b.0.mon.clone());
        c.args(named(i + 1, &track_name(&m, &m.title()))).args([format!("-disposition:v:{}", i + 1), "0".into()]);
    }
    let whole = beside(".all.tmp");
    let gone = Piece(whole.clone());
    let o = c.args(["-movflags", "+faststart", "-f", "mp4"]).arg(&whole).output().map_err(|e| e.to_string())?;
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    if !o.status.success() || size(&whole) < size(clip) {
        return Err(format!("ffmpeg: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("no reason given")));
    }
    crate::recorder::rename_patient(&whole, clip).map_err(|e| e.to_string())?;
    drop(gone);
    log_line(&format!("monitors: {} more in the clip in {:.1} s ({})", best.len(), t0.elapsed().as_secs_f32(),
        best.iter().map(|b| format!("{} from {:.2} s, {} frames", if b.0.mon.id == CAMERA { "Camera".into() } else { b.0.mon.title() }, b.2[0].0 as f64 / 1e6, b.2.len())).collect::<Vec<_>>().join(", ")));
    Ok(best.iter().map(|b| b.0.mon.id.clone()).collect())
}

/// (first picture, length of the picture, how the first picture ends) from the clip's own index
fn first_picture(clip: &Path) -> Option<(i64, i64, Vec<u8>)> {
    use std::io::{Read, Seek, SeekFrom};
    let m = crate::recorder::mp4cut::read(clip).ok()?;
    let t = m.tracks.iter().find(|t| t.video)?;
    let us = |v: f64| (v * 1e6).round() as i64;
    let (zero, from, to) = (m.zero(), t.start()?, t.end()?);
    let s = t.samples.first()?;
    let n = (s.len as u64).min(4096);
    let mut f = std::fs::File::open(clip).ok()?;
    f.seek(SeekFrom::Start(s.at + s.len as u64 - n)).ok()?;
    let mut b = vec![0u8; n as usize];
    f.read_exact(&mut b).ok()?;
    Some((us(from - zero), us(to - from), tail(&b)))
}

/// (first picture, length) in us from framecrc's list
fn times(t: &str) -> Option<(i64, i64)> {
    let tb = t.lines().find_map(|l| l.strip_prefix("#tb 0:")).and_then(|v| v.trim().split_once('/').and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)))?;
    let row = |l: &str| { let v: Vec<i64> = l.split(',').skip(2).take(2).filter_map(|x| x.trim().parse().ok()).collect(); (v.len() == 2).then(|| (v[0], v[1])) };
    let rows: Vec<(i64, i64)> = t.lines().filter(|l| !l.starts_with('#')).filter_map(row).collect();
    let us = |v: i64| (v as f64 * tb * 1e6).round() as i64;
    let first = rows.iter().map(|r| r.0).min()?;
    let end = rows.iter().map(|r| r.0 + r.1).max()?;
    Some((us(first), us(end - first)))
}

fn write_ivf(to: &Path, r: &Ring, chunks: &[Chunk], pkts: &[(i64, usize, usize, usize)]) -> std::io::Result<()> {
    use std::io::Write;
    let (w, h) = *lock(&r.size);
    let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(to)?);
    f.write_all(&crate::framepipe::header(&r.codec, w, h))?;
    let start = pkts[0].0;
    let mut open: Option<(usize, Arc<Vec<u8>>)> = None;
    for &(t, n, off, len) in pkts {
        if open.as_ref().map(|o| o.0) != Some(n) {
            open = Some((n, match &chunks[n].data { Data::Mem(m) => m.clone(), Data::File(p) => Arc::new(std::fs::read(&p.0)?) }));
        }
        let Some((_, d)) = &open else { continue };
        let part = d.get(off..off + len).ok_or(std::io::ErrorKind::UnexpectedEof)?;
        f.write_all(&crate::framepipe::frame_head(len, t - start))?;
        f.write_all(part)?;
    }
    f.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &[u8] = &[0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 1, 0x65, 9, 9, 9];
    const P: &[u8] = &[0, 0, 0, 1, 0x41, 7, 7];

    #[test]
    fn a_ticked_monitor_that_is_not_in_the_clip_is_named() {
        let w = |id: &str, n: u32| (id.to_string(), format!("Monitor {n}"));
        let wanted = [w("AOC#1", 2), w("ACR#2", 3)];
        assert!(missed(&wanted, &["AOC#1".into(), "ACR#2".into()]).is_empty(), "all there");
        assert_eq!(missed(&wanted, &["ACR#2".into()]), ["Monitor 2"]);
        assert_eq!(missed(&wanted, &[]), ["Monitor 2", "Monitor 3"], "none went in, or the joining failed");
        assert!(missed(&[], &[]).is_empty(), "only the main monitor is ticked");
    }

    #[test]
    fn extramon_key_frames_are_told_apart() {
        assert!(is_key("h264", KEY) && !is_key("h264", P));
        assert!(is_key("hevc", &[0, 0, 1, 0x40, 1, 0, 0, 1, 0x26, 1]) && !is_key("hevc", &[0, 0, 1, 0x02, 1]));
        assert!(is_key("av1", &[0x12, 0, 0x0a, 1]) && !is_key("av1", &[0x12, 0, 0x32, 1]));
        assert_eq!(heads("h264", KEY), &KEY[..12]);
        assert_eq!(tail(&[1, 2, 0, 0]), [1, 2]);
    }

    fn mon() -> Mon { Mon { id: "T#1".into(), number: 2, w: 10, h: 10, ..Default::default() } }

    #[test]
    fn bounded_even_when_a_writer_stalls() {
        let mut s = Store::default();
        s.open.push((1, 5));
        s.buf.resize(5, 0);
        close(&mut s);
        assert!(room(&mut s, 6, 10));
        assert!(s.dropped && s.chunks.is_empty() && s.ram == 0);
        assert!(!room(&mut s, 11, 10));
    }

    #[test]
    fn privacy_discards_closed_and_open_chunks_and_ignores_late_packets() {
        let r = Ring::new(mon(), "h264", key_of(&crate::gpucap::Opts::default()));
        r.push(1, KEY);
        r.push(2, KEY);
        assert_eq!(r.all().len(), 2);
        clear_ring(&r);
        r.push(3, KEY);
        assert!(r.all().is_empty());
    }

    #[test]
    fn extramon_old_pieces_go_and_every_piece_can_start_a_clip() {
        let r = Ring::new(mon(), "h264", key_of(&crate::gpucap::Opts::default()));
        r.push(5, P);
        assert!(r.all().is_empty(), "nothing before the first key frame");
        for i in 0..6i64 {
            r.push(i * 1000, if i == 0 { KEY } else { &KEY[12..] }); // only the first one has its settings in front
            r.push(i * 1000 + 500, P);
        }
        let a = r.all();
        assert_eq!(a.len(), 6);
        assert_eq!(a[3].pkts[0].1, KEY.len());
        let dir = std::env::temp_dir().join(format!("echo-extramon-{}", std::process::id()));
        r.tidy(1600, Some(&dir));
        let a = r.all();
        assert_eq!((a.len(), a[0].first()), (4, 2000));
        let Data::File(p) = &a[0].data else { panic!("not on the drive") };
        let path = p.0.clone();
        assert_eq!(std::fs::read(&path).unwrap(), [KEY, P].concat());
        r.tidy(i64::MAX, Some(&dir));
        assert!(path.exists(), "a save still needs it");
        drop(a);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extramon_the_clip_starts_at_the_same_moment() {
        let chunk = |t: i64| Chunk { pkts: (0..4).map(|i| (t + i * 500_000, 1)).collect(), bytes: 4, data: Data::Mem(Arc::new(vec![0; 4])) };
        let chunks: Vec<Chunk> = (0..10).map(|i| chunk(1_000_000_000 + i * 2_000_000 + 16_000)).collect();
        let k = |i: i64, run| (1_000_000_000 + i * 2_000_000, vec![i as u8 + 1; 48], run);
        let keys: VecDeque<_> = (0..10).map(|i| k(i, 1)).collect();
        // the guess is half a second off
        let (map, exact) = when(&[4u8; 48], 1_006_500_000, 6_000_000, &keys, &[]);
        assert!(exact && map == vec![(0, 1_006_000_000)]);
        let v = cut(&chunks, &map, 6_000_000);
        assert_eq!((v[0].0, v[0].1, v.len()), (16_000, 3, 12));
        assert!(v.last().unwrap().0 < 6_000_000);
        // not found: by the clock
        assert_eq!(when(&[99; 48], 5, 6, &keys, &[]), (vec![(0, 5)], false));
        let three = VecDeque::from([k(0, 1), k(4, 2), k(8, 3)]);
        let (map, _) = when(&[1; 48], 1_010_000_000, 10_000_000, &three, &[1_002_000_000, 1_012_000_000]);
        assert_eq!(map, [(0, 1_000_000_000), (2_000_000, 1_008_000_000), (6_000_000, 1_016_000_000)]);
        // a restart: 4 s were not recorded, the clip jumps over them
        let mut keys: VecDeque<_> = (0..4).map(|i| k(i, 1)).collect();
        keys.extend((6..10).map(|i| k(i, 2)));
        let (map, _) = when(&[2u8; 48], 1_020_000_000 - 12_000_000, 12_000_000, &keys, &[]);
        assert_eq!(map, vec![(0, 1_002_000_000), (4_000_000, 1_012_000_000)]);
        let v = cut(&chunks, &map, 12_000_000);
        assert!(v.windows(2).all(|w| w[1].0 > w[0].0 && w[1].0 - w[0].0 <= 600_000), "{v:?}");
    }

    #[test]
    fn extramon_a_monitor_can_have_its_own_quality() {
        let main = crate::gpucap::Opts { fps: 60, gop: 120, bitrate_mbps: 33, target_h: 1440, smart_bitrate: true, smart_quality: 72, ..Default::default() };
        let q = |resolution: &str, fps, mbps| MonQuality { resolution: resolution.into(), fps, mbps };
        let is = |o: crate::gpucap::Opts| (o.target_h, o.fps, o.gop, o.bitrate_mbps);
        assert_eq!(is(with(main.clone(), None)), (1440, 60, 120, 33));
        assert_eq!(is(with(main.clone(), Some(&q("", 0, 0)))), (1440, 60, 120, 33), "nothing picked: like the main one");
        assert_eq!(is(with(main.clone(), Some(&q("1080", 30, 12)))), (1080, 30, 60, 20));
        assert_eq!(is(with(main.clone(), Some(&q("native", 0, 0)))).0, 0);
        assert_eq!(is(with(crate::gpucap::Opts { smart_bitrate: false, ..main }, Some(&q("", 0, 12)))).3, 12);
        let s: crate::settings::Settings = serde_json::from_str(r#"{"monitor_quality":{"AOC2741#UID4355":{"fps":30}}}"#).unwrap();
        assert_eq!(s.monitor_quality["AOC2741#UID4355"], q("", 30, 0));
    }

    #[test]
    fn monitor_name_includes_the_current_coordinates() {
        let mut moved = mon();
        moved.x = -100;
        moved.y = 25;
        assert!(track_name(&moved, &moved.title()).ends_with("|-100,25,10,10"));
    }

    #[test]
    fn extramon_reads_the_clips_times() {
        assert_eq!(times("#software: x\n#tb 0: 1/90000\n0, 1800, 1800, 1500, 9, 0x1\n0, 3300, 3300, 1500, 9, 0x2\n"), Some((20_000, 33_333)));
        assert_eq!(times(""), None);
    }
}
