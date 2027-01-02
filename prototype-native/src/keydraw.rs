//! Keys on clips as drawings (1 Jan 2027, out of ed_keys.rs): libass shapes, the same ones in the player (pl_keys.rs), in the editor's preview
//! and in everything that is saved with the keys in it, so what is on the screen is what the file gets.
//! Three looks: "pressed" (only what's down), "" (a little keyboard and a mouse), "lanes" (bars that rise).
use crate::editor::{ass_family, ass_k};
use crate::keys::{self, Ev};
use serde_json::{json, Value};

/// a key held from .1 to .2, in seconds from the piece's start
pub type Held = (u8, f64, f64);

/// Where the keys are and how big: kept per clip (<thumbs>/<stem>.keylook.json), in an edit (`keep["keys"]`) and for new clips (the setting)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub on: bool,
    /// 'l', 'c' or 'r' at the bottom, until it was put somewhere
    pub side: char,
    pub size: f64,
    /// put somewhere by hand: which part of the free room is left of it and above it (0 = at the edge, 1 = at the other one)
    pub at: Option<(f64, f64)>,
    /// its look; None = the one from Settings
    pub look: Option<&'static str>,
}
pub const SIZES: (f64, f64) = (0.6, 1.6);
impl Default for Layer {
    fn default() -> Layer { Layer { on: true, side: 'l', size: 1.0, at: None, look: None } }
}
/// the three looks' names, any other word is the keyboard
pub fn named(s: &str) -> &'static str { match s { "pressed" => "pressed", "lanes" => "lanes", _ => "" } }

impl Layer {
    pub fn from_json(v: Option<&Value>) -> Layer {
        let g = |k: &str| v.and_then(|v| v.get(k));
        let at = g("at").and_then(|a| Some((a.get(0)?.as_f64()?.clamp(0.0, 1.0), a.get(1)?.as_f64()?.clamp(0.0, 1.0))));
        Layer {
            on: g("on").and_then(|x| x.as_bool()).unwrap_or(true),
            side: match g("side").and_then(|x| x.as_str()) { Some("c") => 'c', Some("r") => 'r', _ => 'l' },
            size: g("size").and_then(|x| x.as_f64()).unwrap_or(1.0).clamp(SIZES.0, SIZES.1),
            at,
            look: g("look").and_then(|x| x.as_str()).map(named),
        }
    }
    pub fn json(&self) -> Value {
        let mut v = json!({ "on": self.on, "side": self.side.to_string(), "size": self.size });
        if let Some((x, y)) = self.at { v["at"] = json!([x, y]); }
        if let Some(l) = self.look { v["look"] = json!(l); }
        v
    }
    /// the look it has, with the one from Settings where the clip has none of its own
    pub fn style(&self) -> &'static str {
        self.look.unwrap_or_else(|| named(&crate::rec_core::rec().map(|r| r.settings().keys_look).unwrap_or_else(|| "pressed".into())))
    }
}

/// held keys back as notes, for keys.rs' working out at a moment
fn as_notes(h: &[Held]) -> Vec<Ev> {
    let mut v: Vec<Ev> = h.iter().flat_map(|k| [(k.1 as f32, k.0, true), (k.2 as f32, k.0, false)]).collect();
    // let go before pressed again at the same moment
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
    v
}

// ---------- drawing: libass shapes, the sizes of keys.slint times u ----------

/// where the layer sits: its left top corner, and the size of one of keys.slint's pixels
#[derive(Clone, Copy)]
pub struct Pen { pub x: f64, pub y: f64, pub u: f64 }

fn alpha(a: f64) -> u8 { ((1.0 - a.clamp(0.0, 1.0)) * 255.0).round() as u8 }

/// a rounded box as an ASS drawing
fn round_box(w: f64, h: f64, r: f64) -> String {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r * 0.45; // where a quarter circle's handles sit, from the corner
    format!("m {r:.1} 0 l {a:.1} 0 b {b:.1} 0 {w:.1} {k:.1} {w:.1} {r:.1} l {w:.1} {c:.1} b {w:.1} {d:.1} {b:.1} {h:.1} {a:.1} {h:.1} l {r:.1} {h:.1} b {k:.1} {h:.1} 0 {d:.1} 0 {c:.1} l 0 {r:.1} b 0 {k:.1} {k:.1} 0 {r:.1} 0",
        a = w - r, b = w - k, c = h - r, d = h - k)
}

/// a filled drawing at x, y; `edge` = its thin light line
fn fill(x: f64, y: f64, col: &str, a: f64, edge: f64, path: &str) -> String {
    let line = if edge > 0.0 { format!("\\bord{edge:.1}\\3c&HFFFFFF&\\3a&HD1&") } else { "\\bord0".into() };
    format!("{{\\an7\\pos({x:.1},{y:.1})\\p1\\shad0\\blur0{line}\\1c{col}\\1a&H{:02X}&}}{path}{{\\p0}}", alpha(a))
}

