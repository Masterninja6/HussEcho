//! Keys on clips in the editor and its exports (22 Dec 2026). The keys the clip noted (keys.rs) are drawn with libass in
//! both (keydraw.rs): over the preview at the play head's moment, and as timed lines in the export's texts script, so what the editor
//! shows is what the file gets. The edit starts with how the clip looks in the player (pl_keys.rs) and then keeps itself whether they show, on which side and how big (`keep["keys"]`, an older Echo carries it along).
//! Times: a key is first turned into when it was held inside each piece, in the piece's own output time, so a slow or a
//! reversed piece shows the right keys.
use crate::editor::{Editor, Seg};
use crate::keydraw::{shifted, still, timed, Held, Layer};
use crate::keys::{self, Ev};
use std::path::{Path, PathBuf};
use std::rc::Rc;

thread_local! {
    /// the open clip's notes, read once per clip
    static NOTES: std::cell::RefCell<(PathBuf, Rc<Vec<Ev>>, Layer)> = std::cell::RefCell::new((PathBuf::new(), Rc::new(vec![]), Layer::default()));
}

/// the editor closed: a trim in the player (Replace) or a new recording under this name has other keys, or none
pub fn forget() {
    NOTES.with(|n| *n.borrow_mut() = Default::default());
}

fn notes(clip: &Path) -> Rc<Vec<Ev>> {
    NOTES.with(|n| {
        let mut n = n.borrow_mut();
        if n.0 != clip { *n = (clip.to_path_buf(), Rc::new(keys::read(clip, &crate::library::find_clips_dir().join(".thumbs"))), crate::pl_keys::look_of(clip)); }
        n.1.clone()
    })
}

