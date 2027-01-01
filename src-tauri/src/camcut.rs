//! "Remove my background" (31 Dec 2026, for Huss): a clip's camera gets its cut-out, one more picture that is white where the person is.
//! The player and a copy take it as the camera's shape, so the background can come back at any time.
//!
//! - Made after the clip is saved, never while it is recorded. All of it stays on this PC.
//! - The model is Robust Video Matting (PeterL1n, GPL-3 like Echo), fetched once, 14 MB, checked by its fingerprint. Windows' own machine
//!   learning runs it (Windows.AI.MachineLearning): on the graphics card, or on the processor where that can't.
//! - ffmpeg hands out the camera's pictures and takes the cut-outs. A camera sends its pictures at uneven times and each cut-out has to
//!   have the time of its picture, so they go back in a small Matroska stream written here.

use crate::recorder::{log_line, stopcopy};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use windows::core::{Interface, HSTRING};
use windows::AI::MachineLearning::{LearningModel, LearningModelBinding, LearningModelDevice, LearningModelDeviceKind, LearningModelSession, TensorFloat};

const MODEL: &str = "https://github.com/PeterL1n/RobustVideoMatting/releases/download/v1.0.0/rvm_mobilenetv3_fp32.onnx";
const PRINT: &str = "sha256:88d4531297118f595bf2fd60f6f566aec2e559393802d1f436c380f0cbbd2828";

fn model() -> Result<PathBuf, String> {
    let dir = crate::settings::data_dir().join("camera");
    let f = dir.join("rvm_mobilenetv3_fp32.onnx");
    if !f.exists() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let part = dir.join(format!("rvm-{}.part", std::process::id()));
        crate::recorder::wholefile::download_checked(MODEL, &part, PRINT).map_err(|e| format!("Couldn't download what removes the background ({e})"))?;
        std::fs::rename(&part, &f).map_err(|e| e.to_string())?;
        log_line("camera: the background remover is on this PC now");
    }
    Ok(f)
}

/// Windows' machine learning with the model and what it remembers of the pictures before
struct Cutter {
    session: LearningModelSession,
    memory: Vec<TensorFloat>,
    w: u32,
    h: u32,
}
impl Cutter {
    fn new(file: &Path, w: u32, h: u32, graphics: bool) -> windows::core::Result<Cutter> {
        let model = LearningModel::LoadFromFilePath(&HSTRING::from(file))?;
        let kind = if graphics { LearningModelDeviceKind::DirectXHighPerformance } else { LearningModelDeviceKind::Cpu };
        let session = LearningModelSession::CreateFromModelOnDevice(&model, &LearningModelDevice::Create(kind)?)?;
        let memory = (0..4).map(|_| TensorFloat::CreateFromShapeArrayAndDataArray(&[1, 1, 1, 1], &[0.0])).collect::<Result<_, _>>()?;
        Ok(Cutter { session, memory, w, h })
    }
    /// how much of each pixel is the person, 0..255; `rgb` = the picture, three bytes a pixel
    fn cut(&mut self, rgb: &[u8]) -> windows::core::Result<Vec<u8>> {
        let n = (self.w * self.h) as usize;
        let mut src = vec![0f32; n * 3];
        for (i, p) in rgb.chunks_exact(3).enumerate() {
            for c in 0..3 { src[i + c * n] = p[c] as f32 / 255.0; }
        }
        let bind = LearningModelBinding::CreateFromSession(&self.session)?;
        bind.Bind(&HSTRING::from("src"), &TensorFloat::CreateFromShapeArrayAndDataArray(&[1, 3, self.h as i64, self.w as i64], &src)?)?;
        for (i, m) in self.memory.iter().enumerate() { bind.Bind(&HSTRING::from(format!("r{}i", i + 1)), m)?; }
        // it looks for the person in a smaller picture, about 512 wide, and finds the edge in the big one
        let small = (512f32 / self.w.max(self.h) as f32).min(1.0);
        bind.Bind(&HSTRING::from("downsample_ratio"), &TensorFloat::CreateFromShapeArrayAndDataArray(&[1], &[small])?)?;
        let out = self.session.Evaluate(&bind, &HSTRING::new())?.Outputs()?;
        let get = |k: &str| out.Lookup(&HSTRING::from(k))?.cast::<TensorFloat>();
        self.memory = (1..=4).map(|i| get(&format!("r{i}o"))).collect::<Result<_, _>>()?;
        let mut pha = vec![0f32; n];
        get("pha")?.GetAsVectorView()?.GetMany(0, &mut pha)?;
        // the faint haze far from the person goes, and what is nearly whole is whole
        Ok(pha.iter().map(|p| (((p - 0.06) / 0.88).clamp(0.0, 1.0) * 255.0 + 0.5) as u8).collect())
    }
}

