//! The monitor map next to the video (27 Dec 2026): a clip of several monitors has a picture for each (extramon.rs), named after its
//! monitor with its place on the desktop. Here you pick the one to see, or several at once, laid out like in Windows' display settings.
//! Saving keeps what was picked. Also the one place that tells mpv which picture and which sounds to play: both go through `lavfi-complex`, the sounds' volumes through `af`.
use crate::pl_cam::{self, Here, Look, Put};
use crate::pl_tracks::Sound;
use crate::{AppWindow, MonBox, Mons, Play, Player};
use echo_core::recorder::mp4box::{TrackBytes, VideoTrack};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::path::{Path, PathBuf};
use std::{cell::{Cell, RefCell}, rc::Rc};

/// the widest and highest picture NVENC makes as H.264
const MOST: f64 = 4096.0;

/// one monitor of a clip
#[derive(Clone, Debug, PartialEq)]
pub struct Mon {
    /// "Monitor 1", or "Game" for a clip of the game's window
    pub name: String,
    pub model: String,
    /// its place on the desktop
    pub at: (i32, i32, u32, u32),
    /// its picture in the clip
    pub w: u32,
    pub h: u32,
    /// from when to when it has a picture: 0 to forever, unless it was switched on or off while recording (30 Dec 2026)
    pub from: f64,
    pub to: f64,
}
impl Mon {
    fn has(&self, t: f64) -> bool {
        t >= self.from - 0.05 && t < self.to
    }
    /// it has a picture all through [a, b]
    fn covers(&self, a: f64, b: f64) -> bool {
        self.from <= a + 0.02 && self.to >= b - 0.02
    }
}

/// The fast MP4 reader can return a valid-looking prefix. For a destructive save or a
/// clipboard export require ffprobe to independently enumerate every video stream.
pub fn inspect(ff: &Path, clip: &Path) -> Result<Vec<VideoTrack>, String> {
    // (our own reader goes through the whole index too, every picture of every track, and says Err when anything in it isn't as it should be)
    if let Some(v) = echo_core::recorder::mp4cut::read(clip).ok().and_then(|m| listed(&m)) { return Ok(v); }
    let out = crate::edrender::hidden_cmd(&crate::edrender::ffprobe(ff))
        .args(["-v", "error", "-select_streams", "v", "-show_entries", "stream=width,height,start_time,duration:stream_tags=handler_name:format=start_time,duration", "-of", "json"])
        .arg(clip).output().map_err(|e| format!("Couldn't inspect the video tracks: {e}"))?;
    if out.status.success() && out.stderr.is_empty() {
        if let Some(v) = checked_tracks(&out.stdout) { return Ok(v); }
    }
    Err("Couldn't verify all the video tracks".into())
}

fn listed(m: &echo_core::recorder::mp4cut::Movie) -> Option<Vec<VideoTrack>> {
    let (zero, end) = (m.zero(), m.zero() + m.length());
    let v: Option<Vec<VideoTrack>> = m.tracks.iter().filter(|t| t.video).map(|t| {
        let (w, h) = t.size().filter(|_| !t.turned)?;
        let (from, to) = (t.start()? - zero, t.end()?);
        Some(VideoTrack { name: t.name.clone(), w, h, from: if from < 0.35 { 0.0 } else { from }, to: if to < end - 0.35 { to - zero } else { f64::INFINITY } })
    }).collect();
    v.filter(|v| !v.is_empty())
}

fn checked_tracks(bytes: &[u8]) -> Option<Vec<VideoTrack>> {
    let data: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let streams = data["streams"].as_array()?;
    if streams.is_empty() { return None; }
    let secs = |v: &serde_json::Value| v.as_str().and_then(|s| s.parse::<f64>().ok()).filter(|t| t.is_finite());
    let zero = secs(&data["format"]["start_time"]).unwrap_or(0.0);
    let end = secs(&data["format"]["duration"]);
    streams.iter().map(|s| {
        let w = u32::try_from(s["width"].as_u64()?).ok()?;
        let h = u32::try_from(s["height"].as_u64()?).ok()?;
        // a clip's pictures never start or end quite together: less than this is no gap
        let from = (secs(&s["start_time"]).unwrap_or(zero) - zero).max(0.0);
        let to = secs(&s["duration"]).map(|d| from + d).filter(|t| end.is_some_and(|e| *t < e - 0.35)).unwrap_or(f64::INFINITY);
        (w > 0 && h > 0).then(|| VideoTrack {
            name: s["tags"]["handler_name"].as_str().unwrap_or_default().into(), w, h, from: if from < 0.35 { 0.0 } else { from }, to
        })
    }).collect()
}

