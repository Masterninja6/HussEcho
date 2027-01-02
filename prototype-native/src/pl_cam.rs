//! Your camera in a clip, in the player (31 Dec 2026, for Huss). echo-core's camera.rs records it as a picture of its own beside the game;
//! here it is laid over the game's picture, and you move it, size it, give it a shape, hide it or take it out.
//!
//! mpv: a filter that changes as you drag mustn't make mpv open the clip's pictures anew, so the game and the camera go through
//! `lavfi-complex` one below the other (`packed`, the same wherever the camera stands), and `vf` lays the lower one over the upper one
//! (`laid`). mpv takes a new `vf` while it plays. ffmpeg (Copy, Save copy with it, GIF, a still) does both at once (`burn`).
//! How it looks is kept per clip in <thumbs>/<stem>.cam.json; before anything was changed it is what the track's name says.
use crate::pl_mons::Mon;
use crate::{AppWindow, MyCam, Play};
use echo_core::recorder::mp4box::VideoTrack;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// how its track is called in the clip (camera.rs writes it): this and how it looked when it was recorded
const TRACK: &str = "Camera|";
/// the person cut out of it, white (camcut.rs)
pub const MASK: &str = "CameraMask|";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape { Box, Round, Circle }

/// How it looks. Places and sizes are parts of the picture, so they fit whatever it is saved as.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub on: bool,
    pub x: f64,
    pub y: f64,
    /// how wide the camera's whole picture would be (a circle is as wide as that is high)
    pub w: f64,
    pub shape: Shape,
    /// 0 = none, 1 = thin, 2 = thick
    pub border: u8,
    /// "ffffff"
    pub colour: String,
    /// only the person, where the clip has that
    pub cut: bool,
}
impl Default for Look {
    fn default() -> Look {
        // the corner most games leave free, with the same gap to both edges of a wide screen
        Look { on: true, x: 0.765, y: 0.75, w: 0.22, shape: Shape::Box, border: 0, colour: "ffffff".into(), cut: false }
    }
}
impl Look {
    /// "x,y,w,shape,border,colour,cut": the setting for new clips and the name of the track
    pub fn text(&self) -> String {
        let shape = match self.shape { Shape::Box => "box", Shape::Round => "round", Shape::Circle => "circle" };
        format!("{:.4},{:.4},{:.4},{shape},{},{},{}", self.x, self.y, self.w, self.border, self.colour, self.cut as u8)
    }
    pub fn of(t: &str) -> Look {
        let d = Look::default();
        let p: Vec<&str> = t.split(',').map(str::trim).collect();
        let n = |i: usize, d: f64| p.get(i).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(d);
        Look {
            on: true,
            x: n(0, d.x).clamp(0.0, 1.0),
            y: n(1, d.y).clamp(0.0, 1.0),
            w: n(2, d.w).clamp(LEAST, 1.0),
            shape: match p.get(3).copied() { Some("round") => Shape::Round, Some("circle") => Shape::Circle, _ => Shape::Box },
            border: n(4, 0.0).clamp(0.0, 2.0) as u8,
            colour: p.get(5).filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())).map_or(d.colour, |c| c.to_lowercase()),
            cut: p.get(6) == Some(&"1"),
        }
    }
    fn circle(&self) -> bool { self.shape == Shape::Circle }
    fn cuts(&self, cam: &Cam) -> bool { self.cut && cam.mask.is_some() }
}
/// The setting for new clips with the camera in a corner ("tl", "tr", "bl", "br"), as big and dressed as before. The gaps are those of the
/// first place it had: 1.5 % of a wide screen's width to both edges.
pub fn in_corner(t: &str, corner: &str) -> String {
    let mut l = Look::of(t);
    let (w, h) = share(&l);
    l.x = if corner.ends_with('r') { (1.0 - w - 0.015).max(0.0) } else { 0.015 };
    l.y = if corner.starts_with('b') { (1.0 - h - 0.0267).max(0.0) } else { 0.0267 };
    l.text()
}
/// how much of a wide screen a camera with a wide picture takes, as the setting says
fn share(l: &Look) -> (f64, f64) {
    (if l.circle() { l.w * 0.5625 } else { l.w }, l.w)
}
/// the corner new clips have it in ("" = a place of your own), and that place: x, y, w, h as parts of the screen
pub fn spot(t: &str) -> (&'static str, (f64, f64, f64, f64)) {
    let l = Look::of(t);
    let (w, h) = share(&l);
    let corner = ["tl", "tr", "bl", "br"].into_iter().find(|c| {
        let n = Look::of(&in_corner(t, c));
        (n.x - l.x).abs() < 0.012 && (n.y - l.y).abs() < 0.012
    });
    (corner.unwrap_or(""), (l.x.min(1.0 - w).max(0.0), l.y.min(1.0 - h).max(0.0), w, h))
}
/// the smallest it gets, a part of the picture's width
const LEAST: f64 = 0.06;

/// the camera's picture in a clip
#[derive(Clone, Debug, PartialEq)]
pub struct Cam {
    /// which of the clip's pictures it is, and the one with the person cut out
    pub index: usize,
    pub mask: Option<usize>,
    pub w: u32,
    pub h: u32,
    pub from: f64,
    pub to: f64,
    /// how it looked when it was recorded
    pub look: String,
}
impl Cam {
    pub fn has(&self, t: f64) -> bool { t >= self.from - 0.05 && t < self.to }
    fn in_part(&self, a: f64, b: f64) -> bool { self.from <= b && self.to > a }
}

