//! Keys on clips in the player (1 Jan 2027, for Huss): drawn over the video, dragged, sized, hidden, and made part of the picture in what is
//! copied or saved with them. mpv draws them (osd-overlay): on Windows its picture covers everything the app itself draws there, which
//! is why the keys of before never showed in the player. The drawings are keydraw.rs', the file's are the same ones.
//! How they look is kept per clip in <thumbs>/<stem>.keylook.json; before anything was changed it's the setting for new clips.
use crate::keydraw::{self, Layer};
use crate::keys::{self, Ev};
use crate::pl_mons::Pick;
use crate::{AppWindow, MyKeys, Play};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// its number among mpv's overlays: 62 and 63 are the editor's, 64 is the line around your camera
const OVERLAY: &str = "65";
/// "Only what's pressed" is as wide as what is pressed: the box you drag is this wide (keys.slint's pixels)
const LOOSE: f64 = 230.0;

// ---------- what is kept about a clip ----------

fn side(clip: &Path) -> Option<PathBuf> {
    Some(crate::library::find_clips_dir().join(".thumbs").join(format!("{}.keylook.json", clip.file_stem()?.to_string_lossy())))
}
fn read_layer(t: &str) -> Option<Layer> {
    serde_json::from_str::<serde_json::Value>(t).ok().filter(|v| v.is_object()).map(|v| Layer::from_json(Some(&v)))
}
/// how the keys look in `clip` (reads a small file)
pub fn look_of(clip: &Path) -> Layer {
    side(clip).and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| read_layer(&t))
        .or_else(|| crate::rec_core::rec().and_then(|r| read_layer(&r.settings().keys_place)))
        .unwrap_or_default()
}
/// written at once: a Copy right after reads it
fn keep(clip: &Path, l: &Layer) {
    let Some(f) = side(clip) else { return };
    let _ = f.parent().map(std::fs::create_dir_all);
    let _ = std::fs::write(f, l.json().to_string());
}

/// The keys of a clip that was cut: `keep` are the parts that stay, joined
pub fn cut_notes(ev: &[Ev], keep: &[(f64, f64)]) -> Vec<Ev> {
    let (mut out, mut at): (Vec<Ev>, f64) = (vec![], 0.0);
    for &(a, b) in keep {
        let h = crate::ed_keys::held(ev, &crate::editor::Seg::new(a, b, 0.0));
        let mut part: Vec<Ev> = h.iter().flat_map(|k| [((k.1 + at) as f32, k.0, true), ((k.2 + at) as f32, k.0, false)]).collect();
        part.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.2.cmp(&y.2)));
        // held on across the cut: it isn't let go there
        for e in part {
            match out.iter().rposition(|o| o.1 == e.1).filter(|i| e.2 && !out[*i].2 && (out[*i].0 - e.0).abs() < 0.002) {
                Some(i) => { out.remove(i); }
                None => out.push(e),
            }
        }
        at += b - a;
    }
    out
}
/// `to` was made from the parts `keep` of `from` without the keys in its picture: it has them beside it, and they look the same
pub fn copied(from: &Path, to: &Path, keep: &[(f64, f64)]) {
    let thumbs = crate::library::find_clips_dir().join(".thumbs");
    let ev = cut_notes(&keys::read(from, &thumbs), keep);
    if ev.is_empty() { return }
    keys::save(to, &thumbs, &ev);
    if let (Some(a), Some(b)) = (side(from), side(to)) { let _ = std::fs::copy(a, b); }
}

// ---------- made part of the picture ----------

/// The keys to be drawn into the picture, and how big that picture is
#[derive(Clone, Debug, PartialEq)]
pub struct Burn { pub ev: Vec<Ev>, pub look: Layer, pub pic: (u32, u32) }
/// a picture of one moment needs a little time to be drawn in
fn till(a: f64, b: f64) -> f64 { b.max(a + 0.5) }