#[test]
fn partial_track_lists_are_never_single_video() {
    assert!(checked_tracks(br#"{"streams":[{"width":4,"height":2},{}]}"#).is_none());
    assert!(checked_tracks(br#"{"streams":[]}"#).is_none());
    assert_eq!(checked_tracks(br#"{"streams":[{"width":4,"height":2}]}"#).unwrap().len(), 1);
}

/// The monitors of a clip from the names of its pictures. Empty for a clip with one picture; one without a place (made by something else)
/// stands to the right of the others. Your camera (pl_cam.rs) isn't one; a clip with one names its only monitor too.
pub fn read(tracks: &[VideoTrack]) -> Vec<Mon> {
    let (tracks, cam) = pl_cam::split(tracks);
    if tracks.len() < 2 && cam.is_none() {
        return vec![];
    }
    let mut out: Vec<Mon> = vec![];
    for (i, t) in tracks.iter().enumerate() {
        let part: Vec<&str> = t.name.split('|').collect();
        let at = part.get(2).and_then(|p| {
            let n: Vec<i64> = p.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (n.len() == 4 && n[2] > 0 && n[3] > 0).then(|| (n[0] as i32, n[1] as i32, n[2] as u32, n[3] as u32))
        });
        let right = out.iter().map(|m| m.at.0 + m.at.2 as i32).max().unwrap_or(0);
        out.push(Mon {
            name: if at.is_some() { part[0].to_string() } else { format!("Monitor {}", i + 1) },
            model: at.and(part.get(1)).map(|s| s.to_string()).unwrap_or_default(),
            at: at.unwrap_or((right, 0, t.w.max(2), t.h.max(2))),
            w: t.w.max(2),
            h: t.h.max(2),
            from: t.from,
            to: t.to,
        });
    }
    out
}

/// the desktop with the empty strips between the picked monitors taken out: 1 and 3 stand next to each other when 2 isn't picked
fn closed(spans: &[(i32, i32)]) -> Vec<i32> {
    let mut by: Vec<(i32, i32)> = spans.to_vec();
    by.sort();
    let (mut end, mut gone, mut gaps) = (by.first().map_or(0, |s| s.0), by.first().map_or(0, |s| s.0), vec![]);
    for (a, b) in by {
        if a > end {
            gone += a - end;
        }
        gaps.push((a, gone));
        end = end.max(b);
    }
    spans.iter().map(|s| s.0 - gaps.iter().rev().find(|g| g.0 <= s.0).map_or(0, |g| g.1)).collect()
}

/// the picked monitors as one picture: (monitor, x, y, w, h) of each, in pixels
pub fn tiles(mons: &[Mon], on: &[usize]) -> Vec<(usize, u32, u32, u32, u32)> {
    let on: Vec<usize> = on.iter().copied().filter(|i| *i < mons.len()).collect();
    let xs = closed(&on.iter().map(|i| (mons[*i].at.0, mons[*i].at.0 + mons[*i].at.2 as i32)).collect::<Vec<_>>());
    let ys = closed(&on.iter().map(|i| (mons[*i].at.1, mons[*i].at.1 + mons[*i].at.3 as i32)).collect::<Vec<_>>());
    // as sharp as the sharpest of them, unless that gets too big
    let k = on.iter().map(|i| mons[*i].w as f64 / mons[*i].at.2 as f64).fold(0.0, f64::max);
    let wide = on.iter().zip(&xs).map(|(i, x)| *x as f64 + mons[*i].at.2 as f64).fold(1.0, f64::max);
    let high = on.iter().zip(&ys).map(|(i, y)| *y as f64 + mons[*i].at.3 as f64).fold(1.0, f64::max);
    let k = k.min(MOST / wide).min(MOST / high);
    let even = |v: f64| (v.max(0.0) as u32) & !1;
    on.iter().enumerate().map(|(n, i)| {
        let (x, y) = (even(xs[n] as f64 * k + 0.5), even(ys[n] as f64 * k + 0.5));
        (*i, x, y, even(mons[*i].at.2 as f64 * k + 0.5).max(2), even(mons[*i].at.3 as f64 * k + 0.5).max(2))
    }).collect()
}

/// The filter that puts the picked monitors into one picture, `[vo]`. `input` names a monitor's picture: `[vid2]` for mpv, `[0:v:1]` for ffmpeg.
/// "" for one monitor: that needs no filter.
pub fn graph(mons: &[Mon], on: &[usize], input: impl Fn(usize) -> String) -> String {
    let t = tiles(mons, on);
    if t.len() < 2 {
        return String::new();
    }
    let mut g: Vec<String> = t.iter().map(|(i, _, _, w, h)| format!("{}scale={w}:{h},setsar=1[mon{i}]", input(*i))).collect();
    let (names, at): (String, Vec<String>) = (t.iter().map(|q| format!("[mon{}]", q.0)).collect(), t.iter().map(|q| format!("{}_{}", q.1, q.2)).collect());
    g.push(format!("{names}xstack=inputs={}:layout={}:fill=black[vo]", t.len(), at.join("|")));
    g.join(";")
}

/// The same picture for mpv while only the `live` ones of `on` have one: the others' places are black. The ones without a picture mustn't
/// be in it at all: mpv would read the whole file for the first one, and jump to where it starts.
fn graph_live(mons: &[Mon], on: &[usize], live: &[usize]) -> String {
    let t = tiles(mons, on);
    let (w, h) = (t.iter().map(|q| q.1 + q.3).max().unwrap_or(2), t.iter().map(|q| q.2 + q.4).max().unwrap_or(2));
    let l: Vec<_> = t.iter().filter(|q| live.contains(&q.0)).collect();
    let mut g = vec![];
    for (n, (i, x, y, tw, th)) in l.iter().enumerate() {
        let out = if n + 1 == l.len() { "vo".to_string() } else { format!("c{n}") };
        if n == 0 {
            g.push(format!("[vid{}]scale={tw}:{th},setsar=1,pad={w}:{h}:{x}:{y}:black[{out}]", i + 1));
        } else {
            g.push(format!("[vid{}]scale={tw}:{th},setsar=1[mon{i}]", i + 1));
            g.push(format!("[c{}][mon{i}]overlay={x}:{y}[{out}]", n - 1));
        }
    }
    g.join(";")
}

/// what mpv shows of the picked monitors at `t`: the graph, the track without one (0 = no picture, only the sound)
fn shown(mons: &[Mon], on: &[usize], t: f64) -> (String, usize) {
    let live: Vec<usize> = on.iter().copied().filter(|i| mons.get(*i).is_some_and(|m| m.has(t))).collect();
    if live.len() == on.len() {
        return (graph(mons, on, |i| format!("[vid{}]", i + 1)), on.first().map_or(1, |i| i + 1));
    }
    if live.is_empty() {
        return (String::new(), 0);
    }
    (graph_live(mons, on, &live), live[0] + 1)
}

/// What saving keeps of a clip with several monitors
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub mons: Vec<Mon>,
    pub on: Vec<usize>,
    /// your camera, made part of the picture
    pub cam: Option<Put>,
    /// the clip has a camera that is hidden: it doesn't come along
    pub hid: bool,
    /// the keys it noted, made part of the picture (pl_keys.rs)
    pub keys: Option<crate::pl_keys::Burn>,
}
impl Pick {
    /// it was picked from a clip with these pictures
    pub fn fits(&self, tracks: &[VideoTrack]) -> bool {
        self.mons == read(tracks) && self.cam.as_ref().is_none_or(|c| pl_cam::split(tracks).1.as_ref() == Some(&c.cam))
    }
    /// the one monitor that stays, None = several in one picture
    pub fn one(&self) -> Option<usize> {
        (self.on.len() == 1).then(|| self.on[0])
    }
    /// the one monitor that stays can be copied as it is: it has a picture all through [a, b]
    pub fn copies(&self, a: f64, b: f64) -> bool {
        !self.films(a, b) && self.one().is_some_and(|i| self.mons.get(i).is_none_or(|m| m.covers(a, b)))
    }
    /// your camera or your keys show in that part
    fn films(&self, a: f64, b: f64) -> bool {
        self.cam.as_ref().is_some_and(|c| c.in_part(a, b)) || self.keys.as_ref().is_some_and(|k| k.in_part(a, b))
    }
    fn names(&self, on: bool) -> String {
        list(&(0..self.mons.len()).filter(|i| self.on.contains(i) == on).map(|i| self.mons[i].name.clone()).collect::<Vec<_>>())
    }
    /// what the question before Save says about it
    pub fn say(&self) -> String {
        let (keep, drop) = (self.names(true), self.names(false));
        let mut s = if self.one().is_some() { format!("Only {keep} stays in the clip.") } else { format!("{keep} stay in the clip, together in one picture.") };
        if !drop.is_empty() {
            s += &format!(" {drop} {} deleted for good.", if self.mons.len() - self.on.len() == 1 { "is" } else { "are" });
        }
        if self.cam.is_some() {
            s += " Your camera becomes part of the picture, where it is now.";
        } else if self.hid {
            s += " Your hidden camera is deleted for good.";
        }
        s
    }
    /// ffmpeg: the graph for [a, b] of the clip (`-ss a` before it); the picture comes out as `[vo]`. A monitor is black where it wasn't
    /// recorded, as the player shows it
    pub fn ff_graph(&self, a: f64, b: f64) -> String {
        let input = |i: usize| {
            let Some(m) = self.mons.get(i) else { return format!("[0:v:{i}]") };
            let (late, early) = ((m.from.min(b) - a).max(0.0), (b - m.to.max(a)).max(0.0));
            if late < 0.02 && early < 0.02 {
                return format!("[0:v:{i}]");
            }
            format!("[0:v:{i}]setpts=PTS-STARTPTS,tpad=start_duration={late:.3}:stop_duration={early:.3}:color=black,")
        };
        let g = match self.one() {
            Some(i) => format!("{}null[vo]", input(i)),
            None => graph(&self.mons, &self.on, input),
        };
        let g = match &self.cam {
            Some(c) if c.in_part(a, b) => c.burn(&g, a),
            _ => g,
        };
        match &self.keys {
            Some(k) if k.in_part(a, b) => k.burn(&g, a, b),
            _ => g,
        }
    }
}
fn list(n: &[String]) -> String {
    match n {
        [] => String::new(),
        [a] => a.clone(),
        [a @ .., b] => format!("{} and {b}", a.join(", ")),
    }
}

/// `src` with only the picked monitors, into `out`: one is copied as it is, several are made into one picture (of the `part` that stays,
/// the rest needs no work). Every sound stays. `tick` gets 0..1.
#[cfg(test)]
pub fn save(ff: &Path, src: &Path, pick: &Pick, part: (f64, f64), dur: f64, out: &Path, tick: &dyn Fn(f64)) -> Result<(), String> {
    save_as(ff, src, pick, part, dur, out, pick.copies(part.0, part.1), tick)
}
/// `copy`: the one monitor as it is (what is cut off later may be a part without its picture)
#[allow(clippy::too_many_arguments)]
pub fn save_as(ff: &Path, src: &Path, pick: &Pick, part: (f64, f64), dur: f64, out: &Path, copy: bool, tick: &dyn Fn(f64)) -> Result<(), String> {
    let (a, b) = part;
    let tick = |t: f64| tick((t / (b - a).max(0.1)).min(1.0));
    if let Some(d) = out.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let mp4 = out.extension().is_some_and(|e| ["mp4", "mov", "m4v"].iter().any(|k| e.eq_ignore_ascii_case(k)));
    let cut = a > 0.001 || b < dur - 0.001;
    let (from, len) = (format!("{a:.3}"), format!("{:.3}", b - a));
    let mut end = vec!["-map", "0:a?", "-map_metadata", "0"];
    // a copied sound would start up to a packet beside the picture made anew
    end.extend(if cut { vec!["-c:a", "aac", "-b:a", "192k", "-t", len.as_str()] } else { vec!["-c:a", "copy"] });
    let pre: Vec<&str> = if cut { vec!["-ss", from.as_str()] } else { vec![] };
    if mp4 {
        end.extend(["-movflags", "+faststart"]);
    }
    let made = if let Some(i) = pick.one().filter(|_| copy) {
        let pic = format!("0:v:{i}");
        let mut tail = vec!["-map", pic.as_str(), "-c:v", "copy", "-disposition:v:0", "default"];
        tail.extend(end);
        crate::pl_actions::run_ff_prog(ff, &pre, src, &tail, out, &tick)
    } else {
        let g = pick.ff_graph(a, b);
        let mut last = Err("no video encoder".to_string());
        let pics = pics_whole(&echo_core::recorder::mp4box::track_bytes(src), &pick.mons, &pick.on, dur);
        let bytes = if pics > 0 { pics } else { std::fs::metadata(src).map_or(0, |m| m.len()) };
        for enc in crate::pl_actions::venc_at(bytes, dur) {
            let mut tail: Vec<&str> = vec!["-filter_complex", &g, "-map", "[vo]"];
            tail.extend(enc.iter().map(String::as_str));
            tail.extend(end.iter().copied());
            last = crate::pl_actions::run_ff_prog(ff, &pre, src, &tail, out, &tick);
            if last.is_ok() || echo_core::recorder::stopcopy::now() {
                break;
            }
        }
        last
    };
    made.inspect_err(|_| {
        let _ = std::fs::remove_file(out);
    })
}

/// what the picked pictures take together
fn pics_of(b: &TrackBytes, on: &[usize]) -> u64 {
    on.iter().filter_map(|i| b.video.get(*i)).sum()
}

/// the same if each had a picture all through the clip: how good a picture made anew has to be
fn pics_whole(b: &TrackBytes, mons: &[Mon], on: &[usize], dur: f64) -> u64 {
    on.iter().filter_map(|i| {
        let (n, m) = (*b.video.get(*i)? as f64, mons.get(*i)?);
        Some((n * (dur / (m.to.min(dur) - m.from).max(0.5)).max(1.0)) as u64)
    }).sum()
}

/// What a copy of the picked monitors takes, and whether that's only the most it can be: one is copied as it is,
/// several are made into one picture, and a calm one takes less (a desktop: 20 MB of 40, 28 Dec 2026)
fn copy_size(b: &TrackBytes, on: &[usize], dur: f64) -> Option<(u64, bool)> {
    let pics = pics_of(b, on);
    if pics == 0 {
        return None;
    }
    if on.len() == 1 {
        return Some((pics + b.sound, false));
    }
    (dur > 0.0).then(|| ((crate::pl_actions::kbps_for(pics, dur) as f64 * 125.0 * dur) as u64 + b.sound, true))
}

/// the size of a clip's main monitor with its sounds, "" for one picture: what Copy takes from a card
pub fn main_size(clip: &Path) -> String {
    let b = echo_core::recorder::mp4box::track_bytes(clip);
    if b.video.len() < 2 { return String::new() }
    copy_size(&b, &[0], 0.0).map(|s| crate::library::fmt_size(s.0)).unwrap_or_default()
}

#[derive(Default)]
struct Open {
    clip: PathBuf,
    mons: Vec<Mon>,
    on: Vec<usize>,
    /// your camera, if the clip has one (pl_cam.rs)
    cam: Option<Here>,
    /// the editor has the clip: it works with the game's picture
    alone: bool,
    /// Save copy makes it part of the picture this time
    bake: bool,
    /// something was picked: an untouched clip keeps all its monitors
    touched: bool,
    /// which opening it is: an older one's answer is dropped
    turn: u64,
    /// what its pictures and sounds take, and how long it is: the size in the Copy ▾ menu
    bytes: TrackBytes,
    dur: f64,
}
/// what mpv was told last
#[derive(Default, PartialEq)]
struct Told {
    graph: String,
    /// where your camera stands in it (pl_cam::laid)
    vf: String,
    vid: usize,
    sound: Sound,
}
impl Told {
    fn nothing() -> Told {
        Told { graph: String::new(), vf: String::new(), vid: 1, sound: Sound::default() }
    }
}
thread_local! {
    static OPEN: RefCell<Open> = RefCell::new(Open::default());
    static TOLD: RefCell<Told> = RefCell::new(Told::nothing());
    /// A picked monitor wasn't recorded all through the clip (30 Dec 2026: every click on the strip jumped to where it starts). mpv then only
    /// gets the ones that have a picture where it is, and this looks after each jump, the loop and the moment one of them starts or ends.
    static GAPS: Cell<bool> = const { Cell::new(false) };
    /// where mpv was sent last, and when: until it says it is there, what it says is the place before
    static SENT: Cell<Option<(f64, std::time::Instant)>> = const { Cell::new(None) };
    /// the time the picture was picked for, the decoder mpv was told, and: tell() is at work, its own jumps aren't looked at
    static AT: Cell<f64> = const { Cell::new(0.0) };
    static HW: RefCell<String> = const { RefCell::new(String::new()) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// your camera was shown cut out last
    static CUT: Cell<bool> = const { Cell::new(false) };
    /// whose pictures the seek strip shows
    static STRIP: Cell<usize> = const { Cell::new(0) };
    /// a loop goes round without a word from here, so the volumes are written down for it when the slider has stopped
    static KEEP: slint::Timer = slint::Timer::default();
    static PLAYER: RefCell<Option<Rc<RefCell<Player>>>> = const { RefCell::new(None) };
}

/// what Save copy and Save keep of `clip`; None = nothing was picked, all of it stays
pub fn wanted(clip: &Path) -> Option<Pick> {
    OPEN.with(|o| {
        let o = o.borrow();
        (o.clip == clip && (o.bake || (o.touched && o.mons.len() > 1)) && !o.on.is_empty()).then(|| o.pick())
    })
}

/// what the player shows of `clip`, for a copy, a picture or a GIF of it
pub fn seen(clip: &Path) -> Option<Pick> {
    OPEN.with(|o| {
        let o = o.borrow();
        let p = (o.clip == clip && !o.on.is_empty()).then(|| o.pick())?;
        (o.touched || p.cam.is_some()).then_some(p)
    })
}

// ---------- your camera, kept here with the monitors (pl_cam.rs does the rest) ----------
impl Open {
    fn pick(&self) -> Pick {
        Pick { mons: self.mons.clone(), on: self.on.clone(), cam: self.cam.as_ref().filter(|c| c.look.on).map(|c| Put { cam: c.cam.clone(), look: c.look.clone(), pic: pl_cam::size_of(&self.mons, &self.on) }), hid: self.cam.as_ref().is_some_and(|c| !c.look.on), keys: None }
    }
    /// the camera mpv lays over the picture at `t`
    fn cam_at(&self, t: f64) -> Option<&Here> {
        self.cam.as_ref().filter(|c| !self.alone && c.look.on && c.cam.has(t))
    }
}
pub fn cam_here() -> Option<Here> {
    OPEN.with(|o| Some(o.borrow()).filter(|o| !o.alone).and_then(|o| o.cam.clone()))
}
/// it is on the screen now: how it looks, and the size of the picture it is in
pub fn cam_seen() -> Option<(Here, (u32, u32))> {
    if TOLD.with(|t| t.borrow().vf.is_empty()) { return None }
    OPEN.with(|o| {
        let o = o.borrow();
        Some((o.cam_at(AT.with(|t| t.get()))?.clone(), pl_cam::size_of(&o.mons, &o.on)))
    })
}
/// how many monitors the open clip has
pub fn monitors() -> usize {
    OPEN.with(|o| o.borrow().mons.len())
}
pub fn cam_pic() -> (u32, u32) {
    OPEN.with(|o| { let o = o.borrow(); pl_cam::size_of(&o.mons, &o.on) })
}
/// the monitors without it at `t`, for ffmpeg: a graph that ends in `[vo]`, and its size. None while one of them has no picture.
pub fn cam_ground(t: f64) -> Option<(String, (u32, u32))> {
    OPEN.with(|o| {
        let o = o.borrow();
        if o.on.is_empty() || o.on.iter().any(|i| !o.mons.get(*i).is_some_and(|m| m.covers(t, t))) { return None }
        let g = graph(&o.mons, &o.on, |i| format!("[0:v:{i}]"));
        Some((if g.is_empty() { format!("[0:v:{}]null[vo]", o.on[0]) } else { g }, pl_cam::size_of(&o.mons, &o.on)))
    })
}
pub fn cam_look(l: Look) {
    OPEN.with(|o| if let Some(c) = &mut o.borrow_mut().cam { c.look = l });
}
/// Your camera was moved or changed: while mpv already lays it over the picture it only gets the new place, without a question to it (the
/// answer comes after the next picture). False: it shows that already.
pub fn cam_send() -> bool {
    let vf = OPEN.with(|o| {
        let o = o.borrow();
        let c = o.cam_at(AT.with(|t| t.get()))?;
        let size = pl_cam::size_of(&o.mons, &o.on);
        Some((c.look.cut, pl_cam::laid(&c.look, &c.cam, size)))
    });
    let (Some((cut, vf)), false) = (vf, TOLD.with(|t| t.borrow().vf.is_empty())) else { play(); return true };
    // the cut-out is a picture more in mpv's graph
    if cut != CUT.with(|c| c.replace(cut)) { play(); return true }
    TOLD.with(|t| {
        let mut t = t.borrow_mut();
        if t.vf != vf {
            with_mpv(|m| m.command_async(&["vf", "set", &crate::mpv::with_base_vf(&vf, true)]));
            t.vf = vf;
            return true;
        }
        false
    })
}
/// mpv shows the video without your camera: you hold it, and it goes along over the video (pl_camlift.rs). `cam_send` puts it back.
pub fn cam_off() {
    let vf = pl_cam::bare(cam_pic());
    TOLD.with(|t| {
        let mut t = t.borrow_mut();
        if t.vf.is_empty() || t.vf == vf { return }
        with_mpv(|m| m.command_async(&["vf", "set", &crate::mpv::with_base_vf(&vf, true)]));
        t.vf = vf;
    })
}
pub fn open_clip() -> PathBuf {
    OPEN.with(|o| o.borrow().clip.clone())
}
/// all the player shows of `clip`: its picked monitors and your camera. None for a clip with one picture
pub fn whole(clip: &Path) -> Option<Pick> {
    OPEN.with(|o| { let o = o.borrow(); (o.clip == clip && !o.on.is_empty()).then(|| o.pick()) })
}
pub fn bake(on: bool) {
    OPEN.with(|o| o.borrow_mut().bake = on);
}

/// The picture and the sounds for `clip` to mpv, both only when they aren't what it plays already. `at_once`: it plays the clip now;
/// else a file is loaded next
pub fn tell(m: &crate::mpv::Mpv, hwdec: &str, clip: &Path, sound: &Sound, at_once: bool) {
    let at = if at_once { m.get("time-pos") } else { None };
    if let Some(t) = at.as_deref().and_then(|t| t.parse().ok()) {
        AT.with(|x| x.set(t));
    }
    tell_at(m, hwdec, clip, sound, at);
}

/// `at`: where mpv plays now, to go on from there (None = something else sends it somewhere next)
fn tell_at(m: &crate::mpv::Mpv, hwdec: &str, clip: &Path, sound: &Sound, at: Option<String>) {
    let ((pic, vid, vf), gaps) = OPEN.with(|o| {
        let o = o.borrow();
        if o.clip != clip || o.mons.is_empty() { return ((String::new(), 1, String::new()), false) }
        // (without a sound mpv has nothing to play where there's no picture)
        let gaps = (o.bytes.sound > 0 && o.on.iter().any(|i| !o.mons[*i].covers(0.0, o.dur)))
            || o.cam.as_ref().is_some_and(|c| !o.alone && c.look.on && (c.cam.from > 0.0 || c.cam.to < o.dur));
        let all = || (graph(&o.mons, &o.on, |i| format!("[vid{}]", i + 1)), o.on.first().map_or(1, |i| i + 1));
        let t = AT.with(|t| t.get());
        let (pic, vid) = if gaps { shown(&o.mons, &o.on, t) } else { all() };
        (with_cam(&o, pic, vid, t), gaps)
    });
    GAPS.with(|g| g.set(gaps));
    HW.with(|h| if *h.borrow() != hwdec { *h.borrow_mut() = hwdec.to_string() });
    m.hold_loop(gaps);
    BUSY.with(|b| b.set(true));
    tell_new(m, hwdec, (pic, vid, vf), sound, at);
    BUSY.with(|b| b.set(false));
    gap_note(m);
}

/// what mpv shows at `t`, with your camera: the graph, the track without one, and the filter that puts the camera in its place
fn with_cam(o: &Open, pic: String, vid: usize, t: f64) -> (String, usize, String) {
    let Some(c) = o.cam_at(t).filter(|_| vid > 0) else { return (pic, vid, String::new()) };
    let size = pl_cam::size_of(&o.mons, &o.on);
    let pic = if pic.is_empty() { format!("[vid{vid}]scale={}:{},setsar=1[vo]", size.0, size.1) } else { pic };
    (pl_cam::packed(&pic, &c.look, &c.cam, size), vid, pl_cam::laid(&c.look, &c.cam, size))
}

fn tell_new(m: &crate::mpv::Mpv, hwdec: &str, (pic, vid, vf): (String, usize, String), sound: &Sound, at: Option<String>) {
    let new = Told { graph: [sound.graph.as_str(), &pic].iter().filter(|g| !g.is_empty()).copied().collect::<Vec<_>>().join(";"), vf, vid, sound: sound.clone() };
    TOLD.with(|t| {
        let mut t = t.borrow_mut();
        if *t == new {
            return;
        }
        let lay = |vf: &str| m.command(&["vf", "set", &crate::mpv::with_base_vf(vf, true)]);
        // only your camera moved: mpv takes that as it plays
        if t.graph == new.graph && t.vid == new.vid && t.sound == new.sound {
            lay(&new.vf);
            *t = new;
            return;
        }
        // only volumes: mpv's filter takes them as it plays
        let steps = if t.graph == new.graph && t.vid == new.vid && t.vf == new.vf { new.sound.steps(&t.sound) } else { None };
        if let Some(steps) = steps {
            for (name, vol) in &steps {
                m.command(&["af-command", "snd", "volume", vol, name]);
            }
            m.af_later(new.sound.af());
            if m.loops() {
                KEEP.with(|k| k.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(300), || with_mpv(|m| m.af_now())));
            }
            *t = new;
            return;
        }
        m.af_now(); // what follows makes the filter anew
        let several = |g: &str| g.contains("[vo]");
        let turned = several(&t.graph) != several(&new.graph) && !crate::mpv::hwdec_copies(hwdec);
        // filters can't take pictures that stay on the graphics card
        let decode = |hw: &str| {
            m.set("hwdec", hw);
            let vf = crate::mpv::with_base_vf("", crate::mpv::hwdec_copies(hw));
            if !vf.is_empty() {
                m.command(&["vf", "set", &vf]);
            }
        };
        if turned && several(&new.graph) {
            decode("auto-copy-safe");
        }
        // (the picture without the camera under it mustn't go through the filter that looks for it there)
        if !t.vf.is_empty() && new.vf.is_empty() {
            lay("");
        }
        if t.graph != new.graph {
            m.set("lavfi-complex", &new.graph);
        }
        if t.vf != new.vf && !new.vf.is_empty() {
            lay(&new.vf);
        }
        // a graph takes the picture and the sound over and doesn't give them back when it goes
        if new.vid == 0 {
            m.set("vid", "no");
        } else if several(&t.graph) && !several(&new.graph) {
            m.take_back("vid", new.vid);
        } else if !several(&new.graph) {
            m.set("vid", &new.vid.to_string());
        }
        let (old_af, new_af) = (t.sound.af(), new.sound.af());
        if t.graph.contains("[ao]") && !new.graph.contains("[ao]") {
            // (the filter goes while nothing plays: it is made for the graph's channels)
            m.set("aid", "no");
            m.set("af", &new_af);
            m.set("aid", "1");
        } else if old_af != new_af {
            m.set("af", &new_af);
        }
        if turned && !several(&new.graph) {
            decode(hwdec);
        }
        // mpv goes on where it has read to: up to a second further on (28 Dec 2026)
        if let Some(at) = at {
            m.command(&["seek", &at, "absolute+exact"]);
        }
        *t = new;
    });
}

/// mpv is sent to `args` ("seek"): the picture for there first
pub fn before_seek(m: &crate::mpv::Mpv, args: &[&str]) {
    if !GAPS.with(|g| g.get()) || BUSY.with(|b| b.get()) {
        return;
    }
    let (Some(to), how) = (args.get(1).and_then(|t| t.parse::<f64>().ok()), args.get(2).copied().unwrap_or("relative")) else { return };
    let t = if how.contains("percent") {
        return;
    } else if how.starts_with("absolute") {
        to
    } else {
        m.val_f64("time-pos").unwrap_or(AT.with(|t| t.get())) + to
    };
    SENT.with(|s| s.set(Some((t.max(0.0), std::time::Instant::now()))));
    region(m, t.max(0.0), None);
}

/// the picture for `t`, if it's another one than before
fn region(m: &crate::mpv::Mpv, t: f64, at: Option<String>) {
    let was = AT.with(|x| x.replace(t));
    let (clip, same) = OPEN.with(|o| {
        let o = o.borrow();
        (o.clip.clone(), o.on.iter().filter_map(|i| o.mons.get(*i)).all(|x| x.has(t) == x.has(was)) && o.cam.as_ref().is_none_or(|c| c.cam.has(t) == c.cam.has(was)))
    });
    if same {
        return;
    }
    let sound = TOLD.with(|x| x.borrow().sound.clone());
    let hw = HW.with(|h| h.borrow().clone());
    // as it plays from one picture into another
    if at.is_some() && TOLD.with(|x| x.borrow().vid > 0) {
        let size = OPEN.with(|o| { let o = o.borrow(); o.on.iter().any(|i| o.mons.get(*i).is_some_and(|x| x.has(t))).then(|| pl_cam::size_of(&o.mons, &o.on)) });
        if let Some(size) = size { crate::pl_camlift::cover(m, size); }
    }
    tell_at(m, &hw, &clip, &sound, at);
}

/// test hooks (lib_cards::snap_hook): what plays, and a picture of it
fn test_state() -> Option<String> {
    let p = PLAYER.with(|p| p.borrow().clone())?;
    let p = p.try_borrow().ok()?;
    let m = p.mpv.as_ref()?;
    let v = |k: &str| m.val(k).unwrap_or_default();
    Some(format!("at {} pause {} speed {} vid {} mute {} graph {}", v("time-pos"), v("pause"), v("speed"), v("vid"), v("mute"), v("lavfi-complex").len()))
}
/// test hook "slowdrag": how often mpv drew its picture again for something over it (it counts up to 256), and how long it takes to answer
pub fn test_redraws() -> String {
    let mut s = String::new();
    with_mpv(|m| {
        let t = std::time::Instant::now();
        let v: serde_json::Value = serde_json::from_str(&m.get("vo-passes").unwrap_or_default()).unwrap_or_default();
        let n = |k: &str| v[k].as_array().map_or(0, |p| p.iter().map(|p| p["samples"].as_array().map_or(0, |s| s.len())).max().unwrap_or(0));
        s = format!("drawn again {} times, new pictures {}, answers in {:.1} ms", n("redraw"), n("fresh"), t.elapsed().as_secs_f64() * 1000.0);
    });
    s
}
/// test hook "watch": how bright what mpv shows is (0 to 255), and what it does
pub fn test_watch() -> String {
    let mut s = String::new();
    with_mpv(|m| {
        let light = m.screenshot("window", |w, h, stride, px| {
            let (mut sum, mut n) = (0u64, 0u64);
            for y in (0..h).step_by(8) { for x in (0..w).step_by(8) { sum += px[y * stride + x * 4 + 1] as u64; n += 1; } }
            sum / n.max(1)
        });
        let v = |k: &str| m.get(k).unwrap_or_default();
        s = format!("light {light:?} at {} pause {} ended {} seeks {} vid {} graph {} starts {}", v("time-pos"), v("pause"), v("eof-reached"), v("seeking"), v("vid"), v("lavfi-complex").len(), m.restarts());
    });
    s
}
/// test hook "endgrab": it plays from this many seconds before its end
pub fn test_near_end(secs: f64) {
    with_mpv(|m| {
        let t = m.get_f64("duration").unwrap_or(0.0) - secs;
        m.command(&["seek", &format!("{t:.3}"), "absolute+exact"]);
        m.set("pause", "no");
    });
}
pub fn test_shot(f: &Path) {
    if let Some(m) = PLAYER.with(|p| p.borrow().clone()).as_ref().and_then(|p| p.try_borrow().ok()).as_ref().and_then(|p| p.mpv.as_ref()) {
        m.command(&["screenshot-to-file", &f.to_string_lossy(), "window"]);
    }
}

/// mpv was sent to `to` this long ago: what it says now can be from there. After 2 s it counts anyway.
fn there(pos: f64, to: f64, since: f64) -> bool {
    since > 2.0 || (pos - to).abs() < 0.5 + 2.0 * since
}
#[test]
fn a_place_from_before_the_jump_doesnt_count() {
    assert!(!there(2.3, 18.8, 0.03) && !there(18.8, 2.3, 0.3));
    assert!(there(18.8, 18.8, 0.03) && there(19.2, 18.8, 0.4) && there(2.3, 18.8, 2.1));
}

/// Every 30 ms while a picked monitor has a gap: it starts or ends where the clip plays now, and the trim's loop goes round (mpv's own one
/// would jump to where the picture starts)
fn look(a: &AppWindow) {
    if !GAPS.with(|g| g.get()) || !a.get_player_open() || a.global::<crate::Ed>().get_open() || crate::pl_seek::any_busy() {
        return;
    }
    let Some(p) = PLAYER.with(|p| p.borrow().clone()) else { return };
    let Ok(p) = p.try_borrow() else { return };
    let Some(m) = p.mpv.as_ref().filter(|m| m.seek_shown() && !m.opening()) else { return };
    let Some(pos) = m.val_f64("time-pos") else { return };
    // (a click in the timeline past the camera's start went back to where it was: 31 Dec 2026)
    if let Some((to, at)) = SENT.with(|s| s.get()) {
        if !there(pos, to, at.elapsed().as_secs_f64()) { return }
        SENT.with(|s| s.set(None));
    }
    let ended = m.val("eof-reached").as_deref() == Some("yes");
    if let (Some(from), Some(to)) = m.loop_ab() {
        let playing = m.val("pause").as_deref() != Some("yes");
        if ended || (playing && pos >= to - 0.02) {
            m.seek_sent(false);
            m.command(&["seek", &format!("{from:.3}"), "absolute+exact"]);
            if ended {
                m.set("pause", "no");
            }
            return;
        }
    }
    if !ended {
        region(m, pos, Some(format!("{pos:.3}")));
    }
}

/// "Monitor 2 wasn't being recorded yet" over the black where the picked monitors have no picture. mpv writes it itself where nothing else
/// can draw over the video (Windows)
fn gap_note(m: &crate::mpv::Mpv) {
    let Some(a) = crate::UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade())) else { return };
    let g = a.global::<Mons>();
    let on = GAPS.with(|g| g.get()) && TOLD.with(|t| t.borrow().vid == 0);
    let (title, sub) = if on { OPEN.with(|o| { let o = o.borrow(); note(&o.mons, &o.on, AT.with(|t| t.get())) }) } else { Default::default() };
    if g.get_gap_title() == title.as_str() {
        return;
    }
    if m.own_window() {
        if on {
            // the black first: mpv leaves the last picture of the monitor before in its window
            let ev = format!("{{\\an7\\pos(0,0)\\bord0\\shad0\\1c&H000000&\\p1}}m -4000 -4000 l 6000 -4000 6000 5000 -4000 5000{{\\p0}}\n{{\\an5\\pos(640,342)\\bord0\\shad0\\b1\\fs34\\1c&HFFFFFF&}}{title}\n{{\\an5\\pos(640,384)\\bord0\\shad0\\fs24\\1c&HAAA1A1&}}{sub}");
            crate::edui::ov(m, &["osd-overlay", "61", "ass-events", &ev, "1280", "720", "0", "no", "no"]);
        } else {
            crate::edui::ov(m, &["osd-overlay", "61", "none", ""]);
        }
    }
    g.set_gap_title(title.into());
    g.set_gap_sub(sub.into());
}

fn note(mons: &[Mon], on: &[usize], t: f64) -> (String, String) {
    let picked: Vec<&Mon> = on.iter().filter_map(|i| mons.get(*i)).collect();
    let who = list(&picked.iter().map(|m| m.name.clone()).collect::<Vec<_>>());
    let were = if picked.len() == 1 { "wasn't" } else { "weren't" };
    match picked.iter().map(|m| m.from).filter(|f| *f > t).fold(f64::INFINITY, f64::min) {
        next if next.is_finite() => (format!("{who} {were} being recorded yet"), format!("The picture starts at {}", crate::library::fmt_dur(next))),
        _ => (format!("{who} {were} being recorded any more"), format!("The picture ends at {}", crate::library::fmt_dur(picked.iter().map(|m| m.to).filter(|t| t.is_finite()).fold(0.0, f64::max)))),
    }
}

/// whose pictures the strip under the video shows: 0 = the clip's own
pub fn strip_of() -> usize {
    STRIP.with(|s| s.get())
}

/// The strip and the small picture at the mouse show the monitor that plays (30 Dec 2026: always the main one)
fn strip(a: &AppWindow) {
    let (turn, clip, i, from, to, dur) = OPEN.with(|o| {
        let o = o.borrow();
        let i = if o.on.contains(&0) { 0 } else { o.on.first().copied().unwrap_or(0) };
        let (from, to) = o.mons.get(i).map_or((0.0, f64::INFINITY), |m| (m.from, m.to));
        (o.turn, o.clip.clone(), i, from, to, o.dur)
    });
    if STRIP.with(|s| s.replace(i)) == i {
        return;
    }
    if i == 0 {
        return crate::main_strip(a);
    }
    let w = a.as_weak();
    std::thread::spawn(move || {
        let Some(d) = crate::sheets::of_monitor(&clip, i, from, to, dur) else { return };
        let _ = w.upgrade_in_event_loop(move |a| {
            if opening() == turn && strip_of() == i {
                crate::monitor_strip(&a, d);
            }
        });
    });
}

/// something else had mpv (the editor clears both)
pub fn forgotten() {
    TOLD.with(|t| *t.borrow_mut() = Told::nothing());
}

pub fn opening() -> u64 { OPEN.with(|o| o.borrow().turn) }

fn invalidate() -> u64 {
    GAPS.with(|g| g.set(false));
    AT.with(|t| t.set(0.0));
    STRIP.with(|s| s.set(0));
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        *o = Open { turn: o.turn + 1, ..Default::default() };
        o.turn
    })
}

pub fn player_closed(a: &AppWindow) {
    invalidate();
    KEEP.with(|k| k.stop());
    with_mpv(gap_note);
    show(a);
}

#[test]
fn closing_invalidates_pending_monitor_reads() {
    let old = invalidate();
    OPEN.with(|o| o.borrow_mut().on.push(2));
    assert_eq!(opening(), old);
        assert_ne!(invalidate(), old);
    OPEN.with(|o| assert!(o.borrow().on.is_empty()));
}

/// The player opened `clip`, or it was written anew: which monitors it has is read on a thread
pub fn opened(a: &AppWindow, clip: &Path) {
    let turn = invalidate();
    show(a);
    let (w, clip) = (a.as_weak(), clip.to_path_buf());
    std::thread::spawn(move || {
        let Some(ff) = crate::sheets::ffmpeg() else { return };
        let Ok(tracks) = inspect(&ff, &clip) else { return };
        let mons = read(&tracks);
        if mons.is_empty() {
            return;
        }
        let cam = pl_cam::split(&tracks).1.map(|cam| Here { look: pl_cam::look_of(&clip, &cam), cam });
        let (bytes, dur) = (echo_core::recorder::mp4box::track_bytes(&clip), crate::sheets::probe_dur(&clip));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(a) = w.upgrade() else { return };
            let mine = OPEN.with(|o| {
                let mut o = o.borrow_mut();
                if o.turn != turn { return false }
                (o.clip, o.mons, o.on, o.cam, o.bytes, o.dur) = (clip, mons, vec![0], cam, bytes, dur);
                true
            });
            if mine {
                show(&a);
                // your camera comes in by itself; a clip that still waits for mpv gets it with the rest (before_load)
                if cam_here().is_some_and(|c| c.look.on) { play_if_loaded(); }
                pl_cam::opened(&a);
            }
        });
    });
}

