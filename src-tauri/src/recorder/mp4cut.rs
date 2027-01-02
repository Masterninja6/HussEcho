//! An MP4 written from parts of others in one go, without ffmpeg (1 Jan 2027). A trim used to be a chain of ffmpeg and ffprobe runs, each
//! of them reading or writing the whole clip: for a clip with two monitors and the camera about twenty. Nearly all of a trim is bytes that
//! are in the clip already, so here the clip's index (`moov`) is read, a new one is made for what stays, and the bytes are copied once.
//!
//! Whatever this reader doesn't know for sure (a fragmented file, an edit list with several parts, a second format in one track) is an Err
//! and the caller does it the old way with ffmpeg. A new file is read again before it counts (`checked`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;

/// one picture or one packet of sound
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// which of the files it's in (`write`), 0 in what `read` gives
    pub from: usize,
    pub at: u64,
    pub len: u32,
    /// when it's shown and when it's decoded, in the track's units; `read`: as in the file, `write`: from the new file's start on
    pub pts: i64,
    pub dts: i64,
    pub dur: u32,
    pub key: bool,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub video: bool,
    pub name: String,
    /// "avc1", "hvc1", "mp4a" ...
    pub codec: [u8; 4],
    pub scale: u32,
    /// its whole `trak` box as it stands in the file
    pub trak: Vec<u8>,
    /// its `stsd` box
    pub stsd: Vec<u8>,
    pub samples: Vec<Sample>,
    /// second of the clip = pts / scale + shift
    pub shift: f64,
    /// nothing of it is shown or heard before this second (an encoder's own start, pictures a trim hid)
    pub wait: f64,
    /// a phone video that is shown turned
    pub turned: bool,
}
impl Track {
    /// how wide and high its pictures are
    pub fn size(&self) -> Option<(u32, u32)> {
        let n = |i: usize| Some(u16::from_be_bytes(self.stsd.get(i..i + 2)?.try_into().ok()?) as u32);
        Some((n(16 + 32)?, n(16 + 34)?)).filter(|s| self.video && s.0 > 0 && s.1 > 0)
    }
    /// the picture players show when they open the file
    pub fn shown(&mut self) {
        if let Some((_, c)) = child(&self.trak, &(8..self.trak.len()), b"tkhd") {
            if let Some(x) = self.trak.get_mut(c.start + 3) { *x |= 1; }
        }
    }
    pub fn secs(&self, pts: i64) -> f64 {
        pts as f64 / self.scale as f64 + self.shift
    }
    /// pictures are stored in another order than they're shown
    pub fn reorders(&self) -> bool {
        self.samples.windows(2).any(|w| w[1].pts < w[0].pts)
    }
    pub fn start(&self) -> Option<f64> {
        self.samples.iter().map(|s| self.secs(s.pts)).reduce(f64::min).map(|t| t.max(self.wait))
    }
    pub fn end(&self) -> Option<f64> {
        self.samples.iter().map(|s| self.secs(s.pts + s.dur as i64)).reduce(f64::max)
    }
}

#[derive(Clone, Debug)]
pub struct Movie {
    pub size: u64,
    ftyp: Vec<u8>,
    mvhd: Vec<u8>,
    udta: Vec<u8>,
    /// how many units of the whole clip make a second
    scale: u32,
    pub tracks: Vec<Track>,
}
impl Movie {
    /// Where players count the clip's seconds from: its first picture or sound
    pub fn zero(&self) -> f64 {
        self.tracks.iter().filter_map(Track::start).reduce(f64::min).unwrap_or(0.0)
    }
    pub fn length(&self) -> f64 {
        self.tracks.iter().filter_map(Track::end).reduce(f64::max).unwrap_or(0.0) - self.zero()
    }
}

// ---- reading ----

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

/// the boxes in `b[at]`: (kind, the whole box, its content). None = they don't fill it exactly, so something isn't as I think
fn boxes(b: &[u8], at: Range<usize>) -> Option<Vec<([u8; 4], Range<usize>, Range<usize>)>> {
    let (mut i, mut out) = (at.start, vec![]);
    while i < at.end {
        // (a `udta` of QuickTime ends with four zeros)
        if at.end - i < 8 {
            return b[i..at.end].iter().all(|x| *x == 0).then_some(out);
        }
        let (mut n, mut head) = (u32_at(b, i)? as u64, 8);
        if n == 1 {
            (n, head) = (u64_at(b, i + 8)?, 16);
        } else if n == 0 {
            n = (at.end - i) as u64;
        }
        if n < head as u64 || n > (at.end - i) as u64 {
            return None;
        }
        out.push((b[i + 4..i + 8].try_into().ok()?, i..i + n as usize, i + head..i + n as usize));
        i += n as usize;
    }
    Some(out)
}
fn child(b: &[u8], at: &Range<usize>, kind: &[u8; 4]) -> Option<(Range<usize>, Range<usize>)> {
    boxes(b, at.clone())?.into_iter().find(|x| &x.0 == kind).map(|x| (x.1, x.2))
}
/// the content of a box some levels down
fn down(b: &[u8], at: &Range<usize>, path: &[&[u8; 4]]) -> Option<Range<usize>> {
    path.iter().try_fold(at.clone(), |at, k| child(b, &at, k).map(|x| x.1))
}