impl Burn {
    /// something of them shows in [a, b]
    pub fn in_part(&self, a: f64, b: f64) -> bool {
        self.look.on && (self.look.style() != "pressed" || !self.held(a, b).is_empty())
    }
    fn held(&self, a: f64, b: f64) -> Vec<keydraw::Held> { crate::ed_keys::held(&self.ev, &crate::editor::Seg::new(a, till(a, b), 0.0)) }
    /// the script libass draws them from, for [a, b] of the clip
    fn script(&self, a: f64, b: f64) -> String {
        let (w, h) = self.pic;
        let mut out = crate::edrender::ass_head(w, h);
        for (from, to, d) in keydraw::timed(self.look.style(), &self.look, &self.held(a, b), till(a, b) - a, w as f64, h as f64) {
            out += &format!("Dialogue: 0,{},{},C,,0,0,0,,{d}\n", crate::edrender::ass_time(from), crate::edrender::ass_time(to));
        }
        out
    }
    /// ffmpeg: `base` (a graph that ends in `[vo]`) with the keys over it. The script is a file in the temp folder, named after what's in it
    pub fn burn(&self, base: &str, a: f64, b: f64) -> String {
        use std::hash::{Hash, Hasher};
        let text = self.script(a, b);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        let dir = std::env::temp_dir().join("hussecho-keys");
        let _ = std::fs::create_dir_all(&dir);
        let day = std::time::Duration::from_secs(24 * 3600);
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > day)) { let _ = std::fs::remove_file(f.path()); }
        }
        let f = dir.join(format!("{:016x}.ass", h.finish()));
        // not written: ffmpeg says it can't find it, and the copy says it failed instead of coming without its keys
        let _ = std::fs::write(&f, text);
        format!("{};[vkeys]{}[vo]", base.replace("[vo]", "[vkeys]"), crate::edrender::ass_filter(&f))
    }
}
/// What a copy of `clip` needs for its keys: none when it has none or they are hidden. `pic` = the picture of a clip with only one
pub fn burn_of(clip: &Path, pick: Option<&Pick>, pic: (u32, u32)) -> Option<Burn> {
    let look = look_of(clip);
    if !look.on { return None }
    let ev = keys::read(clip, &crate::library::find_clips_dir().join(".thumbs"));
    let pic = pick.filter(|p| !p.mons.is_empty()).map_or(pic, |p| crate::pl_cam::size_of(&p.mons, &p.on));
    (!ev.is_empty() && pic.0 > 1 && pic.1 > 1).then_some(Burn { ev, look, pic })
}
/// `pick` with them; a clip with one picture gets one for them
pub fn onto(pick: Option<Pick>, burn: Option<Burn>) -> Option<Pick> {
    let Some(b) = burn else { return pick };
    let mut p = pick.unwrap_or(Pick { mons: vec![], on: vec![0], cam: None, hid: false, keys: None });
    p.keys = Some(b);
    Some(p)
}

// ---------- the open clip ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip { Move, Corner(bool, bool) }
#[derive(Clone, Debug)]
pub struct Drag { pub grip: Grip, pub at: (f64, f64), pub was: Box4, pub look: Layer }
pub type Box4 = (f64, f64, f64, f64);

#[derive(Default)]
struct Here {
    clip: PathBuf,
    ev: Rc<Vec<Ev>>,
    look: Layer,
    /// its look by name (the setting is read once per clip)
    style: &'static str,
    /// the picture's size, mpv's area and the moment, as mpv said last: asking it waits for it
    pic: (f64, f64),
    area: (f64, f64),
    t: f64,
    /// the mouse is on them
    over: bool,
    drag: Option<Drag>,
    /// what mpv draws now
    last: String,
    /// the editor has the clip
    alone: bool,
    /// Save copy makes them part of the picture this time
    bake: bool,
}
thread_local! { static HERE: RefCell<Here> = RefCell::new(Here::default()); }