/// the editor takes the player: only the first picture, which is the one it edits
pub fn alone(a: &AppWindow) {
    if cam_here().is_some_and(|c| c.look.on) {
        crate::toast(a, "The editor works with the game only. To edit it with your camera, use \"Save copy with the camera in it\" first.");
    }
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        o.touched = false;
        o.alone = true;
        if !o.mons.is_empty() {
            o.on = vec![0];
        }
    });
    GAPS.with(|g| g.set(false));
    strip(a);
    show(a);
    if TOLD.with(|t| !t.borrow().vf.is_empty()) { play(); }
}

/// the open clip got another name
pub fn renamed(from: &Path, to: &Path) {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        if o.clip == from {
            o.clip = to.to_path_buf();
        }
    });
}

pub fn with_mpv(f: impl FnOnce(&crate::mpv::Mpv)) {
    let Some(p) = PLAYER.with(|p| p.borrow().clone()) else { return };
    let Ok(p) = p.try_borrow() else { return };
    if let Some(m) = p.mpv.as_ref() {
        f(m);
    }
}

pub fn play() {
    let Some(p) = PLAYER.with(|p| p.borrow().clone()) else { return };
    let Ok(p) = p.try_borrow() else { return };
    let clip = OPEN.with(|o| o.borrow().clip.clone());
    if let Some(m) = p.mpv.as_ref() {
        tell(m, &p.hwdec, &clip, &crate::pl_cuts::sound::playing(), true);
    }
}

