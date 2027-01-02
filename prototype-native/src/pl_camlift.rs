//! Your camera while the mouse moves or sizes it in the player (31 Dec 2026: Huss: "laggy and not moving with my mouse").
//!
//! Until then every step gave mpv a new filter (pl_cam.rs `laid`), and a paused mpv answers that with a seek: on a clip of two 1440p
//! monitors a few pictures a second, while the line around it kept up with the mouse. Now what the camera shows is taken out of mpv's
//! picture once and laid over the video as a picture of its own (`overlay-add`), which mpv moves as fast as the mouse goes. mpv gets one
//! filter when the drag starts (the video without the camera) and one when the mouse lets go (with it, in its new place); the picture
//! over it goes away when that shows.
//!
//! Until 1 Jan 2027 the place the camera left was covered by pictures too, for the whole drag. mpv puts an overlay's colours on the screen in
//! another way than the video's: on Huss's screen it was a box that is lighter in the dark and darker in the light, and it lay over the
//! line around the camera. So now the cover only stays until mpv shows the video without the camera, a quarter to half a second. It is
//! ffmpeg's picture of the game when that is ready (asked for while the mouse rests on the camera), else a small one of mpv's, filled from
//! what is around the camera.
use crate::edui::ov_soon;
use crate::pl_cam::{Here, View};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Spot = (f64, f64, f64, f64);