impl Here {
    fn shows(&self) -> bool { !self.ev.is_empty() && self.look.on && !self.alone && self.pic.0 > 1.0 && self.area.0 > 1.0 }
    /// where the picture is in mpv's area: a pixel of it in pixels of that, its left top corner
    fn view(&self) -> (f64, f64, f64) {
        let (z, px, py) = crate::pl_zoom::now();
        let k = (self.area.0 / self.pic.0).min(self.area.1 / self.pic.1) * z;
        let (vw, vh) = (self.pic.0 * k, self.pic.1 * k);
        (k, self.area.0 / 2.0 + px * vw - vw / 2.0, self.area.1 / 2.0 + py * vh - vh / 2.0)
    }
    /// 0..1 of the video area to pixels of the picture
    fn to_pic(&self, fx: f32, fy: f32) -> (f64, f64) {
        let (k, x, y) = self.view();
        ((fx as f64 * self.area.0 - x) / k, (fy as f64 * self.area.1 - y) / k)
    }
    fn frame(&self) -> Box4 { frame(self.style, &self.look, self.pic) }
}

/// the box the mouse takes, in pixels of the picture
pub fn frame(style: &str, l: &Layer, pic: (f64, f64)) -> Box4 {
    let (wide, high) = (if style == "pressed" { LOOSE } else { keydraw::wide(style, &[]) }, keydraw::high(style));
    let p = keydraw::pen(l, pic.0, pic.1, wide, high);
    (p.x, p.y, wide * p.u, high * p.u)
}

pub fn grip((x, y): (f64, f64), b: Box4, near: f64) -> Option<Grip> {
    let near = near.min(b.2 / 3.0).min(b.3 / 2.5);
    for (r, d) in [(true, true), (false, true), (true, false), (false, false)] {
        let (cx, cy) = (b.0 + if r { b.2 } else { 0.0 }, b.1 + if d { b.3 } else { 0.0 });
        if (x - cx).abs() <= near && (y - cy).abs() <= near { return Some(Grip::Corner(r, d)) }
    }
    (x >= b.0 && y >= b.1 && x < b.0 + b.2 && y < b.1 + b.3).then_some(Grip::Move)
}

/// how they are after the mouse went from `d.at` to `to`
pub fn dragged(d: &Drag, to: (f64, f64), pic: (f64, f64)) -> Layer {
    let (b, mut l) = (d.was, d.look);
    let (mx, my) = (to.0 - d.at.0, to.1 - d.at.1);
    let part = |v: f64, room: f64| if room > 0.5 { (v / room).clamp(0.0, 1.0) } else { 0.0 };
    match d.grip {
        Grip::Move => {
            // it holds on to the edges, a small gap and the middle, like your camera
            let gap = pic.0 * 0.015;
            let hold = |v: f64, most: f64| [0.0, gap, most - gap, most, most / 2.0].into_iter().find(|s| (v - s).abs() < pic.0 * 0.006).unwrap_or(v);
            let (rx, ry) = (pic.0 - b.2, pic.1 - b.3);
            l.at = Some((part(hold(b.0 + mx, rx), rx), part(hold(b.1 + my, ry), ry)));
        }
        Grip::Corner(r, down) => {
            let (wx, wy) = (b.2 + if r { mx } else { -mx }, (b.3 + if down { my } else { -my }) * b.2 / b.3);
            let room = if r { pic.0 - b.0 } else { b.0 + b.2 }.min(if down { pic.1 - b.1 } else { b.1 + b.3 } * b.2 / b.3);
            let k = (wx.max(wy).min(room) / b.2).clamp(keydraw::SIZES.0 / l.size, keydraw::SIZES.1 / l.size);
            l.size = (l.size * k).clamp(keydraw::SIZES.0, keydraw::SIZES.1);
            let (w, h) = (b.2 * k, b.3 * k);
            let (x, y) = (if r { b.0 } else { b.0 + b.2 - w }, if down { b.1 } else { b.1 + b.3 - h });
            l.at = Some((part(x, pic.0 - w), part(y, pic.1 - h)));
        }
    }
    l
}

