//! 2 Jan 2027: no white flash when Echo opens. Windows throws away what is drawn into a window that isn't on screen yet, so
//! the first thing to be seen was an empty white window, then a small one that jumped to full size. Now the window is made
//! "cloaked": for Windows and for Echo it is open, only the screen doesn't get it. Once a picture in its final size is
//! drawn, the cloak comes off. Whatever goes wrong, it comes off after LONGEST: a window nobody sees would be far worse.
#![cfg_attr(not(windows), allow(dead_code))]
use std::time::Duration;

const LONGEST: Duration = Duration::from_millis(1500);

/// `drawn`: the size of the last picture, `is`: the window's size now, `moving`: it's still being maximized or put in its place
fn ready(on: bool, moving: bool, drawn: (u32, u32), is: (u32, u32), since: Duration) -> bool {
    since >= LONGEST || (on && !moving && is.0 > 0 && drawn == is)
}

#[cfg(not(windows))]
pub fn cloak(_: &crate::AppWindow) {}
#[cfg(not(windows))]
pub fn drawn(_: &crate::AppWindow) {}
#[cfg(windows)]
pub use win::{cloak, drawn};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::AppWindow;
    use slint::winit_030::WinitWindowAccessor;
    use slint::ComponentHandle;
    use std::cell::Cell;
    use std::time::Instant;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(h: HWND, what: u32, v: *const core::ffi::c_void, len: u32) -> i32;
        fn DwmFlush() -> i32;
    }
    const DWMWA_CLOAK: u32 = 13;

    thread_local! {
        static SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
        static DRAWN: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
        static TICK: slint::Timer = slint::Timer::default();
    }

    fn hwnd(a: &AppWindow) -> Option<HWND> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match a.window().window_handle().window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    fn put(h: HWND, on: bool) -> bool {
        let v: i32 = on.into();
        unsafe { DwmSetWindowAttribute(h, DWMWA_CLOAK, (&raw const v).cast(), 4) == 0 } // SAFETY: Echo's own live window, and a BOOL that outlives the call.
    }

    /// the window is about to draw for the first time (Slint does that just before it shows it)
    pub fn cloak(a: &AppWindow) {
        let Some(h) = hwnd(a) else { return };
        if SINCE.get().is_some() || unsafe { IsWindowVisible(h) } != 0 || !put(h, true) { // SAFETY: a plain question about Echo's own window.
            return;
        }
        SINCE.set(Some(Instant::now()));
        let w = a.as_weak();
        TICK.with(|t| t.start(slint::TimerMode::Repeated, Duration::from_millis(5), move || if let Some(a) = w.upgrade() { tick(&a) }));
    }

    /// a picture of the window is done
    pub fn drawn(a: &AppWindow) {
        if SINCE.get().is_some() {
            let s = a.window().size();
            DRAWN.set((s.width, s.height));
        }
    }

    fn tick(a: &AppWindow) {
        let (Some(since), Some(h)) = (SINCE.get(), hwnd(a)) else { return };
        let (on, is) = a.window().with_winit_window(|w| (w.is_visible() == Some(true), w.inner_size().into())).unwrap_or((false, (0, 0)));
        if !on && since.elapsed() < LONGEST {
            return;
        }
        if !ready(on, crate::rec_core::maximizing() || crate::autoupd::back::placing(), DRAWN.get(), is, since.elapsed()) {
            return a.window().request_redraw();
        }
        unsafe { DwmFlush() }; // SAFETY: waits until Windows has taken the picture, at most one screen refresh.
        if put(h, false) {
            TICK.with(|t| t.stop());
            SINCE.set(None);
            eprintln!("start: the window was let on the screen {} ms after its first picture, {} x {}", since.elapsed().as_millis(), is.0, is.1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_seen_with_a_picture_in_its_last_size_or_after_a_while() {
        let (small, full, soon) = ((1500, 900), (2560, 1392), Duration::from_millis(40));
        assert!(!ready(false, false, small, small, soon), "not open yet");
        assert!(!ready(true, true, small, small, soon), "about to be maximized");
        assert!(!ready(true, false, small, full, soon), "maximized, not drawn like that yet");
        assert!(!ready(true, false, (0, 0), (0, 0), soon));
        assert!(ready(true, false, full, full, soon));
        assert!(ready(false, true, (0, 0), full, LONGEST), "never stays away");
    }
}