/// the notes as held keys inside one piece. A freeze frame holds what was down at its moment; a piece from another file
/// or without its picture has none.
pub fn held(ev: &[Ev], s: &Seg) -> Vec<Held> {
    if s.src().is_some() || s.vhide() { return vec![]; }
    let len = s.end - s.start;
    let mut out = vec![];
    for id in 0..keys::COUNT as u8 {
        let mut down: Option<f64> = None;
        let mut spans: Vec<(f64, f64)> = vec![];
        for e in ev.iter().filter(|e| e.1 == id) {
            if e.2 { down = down.or(Some(e.0 as f64)); } else if let Some(d) = down.take() { spans.push((d, e.0 as f64)); }
        }
        if let Some(d) = down { spans.push((d, f64::MAX)); }
        for (a, b) in spans {
            if s.freeze() {
                if a <= s.start && b > s.start { out.push((id, 0.0, len)); }
                continue;
            }
            let (a, b) = ((a - s.start).max(0.0), (b - s.start).min(len));
            if b <= a { continue; }
            let (a, b) = if s.rev() { (len - b, len - a) } else { (a, b) };
            let sp = s.speed.clamp(0.1, 4.0);
            out.push((id, a / sp, b / sp));
        }
    }
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

/// what the edit says, before that how the clip looks in the player
fn layer(e: &Editor) -> Layer {
    notes(&e.clip);
    e.p.keep.get("keys").map_or_else(|| NOTES.with(|n| n.borrow().2), |v| Layer::from_json(Some(v)))
}

impl Editor {
    /// the clip has keys; what the edit says about them
    pub fn keys_layer(&self) -> Option<Layer> { (!notes(&self.clip).is_empty()).then(|| layer(self)) }

    /// they're drawn into this edit's export
    pub fn keys_shown(&self) -> bool {
        let n = notes(&self.clip);
        self.keys_layer().is_some_and(|l| l.on) && self.p.segs.iter().any(|s| !held(&n, s).is_empty())
    }

    /// the export's script lines, before the texts so a caption stays on top
    pub fn keys_ass(&self, w: u32, h: u32) -> String {
        let Some(l) = self.keys_layer().filter(|l| l.on) else { return String::new() };
        let (n, look) = (notes(&self.clip), l.style());
        let mut out = String::new();
        for s in self.p.segs.iter().filter(|s| s.src().is_none() && !s.vhide() && s.end - s.start >= 0.05) {
            let len = if s.freeze() { s.end - s.start } else { s.len() };
            for (a, b, d) in timed(look, &l, &held(&n, s), len, w as f64, h as f64) {
                out += &format!("Dialogue: 0,{},{},C,,0,0,0,,{d}\n", crate::edrender::ass_time(s.at + a), crate::edrender::ass_time(s.at + b));
            }
        }
        out
    }

    /// the preview's drawings at the play head
    pub fn keys_now(&self) -> Vec<String> {
        let Some(l) = self.keys_layer().filter(|l| l.on) else { return vec![] };
        let Some(s) = self.p.segs.get(self.cur).filter(|s| !self.gap && s.src().is_none() && !s.vhide()) else { return vec![] };
        let (x, w, h) = self.geo.frame(self.place());
        still(l.style(), &l, &held(&notes(&self.clip), s), self.t - s.at, w, h).iter().map(|d| shifted(d, x, self.geo.fy())).collect()
    }
}

/// the mouse on them in the preview (x, y from the video's top-left), the same as in the player
impl Editor {
    fn on_picture(&self, x: f64, y: f64) -> ((f64, f64), (f64, f64)) {
        let (fx, fw, fh) = self.geo.frame(self.place());
        ((x - fx, y - self.geo.fy()), (fw, fh))
    }

    /// a press on keys that show now takes them
    pub fn keys_press(&mut self, x: f64, y: f64) -> bool {
        let Some(look) = self.keys_layer().filter(|_| !self.keys_now().is_empty()) else { return false };
        let (at, pic) = self.on_picture(x, y);
        let was = crate::pl_keys::frame(look.style(), &look, pic);
        let Some(grip) = crate::pl_keys::grip(at, was, 9.0 * self.geo.sf) else { return false };
        self.sel = None;
        self.msel.clear();
        self.drag = Some(crate::editor::Drag::Keys { grab: crate::pl_keys::Drag { grip, at, was, look }, pushed: false });
        true
    }

    /// far enough from the press to be a drag
    pub fn keys_far(&self, d: &crate::pl_keys::Drag, x: f64, y: f64) -> bool {
        let (at, _) = self.on_picture(x, y);
        (at.0 - d.at.0).abs() + (at.1 - d.at.1).abs() >= 3.0
    }

    pub fn keys_drag(&mut self, d: &crate::pl_keys::Drag, x: f64, y: f64) {
        let (to, pic) = self.on_picture(x, y);
        self.p.keep.insert("keys".into(), crate::pl_keys::dragged(d, to, pic).json());
    }
}

/// what the side panel changes: the switch, the side, the size (SizeLive while its slider moves)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part { On, Side, Size, SizeLive }

impl Part {
    pub fn parse(s: &str) -> Option<Part> {
        Some(match s { "keys-on" => Part::On, "keys-side" => Part::Side, "keys-size" => Part::Size, "keys-size-live" => Part::SizeLive, _ => return None })
    }
}

pub fn set(e: &mut Editor, part: Part, val: &str) {
    let mut l = layer(e);
    match part {
        Part::On => l.on = val == "1",
        Part::Side => (l.side, l.at) = (val.chars().next().unwrap_or('l'), None),
        Part::Size | Part::SizeLive => l.size = val.parse().unwrap_or(1.0),
    }
    e.p.keep.insert("keys".into(), l.json());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keydraw::{high, pen, wide};
    use serde_json::{json, Value};

    fn seg(start: f64, end: f64, at: f64, extra: Value) -> Seg {
        let mut s = Seg::new(start, end, at);
        s.extra = extra.as_object().cloned().unwrap_or_default();
        s
    }

    #[test]
    fn keys_follow_the_pieces() {
        // W held 1..3, left click 2..2.5
        let ev = vec![(1.0, 0, true), (2.0, 16, true), (2.5, 16, false), (3.0, 0, false)];
        assert_eq!(held(&ev, &seg(2.0, 4.0, 10.0, json!({}))), vec![(0, 0.0, 1.0), (16, 0.0, 0.5)], "a key held across a cut is down at once");
        let mut slow = seg(2.0, 4.0, 0.0, json!({}));
        slow.speed = 0.5;
        assert_eq!(held(&ev, &slow), vec![(0, 0.0, 2.0), (16, 0.0, 1.0)], "half speed: twice as long");
        assert_eq!(held(&ev, &seg(2.0, 4.0, 0.0, json!({"rev": true}))), vec![(0, 1.0, 2.0), (16, 1.5, 2.0)], "backwards");
        assert_eq!(held(&ev, &seg(2.2, 5.2, 0.0, json!({"freeze": true}))), vec![(0, 0.0, 3.0), (16, 0.0, 3.0)], "a freeze frame holds them");
        assert!(held(&ev, &seg(0.0, 4.0, 0.0, json!({"src": "/other.mp4"}))).is_empty(), "another file's piece has none");
    }

    #[test]
    fn a_closed_editor_remembers_no_keys() {
        // a trim in the player keeps the name, but the keys of before belong to other moments
        let clip = PathBuf::from("/nowhere/trimmed.mp4");
        NOTES.with(|n| *n.borrow_mut() = (clip.clone(), Rc::new(vec![(1.0, 0, true)]), Layer::default()));
        assert_eq!(notes(&clip).len(), 1);
        forget();
        assert!(notes(&clip).is_empty());
    }

    #[test]
    fn the_mouse_moves_them_in_the_preview() {
        let mut e = crate::ed_cam::tests::ed();
        NOTES.with(|n| *n.borrow_mut() = (e.clip.clone(), Rc::new(vec![(0.0, 0, true), (1.0, 0, false)]), Layer { look: Some("pressed"), ..Layer::default() }));
        e.t = 0.5;
        let (x, w, h) = e.geo.frame(e.place());
        let b = crate::pl_keys::frame("pressed", &layer(&e), (w, h));
        let (px, py) = (x + b.0 + b.2 / 2.0, e.geo.fy() + b.1 + b.3 / 2.0);
        assert!(!e.stage_mouse("down", x + w - 2.0, e.geo.fy() + 2.0) || !matches!(e.drag, Some(crate::editor::Drag::Keys { .. })), "beside them");
        assert!(e.stage_mouse("down", px, py));
        assert!(!e.stage_mouse("move", px + 1.0, py), "a click isn't a drag");
        assert!(e.stage_mouse("move", px + 5000.0, py - 5000.0));
        assert_eq!(layer(&e).at, Some((1.0, 0.0)), "they stay in the picture");
        assert!(e.stage_mouse("up", px, py));
        e.t = 3.0;
        assert!(!e.keys_press(px, py), "nothing shows there then");
        forget();
    }

    #[test]
    fn an_edit_without_a_word_about_keys_shows_them() {
        assert_eq!(Layer::from_json(None), Layer::default());
        let l = Layer { on: false, side: 'r', size: 1.4, at: Some((0.25, 0.5)), look: Some("lanes") };
        assert_eq!(Layer::from_json(Some(&l.json())), l);
        assert_eq!(Layer::from_json(Some(&json!({"size": 99, "side": "x"}))), Layer { size: 1.6, ..Layer::default() });
    }

    #[test]
    fn the_panels_words() {
        for (w, p) in [("keys-on", Part::On), ("keys-side", Part::Side), ("keys-size", Part::Size), ("keys-size-live", Part::SizeLive)] {
            assert_eq!(Part::parse(w), Some(p));
        }
        assert_eq!(Part::parse("mute"), None);
    }

    #[test]
    fn the_export_lights_a_key_only_while_its_down() {
        let l = Layer::default();
        let h = vec![(0u8, 1.0, 2.0)];
        for look in ["", "lanes"] {
            let v = timed(look, &l, &h, 5.0, 1920.0, 1080.0);
            assert!(v.iter().any(|x| x.0 == 1.0 && x.1 == 2.0 && x.2.contains("\\1c&HFFFFFF&\\1a&H00&")), "{look}: white from 1 to 2");
            assert!(v.iter().all(|x| x.1 <= 5.0));
        }
        let v = timed("pressed", &l, &h, 5.0, 1920.0, 1080.0);
        assert!(v.iter().all(|x| x.0 >= 1.0 && x.1 < 2.5), "nothing before the press, gone after the fade");
        assert!(v.iter().any(|x| x.2.contains("\\t(0,450,")), "it fades once let go");
    }

    #[test]
    fn it_stays_inside_the_picture_on_every_side() {
        for (w, h) in [(1920.0, 1080.0), (608.0, 1080.0), (3440.0, 1440.0)] {
            for side in ['l', 'c', 'r'] {
                for look in ["", "lanes"] {
                    let (l, high) = (Layer { side, ..Layer::default() }, high(look));
                    let p = pen(&l, w, h, wide(look, &[]), high);
                    assert!(p.x >= 0.0 && p.x + wide(look, &[]) * p.u <= w && p.y > 0.0 && p.y + high * p.u <= h, "{look} {side} {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn the_preview_and_the_export_draw_the_same_keys() {
        let l = Layer::default();
        let h = vec![(0u8, 0.5, 2.0), (16u8, 1.0, 1.5)];
        let mut now = still("", &l, &h, 1.2, 1920.0, 1080.0);
        let mut file: Vec<String> = timed("", &l, &h, 5.0, 1920.0, 1080.0).into_iter().filter(|x| x.0 <= 1.2 && x.1 > 1.2).map(|x| x.2).collect();
        // the file keeps the dark key under the white one; the preview draws only the white one
        file.retain(|d| now.contains(d));
        now.sort(); file.sort();
        assert_eq!(now, file);
    }
}
