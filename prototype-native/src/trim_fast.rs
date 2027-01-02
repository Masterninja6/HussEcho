//! Trim and save in one go (1 Jan 2027). Before it, each of a clip's pictures (monitors, camera) was taken out of the clip, trimmed by
//! itself with up to eight ffmpeg / ffprobe runs, and put back: the whole clip was read and written four times.
//!
//! Here the clip's index is read once (`mp4cut`), and what stays is copied once, straight from the clip into the new file. Only three things
//! still need ffmpeg, and all of them run side by side and can be ready before Save is pressed (`warm`):
//! - the pictures between the chosen start and the next keyframe (`head`), at most two seconds of each track,
//! - the sound after a cut out of the middle, where whole packets would leave a gap,
//! - a sound somebody made louder, quieter or silent.
//!
//! Nothing gets worse: with cuts the whole video used to be made again, now it's copied there too. What this can't do for sure (AV1 between
//! two keyframes, pictures drawn from later ones with a cut, a turned phone video, anything `mp4cut` doesn't know) is an Err, and the caller
//! does it the old way. Each join is drawn by ffmpeg and compared with the clip before it counts, and the new file is read again.

use echo_core::recorder::mp4cut::{self, Bytes, Movie, Out, Plan, Sample, Track};
use echo_core::recorder::stopcopy;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

/// which of the clip's pictures stay
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pics {
    /// all, but your camera only where it was on
    All,
    /// the first ones: your camera behind them goes
    First(usize),
    /// this monitor alone
    Only(usize),
}

pub struct Want<'a> {
    /// the parts that stay, in the player's seconds
    pub keep: &'a [(f64, f64)],
    /// nothing is cut off anywhere
    pub whole: bool,
    pub pics: Pics,
    pub mix: Option<&'a crate::pl_tracks::Mix>,
}

/// a part of the new file: [from, to) of the clip (as the file counts them) comes at `base`
#[derive(Clone, Copy, Debug)]
struct Part {
    from: f64,
    to: f64,
    base: f64,
}

/// the parts and, for each picture track that stays: (track, what of it goes into each part)
type Parts = (Vec<Part>, Vec<(usize, Vec<Option<Plan>>)>);

fn video(m: &Movie, pics: Pics, keep: &[(f64, f64)]) -> Result<Vec<usize>, String> {
    let all: Vec<usize> = (0..m.tracks.len()).filter(|&i| m.tracks[i].video).collect();
    let v = match pics {
        // (the camera's pictures are the last ones, so the others keep their numbers; it and its cut-out go together)
        Pics::All => all.into_iter().filter(|&i| {
            let t = &m.tracks[i];
            let (from, to) = (t.start().unwrap_or(0.0), t.end().unwrap_or(0.0));
            !crate::pl_cam::is_cam(&t.name) || keep.iter().any(|&(a, b)| from < b - 0.1 && to > a + 0.1)
        }).collect(),
        Pics::First(n) => all.into_iter().take(n).collect(),
        Pics::Only(i) => all.get(i).map(|i| vec![*i]).unwrap_or_default(),
    };
    if v.is_empty() { Err("no picture".into()) } else { Ok(v) }
}

fn parts(m: &Movie, pics: Pics, keep: &[(f64, f64)]) -> Result<Parts, String> {
    let zero = m.zero();
    let keep: Vec<(f64, f64)> = keep.iter().map(|k| (k.0 + zero, k.1 + zero)).collect();
    let tracks = video(m, pics, &keep)?;
    let main = &m.tracks[tracks[0]];
    let mut out: Vec<Part> = vec![];
    let mut plans: Vec<(usize, Vec<Option<Plan>>)> = tracks.iter().map(|t| (*t, vec![])).collect();
    for &(from, to) in &keep {
        let mut first = mp4cut::plan(main, from, to, None)?;
        // a picture that stood still for a while: what it showed at the start belongs to the part
        if !out.is_empty() || first.at > from + 0.1 {
            first = mp4cut::plan(main, from, to, Some(from))?;
        }
        // the file starts with a picture; the parts behind it follow to the millisecond
        let from = if out.is_empty() { first.at.max(from - 0.001) } else { from };
        out.push(Part { from, to, base: out.last().map_or(0.0, |p| p.base + p.to - p.from) });
        plans[0].1.push(Some(first));
        for (t, v) in &mut plans[1..] {
            let t = &m.tracks[*t];
            v.push(match mp4cut::plan(t, from, to, Some(from)) {
                Ok(p) => Some(p),
                // a camera that came later or was off before the end
                Err(_) if t.start().is_some_and(|s| s >= to) || t.end().is_some_and(|e| e <= from) => None,
                Err(e) => return Err(e.into()),
            });
        }
    }
    if let Some((t, _)) = plans.iter().find(|p| p.1.iter().all(Option::is_none)) {
        return Err(format!("no picture of {} in this part", m.tracks[*t].name));
    }
    if keep.len() > 1 && tracks.iter().any(|&t| m.tracks[t].reorders()) {
        return Err("pictures drawn from later ones".into());
    }
    Ok((out, plans))
}