/// BGRA as mpv's overlays want it: the colours already times the alpha
#[derive(Clone, Debug, PartialEq)]
pub struct Pic { w: usize, h: usize, px: Vec<u8> }
impl Pic {
    /// only what is inside a box with corners of this radius (see `edge` in pl_cam.rs, the same sum)
    fn rounded(mut self, r: f64) -> Pic {
        if r > 0.0 {
            let (hw, hh) = (self.w as f64 / 2.0, self.h as f64 / 2.0);
            for (i, p) in self.px.chunks_exact_mut(4).enumerate() {
                let q = |v: usize, half: f64| (v as f64 - half + 0.5).abs() - half + r;
                let (x, y) = (q(i % self.w, hw), q(i / self.w, hh));
                let a = (0.5 - (x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - r)).clamp(0.0, 1.0);
                if a < 1.0 { p.iter_mut().for_each(|c| *c = (*c as f64 * a) as u8); }
            }
        }
        self
    }
    /// the part under `b` (of a picture of `size`), and where exactly that is: whole pixels, never less than `b`
    fn cut(&self, b: Spot, size: (u32, u32)) -> (Pic, Spot) {
        let (sx, sy) = (self.w as f64 / size.0 as f64, self.h as f64 / size.1 as f64);
        let span = |a: f64, l: f64, s: f64, n: usize| {
            let from = ((a * s + 1e-6).floor().max(0.0) as usize).min(n - 1);
            (from, (((a + l) * s - 1e-6).ceil().max(0.0) as usize).clamp(from + 1, n))
        };
        let ((x0, x1), (y0, y1)) = (span(b.0, b.2, sx, self.w), span(b.1, b.3, sy, self.h));
        let px = (y0..y1).flat_map(|r| self.px[(r * self.w + x0) * 4..(r * self.w + x1) * 4].iter().copied()).collect();
        (Pic { w: x1 - x0, h: y1 - y0, px }, (x0 as f64 / sx, y0 as f64 / sy, (x1 - x0) as f64 / sx, (y1 - y0) as f64 / sy))
    }
    /// a picture in memory (`stride` bytes a line) made small: `w` x `h`, each pixel the middle of what it stands for
    fn small((fw, fh, stride, px): (usize, usize, usize, &[u8]), w: usize, h: usize) -> Pic {
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let (y0, y1) = (y * fh / h, ((y + 1) * fh / h).max(y * fh / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * fw / w, ((x + 1) * fw / w).max(x * fw / w + 1));
                let mut sum = [0u32; 3];
                for r in y0..y1 {
                    for p in px[r * stride + x0 * 4..r * stride + x1 * 4].chunks_exact(4) { for c in 0..3 { sum[c] += p[c] as u32; } }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                out.extend_from_slice(&[(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255]);
            }
        }
        Pic { w, h, px: out }
    }
    /// without what stands at `b` (of a picture of `size`): filled from the pixels around it, the nearer the more
    fn without(mut self, b: Spot, size: (u32, u32)) -> Pic {
        let (sx, sy) = (self.w as f64 / size.0 as f64, self.h as f64 / size.1 as f64);
        // (a pixel more: the camera's edge is half in the next one)
        let lo = |v: f64| (v.floor() - 1.0).max(0.0) as usize;
        let (x0, y0) = (lo(b.0 * sx), lo(b.1 * sy));
        let (x1, y1) = ((((b.0 + b.2) * sx).ceil() as usize + 1).min(self.w), (((b.1 + b.3) * sy).ceil() as usize + 1).min(self.h));
        if x0 >= x1 || y0 >= y1 { return self }
        // the line of pixels next to each side, a little smoothed along it; a side on the picture's edge has none
        let line = |n: usize, at: &dyn Fn(usize) -> usize| -> Vec<[f32; 3]> {
            let one: Vec<[f32; 3]> = (0..n).map(|i| { let p = at(i) * 4; [self.px[p] as f32, self.px[p + 1] as f32, self.px[p + 2] as f32] }).collect();
            (0..n).map(|i| {
                let near = &one[i.saturating_sub(3)..(i + 4).min(n)];
                [0, 1, 2].map(|c| near.iter().map(|p| p[c]).sum::<f32>() / near.len() as f32)
            }).collect()
        };
        let w = self.w;
        let left = (x0 > 0).then(|| line(y1 - y0, &|i| (y0 + i) * w + x0 - 1));
        let right = (x1 < w).then(|| line(y1 - y0, &|i| (y0 + i) * w + x1));
        let top = (y0 > 0).then(|| line(x1 - x0, &|i| (y0 - 1) * w + x0 + i));
        let under = (y1 < self.h).then(|| line(x1 - x0, &|i| y1 * w + x0 + i));
        for y in y0..y1 {
            for x in x0..x1 {
                let sides = [(&left, y - y0, x - x0 + 1), (&right, y - y0, x1 - x), (&top, x - x0, y - y0 + 1), (&under, x - x0, y1 - y)];
                let (mut sum, mut all) = ([0f32; 3], 0f32);
                for (l, i, far) in sides {
                    let Some(l) = l else { continue };
                    let k = 1.0 / far as f32;
                    for c in 0..3 { sum[c] += l[i][c] * k; }
                    all += k;
                }
                if all > 0.0 { for c in 0..3 { self.px[(y * w + x) * 4 + c] = (sum[c] / all + 0.5) as u8; } }
            }
        }
        self
    }
}

/// what ffmpeg gets in the background for one place of the clip: the person alone, and the game without the camera
#[derive(Default)]
struct Got { cam: Option<Pic>, game: Option<Pic>, over: bool }
struct Fetch { of: (PathBuf, i64, String), got: Arc<Mutex<Got>> }

/// what covers a place `b` the camera left, and where; `sharp`: it is ffmpeg's
struct Hole { b: Spot, on: Spot, pic: Pic, sharp: bool }
/// what mpv was told last: nothing since the camera left its place, the video without it, the camera in its new place
#[derive(Clone, Copy, Debug, PartialEq)]
enum Told { Old, Bare, New }
struct Lift {
    clip: PathBuf,
    got: Option<Arc<Mutex<Got>>>,
    /// mpv's own picture, small and without the camera
    game: Option<Pic>,
    size: (u32, u32),
    cam: Pic,
    /// it still is a piece of the whole picture, the person alone is to come
    rough: bool,
    at: Spot,
    holes: Vec<Hole>,
    plays: bool,
    /// the mouse let go
    dropped: bool,
    told: Told,
    /// when it was told something, and how many pictures it had started anew by then. None: it shows that.
    sent: Option<(Instant, u32)>,
    seen: [f64; 4],
}
thread_local! {
    static LIFT: RefCell<Option<Lift>> = const { RefCell::new(None) };
    static FETCH: RefCell<Option<Fetch>> = const { RefCell::new(None) };
    static TICK: slint::Timer = slint::Timer::default();
}
/// mpv's numbers for the pictures: the places it left (up to HOLES of them), then the camera over them
const FIRST: usize = 20;
const HOLES: usize = 20;
const CAM: usize = FIRST + HOLES;

/// mpv's word for how a clip's colours are written, as ffmpeg's
fn matrix(mpv: &str) -> &'static str {
    match mpv { "bt.601" => "bt601", "smpte-240m" => "smpte240m", "bt.2020-ncl" | "bt.2020-cl" => "bt2020", _ => "bt709" }
}