/// The clip's index. No pictures are read.
pub fn read(path: &Path) -> Result<Movie, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    read_from(&mut f)
}
/// ... of a file that is in memory
pub fn read_bytes(b: &[u8]) -> Result<Movie, String> {
    read_from(&mut std::io::Cursor::new(b))
}

fn read_from(f: &mut (impl Read + Seek)) -> Result<Movie, String> {
    let io = |e: std::io::Error| e.to_string();
    let size = f.seek(SeekFrom::End(0)).map_err(io)?;
    let (mut at, mut ftyp, mut moov, mut media) = (0u64, vec![], vec![], false);
    while at + 8 <= size {
        let mut h = [0u8; 16];
        f.seek(SeekFrom::Start(at)).map_err(io)?;
        f.read_exact(&mut h[..8]).map_err(io)?;
        let mut n = u32_at(&h, 0).unwrap_or(0) as u64;
        if n == 1 {
            f.read_exact(&mut h[8..]).map_err(io)?;
            n = u64_at(&h, 8).unwrap_or(0);
        } else if n == 0 {
            n = size - at;
        }
        if n < 8 || at + n > size {
            return Err("the file ends in the middle".into());
        }
        match &h[4..8] {
            b"ftyp" | b"moov" => {
                if n > 256 << 20 {
                    return Err("its index is too big".into());
                }
                let mut b = vec![0u8; n as usize];
                f.seek(SeekFrom::Start(at)).map_err(io)?;
                f.read_exact(&mut b).map_err(io)?;
                if &h[4..8] == b"ftyp" { ftyp = b } else { moov = b }
            }
            b"mdat" => media = true,
            b"moof" => return Err("a file in fragments".into()),
            _ => {}
        }
        at += n;
    }
    if moov.is_empty() || ftyp.is_empty() || !media {
        return Err("not a whole MP4".into());
    }
    movie(size, ftyp, &moov).ok_or("its index isn't one I can read")?
}

fn movie(size: u64, ftyp: Vec<u8>, moov: &[u8]) -> Option<Result<Movie, String>> {
    let (_, _, all) = boxes(moov, 0..moov.len())?.into_iter().next()?;
    let parts = boxes(moov, all.clone())?;
    if parts.iter().any(|p| &p.0 == b"mvex") {
        return Some(Err("a file in fragments".into()));
    }
    let (hd, hc) = child(moov, &all, b"mvhd")?;
    let scale = u32_at(moov, hc.start + if moov[hc.start] == 1 { 20 } else { 12 })?;
    if scale == 0 {
        return None;
    }
    let udta = child(moov, &all, b"udta").map(|u| u.0);
    if udta.as_ref().is_some_and(|u| moov[u.clone()].windows(4).any(|w| w == b"chpl")) {
        return Some(Err("it has chapters".into()));
    }
    let mut tracks = vec![];
    for (_, whole, _) in parts.iter().filter(|p| &p.0 == b"trak") {
        match track(&moov[whole.clone()], scale, size)? {
            Ok(Some(t)) => tracks.push(t),
            Ok(None) => {}
            Err(e) => return Some(Err(e)),
        }
    }
    Some(Ok(Movie { size, ftyp, mvhd: moov[hd].to_vec(), udta: udta.map(|u| moov[u].to_vec()).unwrap_or_default(), scale, tracks }))
}

