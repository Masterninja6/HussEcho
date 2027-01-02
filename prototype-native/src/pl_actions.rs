//! the player's buttons that used to be look-only (Echo's recorder.rs frame_png / set_thumb /
//! make_gif, the sound as MP3 / WAV, Replace). Everything runs ffmpeg on a worker thread; the result comes back as a toast.
use crate::{confirm_box, prog_box, prog_done, prog_set, toast, AppWindow, Play, Player};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use crate::clip_work::{Place, Work};
use std::process::Stdio;
use std::rc::Rc;

thread_local! {
    /// the player, for the Replace job's callbacks (an Rc can't travel through worker threads)
    static PL: RefCell<Option<Rc<RefCell<Player>>>> = const { RefCell::new(None) };
    /// open clip `idx` in the player like a fresh one (main.rs: sheet cache dropped + play(row)); false =
    /// it isn't in the current view
    static REOPEN: RefCell<Option<Rc<dyn Fn(usize) -> bool>>> = RefCell::new(None);
}
/// the player is open on this file
fn showing(src: &Path) -> bool {
    PL.with(|p| {
        p.borrow().as_ref().is_some_and(|p| {
            let p = p.borrow();
            p.open && p.clip.and_then(|i| crate::LIB.with(|l| l.borrow().as_ref().map(|l| l.clip(i).path.clone()))).as_deref() == Some(src)
        })
    })
}
/// main.rs hands over its "open this clip" (after `play` exists)
pub fn set_reopen(f: Rc<dyn Fn(usize) -> bool>) {
    REOPEN.with(|r| *r.borrow_mut() = Some(f));
}
/// open clip `idx` like a fresh one (false = not possible)
pub fn reopen(idx: usize) -> bool {
    let f = REOPEN.with(|r| r.borrow().clone());
    f.is_some_and(|f| f(idx))
}
pub fn with_mpv(f: impl FnOnce(&crate::mpv::Mpv)) {
    PL.with(|p| {
        if let Some(p) = p.borrow().as_ref() {
            if let Some(m) = p.borrow().mpv.as_ref() {
                f(m);
            }
        }
    });
}

fn run_ff(ff: &Path, args: &[&str], input: &Path, tail: &[&str], out: &Path) -> Result<(), String> {
    let o = crate::edrender::long_cmd(ff).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).arg("-i").arg(input).args(tail).arg(out)
        .stdin(Stdio::null()).stdout(Stdio::null()).output().map_err(|e| e.to_string())?;
    if o.status.success() && out.exists() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("ffmpeg failed").to_string())
    }
}

/// The same input as the preview, ready for the still or GIF filter.
fn view_input(pick: Option<&crate::pl_mons::Pick>, a: f64, b: f64) -> String {
    match pick {
        Some(p) if !p.copies(a, b) => format!("{};[vo]", p.ff_graph(a, b)),
        _ => format!("[0:v:{}]", pick.and_then(|p| p.one()).unwrap_or(0)),
    }
}

#[test]
fn a_still_uses_the_chosen_video() {
    let pick = crate::pl_mons::Pick { mons: vec![], on: vec![2], cam: None, hid: false, keys: None };
    assert_eq!(view_input(None, 0.0, 9.0), "[0:v:0]");
    assert_eq!(view_input(Some(&pick), 0.0, 9.0), "[0:v:2]");
}

/// run_ff with ffmpeg's progress: `tick` gets the seconds of output written so far (-progress on stdout). The errors
/// are read on their own thread, so a chatty ffmpeg can't block on a full pipe.
pub fn run_ff_prog(ff: &Path, args: &[&str], input: &Path, tail: &[&str], out: &Path, tick: &dyn Fn(f64)) -> Result<(), String> {
    use std::io::Read;
    use echo_core::recorder::stopcopy;
    if stopcopy::now() {
        return Err(stopcopy::SAID.into());
    }
    let mut ch = crate::edrender::long_cmd(ff).args(["-hide_banner", "-loglevel", "error", "-y", "-progress", "pipe:1", "-nostats"]).args(args).arg("-i").arg(input).args(tail).arg(out)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let _job = echo_core::recorder::jobname::started(ch.id(), "trim");
    let err = ch.stderr.take().map(|mut e| std::thread::spawn(move || {
        let mut t = String::new();
        let _ = e.read_to_string(&mut t);
        t
    }));
    let ok = stopcopy::wait(&mut ch, stopcopy::now, tick).is_ok_and(|x| x.success());
    let e = err.and_then(|h| h.join().ok()).unwrap_or_default();
    if stopcopy::now() {
        let _ = std::fs::remove_file(out);
        return Err(stopcopy::SAID.into());
    }
    if ok && out.exists() {
        Ok(())
    } else {
        Err(e.lines().last().unwrap_or("ffmpeg failed").to_string())
    }
}

/// a progress box's bar, fed from a worker thread: `f` = 0..1, sent on only when the whole percent changes
pub fn bar_ticker(pb: i32) -> impl Fn(f64) {
    let last = std::sync::atomic::AtomicU32::new(u32::MAX);
    move |f| {
        let p = (f.clamp(0.0, 1.0) * 100.0) as u32;
        if last.swap(p, std::sync::atomic::Ordering::Relaxed) != p {
            let _ = slint::invoke_from_event_loop(move || prog_set(pb, None, None, Some(p as f32)));
        }
    }
}

/// Echo's trim_clip encoders (recorder.rs): AMF -> NVENC -> QSV -> libx264, at about the
/// source bitrate (4-80 Mb/s), AAC 192k. Linux skips AMF / QSV, and NVENC without libcuda (encgpu.rs).
/// VAAPI (Linux, AMD / Intel) only on PCs with few CPU threads (`vaapi_first`): 7 Dec 2026, 30 s of a 1440p clip on a
/// 9800X3D (16 threads) + RX 9070 XT: h264_vaapi 23-27 s (CPU or GPU decoding, async_depth 16 the same), libx264
/// veryfast 6.5 s - a strong CPU wins, a weak one doesn't (libx264's speed goes with the cores). ⚠ VAAPI on Intel
/// and older AMD, and a weak CPU, not measured. It needs a render node (`-vaapi_device`) and the frames uploaded
/// (`format=nv12,hwupload` at the end of -vf), both added in encode_trim.
pub(crate) fn venc_chain(src: &Path, dur: f64) -> Vec<Vec<String>> {
    venc_at(std::fs::metadata(src).map(|m| m.len()).unwrap_or(0), dur)
}

/// the bitrate for a picture that took `bytes` in `dur` seconds
pub(crate) fn kbps_for(bytes: u64, dur: f64) -> u64 {
    if dur > 0.0 { ((bytes as f64 * 8.0 / dur / 1000.0) as u64).clamp(4000, 80000) } else { 20000 }
}

/// venc_chain for a picture of `bytes`: of several monitors only the picked ones count (28 Dec 2026: two came out as big as all three)
pub(crate) fn venc_at(bytes: u64, dur: f64) -> Vec<Vec<String>> {
    let b = format!("{}k", kbps_for(bytes, dur));
    let cuda = echo_core::encgpu::cuda();
    let mut v: Vec<Vec<&str>> = vec![];
    if cfg!(windows) {
        v.push(vec!["-c:v", "h264_amf", "-frame_skipping", "0", "-quality", "quality", "-b:v", &b, "-maxrate", &b]);
    }
    if cuda {
        v.push(vec!["-c:v", "h264_nvenc", "-preset", "p5", "-b:v", &b, "-maxrate", &b]);
    }
    if cfg!(windows) {
        v.push(vec!["-c:v", "h264_qsv", "-b:v", &b, "-maxrate", &b]);
    }
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    if cfg!(target_os = "linux") && vaapi_first(threads) && vaapi_node().is_some() {
        v.push(vec!["-c:v", "h264_vaapi", "-rc_mode", "VBR", "-b:v", &b, "-maxrate", &b]);
    }
    v.push(vec!["-c:v", "libx264", "-preset", "veryfast", "-crf", "18"]);
    v.into_iter().map(|e| e.into_iter().map(String::from).collect()).collect()
}

/// the GPU encoder before libx264: on 8 CPU threads or fewer (4 cores), where libx264 is the slow one
fn vaapi_first(threads: usize) -> bool {
    threads <= 8
}

/// the first GPU render node (/dev/dri/renderD128 ...), as the recorder picks it (recorder.rs vaapi_device)
fn vaapi_node() -> Option<String> {
    echo_core::recorder::vaapi_device()
}

/// The keyframe at or before `s0` (ffprobe; None = couldn't tell): where a stream copy from `s0` really starts.
fn key_before(ff: &Path, src: &Path, s0: f64) -> Option<f64> {
    let o = crate::edrender::hidden_cmd(&crate::edrender::ffprobe(ff))
        .args(["-v", "error", "-select_streams", "v:0", "-skip_frame", "nokey", "-show_entries", "frame=pts_time", "-of", "csv=p=0"])
        .args(["-read_intervals", &format!("{:.3}%{:.3}", (s0 - 10.0).max(0.0), s0 + 0.05)])
        .arg(src).stdin(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().trim_end_matches(',').parse::<f64>().ok()).filter(|&k| k <= s0 + 0.001).reduce(f64::max)
}

/// In an MP4 only the pictures up to the next keyframe are made again and the rest is copied (trim_join.rs), so a trim is over at once and
/// still exact. From 19 to 24 Dec 2026 every start between two keyframes was re-encoded, the whole clip for two seconds at its start, and a
/// trim took minutes on a slow PC.
fn joins(out: &Path) -> bool {
    out.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "mp4" | "mov" | "m4v"))
}

/// Other files (.mkv, .webm): a copy would start more than about one picture before the selection, so the whole trim is made again. (It
/// was a quarter second as long as there was a tick "Exact" for the rest; every trim is exact now, 28 Dec 2026.)
/// Echo's recordings have a keyframe every 2 s (gsr -keyint 2): a copy moved the start back up to 2 s, and dragging
/// the start a bit further and pressing Replace again changed nothing ("it doesn't trim past a certain point").
pub fn copy_starts_early(s0: f64, key: Option<f64>) -> bool {
    key.is_some_and(|k| s0 - k > 0.035)
}

/// Save copy / Save of the player: the part, the sounds and the monitors of `cut` from `src` into `out`; `tick` gets 0..1
pub fn make(ff: &Path, src: &Path, out: &Path, cut: &Trim, tick: &dyn Fn(f64)) -> Result<(), String> {
    if let Some(want) = cut.fast().filter(|_| joins(out)) {
        match crate::trim_fast::make(ff, src, out, &want, tick) {
            Ok(()) => return Ok(()),
            Err(e) if echo_core::recorder::stopcopy::now() => return Err(e),
            Err(e) => crate::lib_net::log_line(&format!("trim: with ffmpeg, step by step - {e}")),
        }
    }
    let plain = |from: &Path, at: f64, dur: f64, whole: bool, tick: &dyn Fn(f64)| {
        let (s0, s1) = ((cut.s0 - at).max(0.0), cut.s1 - at);
        let keep: Vec<(f64, f64)> = cut.keep.iter().map(|k| ((k.0 - at).max(0.0), k.1 - at)).collect();
        crate::pl_tracks::save(ff, from, whole, cut.sound.as_ref(), out, &|to| trim_steps(ff, from, s0, s1, &keep, cut.has_cuts(), dur, to, tick), s1 - s0, tick)
    };
    if let Some(n) = cut.no_cam { return without_cam(ff, src, n, out, &|t| tick((t / cut.dur.max(0.1)).min(1.0))) }
    let Some(pick) = &cut.pick else { return plain(src, 0.0, cut.dur, cut.whole(), tick) };
    // your camera without the room behind you, and that wasn't made yet: first that, or a friend would see the room
    if let Some(c) = pick.cam.as_ref().filter(|c| c.look.cut && c.cam.mask.is_none() && pick.cam.as_ref().is_some_and(|c| c.in_part(cut.s0, cut.s1))) {
        let with = out.with_extension(format!("cut.{}", out.extension().unwrap_or_default().to_string_lossy()));
        let mut pick = pick.clone();
        if let Some(p) = &mut pick.cam { p.cam.mask = Some(c.cam.index + 1); }
        let cut = Trim { s0: cut.s0, s1: cut.s1, dur: cut.dur, keep: cut.keep.clone(), sound: cut.sound.clone(), pick: Some(pick), no_cam: None };
        let r = crate::pl_cam::cut_out(src, &c.cam, &with, &|t| tick(t * 0.6)).and_then(|()| make(ff, &with, out, &cut, &|t| tick(0.6 + t * 0.4)));
        let _ = std::fs::remove_file(&with);
        return r;
    }
    // the monitors first: one is copied and trimmed after it, several are made into one picture of the part that stays
    let one = pick.copies(cut.s0, cut.s1);
    let (a, b) = if one || cut.whole() { (0.0, cut.dur) } else { (cut.s0, cut.s1) };
    let whole = if one { cut.whole() } else { !cut.has_cuts() };
    let last = whole && cut.sound.is_none();
    let share = if last { 1.0 } else if one { 0.2 } else { 0.7 };
    let mid = out.with_extension(format!("mons.{}", out.extension().unwrap_or_default().to_string_lossy()));
    let r = crate::pl_mons::save_as(ff, src, pick, (a, b), cut.dur, &mid, one, &|t| tick(t * share)).and_then(|()| {
        if last {
            std::fs::rename(&mid, out).map_err(|e| e.to_string())
        } else {
            plain(&mid, a, b - a, whole, &|t| tick(share + t * (1.0 - share)))
        }
    });
    let _ = std::fs::remove_file(&mid);
    if r.is_err() && echo_core::recorder::stopcopy::now() {
        let _ = std::fs::remove_file(out);
    }
    r
}

