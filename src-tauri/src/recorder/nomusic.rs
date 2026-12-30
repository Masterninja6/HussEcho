//! A second sound track for the copy in Echo Cloud: the same mix without music and browser. After a copyright claim about the music a moderator can
//! switch the link to it (cloud/src/soundoff.js), so the game and the voices stay (27 Dec 2026). Only for clips that have such sound in their mix;
//! all others go up as before. Players leave the track alone, and a clip that comes back from the cloud loses it (`take_out`).
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{log_line, mixfind, mp4box, CloudState};

/// the server's switch (off:music_track): copies have the mix alone, as before
pub static OFF: AtomicBool = AtomicBool::new(false);
/// the server finds the track by this name: change both or neither
const NAME: &str = "Without music";
/// browser and music (sound-tracks: the order never changes). Much music is a video in the browser
const DROP: [u32; 2] = [5, 6];

/// What goes up for a clip (cloudsave.rs `cloud_copy`)
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Goes {
    /// the clip itself, or an AV1 clip's H.264 copy that is kept
    Itself,
    /// Echo Cloud's smaller copy, made for this upload
    Small,
    /// the clip with one more sound track (`beside`), made for this upload
    Whole,
}

/// The file of `beside` for as long as it goes up. It is as big as the clip and made anew each time, so it goes on every way out: an upload that
/// failed or was cancelled left it on the clips drive for a week
pub(super) struct Passing(pub PathBuf);
impl Drop for Passing {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The cloud has this whole clip, with one more sound track: "Free up space" doesn't speak of a smaller copy, and the daily sweep may still make one.
/// Known by its size too, so whatever else goes up for the clip later ends it
pub(super) fn is_whole(st: &CloudState, rel: &str) -> bool {
    st.whole.get(rel).is_some_and(|b| st.smaller.get(rel).is_some_and(|v| v[0] == *b))
}

/// the copy in the cloud isn't the clip itself, so the daily sweep leaves it alone
pub(super) fn is_copy(st: &CloudState, rel: &str) -> bool {
    st.h264.contains(rel) || st.smaller.contains_key(rel) && !is_whole(st, rel)
}

/// room in the cloud for the clip and the track; without it, the clip goes the way it always did and the upload says what's missing
pub(super) fn fits(clip: &Path, left: Option<u64>) -> bool {
    let size = fs::metadata(clip).map_or(0, |m| m.len());
    left.is_none_or(|l| size + size / 10 + 1_000_000 < l)
}

/// the filter that makes the track, None = this clip needs none. `clip` = the first input
pub(super) fn filter(clip: &Path) -> Option<String> {
    if OFF.load(Ordering::Relaxed) {
        return None;
    }
    // read from the index, so a clip without music costs nothing here
    let t = mp4box::sound_tracks(clip);
    if t.len() != 7 || !DROP.iter().any(|&k| t[k as usize].heard) {
        return None;
    }
    let parts = mixfind::without(Path::new("ffmpeg"), clip, &DROP)?;
    let end = if mixfind::limited(&parts) { mixfind::IN_TIME } else { "anull" };
    Some(format!("{};[quiet]{end}[clean]", mixfind::sum(&parts, |k| format!("[0:a:{k}]{}", mixfind::FROM_START), "quiet")))
}

/// `c` writes this track too, as sound track number `k`; after the arguments for the ones before it
pub(super) fn add(c: &mut Command, filter: &Option<String>, k: usize) {
    if let Some(f) = filter {
        c.args(["-filter_complex", f, "-map", "[clean]", &format!("-c:a:{k}"), "aac", &format!("-b:a:{k}"), "128k", &format!("-ac:a:{k}"), "2"]);
        c.args([&format!("-metadata:s:a:{k}"), &format!("handler_name={NAME}"), "-disposition:a:0", "default", &format!("-disposition:a:{k}"), "0"]);
    }
}

/// A clip that would go up as it is: a copy with the picture and all its tracks untouched and this one behind them in `out`. false = none needed, or it didn't work
pub(super) fn beside(clip: &Path, out: &Path, cancel: &dyn Fn() -> bool) -> bool {
    // one that hides its first pictures would lose the place where it starts
    let Some(f) = Some(clip).filter(|c| mp4box::hidden_start(c) == 0.0).and_then(filter) else { return false };
    let tmp = PathBuf::from(format!("{}.tmp", out.display()));
    let long = super::cloudsave::video_secs(clip);
    let mut c = super::save::ffmpeg_copy();
    c.args(["-hide_banner", "-loglevel", "error", "-nostats", "-y", "-progress", "pipe:1", "-i"]).arg(clip);
    c.args(["-map", "0:v:0", "-map", "0:a", "-c", "copy", "-sn", "-dn"]);
    add(&mut c, &Some(f), 7);
    c.args(["-movflags", "+faststart", "-f", "mp4"]).arg(&tmp);
    let ok = super::ffmpeg_watch("Echo Cloud copy", &mut c, long, &|_| {}, cancel) && super::cloudsave::video_secs(&tmp) >= long * 0.99 && fs::rename(&tmp, out).is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
    }
    ok
}