/// Ok(None) = neither picture nor sound (a time code, a menu)
fn track(b: &[u8], movie_scale: u32, size: u64) -> Option<Result<Option<Track>, String>> {
    let all = 8..b.len();
    let hdlr = down(b, &all, &[b"mdia", b"hdlr"])?;
    let video = match b.get(hdlr.start + 8..hdlr.start + 12)? {
        b"vide" => true,
        b"soun" => false,
        _ => return Some(Ok(None)),
    };
    let name = String::from_utf8_lossy(b[(hdlr.start + 24).min(hdlr.end)..hdlr.end].split(|x| *x == 0).next()?).into_owned();
    let mdhd = down(b, &all, &[b"mdia", b"mdhd"])?;
    let scale = u32_at(b, mdhd.start + if b[mdhd.start] == 1 { 20 } else { 12 })?;
    if scale == 0 {
        return None;
    }
    let tkhd = down(b, &all, &[b"tkhd"])?;
    let matrix = tkhd.start + if b[tkhd.start] == 1 { 52 } else { 40 };
    let turned = video && [(0, 0x10000), (4, 0), (12, 0), (16, 0x10000)].iter().any(|&(o, v)| u32_at(b, matrix + o) != Some(v));
    let stbl = down(b, &all, &[b"mdia", b"minf", b"stbl"])?;
    let (stsd, sc) = child(b, &stbl, b"stsd")?;
    if u32_at(b, sc.start + 4)? != 1 {
        return Some(Err("a track with two formats".into()));
    }
    let codec: [u8; 4] = b.get(sc.start + 12..sc.start + 16)?.try_into().ok()?;
    let table = |k: &[u8; 4]| child(b, &stbl, k).map(|x| &b[x.1]);

    // how big each one is
    let z = table(b"stsz")?;
    let (one, count) = (u32_at(z, 4)?, u32_at(z, 8)? as usize);
    if one == 0 && z.len() < 12 + count * 4 {
        return None;
    }
    let len = |i: usize| if one > 0 { one } else { u32_at(z, 12 + i * 4).unwrap_or(0) };
    // where: runs of chunks with as many in each
    let (chunks, wide) = match (table(b"stco"), table(b"co64")) {
        (Some(c), _) => (c, false),
        (_, Some(c)) => (c, true),
        _ => return None,
    };
    let n_chunks = u32_at(chunks, 4)? as usize;
    let runs = table(b"stsc")?;
    let n_runs = u32_at(runs, 4)? as usize;
    let mut samples = Vec::with_capacity(count.min(1 << 24));
    let mut run = 0;
    for c in 0..n_chunks {
        while run + 1 < n_runs && u32_at(runs, 8 + (run + 1) * 12)? as usize <= c + 1 {
            run += 1;
        }
        let mut at = if wide { u64_at(chunks, 8 + c * 8)? } else { u32_at(chunks, 8 + c * 4)? as u64 };
        for _ in 0..u32_at(runs, 8 + run * 12 + 4)? {
            if samples.len() == count {
                break;
            }
            let n = len(samples.len());
            if at + n as u64 > size {
                return Some(Err("its index points behind its end".into()));
            }
            samples.push(Sample { from: 0, at, len: n, pts: 0, dts: 0, dur: 0, key: true });
            at += n as u64;
        }
    }
    if samples.len() != count {
        return None;
    }
    // when
    let t = table(b"stts")?;
    let (mut i, mut dts) = (0, 0i64);
    for r in 0..u32_at(t, 4)? as usize {
        let (n, d) = (u32_at(t, 8 + r * 8)?, u32_at(t, 12 + r * 8)?);
        for _ in 0..n {
            let Some(s) = samples.get_mut(i) else { break };
            (s.dts, s.pts, s.dur) = (dts, dts, d);
            dts += d as i64;
            i += 1;
        }
    }
    if i != count {
        return None;
    }
    if let Some(t) = table(b"ctts") {
        let mut i = 0;
        for r in 0..u32_at(t, 4)? as usize {
            // (version 0 says it can't be less than zero, and some write it all the same)
            let (n, o) = (u32_at(t, 8 + r * 8)?, u32_at(t, 12 + r * 8)? as i32);
            for _ in 0..n {
                let Some(s) = samples.get_mut(i) else { break };
                s.pts = s.dts + o as i64;
                i += 1;
            }
        }
    }
    if let Some(t) = table(b"stss") {
        samples.iter_mut().for_each(|s| s.key = false);
        for r in 0..u32_at(t, 4)? as usize {
            samples.get_mut((u32_at(t, 8 + r * 4)? as usize).checked_sub(1)?)?.key = true;
        }
    }
    // the edit list: an empty wait, then from where on it's played
    let (mut wait, mut from) = (0.0, None);
    if let Some(e) = down(b, &all, &[b"edts", b"elst"]) {
        let e = &b[e];
        let long = e[0] == 1;
        for r in 0..u32_at(e, 4)? as usize {
            let (d, m) = if long { (u64_at(e, 8 + r * 20)?, u64_at(e, 16 + r * 20)? as i64) } else { (u32_at(e, 8 + r * 12)? as u64, u32_at(e, 12 + r * 12)? as i32 as i64) };
            match (m, from) {
                (-1, None) => wait += d as f64 / movie_scale as f64,
                (0.., None) => from = Some(m),
                _ => return Some(Err("an edit list with several parts".into())),
            }
        }
    }
    let shift = wait - from.unwrap_or(0) as f64 / scale as f64;
    Some(Ok(Some(Track { video, name, codec, scale, trak: b.to_vec(), stsd: b[stsd].to_vec(), samples, shift, wait, turned })))
}

// ---- what stays ----

/// one track of the new file: everything about it is as in `like` but its format box, its times and where its samples are
pub struct Out {
    pub like: Track,
    pub stsd: Vec<u8>,
    /// in the order they're decoded; `pts` counts from the new file's start. Less than 0 = there, but not heard (an encoder's own start)
    pub samples: Vec<Sample>,
}

/// the pictures of one track that stay for [s0, s1), and the ones that have to be made again before the first keyframe
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// the samples to make anew, in the order they're shown (they're drawn from ones that were cut off)
    pub again: Vec<usize>,
    /// the samples that are copied, in the file's order
    pub copy: Range<usize>,
    /// when the part's first picture comes, in seconds of the clip
    pub at: f64,
}

