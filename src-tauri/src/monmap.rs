//! The monitors as Windows has them right now: where they stand (the same map as Settings > System > Display), how big they are,
//! what they are called, and a number each. Asked again only when the desktop's layout changed, so a monitor that is plugged in or
//! moved shows up by itself (27 Dec 2026).
//! Windows has no call that gives the numbers its own Settings page shows, so each monitor keeps the number it got first
//! (`monitor_numbers` in the settings, by the monitor itself and not by "DISPLAY2", which Windows hands out anew). The picker can change it.

use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mon {
    /// what the recorder opens: "\\.\DISPLAY2"
    pub gdi: String,
    /// the monitor itself and its socket: "AOC2741#UID4355"
    pub id: String,
    /// "Q27G41ZDF"; "" = Windows doesn't know
    pub model: String,
    pub number: u32,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub primary: bool,
}

impl Mon {
    pub fn title(&self) -> String { format!("Monitor {}", self.number) }
}

/// Which monitor it is, the same after a restart: maker and model from its own data, and the plug it's in ("AOC2741#UID4355").
/// Not from `monitorDevicePath`: that came back empty for every monitor on Windows 11 26300.
pub fn ident(maker: u16, product: u16, plug: u32) -> String {
    if maker == 0 && product == 0 { return String::new(); }
    let m = maker.swap_bytes(); // three letters of 5 bits each, the high byte first
    let letter = |n: u16| (b'@' + ((m >> n) & 31) as u8) as char;
    format!("{}{}{}{product:04X}#UID{plug}", letter(10), letter(5), letter(0))
}

/// Gives every monitor its number. `known` = the numbers from before; the same model on another socket keeps its number when its own
/// socket is empty. New ones get the lowest free number. Returns the whole list to remember.
pub fn number(list: &mut [Mon], known: &[(String, u32)]) -> Vec<(String, u32)> {
    let kind = |id: &str| id.split('#').next().unwrap_or("").to_string();
    let here: Vec<String> = list.iter().map(|m| m.id.clone()).collect();
    let mut keep: Vec<(String, u32)> = known.to_vec();
    for m in list.iter_mut() { m.number = 0; }
    for m in list.iter_mut() {
        if let Some(k) = keep.iter().find(|k| k.0 == m.id) { m.number = k.1; }
    }
    for m in list.iter_mut().filter(|m| m.number == 0) {
        if let Some(k) = keep.iter_mut().find(|k| kind(&k.0) == kind(&m.id) && !here.contains(&k.0)) {
            k.0 = m.id.clone();
            m.number = k.1;
        }
    }
    for i in 0..list.len() {
        // two with one number (a hand-edited file): the second counts as new
        let taken = |n: u32, l: &[Mon]| l.iter().enumerate().any(|(j, m)| j != i && m.number == n);
        if list[i].number == 0 || list[..i].iter().any(|m| m.number == list[i].number) {
            let n = (1..).find(|n| !taken(*n, list)).unwrap_or(1);
            // a monitor that isn't here gives its number up only to nobody: take one nobody ever had when there is one
            let never = (1..=list.len() as u32).find(|n| !taken(*n, list) && !keep.iter().any(|k| k.1 == *n));
            list[i].number = never.unwrap_or(n);
            keep.retain(|k| k.0 != list[i].id);
            keep.push((list[i].id.clone(), list[i].number));
        }
    }
    keep
}

/// Which monitor the recorder calls its main one: "" (Windows' main monitor) while that one is ticked, else the first ticked
pub fn main_of(list: &[Mon], off: &[String]) -> String {
    let on = |m: &&Mon| !off.contains(&m.id);
    match list.iter().find(|m| m.primary) {
        Some(p) if !on(&p) => list.iter().find(on).map_or(String::new(), |m| m.gdi.clone()),
        _ => String::new(),
    }
}

/// Resolve a concrete output every time. An empty selection never means "use the primary".
pub fn allowed(list: &[Mon], off: &[String]) -> Option<(String, String)> {
    list.iter().filter(|m| !m.gdi.is_empty() && !off.contains(&m.id))
        .min_by_key(|m| !m.primary).map(|m| (m.id.clone(), m.gdi.clone()))
}

#[cfg(windows)]
static RECORDING: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);
#[cfg(windows)]
pub fn resolve(off: &[String]) -> Option<String> {
    let choice = allowed(&now(), off);
    *RECORDING.lock().unwrap_or_else(|e| e.into_inner()) = choice.clone();
    choice.map(|v| v.1)
}
#[cfg(windows)]
pub fn changed(off: &[String]) -> bool {
    let next = allowed(&now(), off);
    *RECORDING.lock().unwrap_or_else(|e| e.into_inner()) != next
}

