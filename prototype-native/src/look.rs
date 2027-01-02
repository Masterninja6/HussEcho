//! HussEcho's own look (30 Dec 2026): Flat, Glass or Light in one colour of your own, instead of the original's 23 themes. The colours
//! are settings.json's "theme", "theme_accent", "theme_bg" and "theme_btn" (empty = the buttons have the theme's colour); corners, blur
//! and the background picture are its "look_…" keys. `put` hands all of it to the T global, `backdrop` makes what lies behind the pages:
//! the picture you picked, or for Glass a soft one of the background's own shades, and a blurred copy of it for the panes.
use crate::settings::{mix, Palette, Store};
use crate::{lib_color, AppWindow, T};
use slint::ComponentHandle;
use std::cell::RefCell;

pub const LOOKS: [(&str, &str); 3] = [("flat", "Flat"), ("glass", "Glass"), ("light", "Light")];
pub const ACCENT: &str = "#3b82f6";
const BG: &str = "#0c0c0f";
const LIGHT_BG: &str = "#f3f4f6";
/// the longest side of the picture behind the app, and of its blurred copy
const SIDE: u32 = 1920;
const BLUR_SIDE: u32 = 640;

/// the themes there were before, by what they looked like: someone who had one keeps its colours
const OLD: [(&str, &str, &str); 20] = [
    ("ocean", "#2fa8e0", "#0b0e12"),
    ("ember", "#f07a1a", "#100d0b"),
    ("emerald", "#2fbf86", "#0b100e"),
    ("crimson", "#e03232", "#0d0d10"),
    ("rose", "#e0609e", "#100c0f"),
    ("slate", "#8a96a8", "#0c0d0f"),
    ("frost", "#4fb8f0", "#0a0e12"),
    ("lime", "#8fcf3c", "#0c0f0a"),
    ("gold", "#e0a93a", "#100e0a"),
    ("midnight", "#6a6ff0", "#08080f"),
    ("coral", "#ef6a4c", "#0d0d10"),
    ("plum", "#c13fd6", "#140d16"),
    ("mono", "#e4e4e7", "#0b0b0c"),
    ("sand", "#d2b48c", "#14120e"),
    ("christmas", "#e0484a", "#0a100c"),
    ("autumn", "#e07a2a", "#110d09"),
    ("halloween", "#f08a1a", "#0e0a12"),
    ("winter", "#7cc4ec", "#0a0d12"),
    ("rain", "#6f9bd1", "#0d1015"),
    ("paper", "#c0602a", "#f6f2ea"),
];

#[derive(Debug, PartialEq, Clone)]
pub struct Pick {
    pub id: &'static str,
    pub accent: String,
    pub bg: String,
}

/// one of the three looks (else a theme from before, or none picked yet)
pub fn own(id: &str) -> bool {
    LOOKS.iter().any(|l| l.0 == id)
}

/// which look and colours the settings mean
pub fn pick(id: &str, accent: &str, bg: &str) -> Pick {
    let ok = |c: &str, or: &str| if crate::settings::parse_hex(c).is_some() { c.to_string() } else { or.to_string() };
    let system_light = id == "system" && crate::settings::system_light();
    if let Some(o) = OLD.iter().find(|o| o.0 == id) {
        let light = o.0 == "paper";
        return Pick { id: if light { "light" } else { "flat" }, accent: o.1.into(), bg: if light { LIGHT_BG } else { o.2 }.into() };
    }
    match id {
        "light" => Pick { id: "light", accent: ok(accent, ACCENT), bg: LIGHT_BG.into() },
        _ if system_light => Pick { id: "light", accent: ACCENT.into(), bg: LIGHT_BG.into() },
        // "custom" = the look of one's own there was before
        "glass" | "flat" | "custom" => Pick { id: if id == "glass" { "glass" } else { "flat" }, accent: ok(accent, ACCENT), bg: ok(bg, BG) },
        // nothing picked yet: colours left over from a theme one went away from don't count
        _ => Pick { id: "flat", accent: ACCENT.into(), bg: BG.into() },
    }
}

/// the colours into the T global (a pick that isn't saved yet goes through here too)
pub fn put(a: &AppWindow, p: &Palette) {
    on(&a.global::<T>(), p);
}