/// A clip that came down from the cloud: its track without music is marked as empty room, so the editor and the Audio mixer never show it. Four bytes
/// change and the file stays as big as it is in the cloud, which is how Echo knows that the two are the same clip.
pub(super) fn take_out(clip: &Path) {
    let t = mp4box::sound_tracks(clip);
    let Some(second) = t.last().filter(|x| t.len() > 1 && x.name == NAME) else { return };
    let done = || -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new().read(true).write(true).open(clip)?;
        let when = f.metadata()?.modified()?;
        let mut was = [0u8; 4];
        f.seek(SeekFrom::Start(second.at))?;
        f.read_exact(&mut was)?;
        if was == *b"trak" {
            f.seek(SeekFrom::Start(second.at))?;
            f.write_all(b"free")?;
        }
        f.set_modified(when)
    };
    if let Err(e) = done() {
        log_line(&format!("cloud: the track without music stays in the downloaded clip ({e})"));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ffmpeg, hidden};
    use super::*;

    /// "Free up space" said "Echo Cloud keeps a smaller copy (up to 1080p, only the mixed sound track)" of a clip that was up as it is, and the
    /// daily sweep never made that one smaller
    #[test]
    fn a_whole_clip_with_one_more_track_is_no_smaller_copy() {
        let dir = folder("whole");
        let clip = dir.join("a.mp4");
        fs::write(&clip, vec![0u8; 100]).unwrap();
        let rec = super::super::Recorder::new(crate::settings::Settings { clips_dir: dir.to_string_lossy().to_string(), ..Default::default() });
        let path = clip.to_string_lossy().to_string();
        let mut st = CloudState { smaller: [("a.mp4".to_string(), [104, 100])].into(), whole: [("a.mp4".to_string(), 104)].into(), ..Default::default() };
        rec.save_cloud_state(&st);
        assert!(!is_copy(&st, "a.mp4") && rec.same_clip(&st, "a.mp4", 104, 100));
        assert_eq!((rec.cloud_copy_kind(&path), rec.cloud_copy_info(&path).0), ("", ""));
        // the sweep, or another upload, put a smaller copy there
        st.smaller.insert("a.mp4".into(), [30, 100]);
        rec.save_cloud_state(&st);
        assert!(is_copy(&st, "a.mp4"));
        assert_eq!((rec.cloud_copy_kind(&path), rec.cloud_copy_info(&path)), ("smaller", ("smaller", 30, 100)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn its_file_goes_on_every_way_out() {
        let dir = folder("passing");
        let f = dir.join("copy.mp4");
        fs::write(&f, b"x").unwrap();
        let sent = |ok: bool| -> Result<(), String> {
            let _file = Passing(f.clone());
            if ok { Ok(()) } else { Err("Upload cancelled".into()) }
        };
        assert!(sent(false).is_err() && !f.exists());
        fs::write(&f, vec![0u8; 100]).unwrap();
        assert!(fits(&f, None) && fits(&f, Some(1_000_111)) && !fits(&f, Some(150)));
        let _ = fs::remove_dir_all(dir);
    }

    fn no_ffmpeg() -> bool {
        hidden("ffmpeg").arg("-version").output().map_or(true, |o| !o.status.success())
    }
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("echo-nomusic-{name}-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }
    /// a clip with seven tracks, each program its own tone; 0 = silent. The desktop has all programs, the mix the desktop and the microphone
    fn clip(dir: &Path, web: f64, music: f64) -> PathBuf {
        let out = dir.join("clip.mp4");
        let tone = |hz: u32, v: f64, n: &str| format!("sine=f={hz}:r=48000:d=4,volume={v},pan=stereo|c0=c0|c1=c0,asplit=3[{n}][{n}d][{n}m]");
        let g = [tone(150, 1.0, "mic"), tone(300, 1.0, "game"), tone(500, 1.0, "voice"), tone(800, web, "web"), tone(1300, music, "music"),
            "[gamed][voiced][webd][musicd]amix=inputs=4:normalize=0[desk]".into(), "[gamem][voicem][webm][musicm][micm]amix=inputs=5:normalize=0[mix]".into(),
            "[micd]anullsink".into()].join(";");
        let mut c = ffmpeg();
        c.args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=4", "-filter_complex", &g, "-map", "0:v"]);
        for t in ["mix", "desk", "mic", "game", "voice", "web", "music"] {
            c.args(["-map", &format!("[{t}]")]);
        }
        assert!(c.args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "160k"]).arg(&out).status().unwrap().success());
        out
    }
    /// how loud a tone is on one of a file's sound tracks
    fn tone(file: &Path, track: u32, hz: u32) -> f64 {
        let o = ffmpeg().args(["-v", "error", "-i"]).arg(file).args(["-map", &format!("0:a:{track}"), "-ac", "1", "-ar", "8000", "-f", "s16le", "-"]).output().unwrap().stdout;
        let v: Vec<f64> = o.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f64).skip(4000).take(16000).collect();
        let w = |f: fn(f64) -> f64| v.iter().enumerate().map(|(i, x)| x * f(i as f64 * hz as f64 * std::f64::consts::TAU / 8000.0)).sum::<f64>();
        w(f64::sin).hypot(w(f64::cos)) * 2.0 / v.len() as f64
    }

    #[test]
    fn the_second_track_has_everything_but_music_and_browser() {
        if no_ffmpeg() { return; }
        let dir = folder("both");
        let (src, up) = (clip(&dir, 0.6, 1.0), dir.join("up.mp4"));
        assert!(beside(&src, &up, &|| false));
        let t = mp4box::sound_tracks(&up);
        assert_eq!((t.len(), t[7].name.as_str(), t[7].heard), (8, NAME, true));
        for hz in [150, 300, 500] {
            let (was, is) = (tone(&up, 0, hz), tone(&up, 7, hz));
            assert!(was > 1000.0 && (is / was - 1.0).abs() < 0.05, "{hz} Hz: {was} and {is}");
        }
        for hz in [800, 1300] {
            assert!(tone(&up, 0, hz) > 500.0 && tone(&up, 7, hz) < 10.0, "{hz} Hz: {} and {}", tone(&up, 0, hz), tone(&up, 7, hz));
        }
        // players start with the mix
        let o = hidden("ffprobe").args(["-v", "error", "-select_streams", "a", "-show_entries", "stream_disposition=default", "-of", "csv=p=0"]).arg(&up).output().unwrap().stdout;
        assert_eq!(String::from_utf8_lossy(&o).split_whitespace().collect::<Vec<_>>(), ["1", "0", "0", "0", "0", "0", "0", "0"]);
        // back from the cloud: its own tracks, the same size and date, and it still plays
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fs::File::options().write(true).open(&up).unwrap().set_modified(old).unwrap();
        let size = fs::metadata(&up).unwrap().len();
        take_out(&up);
        let m = fs::metadata(&up).unwrap();
        assert_eq!((mp4box::sound_tracks(&up).len(), m.len(), m.modified().unwrap()), (7, size, old));
        assert!(tone(&up, 0, 1300) > 500.0);
        let o = ffmpeg().args(["-v", "error", "-i"]).arg(&up).args(["-f", "null", "-"]).output().unwrap();
        assert!(o.status.success() && o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
        // a clip with its own seven tracks is left alone
        take_out(&src);
        assert_eq!(mp4box::sound_tracks(&src).len(), 7);
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_clip_without_such_sound_gets_no_second_track() {
        if no_ffmpeg() { return; }
        let dir = folder("none");
        let src = clip(&dir, 0.0, 0.0);
        let t: Vec<bool> = mp4box::sound_tracks(&src).iter().map(|x| x.heard).collect();
        assert_eq!(t, [true, true, true, true, true, false, false]);
        assert!(filter(&src).is_none() && !beside(&src, &dir.join("up.mp4"), &|| false) && !dir.join("up.mp4").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