// ---- the pictures before the first keyframe ----

/// them made anew, for a header that fits both them and the clip's own
struct Head {
    stsd: Vec<u8>,
    bytes: Vec<u8>,
    made: Vec<Sample>,
}
#[derive(Clone, PartialEq)]
struct Key {
    src: PathBuf,
    size: u64,
    day: Option<std::time::SystemTime>,
    what: String,
}
impl Key {
    fn of(src: &Path, what: String) -> Key {
        let m = std::fs::metadata(src).ok();
        Key { src: src.into(), size: m.as_ref().map_or(0, |m| m.len()), day: m.and_then(|m| m.modified().ok()), what }
    }
}

type Slot<T> = Arc<Mutex<Option<Result<Arc<T>, String>>>>;
/// What was made already, or is being made right now: who asks for it meanwhile waits for that one
struct Made<T>(Mutex<Vec<(Key, Slot<T>)>>, usize);
impl<T> Made<T> {
    fn get(&self, key: Key, make: impl FnOnce() -> Result<T, String>) -> Result<Arc<T>, String> {
        let slot = {
            let mut v = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let at = v.iter().position(|x| x.0 == key);
            let one = at.map(|i| v.remove(i)).unwrap_or_else(|| (key, Slot::default()));
            let slot = one.1.clone();
            v.push(one);
            let more = v.len().saturating_sub(self.1);
            v.drain(..more);
            slot
        };
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Ok(x)) = s.as_ref() {
            return Ok(x.clone());
        }
        // (one that failed is tried again: the drive may have been busy, or it was stopped)
        let r = make().map(Arc::new);
        *s = Some(r.clone());
        r
    }
}
static HEADS: Made<Head> = Made(Mutex::new(vec![]), 10);
static SOUNDS: Made<Vec<u8>> = Made(Mutex::new(vec![]), 2);
/// the player closed the clip: nothing of it is needed any more
pub fn forget() {
    HEADS.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    SOUNDS.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// files for a moment, on the system's drive (the clips are often on a slow one)
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Scratch, String> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("echo-trim-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(Scratch(d))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// what ffmpeg wrote to its output
fn ffmpeg(ff: &Path, args: &[&str]) -> Result<String, String> {
    if stopcopy::now() {
        return Err(stopcopy::SAID.into());
    }
    let o = crate::edrender::hidden_cmd(ff).args(["-hide_banner", "-loglevel", "error", "-nostats", "-y"]).args(args).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).into_owned()) } else { Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("ffmpeg failed").to_string()) }
}
/// the pictures of `-f framehash`, each as a number (murmur3: with MD5 the look at them took longer than making them)
fn pictures(said: &str) -> Vec<String> {
    said.lines().filter(|l| !l.starts_with('#')).filter_map(|l| Some(l.rsplit(',').next()?.trim().to_string())).collect()
}

fn no_stop(_: f64) -> bool {
    true
}

/// how many copied pictures behind the keyframe are looked at with the new ones
const LOOK: usize = 12;

/// `nth` = how many parts of this track got new pictures before this one
fn head(ff: &Path, src: &Path, m: &Movie, track: usize, plan: &Plan, nth: usize) -> Result<Arc<Head>, String> {
    let what = format!("{track} {nth} {:?} {}", plan.again, plan.copy.is_empty());
    HEADS.get(Key::of(src, what), || make_head(ff, src, m, &m.tracks[track], plan, nth))
}