/// one picture of the clip at `t` as BGRA
fn picture(clip: &std::path::Path, t: f64, graph: &str, (w, h): (u32, u32)) -> Option<Pic> {
    let ff = crate::sheets::ffmpeg()?;
    let run = |at: f64, all: bool| {
        let mut c = crate::edrender::hidden_cmd(&ff);
        c.args(["-hide_banner", "-loglevel", "error", "-ss", &format!("{:.4}", at.max(0.0)), "-i"]).arg(clip)
            .args(["-an", "-sn", "-dn", "-filter_complex", graph, "-map", "[vo]"]);
        if !all { c.args(["-frames:v", "1"]); }
        let o = c.args(["-f", "rawvideo", "-pix_fmt", "bgra", "-"]).stdin(std::process::Stdio::null()).output().ok()?.stdout;
        let one = w as usize * h as usize * 4;
        (one > 0 && o.len() >= one).then(|| o[(o.len() / one - 1) * one..][..one].to_vec())
    };
    // (a hair early, so the picture at `t` is the first one; at the clip's very end there may be none any more)
    let mut px = run(t - 0.004, false).or_else(|| run(t - 0.15, true))?;
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a < 255 { for c in &mut p[..3] { *c = (*c as u32 * a / 255) as u8; } }
    }
    Some(Pic { w: w as usize, h: h as usize, px })
}

/// The mouse is on the camera: when it gets moved from here, these pictures are wanted. Not while the clip plays.
pub fn ready(m: &crate::mpv::Mpv, h: &Here) {
    if m.val("pause").as_deref() != Some("yes") { return }
    if let Some(t) = m.val_f64("time-pos") { fetch(m, h, t); }
}
/// what ffmpeg gets for `t`, if it isn't on that already
fn fetch(m: &crate::mpv::Mpv, h: &Here, t: f64) -> Option<Arc<Mutex<Got>>> {
    let clip = crate::pl_mons::open_clip();
    // the colours as mpv reads them: a clip that doesn't say counts as HD there, as an old TV's in ffmpeg
    let read = m.get("video-params/colormatrix").map_or("bt709", |c| matrix(&c));
    let person = h.cuts().then(|| h.alone(read));
    // (HDR: mpv shows it in other colours than ffmpeg gives)
    let game = crate::pl_mons::cam_ground(t).filter(|_| !m.get("video-params/gamma").is_some_and(|g| g == "pq" || g == "hlg")).map(|(base, size)| {
        let k = (2560.0 / size.0 as f64).min(1.0);
        let s = (((size.0 as f64 * k) as u32).max(2), ((size.1 as f64 * k) as u32).max(2));
        (format!("{};[vg]scale={}:{}:flags=bilinear:in_color_matrix={read},format=bgra[vo]", base.replace("[vo]", "[vg]"), s.0, s.1), s)
    });
    if person.is_none() && game.is_none() { return None }
    let of = (clip.clone(), (t * 1000.0).round() as i64, format!("{person:?}{game:?}"));
    Some(FETCH.with(|f| {
        let mut f = f.borrow_mut();
        // (one that gave nothing is tried again)
        if let Some(f) = f.as_ref().filter(|f| f.of == of && !f.got.try_lock().is_ok_and(|g| g.over && g.cam.is_none() && g.game.is_none())) { return f.got.clone() }
        let got = Arc::new(Mutex::new(Got::default()));
        *f = Some(Fetch { of, got: got.clone() });
        let mine = got.clone();
        std::thread::spawn(move || {
            let cam = person.and_then(|(g, s)| picture(&clip, t, &g, s));
            got.lock().unwrap().cam = cam;
            let game = game.and_then(|(g, s)| picture(&clip, t, &g, s));
            let mut got = got.lock().unwrap();
            (got.game, got.over) = (game, true);
        });
        mine
    }))
}