fn play_if_loaded() {
    let waits = PLAYER.with(|p| p.borrow().clone()).is_some_and(|p| p.try_borrow().map_or(true, |p| p.pending.is_some()));
    if !waits { play(); }
}

/// A click on a monitor puts it in or takes it out; one always stays (30 Dec 2026: the whole box does what its tick did)
pub fn after_click(on: &[usize], i: usize) -> Vec<usize> {
    let mut on: Vec<usize> = if on.contains(&i) { on.iter().copied().filter(|x| *x != i).collect() } else { [on, &[i]].concat() };
    if on.is_empty() {
        on.push(i);
    }
    on.sort();
    on
}

fn show(a: &AppWindow) {
    let g = a.global::<Mons>();
    OPEN.with(|o| {
        let o = o.borrow();
        let (w, h) = (g.get_map_w(), g.get_map_h());
        let places = echo_core::monmap::boxes(&o.mons.iter().map(|m| m.at).collect::<Vec<_>>(), w, h);
        // the map starts at the top of its card, however flat the desktop is
        let top = places.iter().map(|b| b.1).fold(f32::MAX, f32::min);
        let end = places.iter().map(|b| b.1 + b.3).fold(0.0, f32::max);
        g.set_used_h(if places.is_empty() { 0.0 } else { end - top });
        let rows: Vec<MonBox> = o.mons.iter().zip(places).enumerate().map(|(i, (m, b))| MonBox {
            x: b.0, y: b.1 - top, w: b.2, h: b.3,
            num: m.name.rsplit(' ').next().filter(|n| n.parse::<u32>().is_ok()).unwrap_or("").into(),
            name: m.name.clone().into(),
            model: m.model.clone().into(),
            id: "".into(),
            on: o.on.contains(&i),
            pic: Default::default(),
        }).collect();
        g.set_all(o.mons.len() > 1 && o.on.len() == o.mons.len());
        g.set_changed(o.touched && o.mons.len() > 1);
        let size = if o.mons.len() > 1 { copy_size(&o.bytes, &o.on, o.dur) } else { None };
        g.set_copy_size(size.map(|s| crate::library::fmt_size(s.0)).unwrap_or_default().into());
        g.set_copy_about(size.is_some_and(|s| s.1));
        g.set_boxes(ModelRc::new(VecModel::from(rows)));
    });
    pl_cam::show(a);
}