/// a Matroska element: its number, how long it is, what is in it
fn el(id: &[u8], data: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.extend((data.len() as u64 | 1 << 56).to_be_bytes());
    v.extend(data);
    v
}
fn num(id: &[u8], n: u64) -> Vec<u8> { el(id, &n.to_be_bytes()) }
/// a stream of plain grey pictures, its times in tenths of a millisecond
fn mkv_start(w: u32, h: u32) -> Vec<u8> {
    let mut v = el(&[0x1A, 0x45, 0xDF, 0xA3], &el(&[0x42, 0x82], b"matroska"));
    v.extend([0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]); // as long as it gets
    v.extend(el(&[0x15, 0x49, 0xA9, 0x66], &num(&[0x2A, 0xD7, 0xB1], 100_000)));
    let pic = [num(&[0xB0], w as u64), num(&[0xBA], h as u64), el(&[0x2E, 0xB5, 0x24], b"Y800")].concat();
    let track = [num(&[0xD7], 1), num(&[0x73, 0xC5], 1), num(&[0x83], 1), el(&[0x86], b"V_UNCOMPRESSED"), el(&[0xE0], &pic)].concat();
    v.extend(el(&[0x16, 0x54, 0xAE, 0x6B], &el(&[0xAE], &track)));
    v
}
fn mkv_picture(at: u64, grey: &[u8]) -> Vec<u8> {
    let block = [&[0x81, 0, 0, 0x80], grey].concat();
    el(&[0x1F, 0x43, 0xB6, 0x75], &[num(&[0xE7], at), el(&[0xA3], &block)].concat())
}