/// it is this clip's camera, not one of its monitors
pub fn is_cam(name: &str) -> bool { name.starts_with(TRACK) || name.starts_with(MASK) }

/// the clip's monitors, and its camera (always after them)
pub fn split(tracks: &[VideoTrack]) -> (&[VideoTrack], Option<Cam>) {
    let n = tracks.iter().rposition(|t| !is_cam(&t.name)).map_or(0, |i| i + 1);
    let cam = tracks[n..].iter().position(|t| t.name.starts_with(TRACK)).filter(|_| n > 0).map(|i| {
        let t = &tracks[n + i];
        let mask = tracks[n..].iter().position(|t| t.name.starts_with(MASK)).map(|m| n + m);
        Cam { index: n + i, mask, w: t.w.max(2), h: t.h.max(2), from: t.from, to: t.to, look: t.name[TRACK.len()..].to_string() }
    });
    (&tracks[..n], cam)
}

fn even(v: f64) -> u32 { ((v.max(0.0) + 0.5) as u32) & !1 }

/// where it stands in a picture of `pic` pixels: x, y, w, h. Always inside, whatever the numbers say.
pub fn place(l: &Look, cam: &Cam, pic: (u32, u32)) -> (u32, u32, u32, u32) {
    let (pw, ph) = (pic.0 as f64, pic.1 as f64);
    let (mut w, mut h) = (l.w * pw, l.w * pw * cam.h as f64 / cam.w as f64);
    if l.circle() { w = h.min(w); h = w; }
    let k = (pw / w).min(ph / h).min(1.0);
    let (w, h) = (even(w * k).max(16).min(pic.0 & !1), even(h * k).max(16).min(pic.1 & !1));
    (even(l.x * pw).min((pic.0 - w) & !1), even(l.y * ph).min((pic.1 - h) & !1), w, h)
}

/// How far a pixel is inside (-) or outside (+) the shape, for ffmpeg's `geq`: a box with corners of radius `r`
fn edge(r: f64) -> String {
    let q = |p: &str, s: &str| format!("abs({p}-{s}/2+0.5)-{s}/2+{r:.1}");
    let (x, y) = (q("X", "W"), q("Y", "H"));
    format!("hypot(max({x}\\,0)\\,max({y}\\,0))+min(max({x}\\,{y})\\,0)-{r:.1}")
}

/// how round its corners are; `least` = its shorter side
fn radius(shape: Shape, least: f64) -> f64 {
    match shape { Shape::Box => 0.0, Shape::Round => (least * 0.13).round(), Shape::Circle => least / 2.0 }
}

/// The camera's picture `from` in its size, shape and border, as `[cam]`. `mask` = the person cut out of it: only that shows then, inside
/// the shape, with the border around it.
fn dress(l: &Look, (w, h): (u32, u32), from: &str, mask: Option<&str>) -> String {
    let square = if l.circle() { "crop=min(iw\\,ih):min(iw\\,ih)," } else { "" };
    // (named here: the grey shape below would make ffmpeg take the whole camera as grey)
    let sized = format!("{from}{square}scale={w}:{h},setsar=1,format=yuv420p");
    let person = mask.map(|m| format!("{m}{square}scale={w}:{h},setsar=1,format=gray"));
    let least = w.min(h) as f64;
    let r = radius(l.shape, least);
    let line = match l.border { 0 => 0.0, 1 => (least * 0.016).max(2.0).round(), _ => (least * 0.036).max(4.0).round() };
    if r == 0.0 && line == 0.0 {
        return match person {
            Some(p) => format!("{p}[cmask];{sized}[cpic];[cpic][cmask]alphamerge[cam]"),
            None => format!("{sized}[cam]"),
        };
    }
    // the shape is drawn once and laid on every picture (alphamerge, blend and overlay keep the last one they got)
    let edge = edge(r);
    let once = "trim=end_frame=1";
    let mut g = vec![];
    let mut pic = "[cpic]";
    if line > 0.0 {
        g.push(format!("{sized},split=4[cpic][cs1][cs2][cs3]"));
        g.push(format!("[cs2]{once},drawbox=c=0x{}:t=fill[cfill];[cs3]{once},format=gray,geq=lum='255*clip({edge}+{line:.1}+0.5\\,0\\,1)'{}", l.colour, if person.is_some() { ",split[cline][cline2]" } else { "[cline]" }));
        g.push("[cfill][cline]alphamerge[cring];[cpic][cring]overlay=format=auto[cpic2]".to_string());
        pic = "[cpic2]";
    } else {
        g.push(format!("{sized},split[cpic][cs1]"));
    }
    let shape = format!("[cs1]{once},format=gray,geq=lum='255*clip(0.5-({edge})\\,0\\,1)'");
    g.push(match person {
        None => format!("{shape}[cshape]"),
        Some(p) => {
            let (most, last) = if line > 0.0 { ("[cwho];[cwho][cline2]blend=all_mode=lighten", "[cseen]") } else { ("", "[cseen]") };
            format!("{p}{most}{last};{shape}[cwhole];[cseen][cwhole]blend=all_mode=multiply[cshape]")
        }
    });
    g.push(format!("{pic}[cshape]alphamerge[cam]"));
    g.join(";")
}

/// the camera's own size in mpv's graph: as it is, unless the picture over it is narrower
fn packed_size(cam: &Cam, pic: (u32, u32)) -> (u32, u32) {
    let k = (pic.0 as f64 / cam.w as f64).min(1.0);
    (even(cam.w as f64 * k).max(2).min(pic.0 & !1), even(cam.h as f64 * k).max(2))
}

