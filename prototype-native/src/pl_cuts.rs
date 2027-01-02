//! 9 Nov: cut out middle parts in the player's strip, without opening the editor. Shift+drag on the
//! strip highlights a part (Play.h0 / h1), X cuts it. Cuts are fractions of the clip in Play.cuts
//! ([a0, b0, a1, b1, ...], sorted, merged). Playing jumps over them, Save copy leaves them out (re-encode), and
//! E / Edit carries them + the trim + the play head into the editor (edui::carry_in). Click the x on a cut = back.
use crate::{toast, AppWindow, Ed, Play, Player};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{cell::RefCell, rc::Rc, time::Duration, time::Instant};

/// what the editor gets from the player: parts to take out (seconds of the clip) + where the play head was
pub struct Carry {
    pub removed: Vec<(f64, f64)>,
    pub pos: f64,
    pub cuts: usize,
}

pub fn reset(pl: &Play) {
    pl.set_cuts(ModelRc::new(VecModel::from(Vec::<f32>::new())));
    pl.set_cut_sum(0.0);
    pl.set_h0(-1.0);
    pl.set_h1(-1.0);
}

/// the cuts as (a, b) fractions
pub fn spans(pl: &Play) -> Vec<(f64, f64)> {
    let v: Vec<f32> = pl.get_cuts().iter().collect();
    v.as_chunks::<2>().0.iter().map(|c| (c[0] as f64, c[1] as f64)).collect()
}

fn set(pl: &Play, mut s: Vec<(f64, f64)>) {
    s.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut m: Vec<(f64, f64)> = vec![];
    for (a, b) in s {
        match m.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => m.push((a, b)),
        }
    }
    let flat: Vec<f32> = m.iter().flat_map(|(a, b)| [*a as f32, *b as f32]).collect();
    pl.set_cuts(ModelRc::new(VecModel::from(flat)));
    pl.set_cut_sum(m.iter().map(|(a, b)| b - a).sum::<f64>() as f32);
}