/// a picture over the video, where `b` of the clip's picture is on the screen
fn put(m: &crate::mpv::Mpv, id: usize, p: &Pic, b: Spot, v: &View) {
    ov_soon(m, &placed(id, p, b, v).iter().map(String::as_str).collect::<Vec<_>>());
}
fn placed(id: usize, p: &Pic, b: Spot, v: &View) -> Vec<String> {
    let (x0, y0) = ((v.x + b.0 * v.k).round(), (v.y + b.1 * v.k).round());
    let (x1, y1) = ((v.x + (b.0 + b.2) * v.k).round(), (v.y + (b.1 + b.3) * v.k).round());
    let n = |v: f64| format!("{v:.0}");
    vec!["overlay-add".into(), id.to_string(), n(x0), n(y0), format!("&{}", p.px.as_ptr() as usize), "0".into(), "bgra".into(), p.w.to_string(), p.h.to_string(),
        (p.w * 4).to_string(), n((x1 - x0).max(1.0)), n((y1 - y0).max(1.0))]
}
/// mpv reads a picture when it gets to the command, which may be a little later
fn done_with(p: Pic) {
    slint::Timer::single_shot(Duration::from_secs(20), move || drop(p));
}

/// the camera now stands at `at`. The first time, it is taken out of mpv's picture.
pub fn to(m: &crate::mpv::Mpv, h: &Here, size: (u32, u32), was: Spot, at: Spot, v: &View) {
    LIFT.with(|l| {
        let mut l = l.borrow_mut();
        if l.as_ref().is_none_or(|l| l.clip != crate::pl_mons::open_clip()) {
            if let Some(l) = l.take() { away(m, l); }
            let mut n = lift(m, h, size, was, v.k);
            for (i, o) in n.holes.iter().enumerate() { put(m, FIRST + i, &o.pic, o.on, v); }
            n.seen = [v.k, v.x, v.y, v.w];
            *l = Some(n);
            TICK.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_millis(16), tick));
        }
        let Some(l) = l.as_mut() else { return };
        // taken again after mpv was told its last place: it shows up there too
        if std::mem::take(&mut l.dropped) && l.told == Told::New && l.holes.len() < HOLES {
            l.told = Told::Old;
            l.holes.push(hole(l.game.as_ref(), was, size, v.k));
            fill(l);
            let i = l.holes.len() - 1;
            put(m, FIRST + i, &l.holes[i].pic, l.holes[i].on, v);
        }
        l.at = at;
        put(m, CAM, &l.cam, at, v);
    });
}

/// two pixels of the screen more on every side, so nothing of the camera's edge looks out
fn wider(b: Spot, size: (u32, u32), k: f64) -> Spot {
    let e = 2.0 / k.clamp(0.05, 1.0);
    let (x, y) = ((b.0 - e).max(0.0), (b.1 - e).max(0.0));
    (x, y, (b.0 + b.2 + e).min(size.0 as f64) - x, (b.1 + b.3 + e).min(size.1 as f64) - y)
}
/// a place the camera leaves, for now with mpv's own small picture (without one: nothing over it)
fn hole(game: Option<&Pic>, b: Spot, size: (u32, u32), k: f64) -> Hole {
    let (pic, on) = game.map_or_else(|| (Pic { w: 1, h: 1, px: vec![0; 4] }, b), |g| g.cut(wider(b, size, k), size));
    Hole { b, on, pic, sharp: false }
}