/// `lead` = when the part starts for the first picture of the clip; another track then starts with what it shows at that moment
pub fn plan(t: &Track, s0: f64, s1: f64, lead: Option<f64>) -> Result<Plan, &'static str> {
    let time = |i: usize| t.secs(t.samples[i].pts);
    let n = t.samples.len();
    let there = |i: &usize| t.wait <= 0.0 || time(*i) >= t.wait - 0.001;
    let first = match lead {
        Some(l) => {
            let shown = (0..n).filter(there).filter(|&i| time(i) <= l + 0.0005).max_by(|&a, &b| time(a).total_cmp(&time(b)));
            // (one that ended long before shows nothing any more)
            shown.filter(|&i| time(i) + (t.samples[i].dur as f64 / t.scale as f64).max(0.02) > l)
                .or_else(|| (0..n).filter(there).filter(|&i| time(i) > l).min_by(|&a, &b| time(a).total_cmp(&time(b))))
        }
        None => (0..n).filter(there).filter(|&i| time(i) >= s0 - 0.001).min_by(|&a, &b| time(a).total_cmp(&time(b))),
    }.ok_or("no picture after the start")?;
    let ends = s1 - 0.0001;
    if time(first) >= ends {
        return Err("no picture in the selection");
    }
    let from = t.samples[first].pts;
    let key = (0..n).find(|&i| t.samples[i].key && t.samples[i].pts >= from);
    let (copy, until) = match key.filter(|&k| time(k) < ends) {
        Some(k) => {
            let at = t.samples[k].pts;
            // pictures stored after the keyframe but shown before it are drawn from the ones before it too (an open group)
            if t.samples[k + 1..].iter().take_while(|s| !s.key).any(|s| s.pts < at) {
                return Err("the pictures reach over the keyframe");
            }
            let last = (k..n).rev().find(|&i| time(i) < ends).unwrap_or(k);
            (k..last + 1, at)
        }
        None => (0..0, i64::MAX),
    };
    let mut again: Vec<usize> = (0..n).filter(|&i| t.samples[i].pts >= from && t.samples[i].pts < until && time(i) < ends).collect();
    again.sort_by_key(|&i| t.samples[i].pts);
    Ok(Plan { at: time(first), again, copy })
}

/// The samples of a part in the new file: it starts at `base` there, and the clip's second `zero` comes at that moment. `made` = the
/// pictures made anew, one for each in `plan.again`.
pub fn lay(t: &Track, plan: &Plan, made: &[Sample], zero: f64, base: f64, out: &mut Vec<Sample>) -> Result<(), String> {
    if made.len() != plan.again.len() {
        return Err(format!("{} pictures made anew instead of {}", made.len(), plan.again.len()));
    }
    let move_by = ((base - zero + t.shift) * t.scale as f64).round() as i64;
    let least = (base * t.scale as f64).round() as i64;
    // how much later than decoded the copied ones are shown: the new ones before them have to keep to that
    let late = t.samples.get(plan.copy.start).filter(|_| !plan.copy.is_empty()).map_or(0, |s| s.pts - s.dts);
    for (m, &i) in made.iter().zip(&plan.again) {
        let s = t.samples[i];
        let pts = (s.pts + move_by).max(least);
        out.push(Sample { pts, dts: pts - late, dur: s.dur, ..*m });
    }
    for s in &t.samples[plan.copy.clone()] {
        let pts = (s.pts + move_by).max(least);
        out.push(Sample { pts, dts: (s.dts + move_by).max(least - late), ..*s });
    }
    in_order(out)
}

/// Pictures at uneven times, some drawn from later ones: how much earlier than shown one is decoded changes from picture to picture, so
/// where two pieces meet the decoding times can go back. Then they're all counted anew: the showing times in order, as much earlier as the
/// latest needs. When a picture is shown doesn't change.
fn in_order(v: &mut [Sample]) -> Result<(), String> {
    if v.windows(2).all(|w| w[1].dts > w[0].dts) {
        return Ok(());
    }
    let mut shown: Vec<i64> = v.iter().map(|s| s.pts).collect();
    shown.sort_unstable();
    if shown.windows(2).any(|w| w[0] == w[1]) {
        return Err("two pictures at the same moment".into()); // players then guess at the times: left to ffmpeg
    }
    let early = shown.iter().zip(v.iter()).map(|(t, s)| t - s.pts).max().unwrap_or(0);
    v.iter_mut().zip(shown).for_each(|(s, t)| s.dts = t - early);
    Ok(())
}

/// the sound of [from, to): whole packets, the first one that starts in it
pub fn sound(t: &Track, from: f64, to: f64) -> Vec<Sample> {
    let move_by = ((t.shift - from) * t.scale as f64).round() as i64;
    t.samples.iter().filter(|s| (from - 0.0005..to - 0.0001).contains(&t.secs(s.pts)))
        .map(|s| Sample { pts: (s.pts + move_by).max(0), dts: (s.pts + move_by).max(0), ..*s }).collect()
}

