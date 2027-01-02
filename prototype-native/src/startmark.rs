//! How long Echo's start takes, part by part: one line in the log once the window has its first picture.
use std::cell::RefCell;
use std::time::Instant;

thread_local! {
    static MARKS: RefCell<Option<(Instant, Vec<(&'static str, u128)>)>> = const { RefCell::new(None) };
}

/// the very start
pub fn begin() {
    MARKS.with(|m| *m.borrow_mut() = Some((Instant::now(), vec![])));
}

/// `what` is done now
pub fn mark(what: &'static str) {
    MARKS.with(|m| {
        if let Some((t, v)) = m.borrow_mut().as_mut() { v.push((what, t.elapsed().as_millis())); }
    });
}

/// The window is on the screen: the line goes to the log, once
pub fn shown() {
    let Some((t, v)) = MARKS.with(|m| m.borrow_mut().take()) else { return };
    let mut last = 0;
    let parts: Vec<String> = v.iter().map(|(n, at)| { let d = at - last; last = *at; format!("{n} {d}") }).collect();
    eprintln!("start: the window was there after {} ms ({} ms: {})", t.elapsed().as_millis(), last, parts.join(", "));
}