fn lift(m: &crate::mpv::Mpv, h: &Here, size: (u32, u32), was: Spot, k: f64) -> Lift {
    let mut plays = m.get("pause").as_deref() != Some("yes");
    if plays {
        m.set("pause", "yes");
        // (asked now: when the filter was set at the very end, mpv doesn't say any more where it is)
        plays = goes_on(m.get_f64("time-pos"), m.get_f64("duration"), matches!(m.loop_ab(), (Some(_), Some(_))));
    }
    // (asked anew: what `val` knows may be from before the pause, and the picture of another moment would stand in the camera's old place)
    let got = m.get_f64("time-pos").and_then(|t| fetch(m, h, t));
    let (pw, ph) = (size.0 as f64, size.1 as f64);
    let part = (was.0 / pw, was.1 / ph, was.2 / pw, was.3 / ph);
    let shot = m.screenshot("video", |w, h, stride, px| {
        let (x, y) = ((part.0 * w as f64) as usize, (part.1 * h as f64) as usize);
        let (cw, ch) = (((part.2 * w as f64) as usize).clamp(1, w - x.min(w - 1)), ((part.3 * h as f64) as usize).clamp(1, h - y.min(h - 1)));
        let mut out = Vec::with_capacity(cw * ch * 4);
        for r in y.min(h - 1)..y.min(h - 1) + ch {
            for p in px[r * stride + x.min(w - 1) * 4..][..cw * 4].chunks_exact(4) { out.extend_from_slice(&[p[0], p[1], p[2], 255]); }
        }
        let sw = w.min(640);
        (Pic { w: cw, h: ch, px: out }, Pic::small((w, h, stride, px), sw, (h * sw / w).max(1)).without(was, size))
    });
    let (cam, game) = shot.unzip();
    // (without that picture a grey box goes along)
    let cam = cam.unwrap_or_else(|| Pic { w: 16, h: 9, px: [90, 90, 90, 200].repeat(16 * 9) });
    let r = h.radius(cam.w.min(cam.h) as f64);
    let cam = cam.rounded(r);
    let mut l = Lift { clip: crate::pl_mons::open_clip(), got, size, rough: h.cuts(), at: was, holes: vec![hole(game.as_ref(), was, size, k)], game, cam, plays, dropped: false, told: Told::Old, sent: None, seen: [k, 0.0, 0.0, 0.0] };
    fill(&mut l);
    l
}

/// the pictures ffmpeg had ready. True: something else is to be shown
fn fill(l: &mut Lift) -> bool {
    if !l.rough && l.holes.iter().all(|o| o.sharp) { return false }
    let Some(got) = l.got.clone() else { return false };
    let Ok(got) = got.try_lock() else { return false };
    let mut new = false;
    if let Some(p) = got.cam.as_ref().filter(|_| l.rough) {
        done_with(std::mem::replace(&mut l.cam, p.clone()));
        (l.rough, new) = (false, true);
    }
    let Some(g) = &got.game else { return new };
    for o in l.holes.iter_mut().filter(|o| !o.sharp) {
        let (pic, on) = g.cut(wider(o.b, l.size, l.seen[0]), l.size);
        done_with(std::mem::replace(&mut o.pic, pic));
        (o.on, o.sharp, new) = (on, true, true);
    }
    new
}

/// The mouse let go: mpv gets the new place, the picture stays until it shows that. False: nothing is over the video.
pub fn drop_it() -> bool {
    LIFT.with(|l| l.borrow_mut().as_mut().map(|l| l.dropped = true).is_some())
}
/// something else changes the camera: nothing of it stays over the video
pub fn stop() {
    if let Some(l) = LIFT.with(|l| l.borrow_mut().take()) { crate::pl_mons::with_mpv(|m| away(m, l)); }
}

fn away(m: &crate::mpv::Mpv, l: Lift) {
    for id in (FIRST..FIRST + l.holes.len()).chain([CAM]) { ov_soon(m, &["overlay-remove", &id.to_string()]); }
    if l.plays && l.clip == crate::pl_mons::open_clip() { m.set("pause", "no"); }
    l.holes.into_iter().map(|o| o.pic).chain([l.cam]).for_each(done_with);
}

/// It played when the mouse took the camera: it plays again after, unless only its last moment is left. With nothing more to show mpv's
/// window went black for half a second then, at every drop (31 Dec 2026).
fn goes_on(at: Option<f64>, of: Option<f64>, loops: bool) -> bool {
    loops || matches!((at, of), (Some(at), Some(of)) if of - at >= 0.3)
}