/// boxes for a map of `w` x `h`: every monitor's place in it, the whole layout centred and as big as fits
pub fn boxes(rects: &[(i32, i32, u32, u32)], w: f32, h: f32) -> Vec<(f32, f32, f32, f32)> {
    let Some(l) = rects.iter().map(|r| r.0).min() else { return vec![] };
    let t = rects.iter().map(|r| r.1).min().unwrap_or(0);
    let r = rects.iter().map(|r| r.0 + r.2 as i32).max().unwrap_or(1);
    let b = rects.iter().map(|r| r.1 + r.3 as i32).max().unwrap_or(1);
    let (fw, fh) = ((r - l).max(1) as f32, (b - t).max(1) as f32);
    let k = (w / fw).min(h / fh);
    let (ox, oy) = ((w - fw * k) / 2.0, (h - fh * k) / 2.0);
    rects.iter().map(|q| (ox + (q.0 - l) as f32 * k, oy + (q.1 - t) as f32 * k, q.2 as f32 * k, q.3 as f32 * k)).collect()
}

static KNOWN: Mutex<Vec<(String, u32)>> = Mutex::new(Vec::new());
type Seen = (Vec<(isize, i32, i32, i32, i32)>, Vec<(String, u32)>, Vec<Mon>);
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// the numbers from the settings
pub fn remember(known: &[(String, u32)]) {
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = known.to_vec();
}
/// what the settings should hold now (new monitors have been given numbers)
pub fn numbers() -> Vec<(String, u32)> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The monitors now, left to right as numbered. Cheap: Windows is only asked in full when the layout isn't the one from before.
#[cfg(windows)]
pub fn now() -> Vec<Mon> {
    let (sig, known) = (layout(), numbers());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((s, k, l)) = seen.as_ref() {
        if *s == sig && *k == known { return l.clone(); }
    }
    *seen = None;
    let names = names();
    let outputs = crate::gpucap::list_monitors();
    let expected = outputs.len();
    let mut list: Vec<Mon> = outputs.into_iter().filter_map(|m| {
        let n = verified(&names, &m.name)?;
        Some(Mon { id: n.2.clone(), model: n.1.clone(),
            gdi: m.name, number: 0, x: m.x, y: m.y, w: m.width, h: m.height, primary: m.primary })
    }).collect();
    let keep = number(&mut list, &known);
    list.sort_by_key(|m| m.number);
    // nothing at all (the screens are off, the driver restarts): not a layout worth keeping
    if !list.is_empty() && list.len() == expected && list.len() == sig.len() {
        remember(&keep);
        *seen = Some((sig, keep, list.clone()));
    }
    list
}
#[cfg(not(windows))]
pub fn now() -> Vec<Mon> { let _ = &SEEN; vec![] }

/// every monitor's handle and place
#[cfg(windows)]
fn layout() -> Vec<(isize, i32, i32, i32, i32)> {
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, r: *mut RECT, to: LPARAM) -> BOOL {
        // SAFETY: `to` is the Vec below, alive for the call; r is Windows' own rectangle
        let (v, r) = unsafe { (&mut *(to.0 as *mut Vec<(isize, i32, i32, i32, i32)>), &*r) };
        v.push((m.0 as isize, r.left, r.top, r.right, r.bottom));
        true.into()
    }
    let mut v: Vec<(isize, i32, i32, i32, i32)> = vec![];
    // SAFETY: the callback only runs inside this call and only touches `v`
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize)) };
    v
}

fn verified<'a>(names: &'a [(String, String, String)], gdi: &str) -> Option<&'a (String, String, String)> {
    let mut matches = names.iter().filter(|n| n.0.eq_ignore_ascii_case(gdi));
    let n = matches.next()?;
    (!n.2.is_empty() && matches.next().is_none()).then_some(n)
}

#[test]
fn missing_or_ambiguous_identity_is_not_a_new_screen() {
    let n = ("DISPLAY2".to_string(), String::new(), String::new());
    assert!(verified(&[], "display2").is_none());
    assert!(verified(&[n.clone()], "display2").is_none());
    let valid = (n.0, n.1, "physical".into());
    assert!(verified(&[valid.clone()], "display2").is_some());
    assert!(verified(&[valid.clone(), valid], "display2").is_none());
}