fn make_head(ff: &Path, src: &Path, m: &Movie, t: &Track, plan: &Plan, nth: usize) -> Result<Head, String> {
    let (codec, kind) = match &t.codec {
        b"avc1" => ("h264", b"avcC"),
        b"hvc1" | b"hev1" => ("hevc", b"hvcC"),
        _ => return Err("this format is trimmed by ffmpeg".into()),
    };
    if t.turned {
        return Err("a turned video".into());
    }
    let s = &t.samples;
    let (Some(&low), Some(&high)) = (plan.again.iter().min(), plan.again.iter().max()) else { return Err("nothing to make".into()) };
    let first = s[plan.again[0]].pts;
    let theirs = crate::trim_join::settings_in(&mp4cut::settings(&t.stsd, kind).ok_or("no settings in the header")?, codec).ok_or("no settings in the header")?;
    let id = crate::trim_join::free_number(codec, &theirs, nth).ok_or("no number left")?;

    // a little file with just the pictures they're drawn from, and some behind the keyframe
    let from = (0..=low).rev().find(|&i| s[i].key && s[i].pts <= first).ok_or("no keyframe before the start")?;
    let look = plan.copy.start..plan.copy.end.min(plan.copy.start + LOOK);
    let end = if look.is_empty() { high + 1 } else { look.end };
    let near = &s[from..end];
    let zero = near.iter().map(|s| s.pts).min().unwrap_or(0);
    let some = |v: &[Sample], by: i64| v.iter().map(|s| Sample { pts: s.pts - by, dts: s.dts - by, ..*s }).collect::<Vec<_>>();
    let dir = Scratch::new()?;
    let (near_file, part, both) = (dir.0.join("near.mp4"), dir.0.join("part.mp4"), dir.0.join("both.mp4"));
    let of_clip = [Bytes::File(src)];
    mp4cut::write(m, &of_clip, &[Out { like: t.clone(), stsd: t.stsd.clone(), samples: some(near, zero) }], f64::INFINITY, &near_file, &no_stop)?;

    // made again, and in the same run what the first copied pictures look like in the clip
    let (a, scale) = (first - zero, t.scale);
    // (no keyframe in the part: a picture behind its end can be in there too, because earlier ones are drawn from it)
    let b = if look.is_empty() { s[*plan.again.last().unwrap()].pts - zero + 1 } else { s[plan.copy.start].pts - zero };
    let (near_text, part_text, both_text) = (near_file.to_string_lossy(), part.to_string_lossy(), both.to_string_lossy());
    let graph = if look.is_empty() { format!("[0:v:0]trim=start_pts={a}:end_pts={b}[x]") } else { format!("[0:v:0]split[a][b];[a]trim=start_pts={a}:end_pts={b}[x];[b]trim=start_pts={b}[y]") };
    let (base, steps) = (format!("1/{scale}"), scale.to_string());
    let mut args = vec!["-i", &*near_text, "-filter_complex", graph.as_str(), "-map", "[x]"];
    let enc = crate::trim_join::encoders(codec, id).into_iter().next().ok_or("no encoder for this format")?;
    args.extend(enc.iter().map(String::as_str));
    args.extend(["-bf", "0", "-fps_mode", "passthrough", "-enc_time_base", &base, "-video_track_timescale", &steps, "-f", "mp4", &part_text]);
    if !look.is_empty() {
        args.extend(["-map", "[y]", "-fps_mode", "passthrough", "-f", "framehash", "-hash", "murmur3", "-"]);
    }
    let was = pictures(&ffmpeg(ff, &args)?);

    let bytes = crate::trim_join::both_settings(std::fs::read(&part).map_err(|e| e.to_string())?, codec, &theirs, id).ok_or("the two parts' settings don't fit in one header")?;
    let new = mp4cut::read_bytes(&bytes)?;
    let new = new.tracks.first().ok_or("nothing came out")?;
    if new.samples.len() != plan.again.len() || !new.samples[0].key {
        return Err(format!("{} pictures made anew instead of {}", new.samples.len(), plan.again.len()));
    }
    let stsd = mp4cut::with_settings(&t.stsd, &mp4cut::settings(&new.stsd, kind).ok_or("no settings in the new part")?).ok_or("the header can't take both settings")?;
    let made: Vec<Sample> = new.samples.iter().map(|s| Sample { from: 1, ..*s }).collect();

    // the join as it will be, drawn: as many pictures as there should be, and the copied ones the same to the bit
    let mut samples = vec![];
    let small = Plan { copy: look.clone(), ..plan.clone() };
    mp4cut::lay(t, &small, &made, t.secs(first), 0.0, &mut samples)?;
    mp4cut::write(m, &[Bytes::File(src), Bytes::Memory(&bytes)], &[Out { like: t.clone(), stsd: stsd.clone(), samples }], f64::INFINITY, &both, &no_stop)?;
    let now = pictures(&ffmpeg(ff, &["-i", &both_text, "-map", "0:v:0", "-fps_mode", "passthrough", "-f", "framehash", "-hash", "murmur3", "-"])?);
    if now.len() != made.len() + look.len() {
        return Err(format!("the join shows {} pictures, not {}", now.len(), made.len() + look.len()));
    }
    // (pictures drawn from later ones: the last few of this little piece lack theirs)
    if look.len() > 0 && (was.is_empty() || was.iter().zip(&now[made.len()..]).take(3).any(|(a, b)| a != b)) {
        return Err("the copied pictures came out different".into());
    }
    Ok(Head { stsd, bytes, made })
}