/// The in-game popup wears the same colours. It's a window of its own with a `T` of its own, so it reads the saved ones at each card
pub fn popup(w: &crate::PopupWin) {
    let id = std::env::var("ECHO_POPUP_THEME"); // test hook
    let st = Store::load();
    let id = id.unwrap_or_else(|_| st.s("theme"));
    let t = w.global::<T>();
    on(&t, &crate::settings::theme_vars(&id, &st.s("theme_accent"), &st.s("theme_bg"), &st.s("theme_btn")));
    // the RGB look changes its colour all the time: the one on show now
    if let Some((a, b)) = crate::rec_core::accent() {
        t.set_accent(a);
        t.set_accent2(b);
    }
}

fn on(t: &T, p: &Palette) {
    t.set_bg(p.bg);
    t.set_rail(p.rail);
    t.set_panel(p.panel);
    t.set_panel2(p.panel2);
    t.set_line(p.line);
    t.set_hover(p.hover);
    t.set_text(p.text);
    t.set_muted(p.muted);
    t.set_dim(p.dim);
    t.set_accent(p.accent);
    t.set_accent2(p.accent2);
    t.set_hi(p.hi);
    t.set_btn(p.btn);
    t.set_on_btn(p.on_btn);
    t.set_on_accent(p.on_accent);
    t.set_hi_text(p.hi_text);
    t.set_accent_text(p.accent_text);
    t.set_light(p.light);
    t.set_glass(p.glass);
}

/// the whole look as it is saved: colours, corners, background
pub fn apply(a: &AppWindow, st: &Store) {
    let p = crate::settings::theme_vars(&st.s("theme"), &st.s("theme_accent"), &st.s("theme_bg"), &st.s("theme_btn"));
    put(a, &p);
    lib_color::logo(a, &p);
    let t = a.global::<T>();
    t.set_corner(st.n("look_corners").clamp(0.0, 20.0) as f32);
    t.set_back_dim((st.n("look_dim") / 100.0).clamp(0.0, 0.95) as f32);
    backdrop(a, Want { pic: st.s("look_pic"), blur: st.n("look_blur").clamp(0.0, 40.0) as u32, glass: p.glass, accent: p.accent_hex, bg: p.bg_hex });
}

/// a slider on the page while it's dragged: seen at once, saved when it's let go
pub fn live(a: &AppWindow, st: &Store, key: &str, v: f32) {
    let t = a.global::<T>();
    match key {
        "look_corners" => t.set_corner(v.clamp(0.0, 20.0)),
        "look_dim" => t.set_back_dim((v / 100.0).clamp(0.0, 0.95)),
        "look_blur" => {
            let p = pick(&st.s("theme"), &st.s("theme_accent"), &st.s("theme_bg"));
            backdrop(a, Want { pic: st.s("look_pic"), blur: v.clamp(0.0, 40.0) as u32, glass: p.id == "glass", accent: p.accent, bg: p.bg });
        }
        _ => {}
    }
}

#[derive(Clone, PartialEq, Default)]
struct Want {
    pic: String,
    blur: u32,
    glass: bool,
    accent: String,
    bg: String,
}

type Px = slint::SharedPixelBuffer<slint::Rgba8Pixel>;