/// (GDI name, model, short id) of every active monitor
#[cfg(windows)]
fn names() -> Vec<(String, String, String)> {
    use crate::gpucap::wide;
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    let mut v = vec![];
    // SAFETY: the path and mode buffers are sized from GetDisplayConfigBufferSizes and outlive the calls.
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS { return v; }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) != ERROR_SUCCESS { return v; }
        for p in &paths[..np as usize] {
            let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            src.header.adapterId = p.sourceInfo.adapterId;
            src.header.id = p.sourceInfo.id;
            let mut to = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            to.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            to.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            to.header.adapterId = p.targetInfo.adapterId;
            to.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut src.header) != 0 || DisplayConfigGetDeviceInfo(&mut to.header) != 0 { continue; }
            v.push((wide(&src.viewGdiDeviceName), wide(&to.monitorFriendlyDeviceName), ident(to.edidManufactureId, to.edidProductCodeId, p.targetInfo.id)));
        }
    }
    v
}

/// the monitor a window is on ("" = can't be told)
#[cfg(windows)]
pub fn of_window(hwnd: isize) -> String {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONULL};
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: Windows checks the window handle; mi is the whole EX struct with its size set, alive for the call.
    let known = unsafe {
        let m = MonitorFromWindow(HWND(hwnd as _), MONITOR_DEFAULTTONULL);
        !m.is_invalid() && GetMonitorInfoW(m, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool()
    };
    if known { crate::gpucap::wide(&mi.szDevice) } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(id: &str, primary: bool) -> Mon { Mon { id: id.into(), gdi: format!("gdi-{id}"), primary, ..Default::default() } }

    #[test]
    fn monmap_numbers_stay_with_the_monitor() {
        let known = vec![("AOC#UID1".to_string(), 1), ("MSI#UID2".to_string(), 2), ("ACR#UID3".to_string(), 3)];
        let mut l = vec![m("MSI#UID2", true), m("AOC#UID1", false), m("ACR#UID3", false), m("DEL#UID9", false)];
        let keep = number(&mut l, &known);
        assert_eq!(l.iter().map(|m| m.number).collect::<Vec<_>>(), [2, 1, 3, 4], "a fourth one gets the next number");
        assert_eq!(keep.len(), 4);
        // the same monitor on another socket
        let mut l = vec![m("MSI#UID7", true), m("AOC#UID1", false)];
        let keep = number(&mut l, &known);
        assert_eq!((l[0].number, l[1].number, keep.len()), (2, 1, 3));
        // nothing known, two of one model
        let mut l = vec![m("X#UID1", true), m("X#UID2", false)];
        number(&mut l, &[]);
        assert_eq!((l[0].number, l[1].number), (1, 2));
    }

    #[test]
    fn monmap_main_monitor_follows_the_ticks() {
        let l = vec![m("a", false), m("b", true), m("c", false)];
        assert_eq!(main_of(&l, &[]), "");
        assert_eq!(allowed(&l, &["b".into()]).unwrap().1, "gdi-a");
        assert_eq!(allowed(&l[1..2], &["b".into()]), None);
        assert_eq!(allowed(&[], &[]), None);
        assert_eq!(main_of(&l, &["b".into()]), "gdi-a");
        assert_eq!(main_of(&l, &["a".into(), "b".into()]), "gdi-c");
    }

    #[test]
    fn monmap_boxes_keep_the_layout() {
        // Huss's three: one on top of the other, a portrait one on the left
        let b = boxes(&[(0, -1440, 2560, 1440), (0, 0, 2560, 1440), (-1080, -868, 1080, 1920)], 364.0, 288.0);
        assert_eq!(b[0].0, b[1].0);
        assert!((b[0].1 + b[0].3 - b[1].1).abs() < 0.01 && (b[2].0 + b[2].2 - b[0].0).abs() < 0.01);
        assert!((b[2].0 - 0.0).abs() < 0.01 && b.iter().all(|r| r.0 + r.2 <= 364.01 && r.1 + r.3 <= 288.01));
        assert!(boxes(&[], 10.0, 10.0).is_empty());
    }

    #[test]
    fn monmap_idents() {
        // A = 1, O = 15, C = 3
        assert_eq!(ident(((1u16 << 10) | (15 << 5) | 3).swap_bytes(), 0x2741, 4355), "AOC2741#UID4355");
        assert_eq!(ident(0, 0, 1), "");
    }
}