/// a picture of the whole video over it, and when mpv will have started anew
struct Cover { at: Instant, n: u32, pic: Pic }
thread_local! {
    static COVER: RefCell<Option<Cover>> = const { RefCell::new(None) };
    static COVERS: slint::Timer = slint::Timer::default();
}
/// mpv gets another graph as it plays (your camera starts or ends there): its window is black until the next picture comes, a quarter of a
/// second. What it shows now stays over it until then.
pub fn cover(m: &crate::mpv::Mpv, size: (u32, u32)) {
    if COVER.with(|c| c.borrow().is_some()) || LIFT.with(|l| l.try_borrow().map_or(true, |l| l.is_some())) { return }
    let Some(v) = crate::pl_cam::view(m, size) else { return };
    let pic = m.screenshot("video", |w, h, stride, px| Pic { w, h, px: (0..h).flat_map(|r| px[r * stride..][..w * 4].chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], 255])).collect() });
    let Some(pic) = pic.filter(|p| p.w > 1 && p.h > 1) else { return };
    // (not `ov_soon`: it has to be there before the graph)
    crate::edui::ov(m, &placed(CAM + 1, &pic, (0.0, 0.0, size.0 as f64, size.1 as f64), &v).iter().map(String::as_str).collect::<Vec<_>>());
    COVER.with(|c| *c.borrow_mut() = Some(Cover { at: Instant::now(), n: m.restarts(), pic }));
    COVERS.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_millis(16), || {
        let over = COVER.with(|c| c.borrow().as_ref().is_none_or(|c| {
            let mut shown = true;
            crate::pl_mons::with_mpv(|m| shown = m.restarts() != c.n && m.get("seeking").as_deref() != Some("yes") && c.at.elapsed() > Duration::from_millis(60));
            shown || c.at.elapsed() > Duration::from_secs(2)
        }));
        if !over { return }
        COVERS.with(|t| t.stop());
        let Some(c) = COVER.with(|c| c.borrow_mut().take()) else { return };
        crate::pl_mons::with_mpv(|m| ov_soon(m, &["overlay-remove", &(CAM + 1).to_string()]));
        done_with(c.pic);
    }));
}

/// how long mpv gets to show what it was told
const MOST: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Next { Wait, TakeOff, PutOn, Over }
/// What mpv gets next; only when it shows the last thing (`there`), so it is always known what a new picture of it has.
fn next(there: bool, told: Told, dropped: bool) -> Next {
    match (there, told, dropped) {
        (false, ..) | (_, Told::Bare, false) => Next::Wait,
        (_, Told::New, true) => Next::Over,
        (.., true) => Next::PutOn,
        (.., false) => Next::TakeOff,
    }
}

