//! The menu under the recording status (ui/screens.slint): Game or Desktop, and the monitors to record. The monitors come from Windows
//! while Echo runs, so one that is plugged in or moved shows up by itself. All of them are recorded until one is unticked.

use crate::settings::Store;
use crate::{AppWindow, MonBox, MonSet, Scr, SetOpt};
use echo_core::monmap::{self, Mon};
use echo_core::settings::MonQuality;
use serde_json::json;
use slint::{ComponentHandle, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

type Px = SharedPixelBuffer<Rgba8Pixel>;

const MAP: (f32, f32) = (240.0, 190.0);
/// the longer side of a box's picture
const PIC: u32 = 400;

thread_local! {
    static ROWS: Rc<VecModel<MonBox>> = Rc::new(VecModel::default());
    /// the monitors the menu shows
    static HERE: RefCell<Vec<Mon>> = const { RefCell::new(Vec::new()) };
    static SETS: Rc<VecModel<MonSet>> = Rc::new(VecModel::default());
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn off(st: &Store) -> Vec<String> {
    st.v.get("monitors_off").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
}

type Qualities = std::collections::BTreeMap<String, MonQuality>;
fn qualities(st: &Store) -> Qualities {
    st.v.get("monitor_quality").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// the monitor the main recording films: Settings > Quality is about this one
fn main_id(here: &[Mon], off: &[String]) -> String {
    let gdi = monmap::main_of(here, off);
    here.iter().find(|m| if gdi.is_empty() { m.primary } else { m.gdi == gdi }).map(|m| m.id.clone()).unwrap_or_default()
}

/// what the main recording has: resolution, frame rate, average bitrate
fn main_quality(st: &Store) -> MonQuality {
    MonQuality { resolution: st.s("resolution"), fps: st.n("fps") as u32, mbps: (st.n("bitrate_mbps") * st.smart_pct()).round() as u32 }
}

fn res_name(r: &str) -> String {
    if r.parse::<u32>().is_ok() { format!("{r}p") } else { "Native".into() }
}

/// what a click on one of the three values offers: (value, text). "" = like the main monitor
fn choices(what: &str, m: &Mon, main: Option<u32>) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = main.map(|n| (String::new(), format!("Same as {n}"))).into_iter().collect();
    match what {
        "res" => {
            v.push(("native".into(), "Native".into()));
            // never enlarged, so only what is smaller than the monitor
            v.extend([1440, 1080, 720].iter().filter(|h| **h < m.w.min(m.h)).map(|h| (h.to_string(), format!("{h}p"))));
        }
        "fps" => v.extend([30, 60, 120, 144].iter().map(|n| (n.to_string(), n.to_string()))),
        _ => v.extend([4, 8, 12, 20, 30, 40].iter().map(|n| (n.to_string(), n.to_string()))),
    }
    v
}

/// one monitor's quality after a pick; nothing left that is its own = it goes with the main one again
fn with(mut all: Qualities, id: &str, what: &str, val: &str) -> Qualities {
    let q = all.entry(id.into()).or_default();
    match what {
        "res" => q.resolution = val.into(),
        "fps" => q.fps = val.parse().unwrap_or(0),
        _ => q.mbps = val.parse().unwrap_or(0),
    }
    if *q == MonQuality::default() {
        all.remove(id);
    }
    all
}

/// the unticked ones after a click on `id`; None = it is the last ticked one of those that are here
fn toggled(here: &[Mon], off: &[String], id: &str) -> Option<Vec<String>> {
    let mut new = off.to_vec();
    if new.iter().any(|o| o == id) {
        new.retain(|o| o != id);
        return Some(new);
    }
    new.push(id.into());
    here.iter().any(|m| !new.contains(&m.id)).then_some(new)
}

/// `id` takes the next number (after the last one: 1) and gives its own to the monitor that had it
fn renumbered(here: &[Mon], known: &[(String, u32)], id: &str) -> Vec<(String, u32)> {
    let mut new = known.to_vec();
    let Some(old) = here.iter().find(|m| m.id == id).map(|m| m.number) else { return new };
    let next = if old >= here.len() as u32 { 1 } else { old + 1 };
    for k in new.iter_mut() {
        if k.0 == id {
            k.1 = next;
        } else if k.1 == next {
            k.1 = old;
        }
    }
    new
}

/// the numbers the settings hold
fn known(st: &Store) -> Vec<(String, u32)> {
    st.v.get("monitor_numbers").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// Windows' monitors now; a new one's number goes into the settings. true = they changed
pub fn reread(st: &mut Store) -> bool {
    let had = known(st);
    if monmap::numbers().is_empty() && !had.is_empty() {
        monmap::remember(&had);
    }
    let list = monmap::now();
    let has = monmap::numbers();
    if !list.is_empty() && has != had {
        let _ = st.write(&[("monitor_numbers", json!(has))]);
    }
    let new = HERE.with(|h| *h.borrow() != list);
    if new {
        HERE.with(|h| *h.borrow_mut() = list);
    }
    new
}

fn show(a: &AppWindow, st: &Store) {
    let g = a.global::<Scr>();
    g.set_game(st.s("capture") == "game");
    let off = off(st);
    HERE.with(|h| {
        let here = h.borrow();
        let (main, all, m0) = (main_id(&here, &off), qualities(st), main_quality(st));
        let rows: Vec<MonSet> = here.iter().map(|m| {
            let q = if m.id == main { MonQuality::default() } else { all.get(&m.id).cloned().unwrap_or_default() };
            MonSet {
                num: m.number.to_string().into(),
                model: m.model.clone().into(),
                main: m.id == main,
                on: !off.contains(&m.id),
                res: res_name(if q.resolution.is_empty() { &m0.resolution } else { &q.resolution }).into(),
                fps: format!("{} FPS", if q.fps == 0 { m0.fps } else { q.fps }).into(),
                mbps: format!("{} Mbps", if q.mbps == 0 { m0.mbps } else { q.mbps }).into(),
                own_res: !q.resolution.is_empty(),
                own_fps: q.fps > 0,
                own_mbps: q.mbps > 0,
            }
        }).collect();
        let main_no = here.iter().find(|m| m.id == main).map(|m| m.number);
        g.set_main_num(main_no.unwrap_or(1) as i32);
        SETS.with(|s| {
            if s.row_count() == rows.len() {
                rows.into_iter().enumerate().for_each(|(i, r)| if s.row_data(i).as_ref() != Some(&r) { s.set_row_data(i, r) });
            } else {
                s.set_vec(rows);
                g.set_open(-1);
            }
        });
        // the choices of the value that was clicked
        let what = g.get_what().to_string();
        let opts: Vec<SetOpt> = here.get(g.get_open().max(0) as usize).filter(|_| g.get_open() >= 0).map(|m| {
            let is_main = m.id == main;
            let q = if is_main { m0.clone() } else { all.get(&m.id).cloned().unwrap_or_default() };
            let num = |n: u32| if n == 0 { String::new() } else { n.to_string() };
            let now = match what.as_str() { "res" => q.resolution, "fps" => num(q.fps), _ => num(q.mbps) };
            choices(&what, m, main_no.filter(|_| !is_main)).into_iter().map(|(id, label)| SetOpt { on: id == now, id: id.into(), label: label.into() }).collect()
        }).unwrap_or_default();
        if g.get_opts().iter().ne(opts.iter().cloned()) {
            g.set_opts(ModelRc::new(VecModel::from(opts)));
        }
    });
    HERE.with(|h| {
        let h = h.borrow();
        let places = monmap::boxes(&h.iter().map(|m| (m.x, m.y, m.w, m.h)).collect::<Vec<_>>(), MAP.0, MAP.1);
        let top = places.iter().map(|b| b.1).fold(f32::MAX, f32::min);
        let end = places.iter().map(|b| b.1 + b.3).fold(0.0, f32::max);
        g.set_used_h(if places.is_empty() { 0.0 } else { end - top });
        ROWS.with(|r| {
            let old: Vec<MonBox> = r.iter().collect();
            let rows: Vec<MonBox> = h.iter().zip(places).map(|(m, b)| MonBox {
                x: b.0, y: b.1 - top, w: b.2, h: b.3,
                num: m.number.to_string().into(),
                name: format!("Monitor {}", m.number).into(),
                model: m.model.clone().into(),
                id: m.id.clone().into(),
                on: !off.contains(&m.id),
                pic: old.iter().find(|o| o.id == m.id.as_str()).map(|o| o.pic.clone()).unwrap_or_default(),
            }).collect();
            // the same boxes stay: a new list would drop a click that is on its way
            if rows.len() == old.len() {
                rows.into_iter().enumerate().for_each(|(i, b)| if old[i] != b { r.set_row_data(i, b) });
            } else {
                r.set_vec(rows);
            }
        });
    });
}

/// a new picture for every box, made on a thread
fn pictures() {
    if BUSY.with(|b| b.replace(true)) {
        return;
    }
    let mons: Vec<(String, (i32, i32, u32, u32))> = HERE.with(|h| h.borrow().iter().map(|m| (m.id.clone(), (m.x, m.y, m.w, m.h))).collect());
    crate::lib_net::bg(
        move || mons.into_iter().filter_map(|(id, at)| grab(at).map(|p| (id, p))).collect::<Vec<(String, Px)>>(),
        |pics| {
            BUSY.with(|b| b.set(false));
            ROWS.with(|r| for i in 0..r.row_count() {
                let Some(mut b) = r.row_data(i) else { continue };
                let Some(p) = pics.iter().find(|p| b.id == p.0.as_str()) else { continue };
                b.pic = slint::Image::from_rgba8(p.1.clone());
                r.set_row_data(i, b);
            });
        },
    );
}

/// this part of the desktop, small
#[cfg(windows)]
fn grab((x, y, w, h): (i32, i32, u32, u32)) -> Option<Px> {
    use windows_sys::Win32::Graphics::Gdi::*;
    let k = PIC as f32 / w.max(h).max(1) as f32;
    let (pw, ph) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
    let mut px = Px::new(pw, ph);
    // SAFETY: every handle made here is given back below; GetDIBits writes pw * ph * 4 bytes, the size of `px`
    let ok = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, pw as i32, ph as i32);
        let old = SelectObject(dc, bmp as _);
        SetStretchBltMode(dc, HALFTONE);
        let drawn = StretchBlt(dc, 0, 0, pw as i32, ph as i32, screen, x, y, w as i32, h as i32, SRCCOPY) != 0;
        SelectObject(dc, old);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = pw as i32;
        info.bmiHeader.biHeight = -(ph as i32); // top row first
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let got = drawn && GetDIBits(dc, bmp, 0, ph, px.make_mut_bytes().as_mut_ptr() as _, &mut info, DIB_RGB_COLORS) == ph as i32;
        DeleteObject(bmp as _);
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
        got
    };
    // Windows gives blue first and no alpha
    px.make_mut_slice().iter_mut().for_each(|p| *p = Rgba8Pixel { r: p.b, g: p.g, b: p.r, a: 255 });
    ok.then_some(px)
}
#[cfg(not(windows))]
fn grab(_: (i32, i32, u32, u32)) -> Option<Px> {
    None
}

pub fn wire(app: &AppWindow, store: Rc<RefCell<Store>>, redraw: Rc<dyn Fn()>) {
    let g = app.global::<Scr>();
    g.set_boxes(ModelRc::from(ROWS.with(|r| r.clone())));
    g.set_sets(ModelRc::from(SETS.with(|r| r.clone())));
    reread(&mut store.borrow_mut());
    // a write to the settings: the recorder takes it, the menu and the Settings page show it
    let save: Rc<dyn Fn(&[(&str, serde_json::Value)])> = {
        let (w, st, redraw) = (app.as_weak(), store.clone(), redraw.clone());
        Rc::new(move |keys| {
            let done = st.borrow_mut().write(keys);
            let Some(a) = w.upgrade() else { return };
            match done {
                Ok(()) => crate::lib_set::changed(true),
                Err(e) => crate::toast(&a, &e),
            }
            show(&a, &st.borrow());
            redraw();
        })
    };
    {
        let (w, st) = (app.as_weak(), store.clone());
        g.on_look(move |first| {
            let Some(a) = w.upgrade() else { return };
            if first {
                a.global::<Scr>().set_open(-1);
            }
            reread(&mut st.borrow_mut());
            show(&a, &st.borrow());
            pictures();
        });
    }
    {
        let (w, st, save) = (app.as_weak(), store.clone(), save.clone());
        g.on_tick(move |i| {
            let Some(a) = w.upgrade() else { return };
            let here = HERE.with(|h| h.borrow().clone());
            let Some(m) = here.get(i as usize) else { return };
            let was = off(&st.borrow());
            match toggled(&here, &was, &m.id) {
                Some(new) => save(&[("monitor", json!(monmap::main_of(&here, &new))), ("monitors_off", json!(new))]),
                None => crate::toast(&a, "One monitor has to stay ticked"),
            }
        });
    }
    {
        let (w, st) = (app.as_weak(), store.clone());
        g.on_edit(move |i, what| {
            let Some(a) = w.upgrade() else { return };
            let g = a.global::<Scr>();
            let again = g.get_open() == i && g.get_what() == what;
            g.set_open(if again { -1 } else { i });
            g.set_what(what);
            show(&a, &st.borrow());
        });
    }
    {
        let (w, st, save) = (app.as_weak(), store.clone(), save.clone());
        g.on_choose(move |val| {
            let Some(a) = w.upgrade() else { return };
            let g = a.global::<Scr>();
            let (here, what) = (HERE.with(|h| h.borrow().clone()), g.get_what().to_string());
            let Some(m) = here.get(g.get_open().max(0) as usize) else { return };
            let (is_main, all, pct) = {
                let st = st.borrow();
                (main_id(&here, &off(&st)) == m.id, qualities(&st), st.smart_pct())
            };
            // the main one has the settings of Settings > Quality themselves
            let num = val.parse::<u32>().unwrap_or(0);
            match (is_main, what.as_str()) {
                (true, "res") => save(&[("resolution", json!(val.as_str()))]),
                (true, "fps") if num > 0 => save(&[("fps", json!(num))]),
                (true, "mbps") if num > 0 => save(&[("bitrate_mbps", json!((num as f64 / pct).round().clamp(4.0, 80.0) as u32))]),
                (true, _) => {}
                _ => save(&[("monitor_quality", json!(with(all, &m.id, &what, &val)))]),
            }
        });
    }
    {
        let save = save.clone();
        g.on_renumber(move |i| {
            let here = HERE.with(|h| h.borrow().clone());
            let Some(m) = here.get(i as usize) else { return };
            let new = renumbered(&here, &monmap::numbers(), &m.id);
            monmap::remember(&new);
            HERE.with(|h| *h.borrow_mut() = monmap::now());
            save(&[("monitor_numbers", json!(new))]);
        });
    }
    {
        let st = store.clone();
        g.on_set_game(move |on| {
            if (st.borrow().s("capture") == "game") != on {
                save(&[("capture", json!(if on { "game" } else { "screen" }))]);
            }
        });
    }
    let w = app.as_weak();
    g.on_restart(move || if let Some(a) = w.upgrade() {
        a.invoke_rec_act("restart".into());
    });
    // a monitor plugged in, taken away or moved while Echo is open: Settings > Quality lists it too
    let every = slint::Timer::default();
    every.start(slint::TimerMode::Repeated, Duration::from_secs(3), move || {
        let Ok(mut st) = store.try_borrow_mut() else { return };
        if reread(&mut st) {
            st.monitors = crate::settings::monitors();
            let shown = st.sec == "quality" || !st.query.is_empty();
            drop(st);
            if shown {
                redraw();
            }
        }
    });
    std::mem::forget(every); // as long as Echo runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three() -> Vec<Mon> {
        let m = |id: &str, number, primary| Mon { gdi: format!("G{number}"), id: id.into(), model: id.into(), number, x: 0, y: 0, w: 100, h: 50, primary };
        vec![m("top", 1, false), m("main", 2, true), m("left", 3, false)]
    }

    #[test]
    fn screens_one_monitor_always_stays() {
        let here = three();
        let a = toggled(&here, &[], "top").unwrap();
        assert_eq!(a, ["top"]);
        let b = toggled(&here, &a, "left").unwrap();
        assert_eq!(toggled(&here, &b, "main"), None, "the last one");
        assert_eq!(toggled(&here, &b, "top").unwrap(), ["left"], "ticked again");
        // one that isn't plugged in doesn't count as the one that stays
        assert_eq!(toggled(&here[..1], &[], "top"), None);
        // without the main monitor the first ticked one is the clip's main picture
        assert_eq!(monmap::main_of(&here, &["main".to_string()]), "G1");
        assert_eq!(monmap::main_of(&here, &a), "");
    }

    #[test]
    fn screens_a_number_is_swapped_never_doubled() {
        let here = three();
        let known: Vec<(String, u32)> = here.iter().map(|m| (m.id.clone(), m.number)).collect();
        let n = |v: &[(String, u32)]| v.iter().map(|k| k.1).collect::<Vec<_>>();
        assert_eq!(n(&renumbered(&here, &known, "top")), [2, 1, 3]);
        assert_eq!(n(&renumbered(&here, &known, "left")), [3, 2, 1], "after the last comes 1");
        assert_eq!(n(&renumbered(&here, &known, "gone")), [1, 2, 3]);
    }

    #[test]
    fn screens_a_monitor_has_its_own_quality_until_it_goes_with_the_main_one_again() {
        let q = with(Qualities::new(), "left", "fps", "30");
        let q = with(q, "left", "res", "1080");
        assert_eq!(q["left"], MonQuality { resolution: "1080".into(), fps: 30, mbps: 0 });
        let q = with(q, "left", "fps", "");
        assert_eq!(q["left"].fps, 0);
        assert!(with(q, "left", "res", "").is_empty());
        let here = three();
        assert_eq!(main_id(&here, &[]), "main");
        assert_eq!(main_id(&here, &["main".to_string()]), "top");
        // a 1080p monitor isn't offered 1440p or its own height
        let m = Mon { w: 1080, h: 1920, ..here[0].clone() };
        let ids = |v: Vec<(String, String)>| v.into_iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(ids(choices("res", &m, Some(2))), ["", "native", "720"]);
        assert_eq!(ids(choices("fps", &m, None)), ["30", "60", "120", "144"]);
    }

    /// a real look at this PC's screens (a PC without one has nothing to check)
    #[cfg(windows)]
    #[test]
    fn screens_a_picture_of_every_monitor() {
        for m in monmap::now() {
            let p = grab((m.x, m.y, m.w, m.h)).expect("a picture");
            assert_eq!(p.width().max(p.height()), PIC);
            assert_eq!(m.w > m.h, p.width() > p.height());
        }
    }
}