// ---- the sound ----

/// ffmpeg's options for the sound tracks that are made anew: (the track's number among the sounds, its filters)
fn sounds(m: &Movie, parts: &[Part], mix: Option<&crate::pl_tracks::Mix>) -> Vec<(usize, String)> {
    let n = m.tracks.iter().filter(|t| !t.video).count();
    let start = parts.first().map_or(0.0, |p| p.from);
    (0..n).filter_map(|k| {
        let changed = mix.filter(|x| x.changed() && x.tracks as usize == n).and_then(|x| x.chain(k as u32));
        if changed.is_none() && parts.len() < 2 {
            return None;
        }
        // (ends in [m])
        let one = changed.unwrap_or_else(|| format!("[0:a:{k}]{}anull[m]", crate::pl_tracks::FROM_START));
        if parts.len() < 2 {
            return Some((k, one.replace("[m]", "[done]")));
        }
        let c = parts.len();
        let label = |p: &str| (0..c).map(|i| format!("[{p}{i}]")).collect::<String>();
        let cut: String = parts.iter().enumerate().map(|(i, p)| format!("[s{i}]atrim=start={:.6}:end={:.6},asetpts=PTS-STARTPTS[t{i}];", p.from - start, p.to - start)).collect();
        Some((k, format!("{one};[m]asplit={c}{};{cut}{}concat=n={c}:v=0:a=1[done]", label("s"), label("t"))))
    }).collect()
}

/// The sounds `which` as a file in memory, one track for each, in the order of `which`
fn make_sounds(ff: &Path, src: &Path, zero: f64, parts: &[Part], which: &[(usize, String)], rates: &[u32]) -> Result<Vec<u8>, String> {
    let dir = Scratch::new()?;
    let out = dir.0.join("sound.mp4");
    let (start, end) = (parts[0].from, parts.last().map_or(0.0, |p| p.to));
    let (at, len) = (format!("{:.6}", start - zero), format!("{:.6}", end - start));
    let (src_text, out_text) = (src.to_string_lossy(), out.to_string_lossy());
    let mut args: Vec<String> = ["-vn", "-ss", &at, "-t", &len, "-i", &src_text].map(String::from).into();
    for (j, (_, g)) in which.iter().enumerate() {
        args.extend(["-filter_complex".into(), g.replace("[done]", &format!("[o{j}]"))]);
    }
    for (j, r) in rates.iter().enumerate() {
        args.extend(["-map".into(), format!("[o{j}]"), format!("-ar:a:{j}"), r.to_string()]);
    }
    // (why this coder: pl_tracks.rs)
    args.extend(["-c:a", "aac", "-b:a", "192k", "-aac_coder", "fast", "-f", "mp4", &out_text].map(String::from));
    ffmpeg(ff, &args.iter().map(String::as_str).collect::<Vec<_>>())?;
    std::fs::read(&out).map_err(|e| e.to_string())
}

fn sound(ff: &Path, src: &Path, m: &Movie, parts: &[Part], mix: Option<&crate::pl_tracks::Mix>) -> Result<Option<(Vec<usize>, Arc<Vec<u8>>)>, String> {
    let which = sounds(m, parts, mix);
    if which.is_empty() {
        return Ok(None);
    }
    let all: Vec<&Track> = m.tracks.iter().filter(|t| !t.video).collect();
    if all.iter().any(|t| &t.codec != b"mp4a") {
        return Err("a sound in another format".into());
    }
    let rates: Vec<u32> = which.iter().map(|w| all[w.0].scale).collect();
    let zero = m.zero();
    let b = SOUNDS.get(Key::of(src, format!("{parts:?} {which:?}")), || make_sounds(ff, src, zero, parts, &which, &rates))?;
    Ok(Some((which.into_iter().map(|w| w.0).collect(), b)))
}