/// `src` with its first `n` pictures and every sound, as they are: your camera behind them is gone
fn without_cam(ff: &Path, src: &Path, n: usize, out: &Path, tick: &dyn Fn(f64)) -> Result<(), String> {
    let mut tail: Vec<String> = (0..n).flat_map(|i| ["-map".to_string(), format!("0:v:{i}")]).collect();
    tail.extend(["-map", "0:a?", "-c", "copy", "-map_metadata", "0"].map(String::from));
    if joins(out) { tail.extend(["-movflags".into(), "+faststart".into()]); }
    run_ff_prog(ff, &[], src, &tail.iter().map(String::as_str).collect::<Vec<_>>(), out, tick)
}

/// the pictures a trim leaves: your camera goes where it wasn't on in the part that stays (a monitor stays, or nothing is saved)
fn stays(t: &echo_core::recorder::mp4box::VideoTrack, keep: &[(f64, f64)]) -> bool {
    !crate::pl_cam::is_cam(&t.name) || keep.iter().any(|&(a, b)| t.from < b - 0.1 && t.to > a + 0.1)
}

/// The extracted track starts at its first picture. Cut in those coordinates, then
/// restore the retained delay (without the parts removed by cuts) at the final mux.
fn local_ranges(keep: &[(f64, f64)], late: f64) -> (f64, Vec<(f64, f64)>) {
    let delay = keep.iter().map(|&(a, b)| (late.min(b) - a).max(0.0)).sum();
    let ranges = keep.iter().filter(|&&(_, b)| b > late)
        .map(|&(a, b)| ((a - late).max(0.0), b - late)).collect();
    (delay, ranges)
}

#[test]
fn late_start_survives_trim_and_removed_time() {
    assert_eq!(local_ranges(&[(2.0, 4.0), (6.0, 10.0)], 7.0), (3.0, vec![(0.0, 3.0)]));
    assert_eq!(local_ranges(&[(3.0, 6.0)], 1.0), (0.0, vec![(2.0, 5.0)]));
}