fn tick() {
    let (mut todo, mut n) = (Next::Wait, 0);
    let there = LIFT.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return true };
        let Some(l) = s.as_mut() else { return false };
        if l.clip != crate::pl_mons::open_clip() { todo = Next::Over; return true }
        crate::pl_mons::with_mpv(|m| {
            n = m.restarts();
            let late = l.sent.is_some_and(|(t, _)| t.elapsed() > MOST);
            // it starts anew for a filter, and plays again or shows one picture then
            // (played meanwhile, with the space bar: it takes the filter as it goes on, without a word)
            let goes = l.sent.is_some_and(|(t, _)| t.elapsed() > Duration::from_millis(400)) && m.val("pause").as_deref() == Some("no");
            if late || goes || l.sent.is_some_and(|(t, was)| n != was && m.val("seeking").as_deref() != Some("yes") && t.elapsed() > Duration::from_millis(60)) {
                l.sent = None;
                // the video without the camera is there: nothing has to cover its place
                if l.told == Told::Bare && !late {
                    for (i, o) in std::mem::take(&mut l.holes).into_iter().enumerate() {
                        ov_soon(m, &["overlay-remove", &(FIRST + i).to_string()]);
                        done_with(o.pic);
                    }
                }
            }
            todo = next(l.sent.is_none(), l.told, l.dropped);
            match todo {
                Next::Over => return,
                Next::TakeOff | Next::PutOn => (l.told, l.sent) = (if todo == Next::PutOn { Told::New } else { Told::Bare }, Some((Instant::now(), n))),
                Next::Wait => {}
            }
            let Some(v) = crate::pl_cam::view(m, l.size) else { return };
            let now = [v.k, v.x, v.y, v.w];
            if fill(l) || l.seen != now {
                l.seen = now;
                for (i, o) in l.holes.iter().enumerate() { put(m, FIRST + i, &o.pic, o.on, &v); }
                put(m, CAM, &l.cam, l.at, &v);
            }
        });
        true
    });
    match todo {
        Next::TakeOff => crate::pl_mons::cam_off(),
        Next::PutOn => { crate::pl_mons::cam_send(); }
        Next::Over => stop(),
        Next::Wait => {}
    }
    if !there || todo == Next::Over { TICK.with(|t| t.stop()); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(w: usize, h: usize) -> Pic { Pic { w, h, px: (0..w * h).flat_map(|i| [(i % w) as u8, (i / w) as u8, 9, 255]).collect() } }

    #[test]
    fn a_part_is_cut_out_where_it_says() {
        let (p, on) = grid(20, 10).cut((50.0, 20.0, 25.0, 50.0), (100, 100));
        assert_eq!((p.w, p.h, &p.px[..4], &p.px[p.px.len() - 4..]), (5, 5, &[10, 2, 9, 255][..], &[14, 6, 9, 255][..]));
        assert_eq!(on, (50.0, 20.0, 25.0, 50.0));
        // between its pixels: whole ones, and it says where they are
        let (p, on) = grid(20, 10).cut((52.0, 20.0, 20.0, 50.0), (100, 100));
        assert_eq!((p.w, on), (5, (50.0, 20.0, 25.0, 50.0)));
        let (p, _) = grid(20, 10).cut((100.0, 100.0, 50.0, 50.0), (100, 100));
        assert_eq!((p.w, p.h), (1, 1), "never outside of it");
    }

    #[test]
    fn it_stays_at_the_end() {
        assert!(goes_on(Some(3.0), Some(20.0), false) && !goes_on(None, Some(20.0), false));
        assert!(!goes_on(Some(19.9), Some(20.0), false) && !goes_on(Some(20.0), Some(20.0), false));
        assert!(goes_on(Some(19.9), Some(20.0), true), "the trimmed part goes round");
    }

    #[test]
    fn a_circle_has_clear_corners() {
        let p = grid(40, 40).rounded(20.0);
        let a = |x: usize, y: usize| p.px[(y * 40 + x) * 4 + 3];
        assert_eq!((a(0, 0), a(39, 39), a(20, 20), a(20, 1), a(1, 20)), (0, 0, 255, 255, 255));
        assert_eq!(&p.px[..4], &[0; 4], "the colours go with it");
        assert_eq!(grid(4, 4).rounded(0.0), grid(4, 4));
    }

    #[test]
    fn the_place_it_left_is_never_dark() {
        // a bright game with a black camera in the corner
        let (size, b) = ((640, 360), (440.0, 250.0, 200.0, 110.0));
        let px = (0..360).flat_map(|y| (0..640).flat_map(move |x| if x >= 440 && y >= 250 { [0, 0, 0, 255] } else { [200, 180, 160, 255] })).collect::<Vec<u8>>();
        let game = Pic::small((640, 360, 640 * 4, &px), 160, 90).without(b, size);
        let o = hole(Some(&game), b, size, 0.5);
        assert!(o.pic.px.chunks_exact(4).all(|p| p == [200, 180, 160, 255]), "filled from around it");
        assert!(o.on.0 <= b.0 - 4.0 && o.on.1 <= b.1 - 4.0 && o.on.0 + o.on.2 >= 640.0 - 1e-6 && o.on.1 + o.on.3 >= 360.0 - 1e-6, "all of it: {:?}", o.on);
        // over the whole picture there's nothing around it; no picture at all shows nothing, not a box
        assert_eq!(game.clone().without((0.0, 0.0, 640.0, 360.0), size), game);
        assert_eq!(hole(None, b, size, 0.5).pic.px, [0; 4]);
    }

    #[test]
    fn mpv_is_told_one_thing_at_a_time() {
        assert_eq!(next(true, Told::Old, false), Next::TakeOff);
        assert_eq!(next(true, Told::Bare, false), Next::Wait, "it is off as long as the mouse holds it");
        assert_eq!(next(true, Told::Bare, true), Next::PutOn);
        assert_eq!(next(true, Told::Old, true), Next::PutOn, "let go before mpv was told anything");
        assert_eq!(next(true, Told::New, true), Next::Over);
        for told in [Told::Old, Told::Bare, Told::New] { assert!(next(false, told, true) == Next::Wait && next(false, told, false) == Next::Wait); }
    }
}