// ---- all of it ----

/// What `want` needs from ffmpeg is made now, in the background: a moment after the start of the selection was moved. Save then only copies.
pub fn warm(ff: &Path, src: &Path, want: &Want) -> Result<(), String> {
    if want.whole && want.mix.is_none_or(|x| !x.changed()) {
        return Ok(());
    }
    let m = mp4cut::read(src)?;
    let (parts, plans) = if want.whole { (whole_part(&m), vec![]) } else { parts(&m, want.pics, want.keep)? };
    std::thread::scope(|s| {
        for (t, v) in &plans {
            for (nth, p) in v.iter().flatten().filter(|p| !p.again.is_empty()).enumerate() {
                let m = &m;
                s.spawn(move || head(ff, src, m, *t, p, nth));
            }
        }
        sound(ff, src, &m, &parts, want.mix).map(|_| ())
    })
}

/// the format box `a` with the settings of `b` too
fn together(a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    [(b"avcC", "h264"), (b"hvcC", "hevc")].into_iter().find_map(|(k, codec)| {
        mp4cut::with_settings(a, &crate::trim_join::merged(&mp4cut::settings(a, k)?, &mp4cut::settings(b, k)?, codec)?)
    })
}

/// The whole clip read once, unless it was already: what was read lately Windows gives back from memory, and on a slow drive that is most
/// of what a save takes. `on` = false stops it.
pub fn at_hand(src: &Path, on: &dyn Fn() -> bool) {
    use std::io::Read;
    static LAST: Mutex<Option<Key>> = Mutex::new(None);
    let key = Key::of(src, String::new());
    if key.size > 3 << 30 || LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() == Some(&key) { return }
    let (Ok(mut f), mut b) = (std::fs::File::open(src), vec![0u8; 4 << 20]) else { return };
    while on() {
        match f.read(&mut b) {
            Ok(0) => return *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(key),
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

fn whole_part(m: &Movie) -> Vec<Part> {
    vec![Part { from: m.zero(), to: m.zero() + m.length(), base: 0.0 }]
}

/// The new file. Err = not done and nothing is left of it; the caller takes the old way, unless it was stopped.
pub fn make(ff: &Path, src: &Path, out: &Path, want: &Want, tick: &dyn Fn(f64)) -> Result<(), String> {
    let began = std::time::Instant::now();
    if crate::crashmark::off("trim_join") {
        return Err("switched off".into());
    }
    if want.keep.is_empty() {
        return Err("nothing stays".into());
    }
    let m = mp4cut::read(src)?;
    let zero = m.zero();
    let (parts, plans) = if want.whole { (whole_part(&m), video(&m, want.pics, &[(f64::MIN, f64::MAX)])?.into_iter().map(|t| (t, vec![])).collect()) } else { parts(&m, want.pics, want.keep)? };
    // the work for ffmpeg, side by side
    let flag = stopcopy::flag();
    let (heads, new_sound) = std::thread::scope(|s| {
        let jobs: Vec<Vec<_>> = plans.iter().map(|(t, v)| {
            let mut nth = 0;
            v.iter().map(|p| {
                let p = p.as_ref().filter(|p| !p.again.is_empty())?;
                let (m, flag, n) = (&m, &flag, nth);
                nth += 1;
                Some(s.spawn(move || stopcopy::with_some(flag, || head(ff, src, m, *t, p, n))))
            }).collect()
        }).collect();
        let snd = sound(ff, src, &m, &parts, want.mix);
        let heads: Vec<Vec<Option<Result<Arc<Head>, String>>>> = jobs.into_iter().map(|v| v.into_iter().map(|j| j.map(|j| j.join().unwrap_or_else(|_| Err("a part failed".into())))).collect()).collect();
        (heads, snd)
    });
    let new_sound = new_sound?;
    tick(0.1);

    // from: 0 the clip, 1 the new sound, then the new pictures
    let mut from = vec![Bytes::File(src)];
    if let Some((_, b)) = &new_sound {
        from.push(Bytes::Memory(b));
    }
    let new_tracks = new_sound.as_ref().map(|(w, b)| mp4cut::read_bytes(b).map(|x| (w, x.tracks))).transpose()?;
    let mut kept_heads: Vec<Arc<Head>> = vec![];
    let mut outs: Vec<Out> = vec![];
    let mut heads = plans.iter().zip(heads).map(|((t, v), h)| (*t, v, h)).collect::<Vec<_>>();
    let mut k = 0; // the sounds are counted by themselves
    let whole = |t: &Track| -> Result<Vec<Sample>, String> {
        let by = ((t.shift - zero) * t.scale as f64).round() as i64;
        // what a track that comes later hides before its start: of a sound it goes, a picture may be drawn from it
        let hid = |s: &&Sample| t.wait > zero + 0.0005 && t.secs(s.pts) < t.wait - 0.0005;
        if t.video && t.samples.iter().any(|s| hid(&s)) {
            return Err("a late picture with a hidden start".into());
        }
        Ok(t.samples.iter().filter(|s| !hid(s)).map(|s| Sample { pts: s.pts + by, dts: s.dts + by, ..*s }).collect())
    };
    let mut first = true;
    for (i, t) in m.tracks.iter().enumerate() {
        if !t.video {
            let made = new_tracks.as_ref().and_then(|(w, new)| w.iter().position(|x| *x == k).map(|j| new.get(j)));
            k += 1;
            if let Some(new) = made {
                let new = new.ok_or("a sound is missing")?;
                if new.scale != t.scale || new.codec != t.codec {
                    return Err("the new sound has another rate".into());
                }
                let by = (new.shift * new.scale as f64).round() as i64;
                let samples = new.samples.iter().map(|s| Sample { from: 1, pts: s.pts + by, dts: s.dts + by, ..*s }).collect();
                outs.push(Out { like: t.clone(), stsd: new.stsd.clone(), samples });
            } else {
                let samples = if want.whole { whole(t)? } else { mp4cut::sound(t, parts[0].from, parts[0].to) };
                if samples.is_empty() {
                    return Err("a sound has nothing in this part".into());
                }
                outs.push(Out { like: t.clone(), stsd: t.stsd.clone(), samples });
            }
            continue;
        }
        let Some((_, plans, hs)) = heads.iter_mut().find(|h| h.0 == i) else { continue };
        let mut like = t.clone();
        if first {
            like.shown(); // the first picture is the one players show
        }
        first = false;
        if want.whole {
            outs.push(Out { stsd: t.stsd.clone(), samples: whole(t)?, like });
            continue;
        }
        let (mut stsd, mut samples) = (None::<Vec<u8>>, vec![]);
        for ((p, h), part) in plans.iter().zip(hs.drain(..)).zip(&parts) {
            let Some(p) = p else { continue };
            let h = h.transpose()?;
            let made: Vec<Sample> = match &h {
                Some(h) => {
                    stsd = Some(match &stsd {
                        Some(s) => together(s, &h.stsd).ok_or("the parts' settings don't fit in one header")?,
                        None => h.stsd.clone(),
                    });
                    kept_heads.push(h.clone());
                    let n = from.len() + kept_heads.len() - 1;
                    h.made.iter().map(|s| Sample { from: n, ..*s }).collect()
                }
                None => vec![],
            };
            mp4cut::lay(t, p, &made, part.from, part.base, &mut samples)?;
        }
        outs.push(Out { like, stsd: stsd.unwrap_or_else(|| t.stsd.clone()), samples });
    }
    from.extend(kept_heads.iter().map(|h| Bytes::Memory(&h.bytes)));
    if stopcopy::now() {
        return Err(stopcopy::SAID.into());
    }
    if let Some(d) = out.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let ready = began.elapsed();
    mp4cut::write(&m, &from, &outs, f64::INFINITY, out, &|t| {
        tick(0.1 + 0.9 * t);
        !stopcopy::now()
    }).map_err(|e| if stopcopy::now() { stopcopy::SAID.into() } else { e })?;
    mp4cut::checked(out, &from, &outs).inspect_err(|_| {
        let _ = std::fs::remove_file(out);
    })?;
    crate::lib_net::log_line(&format!("trim: {} in {} ms ({} until the copy began)", out.display(), began.elapsed().as_millis(), ready.as_millis()));
    Ok(())
}

#[cfg(test)]
#[path = "trim_fast_tests.rs"]
mod tests;