#[test]
fn a_late_red_screen_keeps_its_position_after_remux() {
    let ff = Path::new("ffmpeg");
    let dir = std::env::temp_dir().join(format!("echo-late-view-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, out) = (dir.join("src.mp4"), dir.join("out.mp4"));
    let input = std::process::Command::new(ff).args(["-v", "error", "-y", "-f", "lavfi", "-i",
        "color=blue:s=160x90:r=20:d=6", "-itsoffset", "2", "-f", "lavfi", "-i", "color=red:s=160x90:r=20:d=4",
        "-map", "0:v", "-map", "1:v", "-fps_mode", "passthrough", "-c:v", "libx264", "-g", "20", "-bf", "0"]).arg(&src).output();
    if !input.is_ok_and(|o| o.status.success()) { return; }
    encode_trim(ff, &src, 1.0, 5.0, &[(1.0, 5.0)], false, 6.0, &out, &|_| {}).unwrap();
    assert!((stream_offset(ff, &out, 1).unwrap() - 1.0).abs() < 0.06);
    let frame = std::process::Command::new(ff).args(["-v", "error", "-ss", "1", "-i"]).arg(&out)
        .args(["-map", "0:v:1", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().unwrap();
    assert!(frame.status.success() && frame.stdout[0] > 200 && frame.stdout[2] < 30);
    let _ = std::fs::remove_dir_all(dir);
}

fn stream_offset(ff: &Path, src: &Path, i: usize) -> Result<f64, String> {
    let o = crate::edrender::hidden_cmd(&crate::edrender::ffprobe(ff))
        .args(["-v", "error", "-select_streams", &format!("v:{i}"), "-show_entries", "stream=start_time:format=start_time", "-of", "json"])
        .arg(src).output().map_err(|e| e.to_string())?;
    let data: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())?;
    let time = |v: &serde_json::Value| v["start_time"].as_str().and_then(|s| s.parse::<f64>().ok())
        .filter(|t| t.is_finite()).ok_or("Cannot read the monitor start time");
    Ok((time(&data["streams"][0])? - time(&data["format"])?).max(0.0))
}

/// [s0, s1] of src into out, with every picture and sound it has: in one go (trim_fast.rs), or step by step when that can't
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn encode_trim(ff: &Path, src: &Path, s0: f64, s1: f64, keep: &[(f64, f64)], has_cuts: bool, dur: f64, out: &Path, tick: &dyn Fn(f64)) -> Result<(), String> {
    let want = crate::trim_fast::Want { keep, whole: false, pics: crate::trim_fast::Pics::All, mix: None };
    if joins(out) && crate::trim_fast::make(ff, src, out, &want, tick).inspect_err(|e| eprintln!("step by step: {e}")).is_ok() {
        return Ok(());
    }
    trim_steps(ff, src, s0, s1, keep, has_cuts, dur, out, tick)
}

/// ... with the picture of every monitor it has (extramon.rs): each is trimmed by itself, like a clip with one picture, then they are put
/// together again under their names.
#[allow(clippy::too_many_arguments)]
pub fn trim_steps(ff: &Path, src: &Path, s0: f64, s1: f64, keep: &[(f64, f64)], has_cuts: bool, dur: f64, out: &Path, tick: &dyn Fn(f64)) -> Result<(), String> {
    let mut mons = crate::pl_mons::inspect(ff, src)?;
    // (the camera's pictures are the last ones, so the others keep their numbers; it and its cut-out go together)
    mons.retain(|t| stays(t, keep));
    if mons.len() < 2 {
        return one_trim(ff, src, s0, s1, keep, has_cuts, dur, out, tick);
    }
    if let Some(d) = out.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let part = |i: usize, what: &str| out.with_extension(format!("{what}{i}.mp4"));
    let n = mons.len() as f64;
    let all = || -> Result<(), String> {
        one_trim(ff, src, s0, s1, keep, has_cuts, dur, &part(0, "part"), &|t| tick(t / n))?;
        let mut delay = vec![0.0; mons.len()];
        for i in 1..mons.len() {
            let from = format!("0:v:{i}");
            run_ff_prog(ff, &[], src, &["-map", &from, "-c", "copy"], &part(i, "pic"), &|_| {})?;
            let late = stream_offset(ff, src, i)?;
            let (offset, ranges) = local_ranges(keep, late);
            let Some(&(a, _)) = ranges.first() else { return Err("No monitor picture in this selection".into()) };
            delay[i] = offset;
            one_trim(ff, &part(i, "pic"), a, ranges.last().unwrap().1, &ranges, has_cuts, dur - late, &part(i, "part"), &|t| tick((i as f64 + t) / n))?;
        }
        let mut tail: Vec<String> = vec![];
        for i in 1..mons.len() {
            tail.extend(["-itsoffset".into(), format!("{:.6}", delay[i]), "-i".into(), part(i, "part").to_string_lossy().into_owned()]);
        }
        tail.extend(["-map", "0", "-c", "copy", "-map_metadata", "0", "-disposition:v:0", "default"].map(String::from));
        for (i, m) in mons.iter().enumerate() {
            if i > 0 {
                tail.extend(["-map".into(), format!("{i}:v:0"), format!("-disposition:v:{i}"), "0".into()]);
            }
            tail.extend([format!("-metadata:s:v:{i}"), format!("handler_name={}", m.name)]);
        }
        tail.extend(crate::ed_tracks::titles(ff, src));
        if joins(out) {
            tail.extend(["-movflags".into(), "+faststart".into()]);
        }
        run_ff_prog(ff, &[], &part(0, "part"), &tail.iter().map(String::as_str).collect::<Vec<_>>(), out, &|_| {})
    };
    let r = all();
    for i in 0..mons.len() {
        let _ = std::fs::remove_file(part(i, "part"));
        let _ = std::fs::remove_file(part(i, "pic"));
    }
    r.inspect_err(|_| {
        let _ = std::fs::remove_file(out);
    })
}

/// Save copy / Replace: [s0, s1] of `src` into `out`. Cuts (`keep` = the parts that stay) = re-encode through
/// the encoder chain above; otherwise a copy that starts at s0 (joins, copy_starts_early). The switch `off:trim_join` makes every MP4 trim
/// again as a whole, should a player somewhere not like the joined ones.
/// `dur` = the whole clip's length.
fn one_trim(ff: &Path, src: &Path, s0: f64, s1: f64, keep: &[(f64, f64)], has_cuts: bool, dur: f64, out: &Path, tick: &dyn Fn(f64)) -> Result<(), String> {
    let mp4 = joins(out);
    let mut again = has_cuts || if mp4 { crate::crashmark::off("trim_join") } else { copy_starts_early(s0, key_before(ff, src, s0)) };
    if let Some(d) = out.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    // 7 Dec 2026: with cuts ffmpeg starts at the first part that stays (-ss before -i seeks, then decodes exactly from
    // there; the parts move by as much). Before, it decoded the whole clip from 0:00 up to the selection first, which
    // took long on a long clip and showed no progress.
    // 8 Dec 2026: the seek only on ffmpeg 8.1+, the version it was checked on (8.0.1, Ubuntu 26.04's and CI's, gave
    // 9 s instead of 4 - its aselect kept all the sound; the cut is trim / concat now, pl_cuts::cut_graph). Older ffmpeg
    // decodes from 0:00 as before.
    let at = if seek_cuts_ok(ff) { keep.iter().map(|k| k.0).fold(f64::MAX, f64::min).max(0.0) } else { 0.0 };
    let moved: Vec<(f64, f64)> = keep.iter().map(|&(a, b)| (a - at, b - at)).collect();
    let total: f64 = if has_cuts { keep.iter().map(|k| k.1 - k.0).sum() } else { s1 - s0 };
    let tick = |t: f64| if total > 0.0 { tick(t / total) };
    let (pre, mut mid): (Vec<String>, Vec<String>) = if has_cuts {
        // every sound track is cut too, and keeps its name (Game, Voice chat, ...)
        let tracks = sound_tracks(ff, src);
        let mut mid: Vec<String> = vec!["-filter_complex".into(), crate::pl_cuts::cut_graph(&moved, tracks), "-map".into(), "[v]".into()];
        for j in 0..tracks {
            mid.extend(["-map".to_string(), format!("[oa{j}]"), format!("-map_metadata:s:a:{j}"), format!("0:s:a:{j}")]);
        }
        (if at > 0.0 { vec!["-ss".into(), format!("{at:.3}")] } else { vec![] }, mid)
    } else {
        (vec!["-ss".into(), format!("{s0:.3}")], ["-t", &format!("{:.3}", s1 - s0), "-map", "0:v:0", "-map", "0:a?"].iter().map(|s| s.to_string()).collect())
    };
    mid.extend(crate::ed_tracks::titles(ff, src));
    let pre: Vec<&str> = pre.iter().map(String::as_str).collect();
    // +faststart only where the muxer has it (Echo's clips are .mp4; a .mkv / .webm import keeps its own container)
    let fast: &[&str] = if mp4 { &["-movflags", "+faststart"] } else { &[] };
    if !again && mp4 {
        match crate::trim_join::join(ff, src, s0, s1, out, &|pre, input, tail, to| run_ff_prog(ff, pre, input, tail, to, &tick)) {
            Ok(()) => {
                crate::lib_net::log_line(&format!("trim: {} ({:.1}s) copied from its first keyframe on", out.display(), s1 - s0));
                return Ok(());
            }
            Err(e) => {
                let _ = std::fs::remove_file(out);
                if echo_core::recorder::stopcopy::now() {
                    return Err(e);
                }
                crate::lib_net::log_line(&format!("trim: re-encodes the whole clip - {e}"));
                again = true;
            }
        }
    }
    if !again {
        let mut tail: Vec<&str> = mid.iter().map(String::as_str).collect();
        tail.extend(["-c", "copy"]);
        // the start is on a keyframe here, or as good as
        tail.extend(["-avoid_negative_ts", "make_zero"]);
        tail.extend(fast);
        run_ff_prog(ff, &pre, src, &tail, out, &tick).inspect_err(|_| {
            let _ = std::fs::remove_file(out);
        })?;
        crate::lib_net::log_line(&format!("trim: {} ({:.1}s) copied", out.display(), s1 - s0));
        return Ok(());
    }
    let mut last = String::from("ffmpeg failed");
    for enc in venc_chain(src, dur) {
        let vaapi = enc[1] == "h264_vaapi";
        let node = if vaapi { vaapi_node().unwrap_or_default() } else { String::new() };
        let (mut pre, mut mid) = (pre.clone(), mid.clone());
        if vaapi {
            pre.splice(0..0, ["-vaapi_device", node.as_str()]);
            match (mid.iter().position(|x| x == "-filter_complex"), mid.iter().position(|x| x == "-vf")) {
                (Some(i), _) => mid[i + 1] = mid[i + 1].replace("[vc]null[v]", "[vc]format=nv12,hwupload[v]"),
                (None, Some(i)) => mid[i + 1].push_str(",format=nv12,hwupload"),
                (None, None) => mid.extend(["-vf".into(), "format=nv12,hwupload".into()]),
            }
        }
        let mut tail: Vec<&str> = mid.iter().map(String::as_str).collect();
        tail.extend(enc.iter().map(String::as_str));
        tail.extend(["-c:a", "aac", "-b:a", "192k"]);
        tail.extend(fast);
        // a GPU encoder that gave up part way must not cut the clip short (the same check as Echo Cloud's copies)
        let whole = || !vaapi || crate::pl_media::duration(ff, out).is_some_and(|d| d >= total * 0.97);
        match run_ff_prog(ff, &pre, src, &tail, out, &tick) {
            Ok(()) if std::fs::metadata(out).is_ok_and(|m| m.len() > 0) && whole() => {
                crate::lib_net::log_line(&format!("trim: {} ({:.1}s) with {}", out.display(), s1 - s0, enc[1]));
                return Ok(());
            }
            Ok(()) => {}
            Err(e) => {
                last = e;
                if echo_core::recorder::stopcopy::now() {
                    break;
                }
            }
        }
    }
    let _ = std::fs::remove_file(out);
    Err(last)
}

/// how many sound tracks the clip has (ffprobe; 0 when it can't be read)
fn sound_tracks(ff: &Path, src: &Path) -> usize {
    crate::edrender::hidden_cmd(&crate::edrender::ffprobe(ff)).args(["-v", "error", "-select_streams", "a", "-show_entries", "stream=index", "-of", "csv=p=0"]).arg(src)
        .stdin(Stdio::null()).stderr(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.trim().is_empty()).count()).unwrap_or(0)
}

/// the ffmpeg cuts with a seek before them (encode_trim): version 8.1 or newer, read once
fn seek_cuts_ok(ff: &Path) -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| {
        let v = crate::edrender::hidden_cmd(ff).arg("-version").stderr(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        ff_version(&v) >= (8, 1)
    })
}

/// "ffmpeg version 8.0.1-3ubuntu2 ..." -> (8, 0); "n7.1" -> (7, 1); a git build ("N-112345-g...") counts as new;
/// unreadable = (0, 0)
fn ff_version(version: &str) -> (u32, u32) {
    let v = version.lines().next().unwrap_or("").split_whitespace().nth(2).unwrap_or("");
    if v.starts_with("N-") {
        return (99, 0);
    }
    let mut n = v.trim_start_matches('n').split(|c: char| !c.is_ascii_digit()).map(|d| d.parse::<u32>().ok());
    match n.next().flatten() {
        Some(major) => (major, n.next().flatten().unwrap_or(0)),
        None => (0, 0),
    }
}

/// the GIF on the clipboard + Echo's toast
fn gif_msg(out: &Path) -> String {
    match crate::copy::clipboard_file(out) {
        Ok(()) => "GIF copied - saved in GIFs folder".into(),
        Err(e) => format!("GIF saved in GIFs folder ({e})"),
    }
}

/// a free name in `dir`: "<stem>.<ext>", "<stem> (2).<ext>", ...
fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    (1..).map(|n| dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") })).find(|p| !p.exists()).unwrap()
}

/// what a job made: its message + the file (2.0.2: the note gets "Show in folder")
type Made = Result<(String, Option<PathBuf>), String>;

/// work on a thread, a toast with the result
fn job(a: &AppWindow, held: Work, busy: &str, f: impl FnOnce() -> Made + Send + 'static) {
    job_then(a, held, busy, f, |_| {});
}

/// `job` + `done` on the UI thread when it ends (the GIF clears Play.gif-busy)
fn job_then(a: &AppWindow, held: Work, busy: &str, f: impl FnOnce() -> Made + Send + 'static, done: impl FnOnce(&AppWindow) + Send + 'static) {
    let pb = prog_box(busy);
    prog_set(pb, None, None, Some(-1.0));
    let w = a.as_weak();
    std::thread::spawn(move || {
        let r = f();
        drop(held);
        let _ = slint::invoke_from_event_loop(move || {
            prog_done(pb, 300);
            if let Some(a) = w.upgrade() {
                done(&a);
                // the box turns into the result; a file made gets "Show in folder"
                match r {
                    Ok((m, Some(f))) => {
                        crate::notes::say_act(crate::notes::Kind::Done, m, "Show in folder", move || crate::show_in_folder(&f));
                    }
                    Ok((m, None)) => toast(&a, m),
                    Err(m) => {
                        crate::notes::say(crate::notes::Kind::Err, m);
                    }
                }
            }
        });
    });
}

/// the player's act(): true = handled here. `clip` = the open clip, `thumbs` = <clips>/.thumbs
pub fn act(a: &AppWindow, p: &Rc<RefCell<Player>>, clip: &Path, thumbs: &Path, what: &str) -> bool {
    let Some(ff) = crate::sheets::ffmpeg() else {
        if matches!(what, "frame" | "thumb" | "audio" | "wav" | "gif" | "replace") {
            toast(a, "This needs ffmpeg (Echo's copy wasn't found)");
            return true;
        }
        return false;
    };
    let pos = p.borrow().mpv.as_ref().and_then(|m| m.get_f64("time-pos")).unwrap_or(0.0).max(0.0);
    let dur = p.borrow().duration.max(0.0);
    let pl = a.global::<Play>();
    let (s0, s1) = if pl.get_trimming() && dur > 0.0 { (pl.get_t0() as f64 * dur, pl.get_t1() as f64 * dur) } else { (0.0, dur) };
    let root = thumbs.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = clip.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let src = clip.to_path_buf();
    let place = Place::of(clip);
    if matches!(what, "frame" | "thumb" | "audio" | "wav" | "gif") && crate::clip_work::moving(&place.rel()) {
        // its new name is being written: this button again with the new one
        let what = what.to_string();
        crate::cloud::when_free(a, vec![place.rel()], "", move |a| if a.get_player_open() { a.global::<Play>().invoke_act(what.as_str().into()) });
        return true;
    }
    let view = {
        let (a, b) = if what == "gif" { (s0, s1.min(s0 + 30.0)) } else { (pos, pos) };
        view_input(crate::pl_keys::seen(&src, crate::pl_mons::seen(&src)).as_ref(), a, b)
    };
    match what {
        // P: the frame as a PNG in <clips>/Screenshots, also on the clipboard (Echo's frame_png command)
        "frame" => job(a, place.hold(), "Saving the frame…", move || {
            let dir = root.join("Screenshots");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let out = dir.join(format!("{stem} @{pos:.1}s.png"));
            run_ff(&ff, &["-ss", &format!("{pos:.3}")], &src, &["-filter_complex", &format!("{view}null[still]"), "-map", "[still]", "-frames:v", "1", "-update", "1"], &out).map_err(|_| "Couldn't grab this frame".to_string())?;
            // Echo: "Frame copied - saved in Screenshots"
            let m = match crate::copy::clipboard_file(&out) {
                Ok(()) => "Frame copied - saved in Screenshots".to_string(),
                Err(e) => format!("Frame saved in Screenshots ({e})"),
            };
            Ok((m, Some(out)))
        }),
        // Use as thumbnail: <stem>.jpg + <stem>.thumbt (the moment, for share previews) in .thumbs (Echo's set_thumb)
        // Linux: the files were written but the card kept its cached picture -> "does nothing". Now the
        // card (+ its 720 px copy) and the player's poster are reloaded, and an Echo Cloud share page gets the new still.
        "thumb" => {
            let th = thumbs.to_path_buf();
            // a cloud-only clip: grab the frame over Echo's streaming server (UI thread: play_path reads the library)
            let input = crate::cloud::play_path(&src);
            let rel = src.strip_prefix(&root).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            let pb = prog_box("Setting the thumbnail…");
            prog_set(pb, None, None, Some(-1.0));
            let w = a.as_weak();
            let clip = src.clone();
            let held = place.hold();
            std::thread::spawn(move || {
                let jpg = th.join(format!("{stem}.jpg"));
                let _ = std::fs::create_dir_all(&th);
                let r = run_ff(&ff, &["-ss", &format!("{pos:.3}")], &input, &["-filter_complex", &format!("{view}scale=480:-2[still]"), "-map", "[still]", "-frames:v", "1", "-q:v", "4"], &jpg)
                    .map_err(|_| "Couldn't grab that frame".to_string());
                let mut px = None;
                let mut cloud_msg = String::new();
                if r.is_ok() {
                    let _ = std::fs::write(th.join(format!("{stem}.thumbt")), format!("{pos:.3}"));
                    let hi = crate::library::card_hi_path(&jpg);
                    let _ = std::fs::remove_file(&hi);
                    let hi_ok = crate::library::make_card_hi(&input, &jpg, &hi);
                    px = crate::library::decode(if hi_ok { &hi } else { &jpg });
                    cloud_msg = cloud_share_thumb(&ff, &input, &th, &rel, pos);
                }
                drop(held);
                let _ = slint::invoke_from_event_loop(move || {
                    prog_done(pb, 300);
                    let Some(a) = w.upgrade() else { return };
                    if let Some(px) = px {
                        let img = slint::Image::from_rgb8(px);
                        if let Some(l) = crate::LIB.with(|l| l.borrow().clone()) {
                            if let Some(idx) = l.index_of_path(&clip) {
                                l.thumb_ready(idx, img.clone());
                            }
                        }
                        a.global::<Play>().set_poster(img);
                    }
                    match r {
                        Ok(()) => toast(&a, format!("Thumbnail updated{cloud_msg}")),
                        Err(e) => toast(&a, e),
                    }
                });
            });
        }
        // MP3 (Echo: <clips>/Audio/<name>.mp3; WAV = 16-bit 48 kHz for sound effects)
        "audio" | "wav" => {
            let wav = what == "wav";
            // Echo's texts, and the file goes on the clipboard too (audio_mp3 / audio_wav)
            job(a, place.hold(), "Exporting sound…", move || {
                let dir = root.join("Audio");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let out = dir.join(format!("{stem}.{}", if wav { "wav" } else { "mp3" }));
                let enc: &[&str] = if wav { &["-map", "0:a:0", "-vn", "-c:a", "pcm_s16le", "-ar", "48000"] } else { &["-map", "0:a:0", "-vn", "-c:a", "libmp3lame", "-b:a", "192k"] };
                run_ff(&ff, &[], &src, enc, &out).map_err(|_| "Couldn't save the sound (does this clip have any?)".to_string())?;
                let what = if wav { "WAV" } else { "MP3" };
                let m = match crate::copy::clipboard_file(&out) {
                    Ok(()) => format!("{what} copied - saved in the Audio folder"),
                    Err(e) => format!("{what} saved in the Audio folder ({e})"),
                };
                Ok((m, Some(out)))
            });
        }
        // GIF of the trim selection (or the first 30 s) into <clips>/GIFs, shrinking until it's under ~10 MB
        // Echo: a selection over 30 s says so first; the result is "GIF copied - saved in GIFs folder"
        // Echo's trim.busy - not while a GIF / Save copy / Replace runs; GIF greyed out while it works
        "gif" if pl.get_gif_busy() || pl.get_busy() => {}
        "gif" => {
            pl.set_gif_busy(true);
            job_then(a, place.hold(), if s1 - s0 > 30.0 { "GIFs are limited to 30 s - using the first 30 s" } else { "Making GIF…" }, move || {
            let len = (s1 - s0).min(30.0);
            if len < 0.3 {
                return Err("The selection is too short for a GIF".into());
            }
            // 9 Nov: Echo's OWN make_gif (same sizes / palette) - it adds the Echo watermark like the old app
            if let Some(rec) = crate::rec_core::rec() {
                let out = rec.make_gif_view(&src.to_string_lossy(), s0, s1, &view).map_err(|e| format!("Couldn't make a GIF: {e}"))?;
                return Ok((gif_msg(Path::new(&out)), Some(PathBuf::from(out))));
            }
            let dir = root.join("GIFs");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let out = free_name(&dir, &stem, "gif");
            let tmp = dir.join(format!("{stem}.giftmp"));
            for (w, fps) in [(640, 20), (480, 15), (360, 12), (270, 10)] {
                let vf = format!("{view}fps={fps},scale={w}:-2:flags=lanczos,split[a][b];[a]palettegen=max_colors=192:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle");
                if run_ff(&ff, &["-ss", &format!("{s0:.3}"), "-t", &format!("{len:.3}")], &src, &["-filter_complex", &vf, "-loop", "0", "-f", "gif"], &tmp).is_err() {
                    continue;
                }
                let size = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
                if size > 0 && (size <= 10 * 1024 * 1024 || w == 270) {
                    echo_core::recorder::rename_patient(&tmp, &out)?;
                    return Ok((gif_msg(&out), Some(out)));
                }
            }
            let _ = std::fs::remove_file(&tmp);
            Err("Couldn't make a GIF of this clip".into())
        }, |a| a.global::<Play>().set_gif_busy(false));
        }
        "replace" => {
            // Echo's trim.busy - Replace would overwrite the file a Save copy / GIF is reading
            if pl.get_busy() || pl.get_gif_busy() {
                return true;
            }
            let dur = p.borrow().duration.max(0.0);
            let trimming = pl.get_trimming();
            let (s0, s1) = if trimming { (s0, s1) } else { (0.0, dur) };
            let name = stem.clone();
            let (p2, th) = (p.clone(), thumbs.to_path_buf());
            // the cuts of this clip, taken now: after a wait for its upload the player may show another one, and this one was cut
            // with that one's cuts (23 Dec 2026)
            let mut cut = Trim::of(s0, s1, dur, |dur| crate::pl_cuts::cuts_secs(&pl, dur));
            cut.sound = crate::pl_cuts::sound::wanted(&src);
            cut.pick = crate::pl_mons::wanted(&src);
            if s1 - s0 < 0.3 || (cut.whole() && cut.sound.is_none() && cut.pick.is_none()) {
                toast(a, "Nothing to save yet: trim it, change the volume or pick a monitor first");
                return true;
            }
            // what the clip loses, each by its name
            let mut say = vec![format!("This changes \"{name}\" itself.")];
            say.extend(cut.pick.as_ref().map(|p| p.say()));
            if !cut.whole() {
                say.push("Only the trimmed part stays.".into());
            }
            if cut.sound.is_some() {
                say.push("The volume you set is saved into it.".into());
            }
            say.push("This can't be undone.".into());
            confirm_box(a, "Are you sure?", &say.join(" "), "Save", move |a| {
                // 17 Dec 2026 (bug hunt 2, R1): not while Echo uploads this clip - the upload kept sending the old file
                // and the cloud kept the untrimmed clip for good. Waits like rename / move do.
                // The clip by its place, not by its path: this question took the focus from the title box, and a name typed there was
                // saved meanwhile (26 Dec 2026).
                crate::cloud::when_free(a, vec![place.rel()], "Trimming once the upload is done…", move |a| replace(a, &p2, ff, place, th, cut));
            });
        }
        // "Remove my background": the clip gets the cut-out of its camera, and the player shows it with that
        "cutcam" => {
            if !pl.get_busy() && !pl.get_gif_busy() {
                let (p2, th) = (p.clone(), thumbs.to_path_buf());
                crate::cloud::when_free(a, vec![place.rel()], "", move |a| cut_cam(a, &p2, ff, place, th));
            }
        }
        // your camera out of the clip for good
        "dropcam" => {
            if pl.get_busy() || pl.get_gif_busy() {
                return true;
            }
            let (p2, th) = (p.clone(), thumbs.to_path_buf());
            confirm_box(a, "Remove your camera?", &format!("Your camera is deleted from \"{stem}\" for good. The game and the sound stay as they are. To only hide it, turn it off instead."), "Remove", move |a| {
                crate::cloud::when_free(a, vec![place.rel()], "Removing it once the upload is done…", move |a| {
                    let n = crate::pl_mons::monitors().max(1);
                    let dur = p2.borrow().duration.max(0.0);
                    replace(a, &p2, ff, place, th, Trim { no_cam: Some(n), ..Trim::of(0.0, dur, dur, |_| vec![]) })
                });
            });
        }
        _ => return false,
    }
    true
}

/// What Save and Save copy keep of the clip they were clicked for
pub struct Trim {
    s0: f64,
    s1: f64,
    dur: f64,
    pub keep: Vec<(f64, f64)>,
    /// single sounds louder, quieter or off (pl_tracks.rs)
    pub sound: Option<crate::pl_tracks::Mix>,
    /// the monitors that stay (pl_mons.rs), None = all
    pub pick: Option<crate::pl_mons::Pick>,
    /// your camera goes, these many pictures (the monitors) stay
    pub no_cam: Option<usize>,
}
impl Trim {
    pub fn of(s0: f64, s1: f64, dur: f64, cuts: impl Fn(f64) -> Vec<(f64, f64)>) -> Trim {
        Trim { s0, s1, dur, keep: crate::pl_cuts::kept(s0, s1, &cuts(dur)), sound: None, pick: None, no_cam: None }
    }
    pub fn whole(&self) -> bool {
        !self.has_cuts() && self.s0 < 0.05 && self.s1 > self.dur - 0.05
    }
    /// what trim_fast.rs does of it; None = the picture has to be made anew (several monitors in one, your camera or keys in it)
    pub fn fast(&self) -> Option<crate::trim_fast::Want<'_>> {
        use crate::trim_fast::Pics;
        let pics = match (self.no_cam, &self.pick) {
            (Some(n), _) => Pics::First(n),
            (_, None) => Pics::All,
            (_, Some(p)) => Pics::Only(p.one().filter(|_| p.copies(self.s0, self.s1))?),
        };
        Some(crate::trim_fast::Want { keep: &self.keep, whole: self.no_cam.is_some() || self.whole(), pics, mix: self.sound.as_ref() })
    }
    /// the text on the progress box
    pub fn doing(&self) -> &'static str {
        if self.has_cuts() || self.pick.as_ref().is_some_and(|p| !p.copies(self.s0, self.s1)) { "Saving (making the video anew)…" } else { "Saving…" }
    }
    pub fn has_cuts(&self) -> bool {
        self.keep.len() != 1 || (self.keep[0].0 - self.s0).abs() > 1e-3 || (self.keep[0].1 - self.s1).abs() > 1e-3
    }
}