pub fn wire(app: &AppWindow, player: Rc<RefCell<Player>>) {
    PLAYER.with(|p| *p.borrow_mut() = Some(player));
    pl_cam::wire(app);
    let g = app.global::<Mons>();
    let w = app.as_weak();
    g.on_save(move || if let Some(a) = w.upgrade() {
        a.global::<Play>().invoke_act("replace".into());
    });
    let w = app.as_weak();
    g.on_copy(move || if let Some(a) = w.upgrade() {
        a.global::<Play>().invoke_trim_save();
    });
    let w = app.as_weak();
    g.on_pick(move |i| {
        let Some(a) = w.upgrade() else { return };
        OPEN.with(|o| {
            let mut o = o.borrow_mut();
            // -1 = all of them
            o.on = if i < 0 { (0..o.mons.len()).collect() } else if (i as usize) < o.mons.len() { after_click(&o.on, i as usize) } else { return };
            o.touched = true;
        });
        play();
        strip(&a);
        show(&a);
    });
    let (w, t) = (app.as_weak(), slint::Timer::default());
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(30), move || if let Some(a) = w.upgrade() { look(&a) });
    crate::idle::keep(t); // pauses while Echo is hidden in the tray
    if std::env::var_os("ECHO_DEBUG_MONS").is_some() {
        let t = Box::leak(Box::new(slint::Timer::default()));
        let t0 = std::time::Instant::now();
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(100), move || if let Some(s) = test_state() { eprintln!("mpv {:.1} {s}", t0.elapsed().as_secs_f64()) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn his() -> Vec<Mon> {
        let t = |n: &str, w, h| VideoTrack { name: n.into(), w, h, from: 0.0, to: f64::INFINITY };
        read(&[t("Monitor 2|MAG 271QP X28|0,0,2560,1440", 1920, 1080), t("Monitor 1|Q27G41ZDF|0,-1440,2560,1440", 1920, 1080), t("Monitor 3|XZ270 X|-1080,-868,1080,1920", 1080, 1920)])
    }

    /// (width, height, seconds, frames) of every picture, and how many sounds
    fn look(clip: &Path) -> (Vec<(u32, u32, f64, u32)>, usize) {
        let q = |s: &str, f: &str| {
            let o = std::process::Command::new("ffprobe").args(["-v", "error", "-count_packets", "-select_streams", s, "-show_entries", f, "-of", "csv=p=0"]).arg(clip).output().unwrap();
            String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().trim_end_matches(',').to_string()).filter(|l| !l.is_empty()).collect::<Vec<_>>()
        };
        let pics = q("v", "stream=width,height,duration,nb_read_packets").iter().map(|l| {
            let p: Vec<&str> = l.split(',').collect();
            (p[0].parse().unwrap(), p[1].parse().unwrap(), p[2].parse().unwrap(), p[3].parse().unwrap())
        }).collect();
        // the picture and the sound can be read from start to end (at their real times: rounded to 60 a second, two can fall together)
        let o = std::process::Command::new("ffmpeg").args(["-v", "error", "-xerror", "-i"]).arg(clip).args(["-map", "0", "-fps_mode", "passthrough", "-enc_time_base:v", "demux", "-f", "null", "-"]).output().unwrap();
        assert!(o.status.success() && o.stderr.is_empty(), "{}: {}", clip.display(), String::from_utf8_lossy(&o.stderr));
        (pics, q("a", "stream=index").len())
    }

    /// ECHO_MON_CLIP = a clip Echo made of three monitors (8 s or longer), ECHO_MON_OUT = where the copies go
    #[test]
    #[ignore]
    fn mons_a_real_clip_saved_every_way() {
        let (Ok(src), Ok(out)) = (std::env::var("ECHO_MON_CLIP"), std::env::var("ECHO_MON_OUT")) else { return };
        let (src, dir, ff, quiet) = (Path::new(&src), Path::new(&out), Path::new("ffmpeg"), |_: f64| {});
        let ((was, sounds), tracks) = (look(src), echo_core::recorder::mp4box::video_tracks(src));
        let (mons, dur) = (read(&tracks), was[0].2);
        assert_eq!((was.len(), mons.len()), (3, 3));
        let near = |a: f64, b: f64| (a - b).abs() < 0.06;
        let timed = |what: &str, to: &str, f: &dyn Fn(&Path) -> Result<(), String>| {
            let (to, t) = (dir.join(to), std::time::Instant::now());
            f(&to).unwrap_or_else(|e| panic!("{what}: {e}"));
            let l = look(&to);
            println!("{what}: {:.1} s, {l:?}", t.elapsed().as_secs_f32());
            assert_eq!(l.1, sounds, "{what}: every sound stays");
            (l.0, to)
        };
        let pick = |on: &[usize]| Pick { mons: mons.clone(), on: on.to_vec(), cam: None, hid: false, keys: None };
        let all = (0.0, dur);
        // one monitor, the whole clip: copied
        let bytes = echo_core::recorder::mp4box::track_bytes(src);
        println!("{bytes:?} of {}", std::fs::metadata(src).unwrap().len());
        // the size the Copy menu says against the file that comes out
        let said = |on: &[usize], f: &Path, off: f64| {
            let (is, (says, about)) = (std::fs::metadata(f).unwrap().len() as f64, copy_size(&bytes, on, dur).unwrap());
            println!("{on:?}: the menu says {:.1} MB, it is {:.1} MB", says as f64 / 1e6, is / 1e6);
            // several: never more than it says
            assert!(is / says as f64 - 1.0 < off && (about || 1.0 - is / (says as f64) < off) && about == (on.len() > 1), "{on:?}");
        };
        let (l, f) = timed("one, whole", "one.mp4", &|o| save(ff, src, &pick(&[1]), all, dur, o, &quiet));
        assert_eq!(l, [was[1]]);
        said(&[1], &f, 0.03);
        let (l, f) = timed("two, whole", "two.mp4", &|o| save(ff, src, &pick(&[0, 1]), all, dur, o, &quiet));
        assert!(l.len() == 1 && near(l[0].2, dur) && l[0].0 % 2 == 0, "{l:?}");
        said(&[0, 1], &f, 0.03);
        // cancelled after a moment: it ends at once and leaves nothing
        let (stop, t) = (std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), std::time::Instant::now());
        let (s2, gone) = (stop.clone(), dir.join("gone.mp4"));
        let press = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(700));
            s2.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        let r = echo_core::recorder::stopcopy::with(&stop, || save(ff, src, &pick(&[0, 1, 2]), all, dur, &gone, &quiet));
        println!("cancelled: {:.1} s, {r:?}", t.elapsed().as_secs_f32());
        assert!(r == Err(echo_core::recorder::stopcopy::SAID.to_string()) && !gone.exists() && t.elapsed().as_secs_f32() < 2.5);
        press.join().unwrap();
        let (l, _) = timed("all, a part", "all.mp4", &|o| save(ff, src, &pick(&[0, 1, 2]), (2.0, 5.0), dur, o, &quiet));
        assert!(l.len() == 1 && near(l[0].2, 3.0), "{l:?}");
        // trimmed with nothing picked: all of them stay, equally long, with their names
        let (l, to) = timed("trim", "trim.mp4", &|o| crate::pl_actions::encode_trim(ff, src, 1.3, 6.1, &[(1.3, 6.1)], false, dur, o, &quiet));
        assert!(l.len() == 3 && l.iter().all(|p| near(p.2, 4.8)), "{l:?}");
        let names = |c: &Path| echo_core::recorder::mp4box::video_tracks(c).into_iter().map(|t| t.name).collect::<Vec<_>>();
        assert_eq!(names(&to), names(src));
        let (l, to) = timed("trim with a cut", "cut.mp4", &|o| crate::pl_actions::encode_trim(ff, src, 1.0, 7.0, &[(1.0, 3.0), (4.0, 7.0)], true, dur, o, &quiet));
        assert!(l.len() == 3 && l.iter().all(|p| near(p.2, 5.0)), "{l:?}");
        assert_eq!(names(&to), names(src));
        // one of them, trimmed the way the player does it: first the monitor, then the trim
        let (l, _) = timed("one, trimmed", "onetrim.mp4", &|o| crate::pl_actions::encode_trim(ff, &dir.join("one.mp4"), 1.3, 6.1, &[(1.3, 6.1)], false, dur, o, &quiet));
        assert!(l.len() == 1 && near(l[0].2, 4.8), "{l:?}");
        // a changed sound keeps every picture as it was
        let mut mix = crate::pl_tracks::Mix::of(sounds as u32, &[-20.0; 7], &[], Default::default());
        mix.rows[0].mute = true;
        let (l, to) = timed("sound", "sound.mp4", &|o| crate::pl_tracks::save(ff, src, true, Some(&mix), o, &|_| panic!("no trim"), dur, &quiet));
        assert_eq!(l, was);
        assert_eq!(names(&to), names(src));
    }

    #[test]
    fn mons_a_monitor_switched_on_late_is_black_until_then() {
        let t = checked_tracks(br#"{"format":{"start_time":"0.0","duration":"62.2"},"streams":[
            {"width":1920,"height":1080,"start_time":"0.0","duration":"62.2","tags":{"handler_name":"Monitor 3|MAG|0,0,2560,1440"}},
            {"width":1280,"height":720,"start_time":"49.925","duration":"12.28","tags":{"handler_name":"Monitor 2|Q27|0,-1440,2560,1440"}}]}"#).unwrap();
        let m = read(&t);
        assert_eq!((m[0].from, m[0].to, m[1].from, m[1].to), (0.0, f64::INFINITY, 49.925, f64::INFINITY));
        // alone: only the sound before it starts, then its own picture; the main one never changes
        assert_eq!(shown(&m, &[1], 10.0), (String::new(), 0));
        assert_eq!(shown(&m, &[1], 49.925), (String::new(), 2));
        assert_eq!(shown(&m, &[0], 10.0), (String::new(), 1));
        // both: the late one isn't in the graph before it starts, its place is there
        assert_eq!(shown(&m, &[0, 1], 10.0).0, "[vid1]scale=1920:1080,setsar=1,pad=1920:2160:0:1080:black[vo]");
        assert!(shown(&m, &[0, 1], 55.0).0.contains("xstack"));
        assert_eq!(note(&m, &[1], 10.0), ("Monitor 2 wasn't being recorded yet".into(), "The picture starts at 0:50".into()));
        // saved as it is shown; a part it covers is copied
        let one = Pick { mons: m.clone(), on: vec![1], cam: None, hid: false, keys: None };
        assert!(!one.copies(0.0, 62.2) && one.copies(50.0, 62.2) && Pick { mons: m, on: vec![0], cam: None, hid: false, keys: None }.copies(0.0, 62.2));
        assert_eq!(one.ff_graph(40.0, 62.2), "[0:v:1]setpts=PTS-STARTPTS,tpad=start_duration=9.925:stop_duration=0.000:color=black,null[vo]");
        assert_eq!(one.ff_graph(50.0, 62.2), "[0:v:1]null[vo]");
    }

    #[test]
    fn mons_the_copy_size_follows_the_pick() {
        let b = TrackBytes { video: vec![30_000_000, 20_000_000, 10_000_000], sound: 1_000_000 };
        assert_eq!(copy_size(&b, &[0], 20.0), Some((31_000_000, false)));
        assert_eq!(copy_size(&b, &[2], 20.0), Some((11_000_000, false)));
        let (two, about) = copy_size(&b, &[1, 2], 20.0).unwrap();
        assert!(about && two.abs_diff(31_000_000) < 100_000, "{two}");
        let all = copy_size(&b, &[0, 1, 2], 20.0).unwrap().0;
        assert!(all.abs_diff(61_000_000) < 100_000, "{all}");
        assert_eq!(copy_size(&TrackBytes::default(), &[0], 20.0), None, "not known: the menu says the file's size");
    }

    #[test]
    fn mons_the_names_give_the_map() {
        let m = his();
        assert_eq!((m[2].name.as_str(), m[2].model.as_str(), m[2].at), ("Monitor 3", "XZ270 X", (-1080, -868, 1080, 1920)));
        let v = |n: &str| VideoTrack { name: n.into(), w: 1920, h: 1080, from: 0.0, to: f64::INFINITY };
        assert!(read(&[v("Monitor 1|X|0,0,1920,1080")]).is_empty(), "one picture: no map");
        let other = read(&[v("VideoHandler"), v("VideoHandler")]);
        assert_eq!((other[1].name.as_str(), other[1].at), ("Monitor 2", (1920, 0, 1920, 1080)), "a clip from elsewhere: next to each other");
        assert!(read(&[v("a|b|0,0,0,5"), v("a|b|1,2")]).iter().all(|m| m.model.is_empty()), "a broken place is none");
    }

    #[test]
    fn mons_together_stand_like_in_windows() {
        let m = his();
        assert_eq!(tiles(&m, &[0, 1]), [(0, 0, 1080, 1920, 1080), (1, 0, 0, 1920, 1080)]);
        assert!(graph(&m, &[1], |i| format!("[vid{}]", i + 1)).is_empty());
        assert_eq!(graph(&m, &[0, 1], |i| format!("[vid{}]", i + 1)),
            "[vid1]scale=1920:1080,setsar=1[mon0];[vid2]scale=1920:1080,setsar=1[mon1];[mon0][mon1]xstack=inputs=2:layout=0_1080|0_0:fill=black[vo]");
        // all three: none lies over another, all even, small enough for the encoder
        let t = tiles(&m, &[0, 1, 2]);
        for (n, a) in t.iter().enumerate() {
            assert!([a.1, a.2, a.3, a.4].iter().all(|v| v % 2 == 0) && a.1 + a.3 <= 4096 && a.2 + a.4 <= 4096, "{t:?}");
            for b in &t[n + 1..] {
                assert!(a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1 || a.2 + a.4 <= b.2 || b.2 + b.4 <= a.2, "{t:?}");
            }
        }
        assert_eq!(closed(&[(0, 100), (300, 400), (50, 120)]), [0, 120, 50], "the strip nobody picked is gone");
        assert_eq!(closed(&[(-1080, 0), (0, 2560)]), [0, 1080]);
    }

    #[test]
    fn mons_a_click_puts_it_in_or_takes_it_out() {
        assert_eq!(after_click(&[2], 0), [0, 2]);
        assert_eq!(after_click(&[0, 2], 2), [0]);
        assert_eq!(after_click(&[0], 0), [0], "one always stays");
        let p = |on: &[usize]| Pick { mons: his(), on: on.to_vec(), cam: None, hid: false, keys: None }.say();
        assert_eq!(p(&[1]), "Only Monitor 1 stays in the clip. Monitor 2 and Monitor 3 are deleted for good.");
        assert_eq!(p(&[0, 1]), "Monitor 2 and Monitor 1 stay in the clip, together in one picture. Monitor 3 is deleted for good.");
    }
}