// ---- writing ----

/// where the bytes come from
pub enum Bytes<'a> {
    File(&'a Path),
    Memory(&'a [u8]),
}

fn bx(kind: &[u8; 4], content: &[&[u8]]) -> Vec<u8> {
    let n = 8 + content.iter().map(|c| c.len()).sum::<usize>();
    let mut b = Vec::with_capacity(n);
    b.extend((n as u32).to_be_bytes());
    b.extend(kind);
    content.iter().for_each(|c| b.extend(*c));
    b
}
fn table(kind: &[u8; 4], version: u32, count: usize, rows: &[u32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(8 + rows.len() * 4);
    b.extend((version << 24).to_be_bytes());
    b.extend((count as u32).to_be_bytes());
    rows.iter().for_each(|r| b.extend(r.to_be_bytes()));
    bx(kind, &[&b])
}
/// runs of the same: [how many, what]
fn runs(v: impl Iterator<Item = u32>) -> Vec<u32> {
    let mut out: Vec<u32> = vec![];
    for x in v {
        match out.len() {
            n if n > 0 && out[n - 1] == x => out[n - 2] += 1,
            _ => out.extend([1, x]),
        }
    }
    out
}
/// a header box with another length in it; `at` = where that is in version 0 and 1
fn with_length(whole: &[u8], at: (usize, usize), len: u64) -> Option<Vec<u8>> {
    let mut b = whole.to_vec();
    if b.get(8)? == &1 {
        b.get_mut(8 + at.1..16 + at.1)?.copy_from_slice(&len.to_be_bytes());
    } else {
        b.get_mut(8 + at.0..12 + at.0)?.copy_from_slice(&u32::try_from(len).ok()?.to_be_bytes());
    }
    Some(b)
}

/// the times of one track as its boxes say them
struct Times {
    stts: Vec<u32>,
    ctts: Vec<u32>,
    /// in the track's units: how long its samples run, and where its first picture is among them
    media: u64,
    starts: i64,
    /// in seconds: when its first one comes, and when its last one is over
    first: f64,
    end: f64,
}
fn times(o: &Out) -> Result<Times, String> {
    let s = &o.samples;
    let (Some(one), Some(last)) = (s.first(), s.last()) else { return Err("a track without anything in it".into()) };
    let mut steps = Vec::with_capacity(s.len());
    for w in s.windows(2) {
        let d = w[1].dts - w[0].dts;
        if d <= 0 || d > u32::MAX as i64 {
            return Err("its times go back".into());
        }
        steps.push(d as u32);
    }
    steps.push(last.dur.max(1));
    let late: Vec<i64> = s.iter().map(|s| s.pts - s.dts).collect();
    if late.iter().any(|l| i32::try_from(*l).is_err()) {
        return Err("its times are too far apart".into());
    }
    let first = s.iter().map(|s| s.pts).min().unwrap_or(0).max(0);
    let end = s.iter().enumerate().map(|(i, x)| x.pts + if i + 1 == s.len() { steps[i] as i64 } else { x.dur as i64 }).max().unwrap_or(0);
    Ok(Times {
        media: steps.iter().map(|d| *d as u64).sum(),
        stts: runs(steps.into_iter()),
        ctts: if late.iter().all(|l| *l == 0) { vec![] } else { runs(late.iter().map(|l| *l as i32 as u32)) },
        starts: first - one.dts,
        first: first as f64 / o.like.scale as f64,
        end: end as f64 / o.like.scale as f64,
    })
}

fn trak_box(o: &Out, t: &Times, scale: u32, until: f64, stbl: &[u8]) -> Option<Vec<u8>> {
    let b = &o.like.trak;
    let units = |secs: f64| (secs * scale as f64 - 0.001).ceil().max(0.0) as u64;
    let end = t.end.min(until);
    let (mut body, mut about) = (vec![], vec![]);
    for (kind, whole, content) in boxes(b, 8..b.len())? {
        match &kind {
            b"tkhd" => {
                body.extend(with_length(&b[whole], (20, 28), units(end))?);
                // how long the first one waits, then from where on it's played
                let wait = (t.first * scale as f64).round() as u64;
                let mut e: Vec<[u64; 2]> = if wait > 0 { vec![[wait, u64::MAX]] } else { vec![] };
                e.push([units((end - t.first).max(0.0)), t.starts as u64]);
                let mut rows = vec![];
                for [d, m] in &e {
                    rows.extend(d.to_be_bytes());
                    rows.extend(m.to_be_bytes());
                    rows.extend([0, 1, 0, 0]);
                }
                let long = e.iter().any(|[d, m]| *d > u32::MAX as u64 || (*m != u64::MAX && *m > i32::MAX as u64));
                if !long {
                    rows = e.iter().flat_map(|[d, m]| [(*d as u32).to_be_bytes(), (*m as u32).to_be_bytes(), [0, 1, 0, 0]].concat()).collect();
                }
                let head = [[long as u8, 0, 0, 0], (e.len() as u32).to_be_bytes()].concat();
                body.extend(bx(b"edts", &[&bx(b"elst", &[&head, &rows])]));
            }
            b"edts" | b"tref" => {}
            b"mdia" => {
                let mut media = vec![];
                for (kind, whole, content) in boxes(b, content)? {
                    match &kind {
                        b"mdhd" => media.extend(with_length(&b[whole], (16, 24), t.media)?),
                        b"minf" => {
                            let mut inf = vec![];
                            for (kind, whole, _) in boxes(b, content)? {
                                inf.extend(if &kind == b"stbl" { stbl } else { &b[whole] });
                            }
                            media.extend(bx(b"minf", &[&inf]));
                        }
                        _ => media.extend(&b[whole]),
                    }
                }
                body.extend(bx(b"mdia", &[&media]));
            }
            b"udta" => about = b[content].to_vec(),
            _ => body.extend(&b[whole]),
        }
    }
    // a sound's name in its second place too, where VLC and video editors look (Echo's recordings have only the first one)
    let name = &o.like.name;
    if !o.like.video && !name.is_empty() && name != "SoundHandler" && !about.windows(4).any(|w| w == b"name") {
        about.truncate(boxes(&about, 0..about.len())?.last().map_or(0, |b| b.1.end)); // QuickTime's zeros behind the last one
        about.extend(bx(b"name", &[name.as_bytes()]));
    }
    if !about.is_empty() {
        body.extend(bx(b"udta", &[&about]));
    }
    Some(bx(b"trak", &[&body]))
}

/// the tables of one track; `chunks` = (where it starts, how many samples)
fn stbl_box(o: &Out, t: &Times, chunks: &[(u64, u32)], wide: bool) -> Option<Vec<u8>> {
    let s = &o.samples;
    let mut b = o.stsd.clone();
    b.extend(table(b"stts", 0, t.stts.len() / 2, &t.stts));
    if !t.ctts.is_empty() {
        let neg = t.ctts.iter().skip(1).step_by(2).any(|x| (*x as i32) < 0);
        b.extend(table(b"ctts", neg as u32, t.ctts.len() / 2, &t.ctts));
    }
    if s.iter().any(|s| !s.key) {
        let keys: Vec<u32> = s.iter().enumerate().filter(|(_, s)| s.key).map(|(i, _)| i as u32 + 1).collect();
        b.extend(table(b"stss", 0, keys.len(), &keys));
    }
    let mut runs: Vec<u32> = vec![];
    for (i, c) in chunks.iter().enumerate() {
        if runs.len() < 3 || runs[runs.len() - 2] != c.1 {
            runs.extend([i as u32 + 1, c.1, 1]);
        }
    }
    b.extend(table(b"stsc", 0, runs.len() / 3, &runs));
    let sizes: Vec<u32> = [0, s.len() as u32].into_iter().chain(s.iter().map(|s| s.len)).collect();
    b.extend(bx(b"stsz", &[&[0; 4], &sizes.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>()]));
    if wide {
        let at: Vec<u32> = chunks.iter().flat_map(|c| [(c.0 >> 32) as u32, c.0 as u32]).collect();
        b.extend(table(b"co64", 0, chunks.len(), &at));
    } else {
        b.extend(table(b"stco", 0, chunks.len(), &chunks.iter().map(|c| c.0 as u32).collect::<Vec<_>>()));
    }
    // "start one packet earlier", which sound needs after a jump: it's true for every packet
    let all = 8..o.like.trak.len();
    let old = down(&o.like.trak, &all, &[b"mdia", b"minf", b"stbl"])?;
    if let Some((g, c)) = child(&o.like.trak, &old, b"sgpd") {
        if !o.like.video && o.like.trak.get(c.start + 4..c.start + 8) == Some(b"roll") {
            b.extend(&o.like.trak[g]);
            b.extend(bx(b"sbgp", &[&[0; 4], b"roll", &1u32.to_be_bytes(), &(s.len() as u32).to_be_bytes(), &1u32.to_be_bytes()]));
        }
    }
    Some(bx(b"stbl", &[&b]))
}

/// how much is read at once
const STEP: usize = 1 << 20;

/// The new file. `movie` = the clip it's like (name, maker); `until` = where a part may end in the middle of a picture. `tick` gets
/// 0..1 and says false to stop.
pub fn write(movie: &Movie, from: &[Bytes], tracks: &[Out], until: f64, out: &Path, tick: &dyn Fn(f64) -> bool) -> Result<(), String> {
    let t: Vec<Times> = tracks.iter().map(times).collect::<Result<_, _>>()?;
    // in the order of the time, and what lies side by side in a file stays that way: then it's read in one go
    let mut order: Vec<(f64, usize, usize)> = vec![];
    for (k, o) in tracks.iter().enumerate() {
        order.extend(o.samples.iter().enumerate().map(|(i, s)| (s.dts as f64 / o.like.scale as f64, k, i)));
    }
    let of = |x: &(f64, usize, usize)| &tracks[x.1].samples[x.2];
    order.sort_by_key(|x| (of(x).from, of(x).at));
    let mut latest = vec![f64::MIN; from.len()];
    for x in order.iter_mut() {
        let l = latest.get_mut(tracks[x.1].samples[x.2].from).ok_or("a file is missing")?;
        *l = l.max(x.0);
        x.0 = *l;
        // (sound made anew goes in by half seconds, not packet by packet)
        let o = &tracks[x.1];
        if !o.like.video && o.samples[x.2].from > 0 { x.0 = (x.0 * 2.0).floor() / 2.0 }
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    // the samples of one track have to keep their order (sorted by place they might not have)
    let mut next = vec![0; tracks.len()];
    for x in &order {
        if x.2 != next[x.1] {
            return Err("its samples aren't in order".into());
        }
        next[x.1] += 1;
    }
    let total: u64 = order.iter().map(|x| of(x).len as u64).sum();
    // where each one lands, counted from the first
    let mut chunks: Vec<Vec<(u64, u32)>> = vec![vec![]; tracks.len()];
    let (mut at, mut was) = (0u64, usize::MAX);
    for x in &order {
        match chunks[x.1].last_mut() {
            Some(c) if was == x.1 => c.1 += 1,
            _ => chunks[x.1].push((at, 1)),
        }
        at += of(x).len as u64;
        was = x.1;
    }
    let length = t.iter().map(|t| t.end.min(until)).fold(0.0, f64::max);
    let build = |base: u64, wide: bool| -> Option<Vec<u8>> {
        let mut body = with_length(&movie.mvhd, (16, 24), (length * movie.scale as f64).ceil() as u64)?;
        for ((o, t), c) in tracks.iter().zip(&t).zip(&chunks) {
            let c: Vec<(u64, u32)> = c.iter().map(|c| (c.0 + base, c.1)).collect();
            body.extend(trak_box(o, t, movie.scale, until, &stbl_box(o, t, &c, wide)?)?);
        }
        body.extend(&movie.udta);
        Some(bx(b"moov", &[&body]))
    };
    let no = "its index can't be written";
    let long = total + 16 > u32::MAX as u64;
    let head = if long { 16 } else { 8 };
    let wide = total + (64 << 20) > u32::MAX as u64;
    let before = movie.ftyp.len() as u64 + build(0, wide).ok_or(no)?.len() as u64 + head;
    let moov = build(before, wide).ok_or(no)?;
    if !wide && before + total > u32::MAX as u64 {
        return Err(no.into());
    }

    let io = |e: std::io::Error| e.to_string();
    let mut files: Vec<Option<File>> = vec![];
    for f in from {
        files.push(match f { Bytes::File(p) => Some(File::open(p).map_err(io)?), Bytes::Memory(_) => None });
    }
    let mut w = File::create(out).map_err(io)?;
    let mut first = [&movie.ftyp[..], &moov].concat();
    if long {
        first.extend(1u32.to_be_bytes());
        first.extend(b"mdat");
        first.extend((total + 16).to_be_bytes());
    } else {
        first.extend((total as u32 + 8).to_be_bytes());
        first.extend(b"mdat");
    }
    w.write_all(&first).map_err(io)?;
    // one thread reads while the other one writes; the same few blocks of memory go round (new ones for each part took a fifth of the time)
    let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(4);
    let (empty, blocks) = std::sync::mpsc::channel::<Vec<u8>>();
    (0..4).for_each(|_| { let _ = empty.send(vec![]); });
    let done = std::thread::scope(|s| {
        let writer = s.spawn(move || -> std::io::Result<File> {
            for b in rx {
                w.write_all(&b)?;
                let _ = empty.send(b);
            }
            Ok(w)
        });
        let mut fill = || -> Result<(), String> {
            let (mut i, mut gone) = (0, 0u64);
            while i < order.len() {
                // as many as lie one behind the other
                let (one, mut len) = (*of(&order[i]), of(&order[i]).len as usize);
                i += 1;
                while i < order.len() && len < STEP {
                    let n = of(&order[i]);
                    if n.from != one.from || n.at != one.at + len as u64 {
                        break;
                    }
                    len += n.len as usize;
                    i += 1;
                }
                let Ok(mut b) = blocks.recv() else { return Ok(()) }; // the writer says why
                b.resize(len, 0);
                match (&from[one.from], &mut files[one.from]) {
                    (Bytes::Memory(m), _) => b.copy_from_slice(m.get(one.at as usize..one.at as usize + len).ok_or("a part is too short")?),
                    (_, Some(f)) => read_at(f, &mut b, one.at).map_err(io)?,
                    _ => return Err("a file is missing".into()),
                }
                gone += len as u64;
                if tx.send(b).is_err() {
                    return Ok(()); // the writer says why
                }
                if !tick(gone as f64 / total.max(1) as f64) {
                    return Err("stopped".into());
                }
            }
            Ok(())
        };
        let r = fill();
        drop(tx);
        let w = writer.join().map_err(|_| "the file couldn't be written".to_string())?.map_err(io)?;
        r.map(|()| w)
    });
    let whole = done.and_then(|w| w.metadata().map_err(io)).and_then(|m| if m.len() == before + total { Ok(()) } else { Err("the file came out too short".into()) });
    whole.inspect_err(|_| {
        let _ = std::fs::remove_file(out);
    })
}

#[cfg(windows)]
fn read_at(f: &mut File, b: &mut [u8], at: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut got = 0;
    while got < b.len() {
        match f.seek_read(&mut b[got..], at + got as u64)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => got += n,
        }
    }
    Ok(())
}
#[cfg(not(windows))]
fn read_at(f: &mut File, b: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, b, at)
}

/// The new file read back from the drive: every track is there with as many samples as it should have, as long as they should be, and each
/// track's first, last and some in between are the same bytes as where they came from.
pub fn checked(out: &Path, from: &[Bytes], tracks: &[Out]) -> Result<Movie, String> {
    let m = read(out)?;
    if m.tracks.len() != tracks.len() {
        return Err("a track is missing".into());
    }
    let io = |e: std::io::Error| e.to_string();
    let mut new = File::open(out).map_err(io)?;
    for (t, o) in m.tracks.iter().zip(tracks) {
        let n = o.samples.len();
        if t.samples.len() != n || t.codec != o.like.codec || t.name != o.like.name || t.samples.iter().zip(&o.samples).any(|(a, b)| (a.len, a.key) != (b.len, b.key)) {
            return Err("a track came out different".into());
        }
        if let (Some(a), Some(b)) = (t.start(), o.samples.iter().map(|s| s.pts).min()) {
            if (a - b.max(0) as f64 / o.like.scale as f64).abs() > 0.002 {
                return Err("a track starts at another time".into());
            }
        }
        for i in [0, n / 4, n / 2, n * 3 / 4, n - 1] {
            let (a, b) = (t.samples[i], o.samples[i]);
            let mut x = vec![0u8; a.len as usize];
            read_at(&mut new, &mut x, a.at).map_err(io)?;
            let same = match from.get(b.from) {
                Some(Bytes::Memory(m)) => m.get(b.at as usize..b.at as usize + b.len as usize) == Some(&x[..]),
                Some(Bytes::File(p)) => {
                    let mut y = vec![0u8; b.len as usize];
                    read_at(&mut File::open(p).map_err(io)?, &mut y, b.at).map_err(io)?;
                    x == y
                }
                None => false,
            };
            if !same {
                return Err("its bytes came out different".into());
            }
        }
    }
    Ok(m)
}

/// Whether every picture of an H.264 / HEVC clip is really there: each is a row of pieces that say how long they are. A file whose index was
/// written but not all of its bytes (the PC lost power) has zeros there. Reads the whole clip.
pub fn intact(path: &Path) -> Result<(), String> {
    let m = read(path)?;
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    for t in &m.tracks {
        let pieces = t.video && matches!(&t.codec, b"avc1" | b"avc3" | b"hvc1" | b"hev1");
        for s in &t.samples {
            let mut b = vec![0u8; s.len as usize];
            read_at(&mut f, &mut b, s.at).map_err(|e| e.to_string())?;
            if !b.is_empty() && b.iter().all(|x| *x == 0) {
                return Err("a part of it was never written".into());
            }
            let mut i = if pieces { 0 } else { b.len() };
            while i < b.len() {
                let n = u32_at(&b, i).unwrap_or(0) as usize;
                if n == 0 || i + 4 + n > b.len() {
                    return Err("a picture isn't whole".into());
                }
                i += 4 + n;
            }
        }
    }
    Ok(())
}

/// the format box of a track with another box in the place of its settings (`avcC`, `hvcC`)
pub fn with_settings(stsd: &[u8], settings: &[u8]) -> Option<Vec<u8>> {
    let kind: [u8; 4] = settings.get(4..8)?.try_into().ok()?;
    let entry = 16..8 + 8 + u32_at(stsd, 16)? as usize;
    // stsd: 8 + 8, the format: 8 + 78 bytes before its boxes
    let inner = entry.start + 86..entry.end;
    if entry.end != stsd.len() || entry.start + 86 > entry.end {
        return None;
    }
    let (old, _) = child(stsd, &inner, &kind)?;
    let mut b = [&stsd[..old.start], settings, &stsd[old.end..]].concat();
    let (all, one) = (b.len() as u32, (b.len() - entry.start) as u32);
    b[..4].copy_from_slice(&all.to_be_bytes());
    b[entry.start..entry.start + 4].copy_from_slice(&one.to_be_bytes());
    Some(b)
}
/// that box of a track, whole
pub fn settings(stsd: &[u8], kind: &[u8; 4]) -> Option<Vec<u8>> {
    let inner = 16 + 86..stsd.len();
    child(stsd, &inner, kind).map(|(w, _)| stsd[w].to_vec())
}

#[cfg(test)]
#[path = "mp4cut_tests.rs"]
mod tests;
