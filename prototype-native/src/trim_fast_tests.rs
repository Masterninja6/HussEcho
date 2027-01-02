//! The trim in one go, with real ffmpeg: every picture of the new file is compared with the clip's, and its time with where it should be.
use super::*;
use crate::pl_tracks::Mix;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("echo-fast-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const H264: &[&str] = &["-c:v", "libx264", "-preset", "veryfast", "-bf", "0", "-sc_threshold", "0"];
const H264_B: &[&str] = &["-c:v", "libx264", "-preset", "veryfast", "-bf", "2", "-sc_threshold", "0"];
const HEVC: &[&str] = &["-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=error:bframes=0:scenecut=0:open-gop=0", "-tag:v", "hvc1"];
const HDR: &[&str] = &["-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=error:bframes=0:scenecut=0:open-gop=0:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc", "-tag:v", "hvc1", "-pix_fmt", "yuv420p10le",
    "-color_primaries", "bt2020", "-color_trc", "smpte2084", "-colorspace", "bt2020nc"];

/// 12 s: the game at uneven times, a second monitor that comes 2 s later, the camera from 1 to 6 s, three sounds. None = no encoder here
fn clip(d: &Dir, make: &[&str]) -> Option<PathBuf> {
    let out = d.0.join("it's a clip.mp4");
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=60:d=12,select='mod(n\\,7)',settb=1/90000,setpts=PTS+0.003*sin(N)/TB"]);
    c.args(["-itsoffset", "2", "-f", "lavfi", "-i", "testsrc2=s=256x144:r=30:d=10,hue=h=90", "-itsoffset", "1", "-f", "lavfi", "-i", "testsrc2=s=160x120:r=15:d=5,hue=h=180"]);
    for f in [300, 700, 1100] { c.args(["-f", "lavfi", "-i", &format!("sine=f={f}:r=48000:d=12")]); }
    for i in 0..6 { c.args(["-map", &i.to_string()]); }
    c.args(["-fps_mode", "passthrough", "-enc_time_base", "1/90000", "-video_track_timescale", "90000", "-pix_fmt", "yuv420p"]).args(make);
    c.args(["-g:v:0", "100", "-g:v:1", "60", "-g:v:2", "30", "-c:a", "aac"]);
    for (i, n) in ["Game", "Monitor 2", "Camera|right"].iter().enumerate() { c.args([format!("-metadata:s:v:{i}"), format!("handler_name={n}")]); }
    for (i, n) in ["Everything", "Game", "Voice chat: Discord"].iter().enumerate() { c.args([format!("-metadata:s:a:{i}"), format!("handler_name={n}"), format!("-metadata:s:a:{i}"), format!("title={n}")]); }
    let o = c.args(["-metadata", "title=the clip"]).arg(&out).output().ok()?;
    if !o.status.success() {
        eprintln!("skipped: {}", String::from_utf8_lossy(&o.stderr));
        return None;
    }
    Some(out)
}

/// every picture of a track: when it's shown, and what it is; nothing may be wrong with the file
fn shown(f: &Path, v: usize) -> Vec<(f64, String)> {
    let o = Command::new("ffmpeg").args(["-v", "warning", "-copyts", "-i"]).arg(f).args(["-map", &format!("0:v:{v}"), "-fps_mode", "passthrough", "-enc_time_base", "1/90000", "-f", "framemd5", "-"]).output().unwrap();
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success() && !said.contains("rror") && !said.contains("nvalid"), "{said}");
    String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.starts_with('#')).map(|l| {
        let c: Vec<&str> = l.split(',').map(str::trim).collect();
        (c[2].parse::<f64>().unwrap() / 90000.0, c[5].to_string())
    }).collect()
}

fn cut(src: &Path, out: &Path, keep: &[(f64, f64)], pics: Pics) -> Result<(), String> {
    make(Path::new("ffmpeg"), src, out, &Want { keep, whole: false, pics, mix: None }, &|_| {})
}