/// mpv's `lavfi-complex`: under `base`, a graph that ends in `[vo]` with a picture of `pic` pixels, comes the camera (and its cut-out)
pub fn packed(base: &str, l: &Look, cam: &Cam, pic: (u32, u32)) -> String {
    let ((w, h), (cw, ch)) = (pic, packed_size(cam, pic));
    let mask = cam.mask.filter(|_| l.cut);
    let sized = |i: usize| format!("[vid{}]scale={cw}:{ch}:force_original_aspect_ratio=increase,crop={cw}:{ch},setsar=1,format=yuv420p", i + 1);
    let mut g = base.replace("[vo]", "[vgame]");
    let high = h + ch * if mask.is_some() { 2 } else { 1 };
    g += &format!(";[vgame]format=yuv420p,pad={w}:{high}:0:0[vroom];{}[vcam];[vroom][vcam]overlay=0:{h}[{}]", sized(cam.index), if mask.is_some() { "vtwo" } else { "vo" });
    if let Some(m) = mask {
        g += &format!(";{}[vmask];[vtwo][vmask]overlay=0:{}[vo]", sized(m), h + ch);
    }
    g
}

/// mpv's `vf` for that: the camera from below to where it stands
pub fn laid(l: &Look, cam: &Cam, pic: (u32, u32)) -> String {
    let ((w, h), (cw, ch), (x, y, tw, th)) = (pic, packed_size(cam, pic), place(l, cam, pic));
    let cut = l.cuts(cam);
    let mask = if cut { format!(";[c]crop={cw}:{ch}:0:{}[clow2]", h + ch) } else { String::new() };
    format!("lavfi=[format=yuv420p,split={}[a][b]{};[a]crop={w}:{h}:0:0[game];[b]crop={cw}:{ch}:0:{h}[clow]{mask};{};[game][cam]overlay={x}:{y}:format=auto]",
        if cut { 3 } else { 2 }, if cut { "[c]" } else { "" }, dress(l, (tw, th), "[clow]", cut.then_some("[clow2]")))
}

/// mpv's `vf` while you move the camera: the picture without it
pub fn bare((w, h): (u32, u32)) -> String { format!("lavfi=[format=yuv420p,crop={w}:{h}:0:0]") }

/// The camera to be made part of the picture, and how big that picture is
#[derive(Clone, Debug, PartialEq)]
pub struct Put { pub cam: Cam, pub look: Look, pub pic: (u32, u32) }
impl Put {
    /// it shows somewhere in [a, b]
    pub fn in_part(&self, a: f64, b: f64) -> bool { self.look.on && self.cam.in_part(a, b) }
    /// ffmpeg: `base` (a graph that ends in `[vo]`) with the camera over it
    pub fn burn(&self, base: &str, a: f64) -> String {
        let (x, y, w, h) = place(&self.look, &self.cam, self.pic);
        // its next picture may come up to 1/15 s later than the game's: a still is taken from the very first one
        let first = if self.cam.from <= a { "setpts='if(eq(N\\,0)\\,0\\,PTS)'," } else { "" };
        let input = |i: usize| format!("[0:v:{i}]{first}");
        let mask = self.cam.mask.filter(|_| self.look.cut).map(input);
        format!("{};{};[vgame][cam]overlay={x}:{y}:format=auto:eof_action=pass[vo]", base.replace("[vo]", "[vgame]"),
            dress(&self.look, (w, h), &input(self.cam.index), mask.as_deref()))
    }
}

// ---------- what is kept about a clip ----------

fn side(clip: &Path) -> Option<PathBuf> {
    Some(crate::library::find_clips_dir().join(".thumbs").join(format!("{}.cam.json", clip.file_stem()?.to_string_lossy())))
}
/// how the camera looks in `clip` (reads a small file)
pub fn look_of(clip: &Path, cam: &Cam) -> Look {
    let kept = side(clip).and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    match kept {
        Some(v) => Look { on: v["on"].as_bool().unwrap_or(true), ..Look::of(v["look"].as_str().unwrap_or(&cam.look)) },
        None => Look::of(&cam.look),
    }
}
fn keep(clip: &Path, l: &Look) {
    let (Some(f), t) = (side(clip), serde_json::json!({ "on": l.on, "look": l.text() }).to_string()) else { return };
    std::thread::spawn(move || {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, t);
    });
}
/// a copy of `from` that still has the camera looks the same
pub fn copied(from: &Path, to: &Path) {
    if let (Some(a), Some(b)) = (side(from), side(to)) {
        let _ = std::fs::copy(a, b);
    }
}

// ---------- the open clip ----------