#[cfg(test)]
mod trim_tests {
    use super::Trim;

    /// 23 Dec 2026: a Replace that waited for an upload took the cuts of the clip opened meanwhile
    #[test]
    fn replace_keeps_the_cuts_from_its_click() {
        let cuts = std::cell::RefCell::new(vec![(4.0, 6.0)]);
        let t = Trim::of(1.0, 9.0, 10.0, |_| cuts.borrow().clone());
        *cuts.borrow_mut() = vec![]; // another clip is open now
        assert_eq!((t.keep.clone(), t.has_cuts()), (vec![(1.0, 4.0), (6.0, 9.0)], true));
        assert!(!Trim::of(1.0, 9.0, 10.0, |_| vec![]).has_cuts());
    }
}

#[cfg(test)]
mod place_tests {
    use super::{change_places, is_edit_of};
    use std::path::Path;

    #[test]
    fn the_original_only_goes_when_the_new_one_can_take_its_place() {
        let d = std::env::temp_dir().join(format!("echo-places-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        let (src, new, gone) = (d.join("x.mp4"), d.join("x (edit).mp4"), d.join("bin/x.mp4"));
        let bin = |p: &Path| std::fs::rename(p, &gone).map_err(|e| e.to_string());
        let quick = std::time::Duration::from_millis(1);
        let text = |p: &Path| std::fs::read_to_string(p).unwrap_or_default();
        std::fs::write(&src, "old").unwrap();
        let day = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options().write(true).open(&src).unwrap().set_modified(day).unwrap();
        let date = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
        // the edit was deleted while it waited for an upload: the original must not go
        assert!(change_places(&new, &src, Some(&bin), quick).is_err());
        assert_eq!((text(&src).as_str(), gone.exists()), ("old", false));
        // the bin says no: both stay, under their names
        std::fs::write(&new, "new").unwrap();
        assert_eq!(change_places(&new, &src, Some(&|_| Err("no bin".into())), quick), Err("no bin".into()));
        assert_eq!((text(&src).as_str(), text(&new).as_str()), ("old", "new"));
        assert!(change_places(&new, &src, Some(&bin), quick).is_ok());
        assert_eq!((text(&src).as_str(), text(&gone).as_str(), new.exists()), ("new", "old", false));
        assert_eq!(date(&src), day, "the new one keeps the day of the old one");
        // the player's own Replace writes over it
        std::fs::write(&new, "newer").unwrap();
        assert!(change_places(&new, &src, None, quick).is_ok());
        assert_eq!(text(&src), "newer");
        assert_eq!(date(&src), day);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2, "nothing is left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_edits_of_this_clip_are_forgotten() {
        assert!(is_edit_of(r#"{"v":1,"clip":"/c/x.mp4"}"#, Path::new("/c/x.mp4")));
        assert!(is_edit_of(r#"{"v":1,"clip":"/not there/x.mp4"}"#, Path::new("/c/x.mp4")), "moved since");
        assert!(!is_edit_of(r#"{"v":1,"clip":"/c/xx.mp4"}"#, Path::new("/c/x.mp4")) && !is_edit_of("{", Path::new("/c/x.mp4")));
    }
}

/// Check video packets, independent of full-length audio or container duration.
fn covers(packets: &str, keep: &[(f64, f64)]) -> bool {
    let mut spans: Vec<(f64, f64)> = packets.lines().filter_map(|line| {
        let mut fields = line.split(',');
        let t = fields.next()?.parse::<f64>().ok()?;
        let d = fields.next()?.parse::<f64>().ok()?;
        (t.is_finite() && d.is_finite() && d > 0.0).then_some((t, t + d))
    }).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    covered(&spans, keep)
}
fn covered(spans: &[(f64, f64)], keep: &[(f64, f64)]) -> bool {
    keep.iter().all(|&(a, b)| {
        let mut end = a;
        for &(t, until) in spans {
            if t > end + 0.05 { break; }
            if until > end && t < b { end = until; }
            if end > a && end >= b - 0.05 { return true; }
        }
        false
    })
}

fn check_picture(ff: &Path, clip: &Path, i: usize, keep: &[(f64, f64)]) -> Result<(), String> {
    // the clip's own index says it at once
    if let Ok(m) = echo_core::recorder::mp4cut::read(clip) {
        let zero = m.zero();
        if let Some(t) = m.tracks.iter().filter(|t| t.video).nth(i) {
            let mut spans: Vec<(f64, f64)> = t.samples.iter().map(|s| (t.secs(s.pts) - zero, t.secs(s.pts + s.dur as i64) - zero)).collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            if covered(&spans, keep) { return Ok(()); }
        }
    }
    let out = crate::edrender::hidden_cmd(&crate::edrender::ffprobe(ff))
        .args(["-v", "error", "-select_streams", &format!("v:{i}"), "-show_entries", "packet=pts_time,duration_time", "-of", "csv=p=0"])
        .arg(clip).output().map_err(|e| e.to_string())?;
    if out.status.success() && out.stderr.is_empty() && covers(&String::from_utf8_lossy(&out.stdout), keep) {
        Ok(())
    } else {
        Err("This view doesn't cover the selection. Use Save copy to keep the original.".into())
    }
}

#[test]
fn replacement_needs_video_across_every_kept_range() {
    let packets = "0.0,0.5\n1.5,0.5";
    assert!(!covers(packets, &[(0.0, 2.0)]));
    assert!(covers(packets, &[(0.0, 0.5), (1.5, 2.0)]));
    assert!(!covers("1.9,0.1", &[(0.0, 2.0)]));
    assert!(!covers("", &[(0.0, 0.02)]));
}

/// Replace: the trimmed part (minus cuts made on the strip) over the original, re-encoded with Echo's encoder chain
/// when there are cuts. mpv lets go of the file first (Windows keeps it locked otherwise), Echo's
/// caches for the old file go, the card is reloaded, and the clip reopens like a fresh one (new length, new seek
/// pictures, no stale picture). Echo's toast: "Clip trimmed".
fn replace(a: &AppWindow, p: &Rc<RefCell<Player>>, ff: PathBuf, clip: Place, thumbs: PathBuf, cut: Trim) {
    let pl = a.global::<Play>();
    if pl.get_busy() || pl.get_gif_busy() {
        return; // one job at a time
    }
    let Some(src) = clip.now() else { return toast(a, "That clip isn't there any more") };
    // (nothing moved to another time: its marks and pictures still fit)
    let kept = if cut.no_cam.is_some() { Kept::All } else if cut.whole() && cut.sound.is_some() && cut.pick.is_none() { Kept::Times } else { Kept::Nothing };
    if cut.keep.is_empty() {
        toast(a, "Nothing left - the cuts cover the whole selection");
        return;
    }
    pl.set_busy(true);
    // 11 Nov 2026: the replaced file gets a new date - a clip already seen on Home stays seen (decided now,
    // while the library still has its old date)
    if let Some(l) = crate::LIB.with(|l| l.borrow().clone()) {
        if let Some(i) = l.index_of_path(&src) {
            crate::home_inbox::keep_seen(&l, i);
        }
    }
    let ext = src.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "mp4".into());
    let stem = src.file_stem().unwrap_or_default().to_string_lossy().to_string();
    // in .thumbs (a dot folder): the library never sees the half-made file as a new clip; same drive = plain rename
    let _ = std::fs::create_dir_all(&thumbs);
    let tmp = thumbs.join(format!("{stem}.replace.{ext}"));
    let pb = prog_box(cut.doing());
    prog_set(pb, None, None, Some(0.0));
    let w = a.as_weak();
    PL.with(|x| *x.borrow_mut() = Some(p.clone()));
    // an upload that ends now mustn't free up its space, and a rename, move or delete waits
    let held = (echo_core::recorder::hold_clip(&src), clip.hold());
    std::thread::spawn(move || {
        let tick = bar_ticker(pb);
        let mut ready = None;
        let r = crate::pl_mons::inspect(&ff, &src).and_then(|before| {
            // its new card picture is in the clip already: it's taken out while the part is copied
            let ahead = card_moment(&cut).filter(|_| kept == Kept::Nothing).map(|(v, at)| {
                let (ff, src, to) = (ff.clone(), src.clone(), tmp.with_extension("card.jpg"));
                std::thread::spawn(move || Cards::make(&ff, &src, v, at, &to))
            });
            if cut.pick.as_ref().is_some_and(|p| !p.fits(&before)) || cut.no_cam.is_some_and(|n| before.iter().position(|t| crate::pl_cam::is_cam(&t.name)) != Some(n)) {
                return Err("The video tracks changed. Reopen this clip.".into());
            }
            if let Some(pick) = &cut.pick {
                for &i in &pick.on { check_picture(&ff, &src, i, &cut.keep)?; }
            }
            let made = make(&ff, &src, &tmp, &cut, &tick);
            ready = ahead.and_then(|t| t.join().ok()).flatten();
            made?;
            if cut.pick.is_some() {
                let len = cut.keep.iter().map(|(a, b)| b - a).sum();
                check_picture(&ff, &tmp, 0, &[(0.0, len)])?;
            }
            let expected = if cut.pick.is_some() { 1 } else if let Some(n) = cut.no_cam { n } else if cut.whole() { before.len() } else { before.iter().filter(|t| stays(t, &cut.keep)).count() };
            if crate::pl_mons::inspect(&ff, &tmp)?.len() != expected {
                return Err("The saved video is missing a track".into());
            }
            Ok(())
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(a) = w.upgrade() else { return };
            if let Err(e) = r {
                let _ = std::fs::remove_file(&tmp);
                prog_done(pb, 300);
                a.global::<Play>().set_busy(false);
                toast(&a, format!("Couldn't save: {e}"));
                return;
            }
            // its keys belong to the parts that stay (the ones made part of the picture are in it already)
            let keys = if cut.pick.as_ref().is_some_and(|p| p.keys.is_some()) { vec![] } else { crate::pl_keys::cut_notes(&crate::keys::read(&src, &thumbs), &cut.keep) };
            swap_in(&a, ff, tmp, src, thumbs, Old::Over, kept, keys, ready, move |a, res| {
                drop(held);
                prog_done(pb, 300);
                a.global::<Play>().set_busy(false);
                match res {
                    Ok(()) => toast(a, "Saved"),
                    Err(e) => toast(a, format!("Couldn't save the clip (it's open in another program?) {e}")),
                }
            });
        });
    });
}

/// The clip is written anew with one more picture, its camera's cut-out; nothing else in it changes. Not done = the switch goes back.
fn cut_cam(a: &AppWindow, p: &Rc<RefCell<Player>>, ff: PathBuf, clip: Place, thumbs: PathBuf) {
    use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
    let (pl, g) = (a.global::<Play>(), a.global::<crate::MyCam>());
    let Some(src) = clip.now().filter(|_| !pl.get_busy() && !pl.get_gif_busy()) else { return };
    pl.set_busy(true);
    g.set_cutting(0.0);
    PL.with(|x| *x.borrow_mut() = Some(p.clone()));
    let name = src.file_name().unwrap_or_default().to_string_lossy().to_string();
    let tmp = thumbs.join(format!("{}.camcut.{}", src.file_stem().unwrap_or_default().to_string_lossy(), src.extension().unwrap_or_default().to_string_lossy()));
    let (pb, stop) = (prog_box("Removing the background…"), Arc::new(AtomicBool::new(false)));
    prog_set(pb, None, Some(&name), Some(0.0));
    let s2 = stop.clone();
    crate::prog_btn(pb, "Cancel", move || {
        s2.store(true, Ordering::Relaxed);
        prog_set(pb, None, Some("Stopping…"), None);
    });
    let (w, held) = (a.as_weak(), (echo_core::recorder::hold_clip(&src), clip.hold()));
    std::thread::spawn(move || {
        let (bar, w2, last) = (bar_ticker(pb), w.clone(), std::cell::Cell::new(0));
        let tick = move |t: f64| {
            bar(t);
            let pct = (t * 100.0) as i32;
            if last.replace(pct) != pct {
                let _ = w2.upgrade_in_event_loop(move |a| a.global::<crate::MyCam>().set_cutting(pct as f32 / 100.0));
            }
        };
        let r = crate::pl_mons::inspect(&ff, &src).and_then(|before| {
            let cam = crate::pl_cam::split(&before).1.filter(|c| c.mask.is_none()).ok_or("The video tracks changed. Reopen this clip.")?;
            echo_core::recorder::stopcopy::with(&stop, || crate::pl_cam::cut_out(&src, &cam, &tmp, &tick))?;
            let after = crate::pl_mons::inspect(&ff, &tmp)?;
            if after.len() != before.len() + 1 || after[..before.len()].iter().zip(&before).any(|(a, b)| a.name != b.name) {
                return Err("The saved video is missing a track".into());
            }
            Ok(())
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(a) = w.upgrade() else { return };
            let done = move |a: &AppWindow, r: Result<(), String>| {
                drop(held);
                prog_done(pb, 300);
                a.global::<Play>().set_busy(false);
                a.global::<crate::MyCam>().set_cutting(-1.0);
                if let Err(e) = r {
                    crate::pl_cam::cut_failed(a, &clip.now().unwrap_or_default());
                    if !stop.load(Ordering::Relaxed) { toast(a, format!("Couldn't remove the background: {e}")); }
                }
            };
            if let Err(e) = r {
                let _ = std::fs::remove_file(&tmp);
                return done(&a, Err(e));
            }
            swap_in(&a, ff, tmp, src, thumbs, Old::Over, Kept::All, vec![], None, done);
        });
    });
}

/// What still fits a clip after it was written anew
#[derive(Clone, Copy, PartialEq)]
pub enum Kept {
    Nothing,
    /// nothing moved to another time: its marks, its keys and its pictures
    Times,
    /// its sound too: only your camera changed
    All,
}

/// While a clip is looked at: as soon as its ends, cuts or volumes rest for a moment, what Save needs of ffmpeg is made in the background
/// (trim_fast.rs), and the clip is read once so that Windows has it at hand. Save then copies only.
pub fn wire_warm(a: &AppWindow, p: Rc<RefCell<Player>>) {
    use std::sync::{atomic::{AtomicU64, Ordering::SeqCst}, Mutex};
    static WISH: AtomicU64 = AtomicU64::new(0);
    static ONE: Mutex<()> = Mutex::new(());
    let w = a.as_weak();
    let (seen, done) = (RefCell::new(String::new()), RefCell::new(String::new()));
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(100), move || {
        let Some(a) = w.upgrade() else { return };
        let pl = a.global::<Play>();
        if !a.get_player_open() {
            if !done.borrow().is_empty() {
                done.borrow_mut().clear();
                WISH.fetch_add(1, SeqCst);
                crate::trim_fast::forget();
            }
            return;
        }
        let Some((src, dur)) = (|| {
            let p = p.borrow();
            let src = p.clip.and_then(|i| crate::LIB.with(|l| l.borrow().as_ref().map(|l| l.clip(i).path.clone())))?;
            Some((src, p.duration))
        })() else { return };
        let sound = crate::pl_cuts::sound::wanted(&src);
        if dur <= 0.0 || pl.get_busy() || (!pl.get_trimming() && sound.is_none()) { return }
        let (s0, s1) = if pl.get_trimming() { (pl.get_t0() as f64 * dur, pl.get_t1() as f64 * dur) } else { (0.0, dur) };
        let mut cut = Trim::of(s0, s1, dur, |d| crate::pl_cuts::cuts_secs(&pl, d));
        (cut.sound, cut.pick) = (sound, crate::pl_mons::wanted(&src));
        if s1 - s0 < 0.3 || cut.keep.is_empty() || !joins(&src) { return }
        let Some(now) = cut.fast().map(|f| format!("{} {:?} {} {:?} {:?}", src.display(), f.keep, f.whole, f.pics, f.mix)) else { return };
        if seen.replace(now.clone()) != now || *done.borrow() == now { return }
        done.replace(now);
        let Some(ff) = crate::sheets::ffmpeg() else { return };
        let wish = WISH.fetch_add(1, SeqCst) + 1;
        std::thread::spawn(move || {
            // one after the other, and only the last wish counts
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            if WISH.load(SeqCst) != wish || !src.is_file() { return }
            if let Some(want) = cut.fast() {
                if let Err(e) = crate::trim_fast::warm(&ff, &src, &want) { crate::lib_net::log_line(&format!("trim: nothing made ahead - {e}")); }
            }
            crate::trim_fast::at_hand(&src, &|| WISH.load(SeqCst) == wish);
        });
    });
    std::mem::forget(t);
}

/// what happens to the file whose place is taken
#[derive(Clone, Copy, PartialEq)]
pub enum Old {
    /// written over (Replace in the player; the question before says so)
    Over,
    /// into the Recycle Bin / Trash (the editor: an edit can't be undone from its result)
    Bin,
}

/// what Echo keeps about a clip that isn't true any more
fn forget(thumbs: &Path, stem: &str, what: &[&str]) {
    for x in what {
        let _ = std::fs::remove_file(thumbs.join(format!("{stem}.{x}")));
    }
}
/// every saved edit made of `clip`: opened on its new video, it would cut a second time
fn forget_edits(thumbs: &Path, clip: &Path) {
    for f in std::fs::read_dir(thumbs).into_iter().flatten().flatten().map(|f| f.path()) {
        if f.to_string_lossy().ends_with(".project.json") && std::fs::read_to_string(&f).is_ok_and(|t| is_edit_of(&t, clip)) {
            let _ = std::fs::remove_file(f);
        }
    }
}
fn is_edit_of(project: &str, clip: &Path) -> bool {
    let v = serde_json::from_str::<serde_json::Value>(project).unwrap_or_default();
    // made before the clip moved to another folder: the editor finds it by its name then (library.rs `index_moved`)
    v["clip"].as_str().map(Path::new).is_some_and(|p| p == clip || (p.file_name() == clip.file_name() && !p.exists()))
}

type ToBin<'a> = &'a dyn Fn(&Path) -> Result<(), String>;
/// `tmp` becomes `src`. On an error `src` is where it was, except when only the very last step failed after `bin` (then it's in the bin).
/// Windows: a file can stay locked a moment after mpv closes it (os error 32), so each step is tried for about 4 s. Mostly it's a few
/// thousandths, so the first waits are short (it was 200 ms each time until 1 Jan 2027).
fn change_places(tmp: &Path, src: &Path, bin: Option<ToBin>, pause: std::time::Duration) -> Result<(), String> {
    let patient = |step: &dyn Fn() -> Result<(), String>| {
        let mut res = step();
        for n in 0..25 {
            if res.is_ok() || !tmp.is_file() {
                break;
            }
            std::thread::sleep(pause.min(std::time::Duration::from_millis(5 << n.min(8))));
            res = step();
        }
        res
    };
    let mv = |a: &Path, b: &Path| std::fs::rename(a, b).map_err(|e| e.to_string());
    // a trimmed clip stays on the day it was recorded, not on today
    let day = std::fs::metadata(src).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
    patient(&|| {
        let f = std::fs::File::options().write(true).open(tmp).map_err(|e| e.to_string())?;
        f.set_modified(day).map_err(|e| e.to_string())?;
        drop(f);
        let saved = std::fs::metadata(tmp).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
        if saved != day { return Err("Couldn't preserve the original clip date".into()); }
        Ok(())
    })?;
    if let Some(bin) = bin.filter(|_| src.exists()) {
        // before the old one goes: is the new one still there, and does nothing hold it?
        let try_name = tmp.with_extension("moving.tmp");
        patient(&|| mv(tmp, &try_name))?;
        patient_back(&try_name, tmp, pause)?;
        patient(&|| bin(src))?;
    }
    patient(&|| mv(tmp, src))?;
    Ok(())
}
/// the finished video keeps its name, whatever it takes
fn patient_back(from: &Path, to: &Path, pause: std::time::Duration) -> Result<(), String> {
    let mut res = Err(String::new());
    for _ in 0..20 {
        res = std::fs::rename(from, to).map_err(|e| e.to_string());
        if res.is_ok() {
            break;
        }
        std::thread::sleep(pause);
    }
    // something holds it: it can still be read
    res.or_else(|_| std::fs::copy(from, to).map(|_| _ = std::fs::remove_file(from)).map_err(|e| e.to_string()))
}

/// The finished file `tmp` takes the place of the clip `src`: Echo's caches for the old one go, its card is loaded again, a copy in the
/// cloud follows, and the player opens it like a fresh clip. When it can't, `src` stays as it was (`Old::Bin`: `tmp` stays too).
#[allow(clippy::too_many_arguments)]
fn swap_in(a: &AppWindow, ff: PathBuf, tmp: PathBuf, src: PathBuf, thumbs: PathBuf, old: Old, kept: Kept, keys: Vec<crate::keys::Ev>, cards: Option<Cards>, done: impl FnOnce(&AppWindow, Result<(), String>) + Send + 'static) {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy().to_string();
    // mpv lets go of the old file (only when the player still shows it - it may be closed or on another clip now)
    if showing(&src) {
        with_mpv(|m| m.command(&["stop"]));
    }
    let w2 = a.as_weak();
    std::thread::spawn(move || {
        let bin: &dyn Fn(&Path) -> Result<(), String> = &crate::library::recycle_file;
        // the old file stays until the new one is on the drive for sure (the PC may lose power with it only half written)
        let before = (old == Old::Over).then(|| Before::keep(&src, &tmp, &thumbs)).flatten();
        let res = change_places(&tmp, &src, (old == Old::Bin).then_some(bin), std::time::Duration::from_millis(200));
        let mut px = None;
        if res.is_ok() && kept != Kept::All {
            forget(&thumbs, &stem, &["edsound.json", "levels.json", "volume.json", "a0.m4a", "a1.m4a", "a2.m4a", "a3.m4a", "a4.m4a", "a5.m4a", "a6.m4a"]);
        }
        if res.is_ok() && kept == Kept::Nothing {
            // Echo's trim_clip(replace) drops these; the card picture + length are made again right away
            forget(&thumbs, &stem, &["strip.jpg", "strip2.jpg", "strip3.jpg", "scrub.jpg", "marks.json", "deaths.json", "keys.json", "thumbt"]);
            if !keys.is_empty() { crate::keys::save(&src, &thumbs, &keys); }
            // (how your camera stands there stays right as long as it is in the clip: made part of the picture, nothing reads it any more)
            if let Some(d) = crate::pl_media::duration(&ff, &src) {
                let _ = std::fs::write(thumbs.join(format!("{stem}.dur")), format!("{d:.3}"));
            }
        }
        let jpg = thumbs.join(format!("{stem}.jpg"));
        let wants_card = res.is_ok() && kept == Kept::Nothing;
        if let Some(c) = cards {
            if wants_card { px = c.put(&jpg); } else { c.gone(); }
        }
        let later = (wants_card && px.is_none()).then(|| (a_card(w2.clone(), src.clone()), ff, src.clone(), jpg));
        if res.is_err() {
            if let Some(b) = &before { b.gone(); }
        }
        let good = before.filter(|_| res.is_ok());
        if res.is_err() && old == Old::Over {
            let _ = std::fs::remove_file(&tmp);
        }
        let _ = slint::invoke_from_event_loop(move || {
            let Some(a) = w2.upgrade() else { return };
            // Echo's trim_clip(replace): a clip that's in the cloud gets the cut version uploaded over its
            // cloud copy (background; does nothing for a clip that isn't in the cloud)
            if res.is_ok() {
                crate::cloud::after_replace(&src);
            }
            let lib = crate::LIB.with(|l| l.borrow().clone());
            let idx = lib.as_ref().and_then(|l| l.index_of_path(&src));
            if let (Some(l), Some(idx)) = (lib.as_ref(), idx) {
                if res.is_ok() {
                    l.reload(idx, thumbs.parent().unwrap_or(&thumbs));
                    l.refresh();
                    crate::home_inbox::new_file(&src);
                }
                if let Some(px) = px {
                    l.thumb_ready(idx, slint::Image::from_rgb8(px));
                }
            }
            // the count and the space next to the list
            crate::UI_SYNC.with(|f| if let Some(f) = f.borrow().as_ref() { f(true) });
            // open it again like a fresh clip (resets trim / cuts, new seek pictures); else just reload mpv
            let reopened = !showing(&src) || idx.is_some_and(reopen);
            if !reopened {
                let pl = a.global::<Play>();
                pl.set_trimming(false);
                pl.set_t0(0.0);
                pl.set_t1(1.0);
                crate::pl_cuts::reset(&pl);
                crate::pl_mons::opened(&a, &src);
                crate::pl_cuts::sound::reset(&a);
                with_mpv(|m| {
                    m.set("ab-loop-a", "no");
                    m.set("ab-loop-b", "no");
                    m.command(&["loadfile", &src.to_string_lossy(), "replace", "-1", "pause=no"]);
                });
            }
            done(&a, res);
        });
        // the clip is open again: the rest has time
        if let Some((show, ff, src, jpg)) = later {
            if let Some(px) = Cards::make(&ff, &src, 0, 0.5, &jpg.with_extension("card.jpg")).and_then(|c| c.put(&jpg)) { show(px); }
        }
        if let Some(b) = good { b.settle(); }
    });
}

/// shows a clip's new card picture once it's made
fn a_card(w: slint::Weak<AppWindow>, src: PathBuf) -> impl FnOnce(slint::SharedPixelBuffer<slint::Rgb8Pixel>) + Send {
    move |px| {
        let _ = w.upgrade_in_event_loop(move |_| {
            if let Some(l) = crate::LIB.with(|l| l.borrow().clone()) {
                if let Some(idx) = l.index_of_path(&src) { l.thumb_ready(idx, slint::Image::from_rgb8(px)); }
            }
        });
    }
}

/// A clip's two card pictures (480 and 720 wide), made in one go, under names of their own until they're wanted
pub struct Cards(PathBuf, PathBuf);
impl Cards {
    /// picture `v` of the clip at second `at`
    pub fn make(ff: &Path, clip: &Path, v: usize, at: f64, to: &Path) -> Option<Cards> {
        let hi = to.with_extension("hi.jpg");
        let (graph, hi_text) = (format!("[0:v:{v}]split[a][b];[a]scale=480:-2[x];[b]scale=720:-2:flags=lanczos[y]"), hi.to_string_lossy().into_owned());
        let r = run_ff(ff, &["-ss", &format!("{at:.3}")], clip, &["-filter_complex", &graph, "-map", "[y]", "-frames:v", "1", "-update", "1", "-q:v", "3", &hi_text, "-map", "[x]", "-frames:v", "1", "-update", "1", "-q:v", "4"], to);
        let c = Cards(to.into(), hi);
        if r.is_ok() && c.1.exists() { Some(c) } else { c.gone(); None }
    }
    /// they become the card of the clip whose small picture is `jpg`; the big one comes back to be shown
    pub fn put(self, jpg: &Path) -> Option<slint::SharedPixelBuffer<slint::Rgb8Pixel>> {
        let hi = crate::library::card_hi_path(jpg);
        // (in this order: a big one older than the small one counts as out of date)
        let ok = std::fs::rename(&self.0, jpg).is_ok();
        let now = std::time::SystemTime::now();
        for f in [&self.1] { let _ = std::fs::File::options().write(true).open(f).and_then(|f| f.set_modified(now)); }
        let hi_ok = std::fs::rename(&self.1, &hi).is_ok();
        self.gone();
        if ok { crate::library::decode(if hi_ok { &hi } else { jpg }) } else { None }
    }
    pub fn gone(&self) {
        for f in [&self.0, &self.1] { let _ = std::fs::remove_file(f); }
    }
}
/// where in the clip the moment is that the new one's card shows (half a second in): (which picture, second). None = its picture is made anew
pub fn card_moment(cut: &Trim) -> Option<(usize, f64)> {
    let v = match cut.fast()?.pics { crate::trim_fast::Pics::Only(i) => i, _ => 0 };
    let mut t = 0.5f64.min(cut.keep.iter().map(|k| k.1 - k.0).sum::<f64>() / 2.0);
    for &(a, b) in &cut.keep {
        if t < b - a { return Some((v, a + t)); }
        t -= b - a;
    }
    None
}

/// The file a Save wrote over, under a second name in .thumbs until the new one is on the drive. Costs nothing: it's the same bytes.
struct Before { clip: PathBuf, old: PathBuf, note: PathBuf }
impl Before {
    fn keep(clip: &Path, new: &Path, thumbs: &Path) -> Option<Before> {
        echo_core::recorder::mp4cut::read(new).ok()?; // (`mend` has to be able to tell whether it's whole)
        let name = clip.file_name()?.to_string_lossy().into_owned();
        let b = Before { clip: clip.into(), old: thumbs.join(format!("{name}.before")), note: thumbs.join(format!("{name}.before.json")) };
        if b.old.exists() { return None; } // one from a crash still waits to be looked at
        std::fs::write(&b.note, serde_json::json!({ "clip": clip }).to_string()).ok()?;
        // (a drive without second names: as before)
        if std::fs::hard_link(clip, &b.old).is_err() { b.gone(); return None; }
        Some(b)
    }
    fn gone(&self) {
        let _ = std::fs::remove_file(&self.old);
        let _ = std::fs::remove_file(&self.note);
    }
    /// the new file is written out to the drive, then the old one goes. Not possible now = the next start looks at it (`mend`)
    fn settle(self) {
        for _ in 0..20 {
            if std::fs::File::options().write(true).open(&self.clip).and_then(|f| f.sync_all()).is_ok() { return self.gone(); }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
}
/// At the start: a Save that the PC didn't survive. The new file is whole = the old one goes; else the old one takes its place again.
pub fn mend(thumbs: &Path) {
    for note in std::fs::read_dir(thumbs).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.to_string_lossy().ends_with(".before.json")) {
        let old = note.with_extension("");
        let clip = std::fs::read_to_string(&note).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v["clip"].as_str().map(PathBuf::from));
        let (Some(clip), true) = (clip, old.is_file()) else {
            if !old.exists() { let _ = std::fs::remove_file(&note); }
            continue;
        };
        if echo_core::recorder::mp4cut::intact(&clip).is_err() {
            crate::lib_net::log_line(&format!("trim: {} wasn't whole after a crash, the clip from before is back", clip.display()));
            if std::fs::rename(&old, &clip).is_err() { continue; }
        }
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::remove_file(&note);
    }
}

/// Export > Replace the original, in the editor: the question before it
pub fn ask_over(a: &AppWindow, clip: &Path, silent: bool, go: impl FnOnce(&AppWindow) + 'static) {
    let name = clip.file_stem().unwrap_or_default().to_string_lossy();
    let mut say = format!("The edited video is saved as \"{name}\". The old one goes to the {}.", crate::lib_set::bin());
    if silent {
        say += "\n\nEvery lane with sound is muted or deleted, so this video will be silent.";
    }
    confirm_box(a, "Replace original?", &say, "Replace", go);
}

/// ... and after the export: `made` takes the place of `clip`, once no upload holds it. When it can't, it stays a clip of its own with
/// `project`, its edit, like any other export.
pub fn take_place(a: &AppWindow, p: &Rc<RefCell<Player>>, made: PathBuf, clip: PathBuf, thumbs: PathBuf, project: String) {
    let Some(ff) = crate::sheets::ffmpeg() else { return };
    PL.with(|x| *x.borrow_mut() = Some(p.clone()));
    if let Some(l) = crate::LIB.with(|l| l.borrow().clone()) {
        if let Some(i) = l.index_of_path(&clip) {
            crate::home_inbox::keep_seen(&l, i); // like Replace in the player
        }
    }
    // the wait can end with Echo: then the export is a clip of its own whose edit opens
    if let Err(x) = std::fs::write(crate::editor::project_path(&thumbs, &made), &project) {
        crate::lib_net::log_line(&format!("editor: couldn't save the project: {x}"));
    }
    let held = echo_core::recorder::hold_clip(&clip); // "Free up space after uploading" would take the new file for the old one
    let place = Place::of(&clip);
    crate::cloud::when_free(a, vec![place.rel()], "Replacing once the upload is done…", move |a| {
        // renamed or moved while it waited: the edit takes the place it has now. Deleted: swap_in puts it where the clip was
        let clip = place.now().unwrap_or(clip);
        let held = (held, echo_core::recorder::hold_clip(&clip), place.hold());
        if crate::edui::with_ed(|e| e.clip == clip).unwrap_or(false) {
            // opened again meanwhile: the new edit is made for the old video
            toast(a, format!("Couldn't replace the original. The edit is a clip of its own: \"{}\"", made.file_stem().unwrap_or_default().to_string_lossy()));
            return crate::cloud::sync_ui(a);
        }
        let own = thumbs.join(format!("{}.jpg", made.file_stem().unwrap_or_default().to_string_lossy()));
        let (kept, dir, was) = (made.clone(), thumbs.clone(), clip.clone());
        swap_in(a, ff, made, clip, thumbs, Old::Bin, Kept::Nothing, vec![], None, move |a, res| match res {
            Ok(()) => {
                drop(held);
                let _ = std::fs::remove_file(crate::editor::project_path(&dir, &kept));
                forget_edits(&dir, &was);
                let _ = std::fs::remove_file(crate::editor::project_path(&dir, &was)); // it was an edit itself: that one is an older cut now
                for x in ["jpg", "dur"] {
                    let _ = std::fs::remove_file(own.with_extension(x)); // the picture and length made for its first name
                }
                toast(a, format!("Replaced. The old video is in the {}", crate::lib_set::bin()));
            }
            Err(e) => {
                let (there, name) = (was.exists(), kept.file_stem().unwrap_or_default().to_string_lossy().to_string());
                crate::lib_net::log_line(&format!("editor: not replaced, the original {}: {e}", if there { "stays" } else { "is in the bin" }));
                if !kept.exists() {
                    toast(a, "Couldn't replace the original, because the edited video was moved or deleted meanwhile");
                } else {
                    toast(a, if there { format!("Couldn't replace the original. The edit is a clip of its own: \"{name}\"") } else { format!("The old video is in the {}. The edit is a clip of its own: \"{name}\"", crate::lib_set::bin()) });
                }
                crate::cloud::sync_ui(a);
            }
        });
    });
}

/// the clip has an Echo Cloud share link (.thumbs/links.json, key "Echo/…"): send the new still to its share
/// page (Discord / browser preview). POST /share again with the same object + what the page showed, keeping the
/// link's remaining lifetime. Returns "" or " (+ share page)" / a short note for the toast. Worker thread.
fn cloud_share_thumb(ff: &Path, input: &Path, thumbs: &Path, rel: &str, pos: f64) -> String {
    use base64::Engine;
    if rel.is_empty() {
        return String::new();
    }
    let lp = thumbs.join("links.json");
    let Some(links) = std::fs::read_to_string(&lp).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) else { return String::new() };
    let Some(k) = links.as_object().and_then(|m| m.keys().find(|k| k.replace('\\', "/").eq_ignore_ascii_case(rel)).cloned()) else { return String::new() };
    let e = links[&k].clone();
    let key = e["key"].as_str().unwrap_or("").to_string();
    if key.is_empty() {
        return String::new(); // another cloud's link: no share page of ours to update
    }
    let token = crate::cloud::token();
    if token.is_empty() {
        return String::new();
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let exp = e["expires"].as_u64().unwrap_or(0);
    if exp != 0 && exp <= now {
        return String::new(); // the link is gone anyway
    }
    let days = if exp == 0 { 0 } else { (exp - now).div_ceil(86400).max(1) };
    let tmp = std::env::temp_dir().join(format!("echo_thumb_{}.jpg", std::process::id()));
    let mut b64 = None;
    for (vf, q) in [("scale='min(1280,iw)':-2", "5"), ("scale='min(640,iw)':-2", "6")] {
        if run_ff(ff, &["-ss", &format!("{pos:.3}")], input, &["-frames:v", "1", "-vf", vf, "-q:v", q], &tmp).is_ok() {
            if let Ok(b) = std::fs::read(&tmp) {
                let s = base64::engine::general_purpose::STANDARD.encode(&b);
                if s.len() < 400_000 {
                    b64 = Some(s);
                    break;
                }
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    let Some(b64) = b64 else { return " (share page not updated)".into() };
    let mut req = if e["meta"].is_object() { e["meta"].clone() } else { serde_json::json!({}) };
    req["path"] = serde_json::json!(key);
    req["days"] = serde_json::json!(days);
    req["thumb"] = serde_json::json!(b64);
    match crate::lib_net::ec_call("POST", "/share", &token, Some(req)) {
        Ok(j) => {
            // only this link's days: the list may have changed while the picture was made and sent
            if let (Some(x), Some(r)) = (j["expires"].as_u64(), crate::rec_core::rec()) {
                r.link_expires(&k, &key, x);
            }
            crate::lib_net::log_line(&format!("cloud: share page thumbnail updated for {rel}"));
            " (+ share page)".into()
        }
        Err(err) => {
            crate::lib_net::log_line(&format!("cloud: share page thumbnail for {rel} failed: {err}"));
            " (share page not updated)".into()
        }
    }
}

/// the side panel's Tags box suggests existing tags (Echo's datalist) and adds the typed tag
/// when it loses focus (Echo's onblur). Slint runs `changed has-focus` a moment later, when the player may already
/// show the next clip: the blur only adds when it's still the clip the text was typed for.
pub fn wire_tags(a: &AppWindow, p: Rc<RefCell<Player>>) {
    let typed_for: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
    let pl = a.global::<Play>();
    {
        let (w, p, tf) = (a.as_weak(), p.clone(), typed_for.clone());
        pl.on_tag_typed(move |t| {
            let Some(a) = w.upgrade() else { return };
            let clip = p.borrow().clip;
            tf.set(clip);
            let q = t.trim().trim_start_matches('#').trim().to_lowercase();
            let mut hints: Vec<String> = vec![];
            if let (false, Some(idx), Some(lib)) = (q.is_empty(), clip, crate::LIB.with(|l| l.borrow().clone())) {
                let mine = lib.meta_of(&lib.clip(idx).name).tags;
                let all: std::collections::BTreeSet<String> = lib.meta.borrow().values().flat_map(|m| m.tags.iter().cloned()).collect();
                // starts-with first, then the rest that contain it
                let (mut a1, mut a2): (Vec<String>, Vec<String>) = all
                    .into_iter()
                    .filter(|x| !mine.contains(x) && x.to_lowercase().contains(&q) && x.to_lowercase() != q)
                    .partition(|x| x.to_lowercase().starts_with(&q));
                a1.append(&mut a2);
                hints = a1.into_iter().take(6).collect();
            }
            let m: Vec<slint::SharedString> = hints.iter().map(|s| s.as_str().into()).collect();
            a.global::<Play>().set_tag_hints(slint::ModelRc::new(slint::VecModel::from(m)));
        });
    }
    {
        let (w, tf) = (a.as_weak(), typed_for);
        pl.on_tag_blur(move |t| {
            let Some(a) = w.upgrade() else { return };
            let same = tf.take().is_some_and(|c| p.borrow().clip == Some(c));
            if same && !t.trim().is_empty() {
                a.global::<Play>().invoke_add_tag(t);
            }
        });
    }
}

/// The play line every frame while a clip plays (pl_clock.rs). Runs for the app's life, not in the tray.
pub fn start_clock(app: &AppWindow, player: Rc<RefCell<Player>>, ds: Rc<crate::pl_seek::DragSeek>) {
    let t = slint::Timer::default();
    let w = app.as_weak();
    t.start(slint::TimerMode::Repeated, crate::pl_clock::EVERY, move || {
        let Some(a) = w.upgrade() else { return };
        if !a.window().is_visible() || a.window().is_minimized() || ds.busy() {
            return;
        }
        let Ok(p) = player.try_borrow() else { return };
        if let Some(m) = p.mpv.as_ref().filter(|_| p.open) {
            if let Some(f) = crate::pl_clock::playing_line(m) {
                let pl = a.global::<Play>();
                pl.set_snap(true);
                pl.set_progress(f);
                // the whole window is drawn again for each step of the line, so it only steps when that can be seen
                if crate::pl_clock::seen(pl.get_line(), f, (a.get_video_w() - 36.0) * a.window().scale_factor()) {
                    pl.set_line(f);
                }
                // keys on clips follow the line
                if let Some(t) = m.val_f64("time-pos") { crate::pl_keys::tick(m, t, false); }
            }
        }
    });
    crate::idle::keep(t);
}

/// the editor's Clip panel: does the open clip have keys, and what the edit says about them (ed_keys.rs)
pub fn keys_panel(a: &AppWindow, e: &crate::editor::Editor) {
    let g = a.global::<crate::EdKeys>();
    let l = e.keys_layer();
    g.set_has(l.is_some());
    if let Some(l) = l {
        g.set_on(l.on);
        g.set_side(if l.at.is_some() { "".into() } else { l.side.to_string().into() });
        g.set_size(l.size as f32);
    }
}

/// what belongs to 9:16 in the editor's side panel (ed_vertical.rs): the webcam on top, a piece's own place
pub fn vertical_panel(a: &AppWindow, e: &crate::editor::Editor) {
    let g = a.global::<crate::EdVert>();
    g.set_cam_can(e.w > e.h);
    g.set_cam(e.cam().is_some());
    let own = e.own_choice();
    g.set_own_can(own.is_some());
    g.set_own(own == Some(true));
}

// ---------- Quick montage: from the library's selection into the open editor. The way in is the one of "Edit together"
// (lib_cards.rs); ed_montage.rs picks the seconds and makes the pieces. ----------

/// the picked clips, oldest first, each with a few seconds
pub fn montage_start(a: &AppWindow, lib: &crate::library::LibModel) {
    let ids: Vec<usize> = lib.picked.borrow().iter().cloned().collect();
    let mut clips = crate::ed_library::together_order(ids.iter().map(|i| lib.clip(*i)).collect());
    clips.retain(|c| !c.sound);
    let Some(first) = clips.first().filter(|_| clips.len() > 1).and_then(|c| lib.index_of_path(&c.path)) else {
        crate::toast(a, "Select at least two clips on this PC for a montage");
        return;
    };
    crate::ed_library::forget();
    crate::ed_montage::queue(clips.iter().map(|c| (c.path.clone(), crate::pl_zoom::marks(&c.path, &c.thumbs).into_iter().map(|m| (m.t as f64, m.k.to_string())).collect())).collect());
    a.invoke_pick_clear();
    if let Some(open) = crate::OPEN_EDITOR.with(|o| o.borrow().clone()) {
        open(first);
    }
}

/// the editor finished opening
pub fn montage_after_open(a: &AppWindow) {
    let Some(want) = crate::ed_montage::take() else { return };
    let Some(ff) = crate::sheets::ffmpeg() else {
        crate::toast(a, "Adding files needs ffmpeg (Echo's copy wasn't found)");
        return;
    };
    // opened on another clip after all (the video "Edit the project?" led to): nothing goes in there
    if crate::edui::with_ed(|e| want.first().is_some_and(|w| w.0 == e.clip)) != Some(true) { return; }
    let (w, clip, asked) = (a.as_weak(), want[0].0.clone(), want.len());
    std::thread::spawn(move || {
        let pieces = crate::ed_montage::read(&ff, want);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(a) = w.upgrade() else { return };
            if crate::edui::with_ed(|e| e.clip == clip && { crate::ed_montage::fill(e, &pieces); true }) != Some(true) { return; }
            crate::edui::elog(format!("editor: montage of {} clips ({asked} asked)", pieces.len()));
            // the edit from its start, all of it in view
            crate::edui::with_ed(|e| {
                (e.scroll, e.pps) = (0.0, ((e.tl_w - 60.0) / e.total().max(1.0)).clamp(5.0, 400.0));
                with_mpv(|m| e.seek_out(m, true));
            });
            crate::edui::repush(&a);
            if pieces.len() < asked { crate::toast(&a, "Some of the clips couldn't be read"); }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Save over the clip, and the PC goes off before the new file is on the drive: the old clip comes back. Whole = the new one stays.
    #[test]
    fn a_save_the_pc_did_not_survive_brings_the_old_clip_back() {
        let dir = std::env::temp_dir().join(format!("echo-before-{}", std::process::id()));
        let thumbs = dir.join(".thumbs");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&thumbs).unwrap();
        let (old, new) = (dir.join("old.mp4"), dir.join("new.mp4"));
        for (p, secs) in [(&old, "4"), (&new, "2")] {
            let o = std::process::Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30", "-t", secs, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-bf", "0"]).arg(p).status();
            if !o.is_ok_and(|s| s.success()) { eprintln!("no ffmpeg with libx264 here - skipped"); return; }
        }
        let (was, is) = (std::fs::read(&old).unwrap(), std::fs::read(&new).unwrap());
        let clip = dir.join("My clip.mp4");
        let left = || std::fs::read_dir(&thumbs).unwrap().count();
        let over = |new: &[u8]| {
            std::fs::write(&clip, &was).unwrap();
            let made = dir.join("made.mp4");
            std::fs::write(&made, &is).unwrap();
            let b = Before::keep(&clip, &made, &thumbs).expect("the old one is kept");
            std::fs::write(&made, new).unwrap();
            std::fs::rename(&made, &clip).unwrap();
            b
        };
        // the normal case: on the drive, the old one goes
        over(&is).settle();
        assert_eq!((std::fs::read(&clip).unwrap() == is, left()), (true, 0));
        // the PC went off: whole anyway
        std::mem::forget(over(&is));
        mend(&thumbs);
        assert_eq!((std::fs::read(&clip).unwrap() == is, left()), (true, 0));
        // ... with its end never written, and with nothing in it at all
        let mut half = is.clone();
        let n = half.len();
        half[n * 3 / 4..].fill(0);
        let none = vec![0; n];
        for broken in [&half[..], &none, &is[..n / 2], &[]] {
            std::mem::forget(over(broken));
            mend(&thumbs);
            assert_eq!((std::fs::read(&clip).unwrap() == was, left()), (true, 0), "{} bytes", broken.len());
        }
        // one that still waits isn't written over
        let b = over(&is);
        assert!(Before::keep(&clip, &new, &thumbs).is_none());
        b.gone();
        assert_eq!(left(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// a start between keyframes re-encodes; on (or just after) a keyframe, or unknown, it stays a fast copy
    #[test]
    fn a_start_between_keyframes_is_not_copied() {
        assert!(copy_starts_early(5.3, Some(4.016)));
        assert!(copy_starts_early(4.1, Some(4.016)), "five pictures too many at 60 a second");
        assert!(!copy_starts_early(4.03, Some(4.016)));
        assert!(!copy_starts_early(5.3, None));
    }

    /// a 12 s clip (picture + tone), cut down to 3-5 s and 8-10 s: 4 s left, and the bar's ticks climb towards 1
    #[test]
    fn a_trim_with_a_cut_seeks_to_its_first_part_and_reports_progress() {
        let ff = Path::new("ffmpeg");
        let dir = std::env::temp_dir().join(format!("echo-trim-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let src = dir.join("in.mp4");
        let made = std::process::Command::new(ff)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=30:duration=12", "-f", "lavfi", "-i", "sine=duration=12", "-c:v", "libx264", "-g", "60", "-c:a", "aac", "-shortest"])
            .arg(&src)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("no ffmpeg with libx264 here - skipped");
            return;
        }
        let out = dir.join("out.mp4");
        let ticks = std::cell::RefCell::new(vec![]);
        let keep = [(3.0, 5.0), (8.0, 10.0)];
        encode_trim(ff, &src, 3.0, 10.0, &keep, true, 12.0, &out, &|f| ticks.borrow_mut().push(f)).unwrap();
        let d = crate::pl_media::duration(ff, &out).unwrap();
        assert!((d - 4.0).abs() < 0.2, "length {d}");
        let t = ticks.borrow();
        assert!(t.iter().any(|&f| f > 0.9) && t.iter().all(|&f| f <= 1.05), "ticks {t:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_cut_graph_cuts_the_picture_and_every_sound_track() {
        use crate::pl_cuts::cut_graph;
        let g = cut_graph(&[(3.0, 5.0), (8.0, 10.0)], 2);
        assert!(g.starts_with("[0:v:0]split=2[v0][v1];[0:a:0]asplit=2[a0_0][a0_1];[0:a:1]asplit=2[a1_0][a1_1];"));
        assert!(g.contains("[v1]trim=start=8.000:end=10.000,setpts=PTS-STARTPTS[tv1];"));
        assert!(g.contains("[a1_0]atrim=start=3.000:end=5.000,asetpts=PTS-STARTPTS[ta1_0];"));
        assert!(g.ends_with("[tv0][ta0_0][ta1_0][tv1][ta0_1][ta1_1]concat=n=2:v=1:a=2[vc][oa0][oa1];[vc]null[v]"));
        assert!(cut_graph(&[(0.0, 1.0)], 0).ends_with("[tv0]concat=n=1:v=1:a=0[vc];[vc]null[v]"), "a clip without sound");
    }

    #[test]
    fn the_ffmpeg_version_decides_the_seek_before_cuts() {
        assert_eq!(ff_version("ffmpeg version 8.0.1-3ubuntu2 Copyright (c) 2000-2025"), (8, 0), "CI's: no seek");
        assert_eq!(ff_version("ffmpeg version 8.1.3 Copyright (c) 2000-2026"), (8, 1));
        assert_eq!(ff_version("ffmpeg version 9.0.2-essentials_build-www.gyan.dev"), (9, 0));
        assert_eq!(ff_version("ffmpeg version n7.1 Copyright"), (7, 1));
        assert_eq!(ff_version("ffmpeg version 6.1.1-3ubuntu5"), (6, 1));
        assert_eq!(ff_version("ffmpeg version N-112345-gabc Copyright"), (99, 0));
        assert_eq!(ff_version(""), (0, 0));
        assert!(ff_version("ffmpeg version 8.0.1") < (8, 1) && ff_version("ffmpeg version 9.0.2") >= (8, 1));
    }

    /// A .mkv can't be joined: it goes through the encoder chain and keeps its length. A start 0.2 s after a keyframe too, which was copied
    /// from the keyframe on before, six pictures too early.
    #[test]
    fn a_trim_of_an_mkv_starts_with_the_picture_that_was_asked_for() {
        let ff = Path::new("ffmpeg");
        let dir = std::env::temp_dir().join(format!("echo-trim-test2-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let (src, out) = (dir.join("in.mkv"), dir.join("out.mkv"));
        let run = |args: &[&str]| std::process::Command::new(ff).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).output().ok();
        // every picture is one grey, brighter each time: 4 steps a picture
        let grey = "color=black:size=320x180:rate=30:duration=8,format=gray,geq=lum='mod(N*4,240)',format=yuv420p";
        let made = run(&["-f", "lavfi", "-i", grey, "-f", "lavfi", "-i", "sine=duration=8", "-c:v", "libx264", "-g", "60", "-c:a", "aac", "-shortest", &src.to_string_lossy()]);
        if !made.is_some_and(|o| o.status.success()) {
            eprintln!("no ffmpeg with libx264 here - skipped");
            return;
        }
        let first = |f: &Path, at: &str| run(&["-ss", at, "-i", &f.to_string_lossy(), "-map", "0:v:0", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "gray", "-"]).and_then(|o| o.stdout.get(9000).copied()).unwrap();
        for (s0, at) in [(2.2, "2.2"), (3.0, "3.0")] {
            encode_trim(ff, &src, s0, 7.0, &[(s0, 7.0)], false, 8.0, &out, &|_| {}).unwrap();
            let d = crate::pl_media::duration(ff, &out).unwrap();
            assert!((d - (7.0 - s0)).abs() < 0.2, "length {d}");
            assert!(first(&out, "0").abs_diff(first(&src, at)) < 3, "{s0}: {} for {}", first(&out, "0"), first(&src, at));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Keyframes every 2 s, the start at 5.3 s: the clip begins with the picture that was asked for and is as long as asked, and
    /// it's a copy. (First it was 4.7 s long, then re-encoded, which took minutes for a long clip.)
    #[test]
    fn a_trim_between_keyframes_starts_where_it_was_asked_and_is_copied_from_the_next_one() {
        let ff = Path::new("ffmpeg");
        let dir = std::env::temp_dir().join(format!("echo-trim-test3-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let src = dir.join("in.mp4");
        let run = |args: &[&str]| std::process::Command::new(ff).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).output();
        let made = run(&["-f", "lavfi", "-i", "testsrc=size=320x180:rate=30:duration=10", "-f", "lavfi", "-i", "sine=duration=10", "-c:v", "libx264", "-g", "60", "-c:a", "aac", "-shortest", &src.to_string_lossy()]);
        if !made.is_ok_and(|o| o.status.success()) {
            eprintln!("no ffmpeg with libx264 here - skipped");
            return;
        }
        let k = key_before(ff, &src, 5.3).expect("keyframe");
        assert!((k - 4.0).abs() < 0.1, "keyframe {k}");
        // the first picture, as numbers
        let first = |f: &Path, at: &str| run(&["-ss", at, "-i", &f.to_string_lossy(), "-map", "0:v:0", "-frames:v", "1", "-f", "framemd5", "-"])
            .map(|o| String::from_utf8_lossy(&o.stdout).lines().last().and_then(|l| l.rsplit(',').next()).unwrap_or("").trim().to_string()).unwrap();
        let trim = |src: &Path, name: &str, s0: f64, s1: f64, len: f64| {
            let out = dir.join(name);
            encode_trim(ff, src, s0, s1, &[(s0, s1)], false, len, &out, &|_| {}).unwrap();
            let d = crate::pl_media::duration(ff, &out).unwrap();
            assert!((d - (s1 - s0)).abs() < 0.2, "{name}: length {d}");
            out
        };
        let out = trim(&src, "out.mp4", 5.3, 8.0, 10.0);
        // from the next keyframe on (6.0) the very same pictures: a re-encoded one is never the same to the bit
        assert!(first(&out, "0.7").len() == 32 && first(&out, "0.7") == first(&src, "6.0"));
        // nothing of what was cut off is left in the file (two pictures' time: some are drawn from later ones here)
        assert!(echo_core::recorder::hidden_start(&out) < 0.07);
        // the preview goes round without standing still: 3 rounds, never the same picture for a quarter second. Also with a file that hides
        // its first pictures, as other programs' trims do
        let hides = dir.join("hides.mp4");
        assert!(run(&["-ss", "5.3", "-i", &src.to_string_lossy(), "-t", "2.7", "-c", "copy", &hides.to_string_lossy()]).unwrap().status.success());
        let hidden = echo_core::recorder::hidden_start(&hides);
        assert!((hidden - 1.3).abs() < 0.1, "{hidden}");
        for clip in [&out, &hides] {
            let mut c = crate::hover_vid::decoder(ff, clip, (64, 36), 30, 0.0);
            let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
            let mut pipe = child.stdout.take().unwrap();
            let (mut last, mut same, mut most) = (vec![], 0, 0);
            for _ in 0..(3.0 * 2.7 * 30.0) as usize {
                let mut b = vec![0u8; 64 * 36 * 3];
                std::io::Read::read_exact(&mut pipe, &mut b).unwrap();
                same = if b == last { same + 1 } else { 0 };
                (most, last) = (most.max(same), b);
            }
            let _ = child.kill();
            let _ = child.wait();
            assert!(most < 8, "stood still for {most} pictures");
        }
        // trimmed once more, from the part that isn't on a keyframe either
        trim(&out, "again.mp4", 0.2, 2.5, 2.7);
        // a file without such a list still starts at the right place
        trim(&src, "out.mkv", 5.3, 8.0, 10.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_gpu_encoder_comes_first_only_on_a_weak_cpu() {
        assert!(vaapi_first(4) && vaapi_first(8));
        assert!(!vaapi_first(12) && !vaapi_first(16));
    }
}

/// "Post a clip": the list of games over its Game box (ui/gamepick.slint). Which games: community/gamelist.rs
pub mod gamepick {
    use crate::community::feed::Game;
    use crate::community::gamelist::{rows, step};
    use crate::community::pics;
    use crate::community::state::{find_path, with};
    use crate::community::suggest::words;
    use crate::{AppWindow, GameRow, Gp};
    use slint::{ComponentHandle, Image, Model, ModelRc, Timer, VecModel};
    use std::cell::RefCell;
    use std::time::Duration;

    #[derive(Default)]
    struct Now {
        /// the game the box had when it was entered
        was: String,
        typed: String,
        /// my games, the newest clip's first
        mine: Vec<String>,
    }
    thread_local! {
        static NOW: RefCell<Now> = RefCell::default();
        static WAIT: Timer = Timer::default();
    }

    pub fn wire(a: &AppWindow) {
        let g = a.global::<Gp>();
        let w = a.as_weak();
        g.on_enter(move |name| {
            let Some(a) = w.upgrade() else { return };
            NOW.with(|n| *n.borrow_mut() = Now { was: name.into(), typed: String::new(), mine: mine() });
            show(&a, false);
        });
        g.on_away(|| !crate::WIN_FOCUSED.with(|f| f.get()));
        let w = a.as_weak();
        g.on_typed(move |t| {
            let Some(a) = w.upgrade() else { return };
            NOW.with(|n| n.borrow_mut().typed = t.to_string());
            show(&a, false);
            ask(&a, &t);
        });
        let w = a.as_weak();
        g.on_step(move |down| {
            let Some(a) = w.upgrade() else { return };
            let g = a.global::<Gp>();
            g.set_on(step(g.get_rows().row_count(), g.get_on(), down));
        });
    }

    fn mine() -> Vec<String> {
        let Some(l) = crate::LIB.with(|l| l.borrow().clone()) else { return vec![] };
        let mut v: Vec<_> = (0..l.len()).map(|i| l.clip(i)).filter(|c| !c.gone.get() && !c.game.is_empty()).map(|c| (std::cmp::Reverse(c.mtime), c.game.clone())).collect();
        v.sort_by_key(|x| x.0);
        let mut seen = std::collections::HashSet::new();
        v.into_iter().map(|x| x.1).filter(|g| seen.insert(g.clone())).collect()
    }

    /// the Community page's games that are here already: its front page's, and what the search found for these words
    fn there(typed: &str) -> Vec<Game> {
        with(|s| {
            let found = words(typed).and_then(|q| s.found(&q).map(|l| l.games.clone())).unwrap_or_default();
            found.into_iter().chain(s.front.iter().flat_map(|f| f.games.iter().cloned())).collect()
        })
    }

    /// asks the page's search too, once the typing stops
    fn ask(a: &AppWindow, typed: &str) {
        let Some(q) = words(typed).filter(|q| with(|s| s.found(q).is_none())) else { return WAIT.with(|t| t.stop()) };
        let w = a.as_weak();
        WAIT.with(|t| {
            t.start(slint::TimerMode::SingleShot, Duration::from_millis(250), move || {
                let Some(a) = w.upgrade() else { return };
                let q = q.clone();
                crate::lib_net::call_ui(&a, "GET", &find_path(&q), String::new(), None, move |a, r| {
                    let Ok(v) = r else { return };
                    with(|s| s.finds(&q, v));
                    if NOW.with(|n| words(&n.borrow().typed).as_deref() == Some(q.as_str())) {
                        show(a, true);
                    }
                });
            })
        });
    }

    fn show(a: &AppWindow, keep: bool) {
        let list = NOW.with(|n| {
            let n = n.borrow();
            rows(&n.typed, &n.was, &n.mine, &there(&n.typed))
        });
        let g = a.global::<Gp>();
        // the search's answer can come after an arrow key: the picked game stays picked
        let on = usize::try_from(g.get_on()).ok().filter(|_| keep).and_then(|i| g.get_rows().row_data(i)).and_then(|r| list.iter().position(|p| echo_core::recorder::same_game(&p.name, &r.name)));
        g.set_on(on.map_or(-1, |i| i as i32));
        g.set_rows(ModelRc::new(VecModel::from(
            list.into_iter()
                .map(|p| {
                    let own = Some(&p.mine).filter(|m| !m.is_empty()).and_then(|m| crate::library::LibModel::game_icon_path(m)).and_then(|f| Image::load_from_path(&f).ok());
                    let pic = if own.is_none() && !p.icon.is_empty() { pics::at(&p.icon, 64, 0.0) } else { -1 };
                    let n = if p.n > 0 { crate::pagelook::counted(p.n, "{} clip", "{} clips") } else { String::new() };
                    GameRow { name: p.name.into(), n: n.into(), has: own.is_some(), icon: own.unwrap_or_default(), pic }
                })
                .collect::<Vec<_>>(),
        )));
    }
}
