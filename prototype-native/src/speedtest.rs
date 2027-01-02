//! How long the things somebody waits for take. Not part of the normal tests: `cargo test --release speed_ -- --ignored --nocapture`,
//! with a clip made up here in the shape of a real one (the game, a second monitor, the camera, seven sounds).
use std::path::{Path, PathBuf};
use std::time::Instant;

/// 62 s at 60 pictures a second, a keyframe every 2 s and no B-frames, like Echo's own encoder writes them
pub fn clip() -> PathBuf {
    let secs = std::env::var("ECHO_SPEED_SECS").unwrap_or_else(|_| "62".into());
    let codec = std::env::var("ECHO_SPEED_CODEC").unwrap_or_else(|_| "h264".into());
    let out = std::env::temp_dir().join(format!("echo-speed-{codec}-{secs}.mp4"));
    if out.exists() { return out; }
    let mut c = std::process::Command::new("ffmpeg");
    c.args(["-v", "error", "-y"]);
    for (size, fps) in [("1920x1080", 60), ("1280x720", 60), ("1280x720", 15)] {
        c.args(["-f", "lavfi", "-i", &format!("testsrc2=s={size}:r={fps}:d={secs},noise=alls=12:allf=t")]);
    }
    for i in 0..7 {
        c.args(["-f", "lavfi", "-i", &format!("sine=f={}:r=48000:d={secs},aformat=channel_layouts=stereo", 220 + 110 * i)]);
    }
    for i in 0..10 { c.args(["-map", &i.to_string()]); }
    c.args(if codec == "hevc" { ["-c:v", "libx265", "-tag:v", "hvc1", "-x265-params", "bframes=0:scenecut=0:open-gop=0:log-level=error"].as_slice() } else { ["-c:v", "libx264", "-bf", "0", "-sc_threshold", "0"].as_slice() });
    c.args(["-preset", "ultrafast", "-pix_fmt", "yuv420p", "-b:v:0", "12M", "-b:v:1", "5M", "-b:v:2", "2M", "-g:v:0", "120", "-g:v:1", "120", "-g:v:2", "30", "-c:a", "aac", "-b:a", "160k"]);
    for (i, n) in ["Game", "Monitor 2", "Camera"].iter().enumerate() { c.args([format!("-metadata:s:v:{i}"), format!("handler_name={n}")]); }
    assert!(c.args(["-movflags", "+faststart"]).arg(&out).status().unwrap().success());
    out
}

pub fn timed<T>(what: &str, n: usize, mut f: impl FnMut() -> T) -> T {
    let mut ms = vec![];
    let mut r = None;
    for _ in 0..n {
        let t = Instant::now();
        r = Some(f());
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    ms.sort_by(f64::total_cmp);
    println!("SPEED {what}: middle {:.1} ms, best {:.1}, worst {:.1} ({n} times)", ms[n / 2], ms[0], ms[n - 1]);
    r.unwrap()
}

#[test]
#[ignore]
fn speed_trim() {
    let (ff, src) = (Path::new("ffmpeg"), clip());
    let out = src.with_extension("trimmed.mp4");
    println!("SPEED clip: {:.0} MB", std::fs::metadata(&src).unwrap().len() as f64 / 1e6);
    let _ = std::fs::read(&src); // a clip that is open in the player is in Windows' memory already
    for (what, s0, s1) in [("between two keyframes, 40 s", 5.3, 45.3), ("just after a keyframe, 40 s", 4.05, 44.05), ("on a keyframe, 40 s", 4.0, 44.0)] {
        timed(&format!("trim {what}"), 3, || crate::pl_actions::encode_trim(ff, &src, s0, s1, &[(s0, s1)], false, 62.0, &out, &|_| {}).unwrap());
    }
    // what Save does round it
    timed("checks round Save", 3, || {
        crate::pl_mons::inspect(ff, &src).unwrap();
        crate::pl_mons::inspect(ff, &out).unwrap();
    });
    let jpg = out.with_extension("jpg");
    timed("card picture, length and big picture", 3, || {
        assert!(std::process::Command::new(ff).args(["-v", "error", "-y", "-ss", "0.5", "-i"]).arg(&out).args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"]).arg(&jpg).status().unwrap().success());
        crate::pl_media::duration(ff, &out).unwrap();
        let hi = crate::library::card_hi_path(&jpg);
        let _ = std::fs::remove_file(&hi);
        crate::library::make_card_hi(&out, &jpg, &hi)
    });
    timed("cut out of the middle, 40 s", 1, || crate::pl_actions::encode_trim(ff, &src, 4.0, 45.3, &[(4.0, 20.5), (21.8, 45.3)], true, 62.0, &out, &|_| {}).unwrap());
}