struct Ends(Child);
impl Drop for Ends {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `clip` with a cut-out of its picture number `cam` (`w` x `h`) as one more picture, into `out`. Everything in it stays as it is.
pub fn cut(clip: &Path, cam: usize, (w, h): (u32, u32), out: &Path, tick: &dyn Fn(f64)) -> Result<(), String> {
    let (w, h) = (w & !1, h & !1);
    let times = times(clip, cam)?;
    let file = model()?;
    let mut read = Ends(crate::recorder::ffmpeg().args(["-v", "error", "-i"]).arg(clip)
        .args(["-map", &format!("0:v:{cam}"), "-fps_mode", "passthrough", "-vf", &format!("scale={w}:{h}"), "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?);
    // the cut-out is the last picture, after the camera; `cam` is the camera, so that's the next one
    let n = cam + 1;
    let mut write = Ends(crate::recorder::ffmpeg().args(["-v", "error", "-y", "-i"]).arg(clip)
        .args(["-itsoffset", &format!("{:.6}", times[0]), "-f", "matroska", "-i", "pipe:0", "-map", "0", "-map", "1:v", "-c", "copy", "-map_metadata", "0"])
        .args([&format!("-c:v:{n}"), "libx264", "-preset", "veryfast", "-crf", "20", "-bf", "0", "-g", "60", "-pix_fmt", "yuv420p", "-fps_mode", "passthrough", "-enc_time_base", "1/10000"])
        .args([&format!("-metadata:s:v:{n}"), &format!("handler_name={}", crate::camera::MASK), &format!("-disposition:v:{n}"), "0", "-movflags", "+faststart"])
        .arg(out).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?);
    let said = write.0.stderr.take().map(|mut e| std::thread::spawn(move || { let mut t = String::new(); let _ = e.read_to_string(&mut t); t }));
    let (mut from, mut to) = (read.0.stdout.take().ok_or("no pipe")?, write.0.stdin.take().ok_or("no pipe")?);
    let made = (|| -> Result<(), String> {
        let t0 = std::time::Instant::now();
        let mut rgb = vec![0u8; (w * h * 3) as usize];
        let mut graphics = true;
        let mut ai: Option<Cutter> = None;
        to.write_all(&mkv_start(w, h)).map_err(|e| e.to_string())?;
        let (mut done, mut somebody) = (0, false);
        for (i, t) in times.iter().enumerate() {
            if stopcopy::now() { return Err(stopcopy::SAID.into()) }
            if from.read_exact(&mut rgb).is_err() { break }
            let grey = loop {
                let got = match &mut ai {
                    Some(c) => c.cut(&rgb),
                    None => Cutter::new(&file, w, h, graphics).and_then(|mut c| { let g = c.cut(&rgb); ai = Some(c); g }),
                };
                match got {
                    Ok(g) => break g,
                    // a graphics card that can't, or that is busy with something else: the processor does the rest
                    Err(e) if graphics => {
                        log_line(&format!("camera: the background is removed without the graphics card ({e})"));
                        (graphics, ai) = (false, None);
                    }
                    Err(e) => return Err(format!("Windows couldn't run what removes the background ({e})")),
                }
            };
            somebody |= grey.iter().filter(|p| **p > 127).count() > grey.len() / 100;
            // never later than its picture, or that one would be shown with the cut-out before
            let at = ((t - times[0]) * 10_000.0 - 3.0).max(0.0) as u64;
            to.write_all(&mkv_picture(at, &grey)).map_err(|e| e.to_string())?;
            done = i + 1;
            tick(done as f64 / times.len() as f64);
        }
        if done == 0 { return Err("the camera's picture can't be read".into()) }
        // all of it would be gone
        if !somebody { return Err("there is no person in the camera's picture".into()) }
        log_line(&format!("camera: background of {done} pictures removed in {:.1} s ({})", t0.elapsed().as_secs_f32(), if graphics { "graphics card" } else { "processor" }));
        Ok(())
    })();
    drop(to);
    let ended = made.and_then(|()| write.0.wait().map_err(|e| e.to_string())).map(|s| s.success());
    drop((read, write));
    let said = said.and_then(|s| s.join().ok()).unwrap_or_default();
    match ended {
        Ok(true) => Ok(()),
        other => {
            let _ = std::fs::remove_file(out);
            Err(other.err().unwrap_or_else(|| said.lines().last().unwrap_or("ffmpeg failed").to_string()))
        }
    }
}

/// when each picture of the camera is shown, in seconds of the clip
fn times(clip: &Path, cam: usize) -> Result<Vec<f64>, String> {
    let o = crate::recorder::ffprobe().args(["-v", "error", "-select_streams", &format!("v:{cam}"), "-show_entries", "packet=pts_time", "-of", "csv=p=0"]).arg(clip)
        .stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    let mut t: Vec<f64> = String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().trim_end_matches(',').parse().ok()).collect();
    t.sort_by(f64::total_cmp);
    if t.is_empty() { Err("the camera's picture can't be read".into()) } else { Ok(t) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The times go through ffmpeg as they were: uneven ones too
    #[test]
    fn grey_pictures_keep_their_times() {
        let mut v = mkv_start(4, 2);
        for (at, g) in [(0u64, 0u8), (667, 128), (900, 255)] { v.extend(mkv_picture(at, &[g; 8])); }
        let f = std::env::temp_dir().join(format!("echo-grey-{}.mkv", std::process::id()));
        std::fs::write(&f, v).unwrap();
        let o = std::process::Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&f).args(["-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "gray", "-"]).output();
        let t = std::process::Command::new("ffprobe").args(["-v", "error", "-show_entries", "packet=pts_time", "-of", "csv=p=0"]).arg(&f).output();
        let _ = std::fs::remove_file(&f);
        let (Ok(o), Ok(t)) = (o, t) else { return };
        assert_eq!(o.stdout, [[0u8; 8], [128; 8], [255; 8]].concat(), "{}", String::from_utf8_lossy(&o.stderr));
        let t: Vec<f64> = String::from_utf8_lossy(&t.stdout).lines().filter_map(|l| l.trim_end_matches(',').parse().ok()).collect();
        assert!(t.len() == 3 && (t[1] - 0.0667).abs() < 1e-3 && (t[2] - 0.09).abs() < 1e-3, "{t:?}");
    }

    /// ECHO_CUT_CLIP = a clip with a person in its camera (its second picture), ECHO_CUT_OUT = where the one with the cut-out goes
    #[test]
    fn a_real_person_is_cut_out() {
        let (Ok(src), Ok(out)) = (std::env::var("ECHO_CUT_CLIP"), std::env::var("ECHO_CUT_OUT")) else { return };
        let t0 = std::time::Instant::now();
        cut(Path::new(&src), 1, (1280, 720), Path::new(&out), &|_| {}).unwrap();
        println!("{:.1} s for {} pictures", t0.elapsed().as_secs_f32(), times(Path::new(&src), 1).unwrap().len());
        let (a, b) = (times(Path::new(&out), 1).unwrap(), times(Path::new(&out), 2).unwrap());
        assert!(a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| *b <= a + 1e-4 && a - b < 0.002), "{:?} {:?}", &a[..4], &b[..4]);
    }
}