/// the camera of the clip in the player (pl_mons.rs keeps it with the monitors)
#[derive(Clone, Debug, PartialEq)]
pub struct Here { pub cam: Cam, pub look: Look }
impl Here {
    /// only the person shows
    pub fn cuts(&self) -> bool { self.look.cuts(&self.cam) }
    pub fn radius(&self, least: f64) -> f64 { radius(self.look.shape, least) }
    /// ffmpeg: the person alone, ends in `[vo]`, and how big that is. `colours` = how the clip's are written
    pub fn alone(&self, colours: &str) -> (String, (u32, u32)) {
        let c = &self.cam;
        let (w, h) = (even(c.w as f64), even(c.h as f64));
        let s = if self.look.circle() { (w.min(h), w.min(h)) } else { (w, h) };
        // (both start at once: a cut-out that comes a picture later would leave the first one whole)
        let input = |i: usize| format!("[0:v:{i}]setpts='if(eq(N\\,0)\\,0\\,PTS)',");
        (format!("{};[cam]scale=in_color_matrix={colours},format=bgra[vo]", dress(&self.look, s, &input(c.index), Some(&input(c.mask.unwrap_or(c.index))))), s)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Grip { Move, Corner(bool, bool) } // right, bottom
struct Drag {
    grip: Grip,
    /// where the mouse went down, and where the camera stood, in pixels of the picture
    at: (f64, f64),
    was: (f64, f64, f64, f64),
    look: Look,
    /// how it looks now; mpv gets that when the mouse lets go (pl_camlift.rs shows it until then)
    now: Option<Look>,
}
thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
    /// the line around it is on the video
    static LINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// the picture in mpv's window: how many pixels of the window one pixel of it takes, and where its left top corner is
pub struct View { pub k: f64, pub x: f64, pub y: f64, pub w: f64, pub h: f64 }
pub fn view(m: &crate::mpv::Mpv, pic: (u32, u32)) -> Option<View> {
    let (w, h) = (m.val_f64("osd-width")?, m.val_f64("osd-height")?);
    if w < 2.0 || h < 2.0 { return None }
    let (z, px, py) = crate::pl_zoom::now();
    let k = (w / pic.0 as f64).min(h / pic.1 as f64) * z;
    let (vw, vh) = (pic.0 as f64 * k, pic.1 as f64 * k);
    Some(View { k, x: w / 2.0 + px * vw - vw / 2.0, y: h / 2.0 + py * vh - vh / 2.0, w, h })
}
impl View {
    /// 0..1 of the video area to pixels of the picture
    fn pic(&self, fx: f32, fy: f32) -> (f64, f64) { ((fx as f64 * self.w - self.x) / self.k, (fy as f64 * self.h - self.y) / self.k) }
}

/// what the mouse would take at a place of the picture; `near` = how far from a corner still counts
fn grip((x, y): (f64, f64), b: (f64, f64, f64, f64), near: f64) -> Option<Grip> {
    let near = near.min(b.2 / 3.0).min(b.3 / 3.0);
    for (r, d) in [(true, true), (false, true), (true, false), (false, false)] {
        let (cx, cy) = (b.0 + if r { b.2 } else { 0.0 }, b.1 + if d { b.3 } else { 0.0 });
        if (x - cx).abs() <= near && (y - cy).abs() <= near { return Some(Grip::Corner(r, d)) }
    }
    (x >= b.0 && y >= b.1 && x < b.0 + b.2 && y < b.1 + b.3).then_some(Grip::Move)
}

/// the look after the mouse went from `d.at` to `to`
fn dragged(d: &Drag, to: (f64, f64), cam: &Cam, pic: (u32, u32)) -> Look {
    let (pw, ph, b) = (pic.0 as f64, pic.1 as f64, d.was);
    let mut l = d.look.clone();
    let (mx, my) = (to.0 - d.at.0, to.1 - d.at.1);
    match d.grip {
        Grip::Move => {
            // it holds on to the edges, and to the gap a new one has
            let hold = |v: f64, most: f64, gap: f64| [0.0, gap, most - gap, most, most / 2.0].into_iter().find(|s| (v - s).abs() < pw * 0.006).unwrap_or(v).clamp(0.0, most.max(0.0));
            let gap = pw * 0.015;
            (l.x, l.y) = (hold(b.0 + mx, pw - b.2, gap) / pw, hold(b.1 + my, ph - b.3, gap) / ph);
        }
        Grip::Corner(r, down) => {
            let k = b.3 / b.2;
            let (wx, wy) = (b.2 + if r { mx } else { -mx }, (b.3 + if down { my } else { -my }) / k);
            // the corner across stays where it is, so it can grow up to the edges on this side
            let room = if r { pw - b.0 } else { b.0 + b.2 }.min(if down { ph - b.1 } else { b.1 + b.3 } / k);
            let whole = if l.circle() { cam.w as f64 / cam.h as f64 } else { 1.0 };
            let w = wx.max(wy).min(room).max(LEAST * pw / whole);
            l.w = (w * whole / pw).clamp(LEAST, 1.0);
            (l.x, l.y) = (if r { b.0 } else { b.0 + b.2 - w }.max(0.0) / pw, if down { b.1 } else { b.1 + b.3 - w * k }.max(0.0) / ph);
        }
    }
    l
}

fn placed(h: &Here, pic: (u32, u32)) -> (f64, f64, f64, f64) {
    let (x, y, w, hi) = place(&h.look, &h.cam, pic);
    (x as f64, y as f64, w as f64, hi as f64)
}

/// the line around it while the mouse is on it. mpv draws it: on Windows nothing else can be over the video.
fn line(m: &crate::mpv::Mpv, b: Option<((f64, f64, f64, f64), &View)>) {
    let Some((b, v)) = b else {
        if LINE.with(|l| l.replace(false)) {
            crate::edui::ov_soon(m, &["osd-overlay", "64", "none", ""]);
        }
        return;
    };
    let (x, y, w, h) = (v.x + b.0 * v.k, v.y + b.1 * v.k, b.2 * v.k, b.3 * v.k);
    let mut ev = vec![];
    handles(&mut ev, (x, y, w, h));
    LINE.with(|l| l.set(true));
    crate::edui::ov_soon(m, &["osd-overlay", "64", "ass-events", &ev.join("\n"), &format!("{:.0}", v.w), &format!("{:.0}", v.h), "0", "no", "no"]);
}
/// a line around something you can drag, with its four corners (pl_keys.rs too)
pub fn handles(ev: &mut Vec<String>, (x, y, w, h): (f64, f64, f64, f64)) {
    ev.extend([crate::edrender::outline(x, y, w, h, "&H000000&", 2.5), crate::edrender::outline(x, y, w, h, "&HFFFFFF&", 1.5)]);
    for (cx, cy) in [(x, y), (x + w, y), (x, y + h), (x + w, y + h)] {
        ev.push(crate::edrender::rect(cx - 6.0, cy - 6.0, 12.0, 12.0, "&H000000&", 0x30));
        ev.push(crate::edrender::rect(cx - 4.5, cy - 4.5, 9.0, 9.0, "&HFFFFFF&", 0));
    }
}

fn cursor(g: Option<Grip>) -> i32 {
    match g {
        None => 0,
        Some(Grip::Move) => 1,
        Some(Grip::Corner(r, d)) if r == d => 2,
        Some(Grip::Corner(..)) => 3,
    }
}

/// what of it the mouse is on; `f` also gets where that is in the picture
fn under(fx: f32, fy: f32, f: impl FnOnce(&crate::mpv::Mpv, &Here, (u32, u32), (f64, f64), Option<Grip>, &View)) -> Option<Grip> {
    let (h, pic) = crate::pl_mons::cam_seen()?;
    let mut got = None;
    crate::pl_mons::with_mpv(|m| {
        let Some(v) = view(m, pic) else { return };
        let (at, b) = (v.pic(fx, fy), placed(&h, pic));
        got = grip(at, b, 13.0 / v.k);
        f(m, &h, pic, at, got, &v);
    });
    got
}

fn moved(fx: f32, fy: f32) {
    let Some((h, pic)) = crate::pl_mons::cam_seen() else { return };
    DRAG.with(|d| {
        let Some(d) = &mut *d.borrow_mut() else { return };
        crate::pl_mons::with_mpv(|m| {
            let Some(v) = view(m, pic) else { return };
            let look = dragged(d, v.pic(fx, fy), &h.cam, pic);
            let at = placed(&Here { look: look.clone(), cam: h.cam.clone() }, pic);
            crate::pl_camlift::to(m, &h, pic, d.was, at, &v);
            line(m, Some((at, &v)));
            d.now = Some(look);
        });
    });
}
fn dropped() {
    let Some(Drag { now: Some(look), .. }) = DRAG.with(|d| d.borrow_mut().take()) else { return };
    crate::pl_mons::cam_look(look.clone());
    if !crate::pl_camlift::drop_it() { crate::pl_mons::cam_send(); }
    keep(&crate::pl_mons::open_clip(), &look);
}

/// `clip` with the person cut out of its camera as one more picture, into `out` (echo-core's camcut.rs)
pub fn cut_out(clip: &Path, cam: &Cam, out: &Path, tick: &dyn Fn(f64)) -> Result<(), String> {
    #[cfg(windows)]
    return echo_core::camcut::cut(clip, cam.index, (cam.w, cam.h), out, tick);
    #[cfg(not(windows))]
    {
        let _ = (clip, cam, out, tick);
        Err("This only works on Windows".into())
    }
}
/// it wasn't made: the switch is off again
pub fn cut_failed(a: &AppWindow, clip: &Path) {
    if crate::pl_mons::open_clip() == clip {
        change(a, |_, l, _| Look { cut: false, ..l });
    }
}
/// the clip was opened: new ones may want their background gone. Not while it was recorded, that would cost the game pictures.
pub fn opened(a: &AppWindow) {
    if crate::pl_mons::cam_here().is_some_and(|h| h.look.on && h.look.cut && h.cam.mask.is_none()) {
        a.global::<Play>().invoke_act("cutcam".into());
    }
}

/// the switches and buttons follow what the clip has
pub fn show(a: &AppWindow) {
    let g = a.global::<MyCam>();
    let h = crate::pl_mons::cam_here();
    g.set_there(h.is_some());
    let Some(Here { look, .. }) = h else { return };
    g.set_on(look.on);
    g.set_shape(look.shape as i32);
    g.set_border(look.border as i32);
    g.set_colour(COLOURS.iter().position(|c| *c == look.colour).map_or(-1, |i| i as i32));
    g.set_cut(look.cut);
}
/// the border's colours, as in ui/cam.slint
const COLOURS: [&str; 6] = ["ffffff", "000000", "a855f7", "3b82f6", "22c55e", "ef4444"];

/// a circle is as wide as the camera is high: it stays around the same middle
fn reshaped(l: &Look, shape: Shape, cam: &Cam, pic: (u32, u32)) -> Look {
    let was = place(l, cam, pic);
    let mut n = Look { shape, ..l.clone() };
    let is = place(&n, cam, pic);
    n.x = ((was.0 as f64 + (was.2 as f64 - is.2 as f64) / 2.0) / pic.0 as f64).clamp(0.0, 1.0);
    n.y = ((was.1 as f64 + (was.3 as f64 - is.3 as f64) / 2.0) / pic.1 as f64).clamp(0.0, 1.0);
    n
}

fn change(a: &AppWindow, f: impl FnOnce(&Cam, Look, (u32, u32)) -> Look) {
    let Some(h) = crate::pl_mons::cam_here() else { return };
    let look = f(&h.cam, h.look, crate::pl_mons::cam_pic());
    crate::pl_camlift::stop();
    crate::pl_mons::cam_look(look.clone());
    crate::pl_mons::cam_send();
    show(a);
    keep(&crate::pl_mons::open_clip(), &look);
}

pub fn wire(app: &AppWindow) {
    let g = app.global::<MyCam>();
    g.on_hover(|fx, fy| cursor(under(fx, fy, |m, h, pic, _, got, v| {
        line(m, got.map(|_| (placed(h, pic), v)));
        if got.is_some() { crate::pl_camlift::ready(m, h); }
    })));
    g.on_leave(|| if DRAG.with(|d| d.borrow().is_none()) { crate::pl_mons::with_mpv(|m| line(m, None)) });
    g.on_grab(|fx, fy| {
        under(fx, fy, |_, h, pic, at, got, _| {
            let d = got.map(|grip| Drag { grip, at, was: placed(h, pic), look: h.look.clone(), now: None });
            DRAG.with(|x| *x.borrow_mut() = d);
        }).is_some()
    });
    g.on_drag(moved);
    g.on_drop(dropped);
    let w = app.as_weak();
    g.on_set(move |what, v| {
        let Some(a) = w.upgrade() else { return };
        change(&a, |cam, l, pic| match what.as_str() {
            "on" => Look { on: v != 0, ..l },
            "shape" => reshaped(&l, match v { 1 => Shape::Round, 2 => Shape::Circle, _ => Shape::Box }, cam, pic),
            "border" => Look { border: v.clamp(0, 2) as u8, ..l },
            "colour" => Look { colour: COLOURS[(v.max(0) as usize).min(COLOURS.len() - 1)].into(), border: l.border.max(1), ..l },
            "cut" => Look { cut: v != 0, ..l },
            _ => l,
        });
        if what == "cut" && v != 0 { opened(&a); }
    });
    let w = app.as_weak();
    g.on_act(move |what| {
        let (Some(a), Some(h)) = (w.upgrade(), crate::pl_mons::cam_here()) else { return };
        match what.as_str() {
            // the next clips start like this one
            "new" => match crate::settings::Store::load().write(&[("cam_look", h.look.text().into())]) {
                Ok(()) => {
                    crate::toast(&a, "New clips show your camera like this");
                    std::thread::spawn(crate::rec_core::apply_settings_now);
                }
                Err(e) => crate::toast(&a, e),
            },
            "save" => {
                crate::pl_mons::bake(true);
                a.global::<Play>().invoke_trim_save();
                crate::pl_mons::bake(false);
            }
            "remove" => a.global::<Play>().invoke_act("dropcam".into()),
            _ => {}
        }
    });
}

/// the monitors as one picture: how big it is
pub fn size_of(mons: &[Mon], on: &[usize]) -> (u32, u32) {
    let t = crate::pl_mons::tiles(mons, on);
    (t.iter().map(|q| q.1 + q.3).max().unwrap_or(2), t.iter().map(|q| q.2 + q.4).max().unwrap_or(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(name: &str, w: u32, h: u32) -> VideoTrack { VideoTrack { name: name.into(), w, h, from: 0.0, to: f64::INFINITY } }
    fn cam() -> Cam { split(&[t("Game||0,0,1920,1080", 1920, 1080), t("Camera|", 1280, 720)]).1.unwrap() }

    #[test]
    fn cam_is_told_from_the_monitors() {
        let all = [t("Monitor 1|X|0,0,1920,1080", 1920, 1080), t("Monitor 2|X|1920,0,1920,1080", 1920, 1080), t("Camera|0.1,0.2,0.3,circle,1,ff0000,0", 1280, 720), t("CameraMask|", 1280, 720)];
        let (m, c) = split(&all);
        let c = c.unwrap();
        assert_eq!((m.len(), c.index, c.mask, c.look.as_str()), (2, 2, Some(3), "0.1,0.2,0.3,circle,1,ff0000,0"));
        assert_eq!(split(&all[..2]).1, None);
        assert_eq!(split(&all[2..3]).1, None, "a file with nothing but a camera is a plain clip");
        assert!(split(&[t("Camera|", 2, 2), t("Monitor 1", 2, 2)]).0.len() == 2, "only after the monitors");
    }

    #[test]
    fn cam_look_survives_being_written_down() {
        let l = Look { x: 0.1, y: 0.2, w: 0.3, shape: Shape::Circle, border: 2, colour: "a855f7".into(), cut: true, on: true };
        assert_eq!(Look::of(&l.text()), l);
        assert_eq!(Look::of(""), Look::default());
        assert_eq!(Look::of("9,-1,nan,star,7,zzz'];,1").colour, "ffffff", "only a colour gets into a filter");
        let l = Look::of("9,-1,nan,star,7");
        assert_eq!((l.x, l.y, l.w, l.shape, l.border), (1.0, 0.0, 0.22, Shape::Box, 2));
    }

    #[test]
    fn cam_goes_to_the_corner_that_was_picked() {
        assert_eq!(spot("").0, "br", "where it is from the start");
        for look in ["", "0.4,0.4,0.3,circle,2,a855f7,0", "0.1,0.5,0.15,round,1,ffffff,1"] {
            for c in ["tl", "tr", "bl", "br"] {
                let t = in_corner(look, c);
                assert_eq!(spot(&t).0, c);
                let (a, b) = (Look::of(look), Look::of(&t));
                assert_eq!(Look { x: 0.0, y: 0.0, ..a }, Look { x: 0.0, y: 0.0, ..b.clone() }, "only its place changes");
                let (x, y, w, h) = place(&b, &cam(), (1920, 1080));
                assert_eq!((x + w / 2 > 960, y + h / 2 > 540), (c.ends_with('r'), c.starts_with('b')));
                let gap = |v: u32, n: u32, all: u32| v.min(all - v - n) as i32;
                assert!((gap(x, w, 1920) - 29).abs() < 4 && (gap(y, h, 1080) - 29).abs() < 4, "{c} {look}: {x} {y} {w} {h}");
            }
        }
        assert_eq!(spot("0.4,0.4,0.3,box,0,ffffff,0").0, "", "a place of its own");
    }

    #[test]
    fn cam_always_stands_inside_the_picture() {
        for pic in [(1920, 1080), (1080, 1920), (1366, 768), (320, 200)] {
            for look in ["1,1,1,box", "1,1,1,circle", "0,0,0.06,round", "0.5,0.9,0.4,circle", ""] {
                let (x, y, w, h) = place(&Look::of(look), &cam(), pic);
                assert!(x + w <= pic.0 && y + h <= pic.1 && [x, y, w, h].iter().all(|v| v % 2 == 0) && w >= 16 && h >= 16, "{look} in {pic:?}: {x} {y} {w} {h}");
            }
        }
        assert_eq!(place(&Look::default(), &cam(), (1920, 1080)), (1468, 810, 422, 238));
        let (_, _, w, h) = place(&Look::of("0,0,0.22,circle"), &cam(), (1920, 1080));
        assert_eq!((w, h), (238, 238));
    }

    #[test]
    fn cam_follows_the_mouse() {
        let (c, pic) = (cam(), (1920, 1080));
        let l = Look::of("0.5,0.5,0.2");
        let h = Here { cam: c.clone(), look: l.clone() };
        let b = placed(&h, pic);
        let at = |grip, mx: f64, my: f64| place(&dragged(&Drag { grip, at: (1000.0, 600.0), was: b, look: l.clone(), now: None }, (1000.0 + mx, 600.0 + my), &c, pic), &c, pic);
        assert_eq!(at(Grip::Move, 100.0, -50.0), (1060, 490, 384, 216));
        let edge = at(Grip::Move, 5000.0, 5000.0);
        assert_eq!((edge.0 + edge.2, edge.1 + edge.3), pic, "not out of the picture");
        // a corner: the one across stays
        assert_eq!(at(Grip::Corner(true, true), 96.0, 0.0), (960, 540, 480, 270));
        let up = at(Grip::Corner(false, false), -96.0, 0.0);
        assert_eq!((up.0 + up.2, up.1 + up.3), (960 + 384, 540 + 216));
        let most = at(Grip::Corner(true, true), 9000.0, 9000.0);
        assert!(most.0 == 960 && most.0 + most.2 <= 1920 && most.1 + most.3 <= 1080, "{most:?}");
        // what the mouse takes
        assert!(grip((960.0, 540.0), b, 13.0) == Some(Grip::Corner(false, false)) && grip((1100.0, 640.0), b, 13.0) == Some(Grip::Move) && grip((10.0, 10.0), b, 13.0).is_none());
        // a circle around the same middle
        let r = place(&reshaped(&l, Shape::Circle, &c, pic), &c, pic);
        assert!((r.0 + r.2 / 2).abs_diff(960 + 192) <= 2 && r.2 == r.3, "{r:?}");
    }

    #[test]
    fn cam_graphs_keep_mpvs_one_while_it_moves() {
        let (c, pic) = (Cam { mask: Some(2), ..cam() }, (1920, 1080));
        let (a, b) = (Look::default(), Look::of("0,0,0.4,circle,2,ff0000"));
        assert_eq!(packed("[vid1]null[vo]", &a, &c, pic), packed("[vid1]null[vo]", &b, &c, pic));
        assert!(laid(&a, &c, pic) != laid(&b, &c, pic));
        assert!(!packed("[vid1]null[vo]", &a, &c, pic).contains("[vid3]"));
        assert!(packed("[vid1]null[vo]", &Look { cut: true, ..a }, &c, pic).contains("[vid3]"));
    }

    /// ffmpeg makes what was asked: a red camera over a blue game, in every shape; the corners of a round one stay blue
    #[test]
    fn cam_is_burnt_in_where_it_stands() {
        let ff = Path::new("ffmpeg");
        let dir = std::env::temp_dir().join(format!("echo-cam-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.mp4");
        let made = std::process::Command::new(ff).args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=blue:s=640x360:r=30:d=4", "-itsoffset", "1", "-f", "lavfi", "-i", "color=red:s=320x180:r=15:d=2",
            "-map", "0:v", "-map", "1:v", "-c:v", "libx264", "-bf", "0", "-metadata:s:v:1", "handler_name=Camera|0.5,0.5,0.25"]).arg(&src).output();
        if !made.is_ok_and(|o| o.status.success()) { return }
        let tracks = crate::pl_mons::inspect(ff, &src).unwrap();
        let (_, c) = split(&tracks);
        let c = c.unwrap();
        assert!((c.from - 1.0).abs() < 0.1 && (c.to - 3.0).abs() < 0.1, "{c:?}");
        // the pixel at (x, y) of the picture at `t`, as r, g, b
        let px = |look: &str, t: f64, x: u32, y: u32| {
            let put = Put { cam: c.clone(), look: Look::of(look), pic: (640, 360) };
            let g = format!("{};[vo]crop=2:2:{x}:{y}[p]", if put.in_part(t, t) { put.burn("[0:v:0]null[vo]", t) } else { "[0:v:0]null[vo]".into() });
            let o = std::process::Command::new(ff).args(["-v", "error", "-ss", &format!("{t}"), "-i"]).arg(&src)
                .args(["-filter_complex", &g, "-map", "[p]", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().unwrap();
            assert!(o.status.success() && o.stdout.len() >= 3, "{look}: {}", String::from_utf8_lossy(&o.stderr));
            let p = &o.stdout[..3];
            if p[0] > 180 && p[2] < 60 { 'r' } else if p[2] > 180 && p[0] < 60 { 'b' } else if p[1] > 100 && p[0] < 80 { 'g' } else { '?' }
        };
        // 320,180 .. 480,270
        assert_eq!((px("0.5,0.5,0.25", 2.03, 322, 182), px("0.5,0.5,0.25", 2.03, 310, 182), px("0.5,0.5,0.25", 2.03, 476, 266)), ('r', 'b', 'r'));
        assert_eq!((px("0.5,0.5,0.25", 0.5, 400, 220), px("0.5,0.5,0.25", 3.5, 400, 220)), ('b', 'b'), "only while it was on");
        assert_eq!((px("0.5,0.5,0.25,round", 2.0, 320, 180), px("0.5,0.5,0.25,round", 2.0, 400, 182)), ('b', 'r'));
        assert_eq!((px("0.5,0.5,0.25,circle", 2.0, 322, 182), px("0.5,0.5,0.25,circle", 2.0, 364, 224)), ('b', 'r'), "a circle of 90 x 90");
        assert_eq!((px("0.5,0.5,0.25,box,2,22c55e", 2.0, 322, 220), px("0.5,0.5,0.25,box,2,22c55e", 2.0, 400, 220)), ('g', 'r'));
        // the person alone (the left half of it) goes with the shapes and the border
        let src = dir.join("cut.mp4");
        let o = std::process::Command::new(ff).args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=blue:s=640x360:r=30:d=2", "-f", "lavfi", "-i", "color=red:s=320x180:r=15:d=2", "-f", "lavfi", "-i", "color=black:s=320x180:r=15:d=2,drawbox=w=160:h=180:c=white:t=fill",
            "-map", "0:v", "-map", "1:v", "-map", "2:v", "-c:v", "libx264", "-bf", "0", "-metadata:s:v:1", "handler_name=Camera|", "-metadata:s:v:2", "handler_name=CameraMask|"]).arg(&src).output().unwrap();
        assert!(o.status.success());
        let c = split(&crate::pl_mons::inspect(ff, &src).unwrap()).1.unwrap();
        assert_eq!(c.mask, Some(2));
        let row = |look: &str, at: [(u32, u32); 4]| -> String {
            let put = Put { cam: c.clone(), look: Look::of(look), pic: (640, 360) };
            at.iter().map(|(x, y)| {
                let g = format!("{};[vo]crop=2:2:{x}:{y}[p]", put.burn("[0:v:0]null[vo]", 1.0));
                let o = std::process::Command::new(ff).args(["-v", "error", "-ss", "1", "-i"]).arg(&src).args(["-filter_complex", &g, "-map", "[p]", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().unwrap();
                assert!(o.status.success() && o.stdout.len() >= 3, "{look}: {}", String::from_utf8_lossy(&o.stderr));
                match o.stdout[..3] { [r, _, b] if r > 180 && b < 60 => 'r', [r, _, b] if b > 180 && r < 60 => 'b', [r, g, _] if g > 100 && r < 80 => 'g', _ => '?' }
            }).collect()
        };
        // its corner, the person, beside the person, the far edge
        assert_eq!(row("0.5,0.5,0.25,box,0,ffffff,1", [(322, 182), (360, 224), (440, 224), (476, 224)]), "rrbb");
        assert_eq!(row("0.5,0.5,0.25,round,0,ffffff,1", [(320, 180), (360, 224), (440, 224), (476, 224)]), "brbb");
        assert_eq!(row("0.5,0.5,0.25,circle,0,ffffff,1", [(322, 182), (340, 224), (384, 224), (406, 224)]), "brbb");
        assert_eq!(row("0.5,0.5,0.25,circle,2,22c55e,1", [(322, 182), (340, 224), (384, 224), (407, 224)]), "brbg", "the border goes all around");
        assert_eq!(row("0.5,0.5,0.25,box,2,22c55e,1", [(322, 220), (360, 224), (440, 224), (477, 224)]), "grbg");
        let src = dir.join("src.mp4");
        // the whole clip through: it comes and goes, and the length stays
        let put = Put { cam: c.clone(), look: Look::of("0.5,0.5,0.25,round,1"), pic: (640, 360) };
        let out = dir.join("out.mp4");
        let o = std::process::Command::new(ff).args(["-v", "error", "-y", "-i"]).arg(&src).args(["-filter_complex", &put.burn("[0:v:0]null[vo]", 0.0), "-map", "[vo]", "-c:v", "libx264"]).arg(&out).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert!((crate::sheets::probe_dur(&out) - 4.0).abs() < 0.05);
        let _ = std::fs::remove_dir_all(dir);
    }
}