/// [s0, s1] (seconds) without the cuts (seconds): the parts that stay
pub fn kept(s0: f64, s1: f64, cuts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = vec![];
    let mut at = s0;
    for &(a, b) in cuts {
        if b <= at || a >= s1 {
            continue;
        }
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if s1 > at {
        out.push((at, s1));
    }
    out.into_iter().filter(|(a, b)| b - a >= 0.05).collect()
}

/// ffmpeg -filter_complex keeping these parts of the picture and of each of `tracks` sound tracks, joined: every part is
/// cut out (trim / atrim) and the parts are put one after the other (concat). 8 Dec 2026: was select / aselect
/// expressions - ffmpeg 8.0.1 (Ubuntu 26.04) cut the picture but kept ALL the sound, so the file was as long as the
/// whole selection. Outputs [v] and [oa0], [oa1], ...; the picture's last step is "[vc]null[v]" (VAAPI swaps it).
pub fn cut_graph(kept: &[(f64, f64)], tracks: usize) -> String {
    let n = kept.len();
    let labels = |p: &str| (0..n).map(|i| format!("[{p}{i}]")).collect::<String>();
    let mut g = format!("[0:v:0]split={n}{};", labels("v"));
    for j in 0..tracks {
        g += &format!("[0:a:{j}]asplit={n}{};", labels(&format!("a{j}_")));
    }
    let mut join = String::new();
    for (i, (a, b)) in kept.iter().enumerate() {
        g += &format!("[v{i}]trim=start={a:.3}:end={b:.3},setpts=PTS-STARTPTS[tv{i}];");
        join += &format!("[tv{i}]");
        for j in 0..tracks {
            g += &format!("[a{j}_{i}]atrim=start={a:.3}:end={b:.3},asetpts=PTS-STARTPTS[ta{j}_{i}];");
            join += &format!("[ta{j}_{i}]");
        }
    }
    let outs = (0..tracks).map(|j| format!("[oa{j}]")).collect::<String>();
    g + &format!("{join}concat=n={n}:v=1:a={tracks}[vc]{outs};[vc]null[v]")
}

/// the cuts in seconds
pub fn cuts_secs(pl: &Play, d: f64) -> Vec<(f64, f64)> {
    spans(pl).into_iter().map(|(a, b)| (a * d, b * d)).collect()
}

/// E / Edit from the player: what to take into the editor (None = nothing to carry). Also ends the A-B loop of the
/// trim, so the editor's own playback isn't held inside it.
pub fn take_for_editor(a: &AppWindow, p: &Rc<RefCell<Player>>) -> Option<Carry> {
    crate::pl_mons::alone(a);
    crate::pl_keys::alone(a);
    sound::reset(a); // the editor has its own rows for the sounds, and plays them the same way
    let pl = a.global::<Play>();
    let pb = p.borrow();
    let m = pb.mpv.as_ref()?;
    let d = m.get_f64("duration").unwrap_or(pb.duration);
    if d <= 0.0 {
        return None;
    }
    let pos = m.get_f64("time-pos").unwrap_or(0.0);
    m.set("ab-loop-a", "no");
    m.set("ab-loop-b", "no");
    let mut removed = vec![];
    if pl.get_trimming() && pl.get_t0() > 0.0 {
        removed.push((0.0, pl.get_t0() as f64 * d));
    }
    let cuts = cuts_secs(&pl, d);
    let n = cuts.len();
    removed.extend(cuts);
    if pl.get_trimming() && pl.get_t1() < 1.0 {
        removed.push((pl.get_t1() as f64 * d, d));
    }
    Some(Carry { removed, pos, cuts: n })
}

pub fn wire(app: &AppWindow, player: Rc<RefCell<Player>>) {
    let pl = app.global::<Play>();
    {
        let (w, p) = (app.as_weak(), player.clone());
        pl.on_cut(move || {
            let Some(a) = w.upgrade() else { return };
            let pl = a.global::<Play>();
            let (h0, h1) = (pl.get_h0().min(pl.get_h1()) as f64, pl.get_h0().max(pl.get_h1()) as f64);
            pl.set_h0(-1.0);
            pl.set_h1(-1.0);
            if h0 < 0.0 || h1 - h0 < 0.002 {
                return;
            }
            let mut s = spans(&pl);
            s.push((h0, h1));
            set(&pl, s);
            // the Save copy bar shows (trim mode); the kept part stays the whole clip unless the ends were moved
            pl.set_trimming(true);
            let d = p.borrow().duration;
            toast(&a, format!("Cut {:.1} s - skipped while playing. Save copy leaves it out, E takes it into the editor", (h1 - h0) * d));
        });
    }
    {
        let w = app.as_weak();
        pl.on_uncut(move |k| {
            let Some(a) = w.upgrade() else { return };
            let pl = a.global::<Play>();
            let mut s = spans(&pl);
            if (k as usize) < s.len() {
                s.remove(k as usize);
                set(&pl, s);
            }
        });
    }
    // playing: jump over the cuts (checked every 30 ms; not while paused, so scrubbing into a cut still shows it)
    let last: Rc<std::cell::Cell<Option<(f64, Instant)>>> = Rc::new(std::cell::Cell::new(None));
    let t = slint::Timer::default();
    let (w, p) = (app.as_weak(), player);
    t.start(slint::TimerMode::Repeated, Duration::from_millis(30), move || {
        let Some(a) = w.upgrade() else { return };
        if !a.get_player_open() || a.global::<Ed>().get_open() {
            return;
        }
        let pl = a.global::<Play>();
        if pl.get_cuts().row_count() < 2 {
            return;
        }
        let Ok(pb) = p.try_borrow() else { return };
        let Some(m) = pb.mpv.as_ref() else { return };
        if m.val("pause").as_deref() == Some("yes") {
            return;
        }
        let d = m.val_f64("duration").unwrap_or(pb.duration);
        let Some(pos) = m.val_f64("time-pos") else { return };
        if d <= 0.0 {
            return;
        }
        for (ca, cb) in cuts_secs(&pl, d) {
            if pos >= ca && pos < cb - 0.02 {
                // don't send the same jump again while mpv is still getting there
                if let Some((tgt, at)) = last.get() {
                    if (tgt - cb).abs() < 1e-3 && at.elapsed() < Duration::from_millis(400) {
                        return;
                    }
                }
                last.set(Some((cb, Instant::now())));
                m.command(&["seek", &format!("{:.3}", cb.min(d)), "absolute+exact"]);
                return;
            }
        }
    });
    crate::idle::keep(t); // pauses while Echo is hidden in the tray
}

/// The list behind Trim > Audio (ui/tracks.slint): which sounds the open clip has, what was changed on them, and mpv playing it. What a
/// change does to the sound and to the saved file is in pl_tracks.rs.
pub mod sound {
    use crate::pl_tracks::{Mix, Sound};
    use crate::{AppWindow, Player, Snd, SndRow};
    use slint::{ComponentHandle, Model, ModelRc, VecModel};
    use std::path::{Path, PathBuf};
    use std::{cell::RefCell, rc::Rc};

    #[derive(Default)]
    struct Open {
        /// the clip the list was made for
        clip: PathBuf,
        mix: Mix,
        /// the clip that is being read, and which reading it is: an older one's answer is dropped
        reading: (PathBuf, u64),
        /// the list was opened: mpv has all the sounds ready, so a change is heard without a gap
        ready: bool,
        /// the button was pressed for this clip
        asked: bool,
        /// the clip has sound of programs without a track of their own
        others: bool,
        player: Option<Rc<RefCell<Player>>>,
    }
    thread_local! {
        static OPEN: RefCell<Open> = RefCell::new(Open::default());
    }

    /// what Save copy and Replace take along for `clip`
    pub fn wanted(clip: &Path) -> Option<Mix> {
        OPEN.with(|o| Some(o.borrow()).filter(|o| o.clip == clip && o.mix.changed()).map(|o| o.mix.clone()))
    }

    /// right before mpv loads a file: another clip has other tracks
    pub fn before_load(m: &crate::mpv::Mpv, hwdec: &str, clip: &Path) {
        crate::pl_mons::tell(m, hwdec, clip, &wanted(clip).map(|x| x.preview()).unwrap_or_default(), false);
    }

    /// the sounds for mpv, empty = the clip's own track as it is
    pub fn playing() -> Sound {
        OPEN.with(|o| {
            let o = o.borrow();
            if o.ready || o.mix.changed() { o.mix.preview() } else { Sound::default() }
        })
    }

    // Every clip opens as it was recorded (Huss, 28 Dec 2026): what was changed counts while it's open, for Copy, Save and Save copy
    thread_local! {
        static ANALYSIS: RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> = const { RefCell::new(None) };
    }

    fn cancel_analysis() {
        if let Some(flag) = ANALYSIS.with(|a| a.take()) {
            flag.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    #[test]
    fn only_the_pending_analysis_is_cancelled() {
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        ANALYSIS.with(|a| a.replace(Some(flag.clone())));
        cancel_analysis();
        assert!(flag.load(std::sync::atomic::Ordering::Acquire));
        assert!(ANALYSIS.with(|a| a.borrow().is_none()));
    }

    thread_local! { static SOON: slint::Timer = slint::Timer::default(); }
    fn forget() {
        cancel_analysis();
        SOON.with(|t| t.stop());
        OPEN.with(|o| {
            let mut o = o.borrow_mut();
            (o.clip, o.mix, o.others, o.ready, o.asked) = Default::default();
            o.reading = (PathBuf::new(), o.reading.1 + 1);
        });
    }

    /// the player closed: opened again, the clip is as recorded
    pub fn closed(a: &AppWindow) {
        forget();
        show(a);
    }

    /// the player opens a clip (mpv hears of it in before_load)
    pub fn opened(a: &AppWindow) {
        forget();
        a.global::<Snd>().set_note("".into());
        a.global::<Snd>().set_reading(false);
        show(a);
        // which sounds it has is read a moment after it plays: the list is there when the button is pressed (30 Dec 2026)
        let w = a.as_weak();
        SOON.with(|t| t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(900), move || {
            let (Some(a), Some(p)) = (w.upgrade(), OPEN.with(|o| o.borrow().player.clone())) else { return };
            if a.get_player_open() && p.try_borrow().is_ok() {
                open(&a, &p);
            }
        }));
    }

    /// a new clip, Cancel: everything as recorded
    pub fn reset(a: &AppWindow) {
        forget();
        play();
        show(a);
    }

    /// The open clip got another name: what was changed on its sounds stays with it. Save copy and Replace left it out after a rename,
    /// while the player still played it (26 Dec 2026).
    pub fn renamed(from: &Path, to: &Path) {
        OPEN.with(|o| {
            let mut o = o.borrow_mut();
            let o = &mut *o;
            for p in [&mut o.clip, &mut o.reading.0] {
                if p == from {
                    *p = to.to_path_buf();
                }
            }
        });
    }

    fn play() {
        crate::pl_mons::play(); // the picked monitors go through the same setting
    }

    fn show(a: &AppWindow) {
        let g = a.global::<Snd>();
        OPEN.with(|o| {
            let o = o.borrow();
            let rows: Vec<SndRow> = o.mix.rows.iter().map(|r| SndRow { name: r.name.clone().into(), vol: r.vol as f32, mute: r.mute }).collect();
            // the same rows are changed in place: a new list would make the slider anew under the mouse
            let old = g.get_rows();
            if old.row_count() == rows.len() && !rows.is_empty() {
                rows.into_iter().enumerate().for_each(|(i, r)| old.set_row_data(i, r));
            } else {
                g.set_rows(ModelRc::new(VecModel::from(rows)));
            }
            g.set_changed(o.mix.changed());
            g.set_whole(o.mix.only_whole());
            g.set_anew(o.mix.made_anew());
            g.set_less(o.others && o.mix.leaves_others_out());
        });
    }

    pub fn wire(app: &AppWindow, player: Rc<RefCell<Player>>) {
        OPEN.with(|o| o.borrow_mut().player = Some(player.clone()));
        let g = app.global::<Snd>();
        let w = app.as_weak();
        g.on_open(move || {
            if let Some(a) = w.upgrade() {
                open(&a, &player);
                // from now on mpv has all the sounds ready
                let now = OPEN.with(|o| {
                    let mut o = o.borrow_mut();
                    o.asked = true;
                    let now = !o.ready && !o.mix.rows.is_empty();
                    o.ready |= now;
                    now
                });
                if now {
                    play();
                }
            }
        });
        let w = app.as_weak();
        g.on_set(move |i, vol, mute| {
            let Some(a) = w.upgrade() else { return };
            OPEN.with(|o| {
                if let Some(r) = o.borrow_mut().mix.rows.get_mut(i.max(0) as usize) {
                    (r.vol, r.mute) = ((vol as f64).clamp(0.0, 2.0), mute);
                }
            });
            play();
            show(&a);
        });
        let w = app.as_weak();
        g.on_undo(move || {
            let Some(a) = w.upgrade() else { return };
            OPEN.with(|o| o.borrow_mut().mix.rows.iter_mut().for_each(|r| (r.vol, r.mute) = (1.0, r.out)));
            play();
            show(&a);
        });
    }

    /// the list opens: which sounds the clip has is read once, on a thread of its own
    fn open(a: &AppWindow, player: &Rc<RefCell<Player>>) {
        let g = a.global::<Snd>();
        let Some(c) = player.borrow().clip.and_then(|i| crate::LIB.with(|l| l.borrow().as_ref().map(|l| l.clip(i)))) else { return };
        if OPEN.with(|o| o.borrow().clip == c.path || o.borrow().reading.0 == c.path) {
            return;
        }
        g.set_rows(Default::default());
        // (another clip's list may still have been on its way)
        g.set_reading(false);
        if c.cloud.is_some() {
            return g.set_note("Download the clip first".into());
        }
        let Some(ff) = crate::sheets::ffmpeg() else { return g.set_note("This needs ffmpeg (Echo's copy wasn't found)".into()) };
        g.set_reading(true);
        let kept = c.thumbs.join(format!("{}.edsound.json", c.path.file_stem().unwrap_or_default().to_string_lossy()));
        let (w, clip) = (a.as_weak(), c.path.clone());
        let held = crate::clip_work::reads(&crate::cloud::rel_of(&c));
        let mine = OPEN.with(|o| {
            let mut o = o.borrow_mut();
            o.reading = (clip.clone(), o.reading.1 + 1);
            o.reading.1
        });
        cancel_analysis();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        ANALYSIS.with(|a| a.replace(Some(stop.clone())));
        std::thread::spawn(move || {
            let tracks = crate::edrender::probe(&ff, &clip).3;
            if stop.load(std::sync::atomic::Ordering::Acquire) { return; }
            let Some((mix, s)) = echo_core::recorder::stopcopy::with(&stop, || {
            let s = crate::ed_sound::of(&ff, &clip, tracks, &kept);
            if echo_core::recorder::stopcopy::now() { return None; }
            let mix = Mix::of(tracks, &s.levels, &s.apps, echo_core::recorder::mixfind::cached(&ff, &clip, tracks));
            Some((mix, s))
            }) else { return };
            drop(held);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(a) = w.upgrade() else { return };
                // another clip meanwhile, or Cancel and the list opened anew
                if OPEN.with(|o| o.borrow().reading.1 != mine) {
                    return;
                }
                // (under its name of now: it may have been renamed since)
                let clip = OPEN.with(|o| std::mem::take(&mut o.borrow_mut().reading.0));
                a.global::<Snd>().set_reading(false);
                let now = OPEN.with(|o| o.borrow().player.clone()).and_then(|p| p.borrow().clip);
                if now.and_then(|i| crate::LIB.with(|l| l.borrow().as_ref().map(|l| l.clip(i).path.clone()))).as_ref() != Some(&clip) {
                    return;
                }
                a.global::<Snd>().set_note(if mix.rows.is_empty() { "No sound in this clip" } else { "" }.into());
                OPEN.with(|o| {
                    let mut o = o.borrow_mut();
                    let asked = o.asked;
                    (o.clip, o.mix, o.others, o.ready) = (clip, mix, s.other, asked);
                });
                play();
                show(&a);
                a.global::<Snd>().set_reading(false);
            });
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn changed_sounds_stay_with_a_renamed_clip() {
            let mut mix = Mix::of(1, &[], &[], Default::default());
            mix.rows[0].vol = 0.5;
            let (old, new) = (PathBuf::from("/c/old.mp4"), PathBuf::from("/c/new.mp4"));
            OPEN.with(|o| *o.borrow_mut() = Open { clip: old.clone(), mix, ..Default::default() });
            renamed(Path::new("/c/another.mp4"), &new);
            assert!(wanted(&old).is_some() && wanted(&new).is_none(), "another clip's rename changes nothing");
            renamed(&old, &new);
            assert!(wanted(&new).is_some() && wanted(&old).is_none());
        }

        #[test]
        fn a_muted_sound_counts_while_the_clip_is_open_and_no_longer() {
            let (clip, other) = (Path::new("/c/clip.mp4"), Path::new("/c/other.mp4"));
            let mut mix = Mix::of(7, &[-20.0; 7], &[], Default::default());
            mix.rows[3].mute = true;
            OPEN.with(|o| *o.borrow_mut() = Open { clip: clip.into(), mix: mix.clone(), others: true, ..Default::default() });
            assert_eq!(wanted(clip), Some(mix), "Copy, Save and Save copy take it along");
            assert!(wanted(other).is_none() && playing().vol[6] == 0.0 && playing().vol[3] == 1.0);
            // Reset: the clip's own mix again, through the same graph
            let graph = playing().graph;
            OPEN.with(|o| (o.borrow_mut().ready, o.borrow_mut().mix.rows[3].mute) = (true, false));
            assert_eq!((playing().graph, playing().vol[0], playing().vol[6]), (graph, 1.0, 0.0));
            forget(); // closed, or another clip opened
            assert!(wanted(clip).is_none() && wanted(other).is_none() && playing() == Sound::default());
            // a reading that was under way when it closed isn't taken any more
            assert_eq!(OPEN.with(|o| o.borrow().reading.clone()), (PathBuf::new(), 1));
        }
    }
}
