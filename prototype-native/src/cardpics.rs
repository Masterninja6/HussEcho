//! The library's card pictures, read and decoded away from the window. Four at a time, the newest wish first (= the cards on the screen now);
//! the sharper 720 px ones that still have to be made with ffmpeg have a thread of their own. One thread did it all in a row before, and while
//! ffmpeg made one picture every other card waited.
//!
//! 17 Nov 2026 (library froze + went black far down a big library, then needed a restart): wishes were handled strictly in order, so after fast
//! scrolling the cards on screen waited behind every card passed. Newest first, and only the newest slow ones are kept.
use crate::library::{card_hi_fresh, card_hi_path, decode, make_card_hi};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};

pub type Pixels = slint::SharedPixelBuffer<slint::Rgb8Pixel>;
type Wish = (usize, PathBuf, Option<PathBuf>);
const SLOW_MAX: usize = 60;
const AT_ONCE: usize = 4;

#[derive(Default)]
struct Wishes {
    quick: Vec<(u64, Wish)>,
    slow: VecDeque<(u64, usize, PathBuf, PathBuf, PathBuf)>,
    /// a card's newest wish: two threads may have the same card, and the older picture must not come last
    last: HashMap<usize, u64>,
    n: u64,
    over: bool,
}

#[derive(Default)]
struct Shared(Mutex<Wishes>, Condvar);

impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut Wishes) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
    /// waits for the next piece of work; None = Echo is closing
    fn next<T>(&self, mut take: impl FnMut(&mut Wishes) -> Option<T>) -> Option<T> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(t) = take(&mut g) { return Some(t); }
            if g.over { return None; }
            g = self.1.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// `show` gets each picture (called on one of the threads here)
pub fn start(wishes: Receiver<Wish>, show: impl Fn(usize, Pixels) + Send + Sync + 'static) {
    let s = Arc::new(Shared::default());
    let show = Arc::new(move |s: &Shared, n: u64, idx: usize, px: Pixels| {
        if s.with(|w| w.last.get(&idx) == Some(&n)) { show(idx, px); }
    });
    for _ in 0..AT_ONCE {
        let (s, show) = (s.clone(), show.clone());
        std::thread::spawn(move || {
            while let Some((n, (idx, path, clip))) = s.next(|w| w.quick.pop()) {
                // 9 Nov: sharper card pictures - Echo's .thumbs/<name>.jpg is 480 px, stretched to ~600 px on a
                // 1440p screen. A 720 px still of the SAME moment (Echo's .thumbt, else 0.5 s) is made once per clip
                // as <name>.card720.jpg next to it (remade when Echo's picture changes, e.g. Use as thumbnail).
                let hi = card_hi_path(&path);
                if let Some(px) = card_hi_fresh(&path, &hi).then(|| decode(&hi)).flatten() {
                    show(&s, n, idx, px);
                    continue;
                }
                if let Some(px) = decode(&path) { show(&s, n, idx, px); }
                let Some(clip) = clip else { continue };
                s.with(|w| {
                    w.slow.retain(|j| j.1 != idx);
                    w.slow.push_back((n, idx, path, hi, clip));
                    // a card scrolled past long ago: made the next time it's shown
                    while w.slow.len() > SLOW_MAX { w.slow.pop_front(); }
                });
                s.1.notify_all();
            }
        });
    }
    {
        let (s, show) = (s.clone(), show);
        std::thread::spawn(move || {
            while let Some((n, idx, path, hi, clip)) = s.next(|w| w.slow.pop_back()) {
                if make_card_hi(&clip, &path, &hi) {
                    if let Some(px) = decode(&hi) { show(&s, n, idx, px); }
                }
            }
        });
    }
    std::thread::spawn(move || {
        for w in wishes {
            s.with(|q| {
                q.n += 1;
                // an older wish for the same card is the same work
                q.quick.retain(|j| j.1.0 != w.0);
                q.last.insert(w.0, q.n);
                let n = q.n;
                q.quick.push((n, w));
            });
            s.1.notify_all();
        }
        s.with(|q| q.over = true);
        s.1.notify_all();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn every_card_gets_its_own_picture_and_a_new_one_wins() {
        let d = std::env::temp_dir().join(format!("echo-cardpics-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let paint = |n: usize, w: u32| image::RgbImage::from_pixel(w, 90, image::Rgb([60, 90, 120])).save(d.join(format!("{n}.jpg"))).unwrap();
        for n in 0..40 { paint(n, 100 + n as u32); }
        let (tx, rx) = std::sync::mpsc::channel();
        let (out, got) = std::sync::mpsc::channel();
        let out = Mutex::new(out);
        start(rx, move |i, px| { let _ = out.lock().unwrap().send((i, px.width())); });
        for n in 0..40 { tx.send((n, d.join(format!("{n}.jpg")), None)).unwrap(); }
        let mut have = HashMap::new();
        while have.len() < 40 {
            let (i, w) = got.recv_timeout(Duration::from_secs(20)).expect("a card stayed without its picture");
            have.insert(i, w);
        }
        assert!(have.iter().all(|(i, w)| *w == 100 + *i as u32), "{have:?}");
        paint(7, 222);
        for _ in 0..5 { tx.send((7, d.join("7.jpg"), None)).unwrap(); }
        drop(tx);
        let mut last = 0;
        while let Ok((i, w)) = got.recv_timeout(Duration::from_secs(20)) { assert_eq!(i, 7); last = w; }
        assert_eq!(last, 222, "and the threads end with the library");
        let _ = std::fs::remove_dir_all(&d);
    }
}