fn word(cx: f64, cy: f64, px: f64, col: &str, a: f64, s: &str) -> String {
    format!("{{\\an5\\pos({cx:.1},{cy:.1})\\fn{}\\b1\\fs{:.1}\\bord0\\shad0\\blur0\\q2\\1c{col}\\1a&H{:02X}&}}{s}", ass_family(), px * ass_k(), alpha(a))
}

const DARK: &str = "&H0E0B0B&";
const INK: &str = "&H141010&";
const WHITE: &str = "&HFFFFFF&";

/// one key: dark and see-through, or white while it's down
fn cap(p: Pen, x: f64, y: f64, w: f64, h: f64, label: &str, down: bool) -> Vec<String> {
    let u = p.u;
    let (px, py) = (p.x + x * u, p.y + y * u);
    let (cx, cy) = (px + w * u / 2.0, py + (h / 2.0 + if down { 2.0 } else { 0.0 }) * u);
    let (col, a) = if down { (INK, 1.0) } else { (WHITE, 0.79) };
    let mut v = vec![fill(px, py, if down { WHITE } else { DARK }, if down { 1.0 } else { 0.55 }, if down { 0.0 } else { (0.8 * u).max(0.6) }, &round_box(w * u, h * u, 8.0 * u))];
    if label == "␣" {
        // drawn: not every font has it
        let (bw, bh, t) = (14.0 * u, 5.0 * u, (1.6 * u).max(1.0));
        v.push(fill(cx - bw / 2.0, cy - bh / 2.0, col, a, 0.0, &format!("m 0 0 l {t:.1} 0 {t:.1} {i:.1} {j:.1} {i:.1} {j:.1} 0 {bw:.1} 0 {bw:.1} {bh:.1} 0 {bh:.1}", i = bh - t, j = bw - t)));
    } else {
        v.push(word(cx, cy, 15.0 * u, col, a, label));
    }
    v
}

/// the little keyboard: x, y, width, word, key id
const BOARD: [(f64, f64, f64, &str, u8); 10] = [
    (69.0, 0.0, 42.0, "Q", 7), (116.0, 0.0, 42.0, "W", 0), (163.0, 0.0, 42.0, "E", 8), (210.0, 0.0, 42.0, "R", 9),
    (0.0, 47.0, 64.0, "Shift", 5), (82.0, 47.0, 42.0, "A", 1), (129.0, 47.0, 42.0, "S", 2), (176.0, 47.0, 42.0, "D", 3),
    (0.0, 94.0, 64.0, "Ctrl", 6), (82.0, 94.0, 136.0, "Space", 4),
];
/// "With a trail": a lane's width, the space between, the bars' room, the keys' height
const LANE: (f64, f64, f64, f64) = (38.0, 5.0, 120.0, 34.0);
const LANE_WORDS: [&str; 7] = ["W", "A", "S", "D", "␣", "M1", "M2"];

/// the mouse's body, or one of its buttons lit
fn mouse(p: Pen, lit: Option<u8>) -> Vec<String> {
    let u = p.u;
    let (x, y) = (p.x + 228.0 * u, p.y + 46.0 * u);
    let (r, h) = (31.0 * u, 42.0 * u);
    let k = r * 0.45;
    let wheel = |a: f64| fill(x + 28.0 * u, y + 15.0 * u, WHITE, a, 0.0, &round_box(6.0 * u, 15.0 * u, 3.0 * u));
    match lit {
        None => {
            let line = |lx: f64, ly: f64, w: f64, h: f64| fill(lx, ly, WHITE, 0.18, 0.0, &round_box(w, h, 0.0));
            let t = (0.8 * u).max(0.6);
            vec![fill(x, y, DARK, 0.55, t, &round_box(62.0 * u, 90.0 * u, r)), line(x + r - t / 2.0, y, t, h), line(x, y + h, 62.0 * u, t), wheel(0.44)]
        }
        Some(16) => vec![fill(x, y, WHITE, 1.0, 0.0, &format!("m {r:.1} 0 l {r:.1} {h:.1} 0 {h:.1} 0 {r:.1} b 0 {k:.1} {k:.1} 0 {r:.1} 0"))],
        Some(17) => vec![fill(x + r, y, WHITE, 1.0, 0.0, &format!("m 0 0 b {b:.1} 0 {r:.1} {k:.1} {r:.1} {r:.1} l {r:.1} {h:.1} 0 {h:.1}", b = r - k))],
        Some(18) => vec![wheel(1.0)],
        _ => vec![],
    }
}

/// a key of "Only what's pressed": its width in keys.slint's pixels
fn chip_w(label: &str) -> f64 { crate::editor::text_em(label) * 14.0 + 24.0 }