/// tells mpv what to draw, when that is something else than before
fn draw(m: &crate::mpv::Mpv) {
    HERE.with(|h| {
        let h = &mut *h.borrow_mut();
        let mut ev: Vec<String> = vec![];
        if h.shows() {
            let (k, x, y) = h.view();
            // drawn at the size it has on the screen, so its lines are as sharp as they can be
            let (w, hh) = (h.pic.0 * k, h.pic.1 * k);
            let held = now_held(&h.ev, h.t);
            let mut d = keydraw::still(h.style, &h.look, &held, h.t, w, hh);
            // nothing pressed right now: a few keys, so you see what you move
            if d.is_empty() && h.over { d = keydraw::still(h.style, &h.look, &[(0, h.t - 2.0, h.t + 1.0), (5, h.t - 1.0, h.t + 1.0), (16, h.t - 0.5, h.t + 1.0)], h.t, w, hh); }
            ev.extend(d.iter().map(|s| keydraw::shifted(s, x, y)));
            if h.over {
                let b = h.frame();
                crate::pl_cam::handles(&mut ev, (x + b.0 * k, y + b.1 * k, b.2 * k, b.3 * k));
            }
        }
        let text = ev.join("\n");
        let sig = if text.is_empty() { String::new() } else { format!("{}x{}\n{text}", h.area.0, h.area.1) };
        if sig == h.last { return }
        if text.is_empty() {
            crate::edui::ov_soon(m, &["osd-overlay", OVERLAY, "none", ""]);
        } else {
            crate::edui::ov_soon(m, &["osd-overlay", OVERLAY, "ass-events", &text, &format!("{:.0}", h.area.0), &format!("{:.0}", h.area.1), "0", "no", "no"]);
        }
        h.last = sig;
    });
}
/// the notes around a moment: a long recording has thousands, and this runs for each picture
fn now_held(ev: &[Ev], t: f64) -> Vec<keydraw::Held> {
    let (mut down, mut out) = ([None::<f64>; keys::COUNT], vec![]);
    for e in ev.iter().take_while(|e| e.0 as f64 <= t) {
        let i = e.1 as usize;
        if i >= keys::COUNT { continue }
        if e.2 { down[i] = down[i].or(Some(e.0 as f64)); } else if let Some(a) = down[i].take() {
            if e.0 as f64 >= t - keys::SPAN as f64 - 0.1 { out.push((e.1, a, e.0 as f64)); }
        }
    }
    out.extend(down.iter().enumerate().filter_map(|(i, d)| d.map(|a| (i as u8, a, f64::MAX))));
    out
}

fn redraw() { crate::pl_mons::with_mpv(draw); }

/// each picture while it plays, and every look at mpv (main.rs). `look` = also ask mpv how big everything is
pub fn tick(m: &crate::mpv::Mpv, t: f64, look: bool) {
    let none = HERE.with(|h| {
        let mut h = h.borrow_mut();
        h.t = t;
        if h.ev.is_empty() { return h.last.is_empty() }
        if look || h.area.0 < 2.0 || h.pic.0 < 2.0 {
            let two = |a: &str, b: &str| Some((m.val_f64(a)?, m.val_f64(b)?));
            if let Some(v) = two("osd-width", "osd-height") { h.area = v; }
            if let Some(v) = two("dwidth", "dheight") { h.pic = v; }
        }
        false
    });
    if !none { draw(m); }
}

/// a clip opened in the player
pub fn opened(a: &AppWindow, clip: &Path, thumbs: &Path) {
    let (ev, look) = (keys::read(clip, thumbs), look_of(clip));
    HERE.with(|h| {
        let mut h = h.borrow_mut();
        // `last` stays: mpv may still draw the clip before's
        *h = Here { clip: clip.to_path_buf(), ev: Rc::new(ev), look, style: look.style(), last: std::mem::take(&mut h.last), ..Here::default() };
    });
    show(a);
    redraw();
}
pub fn closed() {
    HERE.with(|h| { let mut h = h.borrow_mut(); *h = Here { last: std::mem::take(&mut h.last), ..Here::default() }; });
    redraw();
}
/// another mpv, or its overlays are gone: it is told everything anew
pub fn forgotten() { HERE.with(|h| h.borrow_mut().last.clear()); }
/// the editor takes the player, and draws the keys of its edit itself
pub fn alone(a: &AppWindow) {
    HERE.with(|h| { let mut h = h.borrow_mut(); (h.alone, h.over, h.drag) = (true, false, None); });
    show(a);
    redraw();
}
pub fn renamed(from: &Path, to: &Path) {
    HERE.with(|h| { let mut h = h.borrow_mut(); if h.clip == from { h.clip = to.to_path_buf(); } });
}
/// what Save copy makes part of the picture, when it was asked to
pub fn baked(clip: &Path, pick: Option<Pick>) -> Option<Pick> {
    if !HERE.with(|h| { let h = h.borrow(); h.bake && h.clip == clip }) { return pick }
    seen(clip, pick.or_else(|| crate::pl_mons::whole(clip)))
}
/// a copy, a picture or a GIF of the open clip, as the player shows it
pub fn seen(clip: &Path, pick: Option<Pick>) -> Option<Pick> {
    let pic = HERE.with(|h| { let h = h.borrow(); (h.clip == clip && !h.alone).then_some((h.pic.0 as u32, h.pic.1 as u32)) });
    let Some(pic) = pic else { return pick };
    let b = burn_of(clip, pick.as_ref(), pic);
    onto(pick, b)
}