thread_local! {
    /// what is shown (or being made), and what was asked for meanwhile
    static NOW: RefCell<Option<Want>> = const { RefCell::new(None) };
    static NEXT: RefCell<Option<Want>> = const { RefCell::new(None) };
    static BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn backdrop(a: &AppWindow, w: Want) {
    if BUSY.get() {
        NEXT.with(|n| *n.borrow_mut() = Some(w));
        return;
    }
    if NOW.with(|n| n.borrow().as_ref() == Some(&w)) {
        return;
    }
    NOW.with(|n| *n.borrow_mut() = Some(w.clone()));
    if !w.glass && w.pic.is_empty() {
        let t = a.global::<T>();
        t.set_back(false);
        t.set_back_img(Default::default());
        t.set_back_blur(Default::default());
        return;
    }
    BUSY.set(true);
    let ui = a.as_weak();
    std::thread::spawn(move || {
        let made = make(&w);
        let _ = ui.upgrade_in_event_loop(move |a| {
            BUSY.set(false);
            let t = a.global::<T>();
            t.set_back(made.is_some());
            if let Some((sharp, soft)) = made {
                t.set_back_img(slint::Image::from_rgba8(sharp));
                t.set_back_blur(slint::Image::from_rgba8(soft));
            }
            if let Some(n) = NEXT.with(|n| n.borrow_mut().take()) {
                backdrop(&a, n);
            }
        });
    });
}

fn buf(i: &image::RgbaImage) -> Px {
    Px::clone_from_slice(i.as_raw(), i.width(), i.height())
}

/// (the picture, its blurred copy); None = flat, or the picture is gone
fn make(w: &Want) -> Option<(Px, Px)> {
    let own = (!w.pic.is_empty()).then(|| image::open(&w.pic).ok()).flatten().map(|i| {
        let i = if i.width().max(i.height()) > SIDE { i.resize(SIDE, SIDE, image::imageops::FilterType::Triangle) } else { i };
        i.to_rgba8()
    });
    let sharp = match own {
        Some(i) => i,
        None if w.glass => shades(&w.bg, &w.accent),
        None => return None,
    };
    let k = (BLUR_SIDE as f32 / sharp.width().max(sharp.height()) as f32).min(1.0);
    let small = image::imageops::resize(&sharp, ((sharp.width() as f32 * k) as u32).max(1), ((sharp.height() as f32 * k) as u32).max(1), image::imageops::FilterType::Triangle);
    // the slider counts in points of a window about 1300 wide
    let soft = if w.blur == 0 { small } else { image::imageops::blur(&small, w.blur as f32 / 2.0) };
    Some((buf(&sharp), buf(&soft)))
}

/// Glass without a picture needs something to look through at: wide, calm waves in the background's own shades with a little of the
/// colour in one of them
fn shades(bg: &str, accent: &str) -> image::RgbaImage {
    let c = |h: &str| crate::settings::parse_hex(h).unwrap_or((12.0, 12.0, 15.0));
    let light = crate::settings::rel_lum(bg) > 0.4;
    let up = if light { "#000000" } else { "#ffffff" };
    let bands = [c(bg), c(&mix(bg, up, if light { 0.05 } else { 0.055 })), c(&mix(bg, accent, 0.16)), c(&mix(bg, up, if light { 0.09 } else { 0.10 })), c(&mix(bg, up, 0.03))];
    let (w, h) = (960u32, 600u32);
    image::RgbaImage::from_fn(w, h, |x, y| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        // which wave this point is in, with a soft edge of a few pixels between two
        let at = (fy * 0.9 + fx * 0.55 + (fx * 5.2 + 0.6).sin() * 0.085 + (fx * 2.1 + fy * 1.4).cos() * 0.07 + 0.08) * 3.2;
        let i = at.floor().max(0.0);
        let edge = ((at - i - 0.94) / 0.06).clamp(0.0, 1.0);
        let (p, q) = (bands[i as usize % 5], bands[(i as usize + 1) % 5]);
        let m = |a: f32, b: f32| (a + (b - a) * edge) as u8;
        image::Rgba([m(p.0, q.0), m(p.1, q.1), m(p.2, q.2), 255])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_from_before_keeps_its_colours() {
        assert_eq!(pick("crimson", "", ""), Pick { id: "flat", accent: "#e03232".into(), bg: "#0d0d10".into() });
        assert_eq!(pick("custom", "#112233", "#050505"), Pick { id: "flat", accent: "#112233".into(), bg: "#050505".into() });
        assert_eq!(pick("paper", "", "").id, "light");
        // never picked: ours, whatever is left over in the file
        assert_eq!(pick("", "#7c5cff", "#0d0d10").accent, ACCENT);
        assert_eq!(pick("glass", "#e03232", "").accent, "#e03232");
    }

    #[test]
    fn the_buttons_have_the_colour_until_one_is_picked() {
        let v = |btn: &str| crate::settings::theme_vars("flat", "#e03232", "", btn);
        assert!(v("").btn == v("").accent && v("#00ff00").btn != v("").accent);
        assert_eq!(v("#ffffff").on_btn, slint::Color::from_rgb_u8(13, 13, 16));
    }

    #[test]
    fn glass_has_something_behind_it_and_flat_has_not() {
        let w = Want { glass: true, blur: 12, accent: ACCENT.into(), bg: BG.into(), ..Default::default() };
        let (sharp, soft) = make(&w).unwrap();
        assert!(sharp.width() == 960 && soft.width() == BLUR_SIDE);
        assert!(make(&Want { glass: false, pic: "Z:/not/there.png".into(), ..w }).is_none());
    }
}