/// how wide a look is (keys.slint's pixels), for the side it stands on
pub fn wide(look: &str, chips: &[(u8, f32)]) -> f64 {
    match look {
        "pressed" => chips.iter().map(|c| chip_w(&keys::label(c.0)) + 6.0).sum::<f64>() - if chips.is_empty() { 0.0 } else { 6.0 },
        "lanes" => 7.0 * LANE.0 + 6.0 * LANE.1,
        _ => 290.0,
    }
}

/// how high a look is (keys.slint's pixels once)
pub fn high(look: &str) -> f64 {
    match look { "pressed" => 34.0, "lanes" => LANE.2 + LANE.3, _ => 136.0 }
}

/// one of the look's own pixels in a picture w x h
pub fn unit(size: f64, w: f64, h: f64) -> f64 { w.max(h * 1.3) / 1216.0 * size }

/// where the layer goes in a picture w x h at 0, 0
pub fn pen(l: &Layer, w: f64, h: f64, wide: f64, high: f64) -> Pen {
    let u = unit(l.size, w, h);
    if let Some((fx, fy)) = l.at {
        return Pen { x: fx * (w - wide * u).max(0.0), y: fy * (h - high * u).max(0.0), u };
    }
    // the right side stays above Echo's watermark
    let bottom = if l.side == 'r' { 0.88 } else { 0.955 };
    let x = match l.side { 'c' => (w - wide * u) / 2.0, 'r' => w * 0.97 - wide * u, _ => w * 0.03 };
    Pen { x, y: h * bottom - high * u, u }
}

/// one line of the script: from, to (seconds from the piece's start), its drawing
pub type Line = (f64, f64, String);

/// everything for one piece of `len` seconds, as timed lines
pub fn timed(look: &str, l: &Layer, h: &[Held], len: f64, w: f64, hh: f64) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    let mut put = |a: f64, b: f64, v: Vec<String>| { let b = b.min(len); if b - a > 0.004 { out.extend(v.into_iter().map(|s| (a, b, s))); } };
    match look {
        "pressed" => {
            let ev = as_notes(h);
            let fade = keys::FADE as f64;
            let mut cuts: Vec<f64> = h.iter().flat_map(|k| [k.1, k.2, k.2 + fade]).chain([0.0, len]).filter(|t| (0.0..=len).contains(t)).collect();
            cuts.sort_by(f64::total_cmp);
            cuts.dedup_by(|a, b| (*a - *b).abs() < 0.005);
            for c in cuts.windows(2) {
                let at = |t: f64| keys::state_at(&ev, t as f32);
                let (mid, since) = at((c[0] + c[1]) / 2.0);
                let (a0, a1) = (at(c[0] + 0.002).0, at(c[1] - 0.002).0);
                let chips = keys::shown(&mid, &since);
                let p = pen(l, w, hh, wide(look, &chips), high(look));
                let ms = ((c[1] - c[0]) * 1000.0).round() as i64;
                let mut x = 0.0;
                for (id, _) in &chips {
                    let (from, to) = (a0[*id as usize] as f64, a1[*id as usize] as f64);
                    let v = chip(p, x, *id, from).into_iter().zip(chip(p, x, *id, to)).map(|(s, e)| if from == to { s } else { fading(&s, &e, ms) }).collect();
                    put(c[0], c[1], v);
                    x += chip_w(&keys::label(*id)) + 6.0;
                }
            }
        }
        "lanes" => {
            let p = pen(l, w, hh, wide(look, &[]), high(look));
            for i in 0..7 { put(0.0, len, lane_cap(p, i, false)); }
            for k in h {
                let Some(i) = keys::LANES.iter().position(|x| *x == k.0) else { continue };
                put(k.1, k.2, lane_cap(p, i, true));
                put(k.1, k.2 + keys::SPAN as f64, vec![rising(p, i, k, len)]);
            }
        }
        _ => {
            let p = pen(l, w, hh, wide(look, &[]), high(look));
            for c in BOARD { put(0.0, len, cap(p, c.0, c.1, c.2, 42.0, c.3, false)); }
            put(0.0, len, mouse(p, None));
            for k in h {
                match BOARD.iter().find(|c| c.4 == k.0) {
                    Some(c) => put(k.1, k.2, cap(p, c.0, c.1, c.2, 42.0, c.3, true)),
                    None => put(k.1, k.2, mouse(p, Some(k.0))),
                }
            }
        }
    }
    out
}

fn lane_cap(p: Pen, i: usize, down: bool) -> Vec<String> { cap(p, i as f64 * (LANE.0 + LANE.1), LANE.2, LANE.0, LANE.3, LANE_WORDS[i], down) }