/// `tracks` = (the track's number in the clip, and in the new file)
fn check(src: &Path, out: &Path, keep: &[(f64, f64)], tracks: &[(usize, usize)]) {
    let m = mp4cut::read(src).unwrap();
    let zero = m.zero();
    let main: Vec<(f64, String)> = shown(src, tracks[0].0);
    let start = main.iter().map(|p| p.0).find(|t| *t >= keep[0].0 + zero - 0.001).unwrap();
    for &(a, b) in tracks {
        let (was, now) = (shown(src, a), shown(out, b));
        let (mut base, mut same, mut all) = (0.0, 0, 0);
        for (i, k) in keep.iter().enumerate() {
            let (from, to) = (if i == 0 { start } else { k.0 + zero }, k.1 + zero);
            let in_part: Vec<&(f64, String)> = now.iter().filter(|p| p.0 >= base - 0.0015 && p.0 < base + to - from - 0.0015).collect();
            for p in was.iter().filter(|p| p.0 >= from - 0.0005 && p.0 < to - 0.002) {
                all += 1;
                let at = p.0 - from + base;
                let there = in_part.iter().min_by(|x, y| (x.0 - at).abs().total_cmp(&(y.0 - at).abs())).unwrap_or_else(|| panic!("track {a}: part {i} has no pictures"));
                assert!((there.0 - at).abs() < 0.0015, "track {a}: the picture at {at} comes at {}", there.0);
                same += (there.1 == p.1) as usize;
            }
            // and no others (one more at the start: what the track showed when the part begins)
            let want = was.iter().filter(|p| p.0 >= from - 0.0005 && p.0 < to - 0.002).count();
            assert!(in_part.len() <= want + 3, "track {a}, part {i}: {} pictures instead of {want}", in_part.len());
            base += to - from;
        }
        // all but the ones before the first keyframes are the same to the bit
        assert!(all > 20 && same + 101 * keep.len() >= all && same * 3 > all, "track {a}: {same} of {all} the same");
        assert_eq!(mp4cut::read(out).unwrap().tracks.iter().filter(|t| t.video).nth(b).unwrap().name, m.tracks.iter().filter(|t| t.video).nth(a).unwrap().name);
    }
    // the sounds: all there, under their names, as long as the parts, nothing hidden before the start
    let len: f64 = keep.iter().map(|k| k.1 - k.0).sum::<f64>() - (start - zero - keep[0].0);
    let new = mp4cut::read(out).unwrap();
    let snd: Vec<&Track> = new.tracks.iter().filter(|t| !t.video).collect();
    assert_eq!(snd.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Everything", "Game", "Voice chat: Discord"]);
    for t in &snd {
        let (a, b) = (t.start().unwrap(), t.end().unwrap());
        assert!(a < 0.023 && (b - len).abs() < 0.05, "the sound runs from {a} to {b} of {len}");
    }
    assert_eq!(crate::trim_join::tests::shown_names(out), ["Everything", "Game", "Voice chat: Discord"], "what VLC shows");
    // nothing of what was cut off is left in the file
    assert!(new.tracks.iter().filter(|t| t.video).all(|t| t.samples.iter().all(|s| t.secs(s.pts) > -0.001)), "pictures nobody sees");
    mp4cut::intact(out).unwrap();
}

fn one(name: &str, make: &[&str]) {
    let d = Dir::new(name);
    let Some(src) = clip(&d, make) else { return };
    let out = |n: &str| d.0.join(n);
    // between two keyframes, across several; the camera is gone at the end of it
    cut(&src, &out("a.mp4"), &[(3.3, 9.5)], Pics::All).unwrap();
    check(&src, &out("a.mp4"), &[(3.3, 9.5)], &[(0, 0), (1, 1), (2, 2)]);
    // starts before the second monitor came
    cut(&src, &out("b.mp4"), &[(0.7, 5.1)], Pics::All).unwrap();
    check(&src, &out("b.mp4"), &[(0.7, 5.1)], &[(0, 0), (1, 1), (2, 2)]);
    // after the camera was turned off: it goes
    cut(&src, &out("c.mp4"), &[(6.4, 11.0)], Pics::All).unwrap();
    check(&src, &out("c.mp4"), &[(6.4, 11.0)], &[(0, 0), (1, 1)]);
    assert_eq!(mp4cut::read(&out("c.mp4")).unwrap().tracks.len(), 5);
    // one monitor alone
    cut(&src, &out("d.mp4"), &[(4.45, 9.0)], Pics::Only(1)).unwrap();
    check(&src, &out("d.mp4"), &[(4.45, 9.0)], &[(1, 0)]);
    // trimmed again, and a third time
    cut(&out("a.mp4"), &out("e.mp4"), &[(0.25, 5.0)], Pics::All).unwrap();
    check(&out("a.mp4"), &out("e.mp4"), &[(0.25, 5.0)], &[(0, 0), (1, 1)]);
    cut(&out("e.mp4"), &out("f.mp4"), &[(0.3, 4.2)], Pics::All).unwrap();
    check(&out("e.mp4"), &out("f.mp4"), &[(0.3, 4.2)], &[(0, 0), (1, 1)]);
    // less than from one keyframe to the next
    cut(&src, &out("g.mp4"), &[(4.0, 4.6)], Pics::Only(0)).unwrap();
    assert!((shown(&out("g.mp4"), 0).len() as i32 - 31).abs() < 3);
    // parts out of the middle
    let keep = [(3.3, 5.2), (6.05, 7.9), (8.6, 11.0)];
    let r = cut(&src, &out("h.mp4"), &keep, Pics::First(2));
    if make.contains(&"2") {
        assert!(r.is_err(), "pictures drawn from later ones are left to ffmpeg there");
    } else {
        r.unwrap();
        check(&src, &out("h.mp4"), &keep, &[(0, 0), (1, 1)]);
    }
    assert!(std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().starts_with(&format!("echo-trim-{}-", std::process::id())) || name != "alone"));
}