fn show(a: &AppWindow) {
    HERE.with(|h| {
        let h = h.borrow();
        let g = a.global::<MyKeys>();
        g.set_there(!h.ev.is_empty() && !h.alone);
        g.set_on(h.look.on);
        g.set_look(h.style.into());
        g.set_size(h.look.size as f32);
    });
}

fn cursor(g: Option<Grip>) -> i32 {
    match g {
        None => 0,
        Some(Grip::Move) => 1,
        Some(Grip::Corner(r, d)) if r == d => 2,
        Some(Grip::Corner(..)) => 3,
    }
}

fn under(h: &Here, fx: f32, fy: f32) -> Option<(Grip, (f64, f64))> {
    if !h.shows() { return None }
    let at = h.to_pic(fx, fy);
    grip(at, h.frame(), 11.0 / h.view().0).map(|g| (g, at))
}

fn set(a: &AppWindow, f: impl FnOnce(&mut Layer)) {
    HERE.with(|h| {
        let mut h = h.borrow_mut();
        f(&mut h.look);
        h.style = h.look.style();
        keep(&h.clip, &h.look);
    });
    show(a);
    redraw();
}

pub fn wire(app: &AppWindow) {
    let g = app.global::<MyKeys>();
    g.on_hover(|fx, fy| {
        let g = HERE.with(|h| {
            let mut h = h.borrow_mut();
            let g = under(&h, fx, fy).map(|u| u.0);
            h.over = g.is_some();
            g
        });
        redraw();
        cursor(g)
    });
    g.on_leave(|| {
        HERE.with(|h| { let mut h = h.borrow_mut(); if h.drag.is_none() { h.over = false; } });
        redraw();
    });
    g.on_grab(|fx, fy| HERE.with(|h| {
        let mut h = h.borrow_mut();
        let d = under(&h, fx, fy).map(|(grip, at)| Drag { grip, at, was: h.frame(), look: h.look });
        h.drag = d;
        h.drag.is_some()
    }));
    g.on_drag(|fx, fy| {
        HERE.with(|h| {
            let mut h = h.borrow_mut();
            let to = h.to_pic(fx, fy);
            let Some(l) = h.drag.as_ref().map(|d| dragged(d, to, h.pic)) else { return };
            (h.look, h.over) = (l, true);
        });
        redraw();
    });
    let w = app.as_weak();
    g.on_drop(move || {
        if HERE.with(|h| h.borrow_mut().drag.take()).is_none() { return }
        if let Some(a) = w.upgrade() { set(&a, |_| ()); }
    });
    let w = app.as_weak();
    g.on_set(move |what, v| {
        let Some(a) = w.upgrade() else { return };
        set(&a, |l| match what.as_str() {
            "on" => l.on = v > 0.5,
            "size" => l.size = (v as f64).clamp(keydraw::SIZES.0, keydraw::SIZES.1),
            "look" => l.look = Some(["pressed", "", "lanes"][(v as usize).min(2)]),
            _ => (),
        });
    });
    let w = app.as_weak();
    g.on_act(move |what| {
        let Some(a) = w.upgrade() else { return };
        match what.as_str() {
            "new" => {
                let (l, style) = HERE.with(|h| { let h = h.borrow(); (h.look, h.style) });
                let place = Layer { look: None, ..l }.json().to_string();
                match crate::settings::Store::load().write(&[("keys_place", place.into()), ("keys_look", style.into())]) {
                    Ok(()) => {
                        crate::toast(&a, "New clips show your keys like this");
                        std::thread::spawn(crate::rec_core::apply_settings_now);
                    }
                    Err(e) => crate::toast(&a, e),
                }
            }
            "save" => {
                HERE.with(|h| h.borrow_mut().bake = true);
                a.global::<Play>().invoke_trim_save();
                HERE.with(|h| h.borrow_mut().bake = false);
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_clip_has_its_own_keys() {
        // W 1..3, left click 5..6; kept 2..4 and 5.5..8
        let ev = vec![(1.0, 0, true), (3.0, 0, false), (5.0, 16, true), (6.0, 16, false)];
        assert_eq!(cut_notes(&ev, &[(2.0, 4.0), (5.5, 8.0)]), vec![(0.0, 0, true), (1.0, 0, false), (2.0, 16, true), (2.5, 16, false)]);
        // a key held through the cut stays down
        assert_eq!(cut_notes(&[(0.0, 0, true), (9.0, 0, false)], &[(1.0, 2.0), (4.0, 6.0)]), vec![(0.0, 0, true), (3.0, 0, false)]);
        assert!(cut_notes(&ev, &[(8.0, 9.0)]).is_empty());
    }

    #[test]
    fn dragging_keeps_them_in_the_picture() {
        let pic = (1920.0, 1080.0);
        for style in ["pressed", "", "lanes"] {
            let look = Layer::default();
            let was = frame(style, &look, pic);
            let d = |grip, look| Drag { grip, at: (0.0, 0.0), was: frame(style, &look, pic), look };
            for to in [(-9000.0, -9000.0), (9000.0, 9000.0), (300.0, -200.0)] {
                let b = frame(style, &dragged(&d(Grip::Move, look), to, pic), pic);
                assert!(b.0 >= -0.01 && b.1 >= -0.01 && b.0 + b.2 <= pic.0 + 0.01 && b.1 + b.3 <= pic.1 + 0.01, "{style} {to:?} {b:?}");
            }
            let b = frame(style, &dragged(&d(Grip::Move, look), (300.0, -200.0), pic), pic);
            assert!((b.0 - was.0 - 300.0).abs() < 13.0 && (b.1 - was.1 + 200.0).abs() < 13.0, "it goes along with the mouse: {was:?} {b:?}");
            // the corner across stays where it is
            let b = frame(style, &dragged(&d(Grip::Corner(true, false), look), (60.0, -10.0), pic), pic);
            assert!(b.2 > was.2 && (b.0 - was.0).abs() < 0.1 && (b.1 + b.3 - was.1 - was.3).abs() < 0.1, "{style} {was:?} {b:?}");
        }
    }

    #[test]
    fn the_notes_around_a_moment_are_the_ones_that_count() {
        let ev = vec![(0.0, 0, true), (1.0, 1, true), (1.2, 1, false), (5.0, 16, true), (5.1, 16, false)];
        assert_eq!(now_held(&ev, 5.3).len(), 2, "W still down, the click just let go, A long gone");
    }

    #[test]
    fn a_hidden_or_quiet_part_needs_no_new_picture() {
        let b = Burn { ev: vec![(1.0, 0, true), (2.0, 0, false)], look: Layer { look: Some("pressed"), ..Layer::default() }, pic: (1920, 1080) };
        assert!(b.in_part(0.0, 5.0) && !b.in_part(3.0, 5.0));
        assert!(b.in_part(1.5, 1.5) && !b.in_part(3.0, 3.0) && b.script(1.5, 1.5).contains("Dialogue: 0,0:00:00.00,0:00:00.50"), "a picture of one moment");
        assert!(!Burn { look: Layer { on: false, ..b.look }, ..b.clone() }.in_part(0.0, 5.0));
        let p = onto(None, Some(b)).unwrap();
        assert!(!p.copies(0.0, 5.0) && p.copies(3.0, 5.0));
        let g = p.ff_graph(0.5, 5.0);
        assert!(g.starts_with("[0:v:0]null[vkeys];[vkeys]subtitles=") && g.ends_with("[vo]"), "{g}");
    }
}