fn chip(p: Pen, x: f64, id: u8, a: f64) -> Vec<String> {
    let label = keys::label(id);
    let w = chip_w(&label);
    vec![
        fill(p.x + x * p.u, p.y, DARK, 0.72 * a, 0.0, &round_box(w * p.u, 34.0 * p.u, 8.0 * p.u)),
        word(p.x + (x + w / 2.0) * p.u, p.y + 17.0 * p.u, 14.0 * p.u, WHITE, a, &crate::edrender::ass_escape(&label)),
    ]
}

/// a drawing that goes from its look `s` to the same one with `e`'s alpha in `ms`
fn fading(s: &str, e: &str, ms: i64) -> String {
    let tag = |x: &str| x.find("\\1a&H").map(|i| x[i..i + 8].to_string());
    match (tag(e), s.find('}')) {
        (Some(to), Some(end)) => format!("{}\\t(0,{ms},{to}){}", &s[..end], &s[end..]),
        _ => s.to_string(),
    }
}

/// a press in "With a trail": a bar that comes out of its key and rises; the room above the keys cuts it off
fn rising(p: Pen, i: usize, k: &Held, len: f64) -> String {
    let (u, span) = (p.u, keys::SPAN as f64);
    let v = LANE.2 * u / span;
    let x = p.x + (i as f64 * (LANE.0 + LANE.1) + 4.0) * u;
    let (w, h) = ((LANE.0 - 8.0) * u, ((k.2 - k.1) * v - 3.0 * u).max(5.0 * u));
    let (floor, end) = (p.y + LANE.2 * u, (k.2 + span).min(len));
    let (t0, t1) = (((k.2 - k.1) * 1000.0).round() as i64, ((k.2 - k.1 + span) * 1000.0).round() as i64);
    format!("{{\\an7\\move({x:.1},{floor:.1},{x:.1},{:.1})\\clip({:.0},{:.0},{:.0},{floor:.0})\\p1\\bord0\\shad0\\blur0\\1c{WHITE}\\1a&H{:02X}&\\t({t0},{t1},\\1a&H{:02X}&)}}{}{{\\p0}}",
        floor - (end - k.1) * v, x - 1.0, p.y, x + w + 1.0, alpha(0.85), alpha(0.25), round_box(w, h, 8.0 * u))
}

/// the same at one moment, for the preview
pub fn still(look: &str, l: &Layer, h: &[Held], t: f64, w: f64, hh: f64) -> Vec<String> {
    let ev = as_notes(h);
    let (a, since) = keys::state_at(&ev, t as f32);
    let down = |id: u8| a[id as usize] >= 0.99;
    let mut out = vec![];
    match look {
        "pressed" => {
            let chips = keys::shown(&a, &since);
            let p = pen(l, w, hh, wide(look, &chips), high(look));
            let mut x = 0.0;
            for (id, a) in chips { out.extend(chip(p, x, id, a as f64)); x += chip_w(&keys::label(id)) + 6.0; }
        }
        "lanes" => {
            let p = pen(l, w, hh, wide(look, &[]), high(look));
            for (i, y0, y1) in keys::bars(&ev, t as f32) {
                let (y0, y1) = (y0 as f64, y1 as f64);
                let bh = ((LANE.2 * (y0 - y1) - 3.0) * p.u).max(5.0 * p.u);
                out.push(fill(p.x + (i as f64 * (LANE.0 + LANE.1) + 4.0) * p.u, p.y + LANE.2 * (1.0 - y0) * p.u, WHITE, 0.25 + 0.6 * (1.0 - y1), 0.0, &round_box((LANE.0 - 8.0) * p.u, bh, 8.0 * p.u)));
            }
            for (i, id) in keys::LANES.iter().enumerate() { out.extend(lane_cap(p, i, down(*id))); }
        }
        _ => {
            let p = pen(l, w, hh, wide(look, &[]), high(look));
            for c in BOARD { out.extend(cap(p, c.0, c.1, c.2, 42.0, c.3, down(c.4))); }
            out.extend(mouse(p, None));
            for id in 16..19 { if down(id) { out.extend(mouse(p, Some(id))); } }
        }
    }
    out
}

/// a drawing moved to where the picture sits in the window (every place in it is a \pos or a \move with two)
pub fn shifted(s: &str, dx: f64, dy: f64) -> String {
    let Some(i) = s.find("\\pos(") else { return s.to_string() };
    let Some(j) = s[i..].find(')').map(|j| i + j) else { return s.to_string() };
    let xy: Vec<f64> = s[i + 5..j].split(',').filter_map(|v| v.parse().ok()).collect();
    if xy.len() != 2 { return s.to_string(); }
    format!("{}\\pos({:.1},{:.1}{}", &s[..i], xy[0] + dx, xy[1] + dy, &s[j..])
}