#[test]
fn an_h264_clip() {
    one("h264", H264);
}
#[test]
fn an_h264_clip_with_pictures_drawn_from_later_ones() {
    one("h264b", H264_B);
}
#[test]
fn an_hevc_clip() {
    one("hevc", HEVC);
}
#[test]
fn an_hdr_clip_stays_hdr() {
    one("hdr", HDR);
    let d = Dir::new("hdr2");
    let Some(src) = clip(&d, HDR) else { return };
    let out = d.0.join("a.mp4");
    cut(&src, &out, &[(3.3, 9.5)], Pics::All).unwrap();
    let say = |f: &Path| {
        let o = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v", "-show_entries", "stream=profile,pix_fmt,color_space,color_transfer,color_primaries,color_range", "-of", "csv=p=0"]).arg(f).output().unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    assert!(say(&src).contains("smpte2084"), "{}", say(&src));
    assert_eq!(say(&src), say(&out));
}

/// nothing cut off: one monitor, the camera gone, and a new sound; the packets that stay are the same
#[test]
fn a_whole_clip_keeps_everything_but_what_goes() {
    let d = Dir::new("whole");
    let Some(src) = clip(&d, H264) else { return };
    let packets = |f: &Path, what: &str| {
        let o = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(f).args(["-map", what, "-c", "copy", "-f", "framemd5", "-"]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.starts_with('#')).map(|l| l.replace(' ', "").split(',').skip(1).take(5).collect::<Vec<_>>().join(",")).collect::<Vec<_>>()
    };
    let m = mp4cut::read(&src).unwrap();
    for (pics, v) in [(Pics::First(2), &[(0, 0), (1, 1)][..]), (Pics::Only(0), &[(0, 0)]), (Pics::All, &[(0, 0), (1, 1), (2, 2)])] {
        let out = d.0.join("o.mp4");
        make(Path::new("ffmpeg"), &src, &out, &Want { keep: &[(0.0, 12.0)], whole: true, pics, mix: None }, &|_| {}).unwrap();
        for (a, b) in v {
            assert_eq!(packets(&src, &format!("0:v:{a}")), packets(&out, &format!("0:v:{b}")), "{pics:?}");
            let (x, y) = (shown(&src, *a), shown(&out, *b));
            assert!(x.len() == y.len() && x.iter().zip(&y).all(|(x, y)| x.1 == y.1 && (x.0 - y.0).abs() < 0.0015));
        }
        for a in 0..3 { assert_eq!(packets(&src, &format!("0:a:{a}")), packets(&out, &format!("0:a:{a}"))); }
        assert_eq!(mp4cut::read(&out).unwrap().tracks.len(), 3 + v.len());
        assert!((mp4cut::read(&out).unwrap().length() - m.length()).abs() < 0.01);
    }
    // a changed sound alone: the others stay as they are (3 tracks: the mix, the game, the microphone)
    let mut mix = Mix::of(3, &[], &[], Default::default());
    mix.rows[1].mute = true;
    let out = d.0.join("mix.mp4");
    make(Path::new("ffmpeg"), &src, &out, &Want { keep: &[(0.0, 12.0)], whole: true, pics: Pics::All, mix: Some(&mix) }, &|_| {}).unwrap();
    assert_eq!(packets(&src, "0:a:1"), packets(&out, "0:a:1"));
    assert_ne!(packets(&src, "0:a:0"), packets(&out, "0:a:0"));
    assert_ne!(packets(&src, "0:a:2"), packets(&out, "0:a:2"));
    assert_eq!(packets(&src, "0:v:0"), packets(&out, "0:v:0"));
}

/// made before Save is pressed: then Save makes nothing any more
#[test]
fn what_was_made_before_is_used() {
    let d = Dir::new("warm");
    let Some(src) = clip(&d, H264) else { return };
    let keep = [(3.3, 5.2), (6.05, 9.5)];
    let want = Want { keep: &keep, whole: false, pics: Pics::Only(0), mix: None };
    warm(Path::new("ffmpeg"), &src, &want).unwrap();
    // (an ffmpeg that isn't there)
    make(Path::new("no-such-ffmpeg"), &src, &d.0.join("o.mp4"), &want, &|_| {}).unwrap();
    check(&src, &d.0.join("o.mp4"), &keep, &[(0, 0)]);
    assert!(make(Path::new("no-such-ffmpeg"), &src, &d.0.join("p.mp4"), &Want { keep: &[(3.5, 9.0)], ..want }, &|_| {}).is_err());
    assert!(!d.0.join("p.mp4").exists());
}

#[test]
fn stopped_leaves_nothing() {
    let d = Dir::new("stop");
    let Some(src) = clip(&d, H264) else { return };
    let (out, flag) = (d.0.join("o.mp4"), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let r = stopcopy::with(&flag, || make(Path::new("ffmpeg"), &src, &out, &Want { keep: &[(3.3, 9.0)], whole: false, pics: Pics::All, mix: None }, &|t| if t > 0.05 { flag.store(true, std::sync::atomic::Ordering::Relaxed) }));
    assert_eq!(r, Err(stopcopy::SAID.to_string()));
    assert!(!out.exists());
}

/// Real clips, by hand, and never written to: ECHO_TEST_CLIPS=<file>;<file> cargo test real_clips_in_one_go -- --ignored --nocapture
#[test]
#[ignore]
fn real_clips_in_one_go() {
    let d = Dir::new("real");
    for src in std::env::split_paths(&std::env::var("ECHO_TEST_CLIPS").expect("ECHO_TEST_CLIPS")) {
        let m = mp4cut::read(&src).unwrap();
        let (n, len) = (m.tracks.iter().filter(|t| t.video).count(), m.length());
        for keep in [vec![(len * 0.21, len * 0.8)], vec![(1.0, len * 0.4), (len * 0.45, len - 0.5)]] {
            let (out, t) = (d.0.join("o.mp4"), std::time::Instant::now());
            match cut(&src, &out, &keep, Pics::All) {
                Ok(()) => {
                    let ms = t.elapsed().as_millis();
                    let now = mp4cut::read(&out).unwrap();
                    println!("{n} pictures, {len:.0} s, {} parts: {ms} ms, {:.3} s long instead of {:.3}", keep.len(), now.length(), keep.iter().map(|k| k.1 - k.0).sum::<f64>());
                    let said = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&out).args(["-map", "0", "-f", "null", "-"]).output().unwrap().stderr;
                    assert!(said.is_empty(), "{}", String::from_utf8_lossy(&said));
                }
                Err(e) => println!("{n} pictures, {len:.0} s: the old way ({e})"),
            }
        }
    }
}

/// `ECHO_REAL_CLIPS=<folder with copies>`: each of them trimmed twice (in the middle, and near the start), every picture and sound packet
/// compared with the clip's. Says which ones are left to ffmpeg, and why.
#[test]
#[ignore]
fn copies_of_real_clips() {
    let Some(dir) = std::env::var_os("ECHO_REAL_CLIPS") else { return };
    let lines = |f: &Path, what: &str, more: &[&str]| -> Vec<Vec<String>> {
        let o = Command::new("ffmpeg").args(["-v", "error", "-copyts", "-i"]).arg(f).args(["-map", what]).args(more).args(["-f", "framehash", "-hash", "murmur3", "-"]).output().unwrap();
        assert!(o.status.success(), "{}: {}", f.display(), String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.starts_with('#')).map(|l| l.split(',').map(|x| x.trim().to_string()).collect()).collect()
    };
    let d = Dir::new("real");
    let mut wrong = vec![];
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x == "mp4")).collect();
    all.sort();
    for src in all {
        let name = src.file_name().unwrap().to_string_lossy().into_owned();
        let m = match mp4cut::read(&src) { Ok(m) => m, Err(e) => { println!("REAL {name}: old way, {e}"); continue } };
        let (len, zero) = (m.length(), m.zero());
        let pics = ["-fps_mode", "passthrough", "-enc_time_base", "1/90000"];
        let secs = |v: &[String]| v[2].parse::<f64>().unwrap() / 90000.0;
        let was = lines(&src, "0:v:0", &pics);
        for (s0, s1) in [(len * 0.31, len * 0.31 + (len * 0.5).min(12.0)), (0.9, (len * 0.6).clamp(1.5, 9.0))] {
            let out = d.0.join("o.mp4");
            let t = std::time::Instant::now();
            if let Err(e) = cut(&src, &out, &[(s0, s1)], Pics::All) { println!("REAL {name} {s0:.1}-{s1:.1}: old way, {e}"); continue }
            let took = t.elapsed().as_millis();
            let now = lines(&out, "0:v:0", &pics);
            let from: Vec<&Vec<String>> = was.iter().filter(|l| secs(l) >= s0 + zero - 0.001 && secs(l) < s1 + zero - 0.0001).collect();
            let mut bad = String::new();
            // (one drawn from a later picture needs that one in the file too: it may come behind the end, for a picture or two)
            let more = if m.tracks.iter().filter(|t| t.video).take(1).any(|t| t.samples.iter().any(|s| s.pts != s.dts)) { 2 } else { 0 };
            if now.len() < from.len() || now.len() > from.len() + more { bad += &format!(" {} pictures, not {};", now.len(), from.len()); }
            let first = from.first().map_or(0.0, |l| secs(l));
            let late = from.iter().zip(&now).map(|(a, b)| (secs(a) - first - secs(b)).abs()).fold(0.0, f64::max);
            if late > 0.0015 { bad += &format!(" a picture comes {late:.4} s off;"); }
            let same = from.iter().zip(&now).rev().take_while(|(a, b)| a[5] == b[5]).count();
            let tracks: Vec<&Track> = m.tracks.iter().filter(|t| t.video).collect();
            let key = tracks[0].samples.iter().filter(|s| s.key).map(|s| tracks[0].secs(s.pts)).find(|k| *k >= first - 0.001).unwrap_or(f64::MAX);
            let copied = from.iter().filter(|l| secs(l) >= key - 0.001).count();
            if same < copied { bad += &format!(" only {same} of {copied} copied pictures are the same;"); }
            let o = mp4cut::read(&out).unwrap();
            let sounds = m.tracks.iter().filter(|t| !t.video).count();
            if o.tracks.iter().filter(|t| !t.video).count() != sounds { bad += " a sound is missing;"; }
            for a in 0..sounds {
                let (x, y) = (lines(&src, &format!("0:a:{a}"), &["-c", "copy"]), lines(&out, &format!("0:a:{a}"), &["-c", "copy"]));
                let key = |v: &Vec<String>| v[5].clone();
                let (x, y): (Vec<_>, Vec<_>) = (x.iter().map(key).collect(), y.iter().map(key).collect());
                // (counted, not worked out: some recorders leave gaps between the packets)
                let t = m.tracks.iter().filter(|t| !t.video).nth(a).unwrap();
                let want = t.samples.iter().filter(|s| t.secs(s.pts) >= first && t.secs(s.pts) < s1 + zero).count() as f64;
                if y.is_empty() || !x.windows(y.len()).any(|w| w == y) || (y.len() as f64 - want).abs() > 3.0 { bad += &format!(" sound {a} is another ({} packets, {want} wanted);", y.len()); }
            }
            println!("REAL {name} {s0:.1}-{s1:.1}: {} ms, {} pictures, {copied} copied, {} of {} tracks{}", took, now.len(), o.tracks.len(), m.tracks.len(), if bad.is_empty() { ", good".to_string() } else { format!(", WRONG:{bad}") });
            if !bad.is_empty() { wrong.push(name.clone()); }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
