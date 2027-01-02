//! Reading and writing an MP4's index, without ffmpeg (what ffmpeg makes of such a file: prototype-native/src/trim_fast_tests.rs)
use super::*;

/// a track as an MP4 has it, with nothing in it yet
fn like(video: bool, scale: u32) -> Track {
    let kind: &[u8; 4] = if video { b"vide" } else { b"soun" };
    let hdlr = bx(b"hdlr", &[&[0; 8], kind, &[0; 12], b"Game\0"]);
    let mut tkhd = vec![0u8; 84];
    for (o, v) in [(40, 0x10000u32), (56, 0x10000), (72, 0x40000000)] { tkhd[o..o + 4].copy_from_slice(&v.to_be_bytes()); }
    let mut mdhd = vec![0u8; 24];
    mdhd[12..16].copy_from_slice(&scale.to_be_bytes());
    let code: &[u8; 4] = if video { b"avc1" } else { b"mp4a" };
    let stsd = bx(b"stsd", &[&[0; 4], &1u32.to_be_bytes(), &bx(code, &[&[0; 78], &bx(b"avcC", &[&[1, 2, 3]])])]);
    let stbl = bx(b"stbl", &[&stsd]);
    let trak = bx(b"trak", &[&bx(b"tkhd", &[&tkhd]), &bx(b"mdia", &[&bx(b"mdhd", &[&mdhd]), &hdlr, &bx(b"minf", &[&stbl])])]);
    Track { video, name: "Game".into(), codec: *code, scale, trak, stsd, samples: vec![], shift: 0.0, wait: 0.0, turned: false }
}
fn clip() -> Movie {
    let mut mvhd = vec![0u8; 100];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    Movie { size: 0, ftyp: bx(b"ftyp", &[b"isom\0\0\0\0"]), mvhd: bx(b"mvhd", &[&mvhd]), udta: vec![], scale: 1000, tracks: vec![] }
}
fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("echo-mp4cut-{name}-{}.mp4", std::process::id()))
}

#[test]
fn what_is_written_reads_the_same() {
    // pictures of different sizes, every tenth a keyframe, shown a little after they're decoded; a sound that starts hidden
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
    let (mut v, mut a, mut at) = (vec![], vec![], 0u64);
    for i in 0..40i64 {
        let len = 900 + (i as u32 * 37) % 400;
        v.push(Sample { from: 0, at, len, pts: 45_000 + i * 1500 + (i % 3) * 100, dts: 45_000 + i * 1500 - 1500, dur: 1500, key: i % 10 == 0 });
        at += len as u64;
        a.push(Sample { from: 0, at, len: 200, pts: i * 1024 - 1024, dts: i * 1024 - 1024, dur: 1024, key: true });
        at += 200;
    }
    let outs = [(true, 90_000, v.clone()), (false, 48_000, a.clone())].map(|(video, scale, samples)| { let like = like(video, scale); Out { stsd: like.stsd.clone(), like, samples } });
    let out = temp("same");
    write(&clip(), &[Bytes::Memory(&bytes)], &outs, f64::INFINITY, &out, &|_| true).unwrap();
    let m = checked(&out, &[Bytes::Memory(&bytes)], &outs).unwrap();
    for (t, o) in m.tracks.iter().zip(&outs) {
        for (x, y) in t.samples.iter().zip(&o.samples) {
            assert!((t.secs(x.pts) - y.pts as f64 / t.scale as f64).abs() < 0.0006, "{} {}", t.secs(x.pts), y.pts);
        }
    }
    assert!((m.tracks[0].start().unwrap() - 0.5).abs() < 0.0006 && m.tracks[1].start() == Some(0.0) && m.zero() == 0.0);
    // another byte in it = not good
    let mut b = std::fs::read(&out).unwrap();
    let last = b.len() - 1;
    b[last] ^= 1;
    std::fs::write(&out, &b).unwrap();
    assert!(checked(&out, &[Bytes::Memory(&bytes)], &outs).is_err());
    // cut short = it isn't read at all
    std::fs::write(&out, &b[..b.len() - 500]).unwrap();
    assert!(read(&out).is_err());
    let _ = std::fs::remove_file(&out);
}

#[test]
fn a_file_with_zeros_where_pictures_were_is_found_out() {
    let mut bytes = vec![];
    for i in 0..5u8 {
        bytes.extend(20u32.to_be_bytes());
        bytes.extend([i + 1; 20]);
    }
    let like = like(true, 90_000);
    let samples = (0..5).map(|i| Sample { from: 0, at: i as u64 * 24, len: 24, pts: i * 1500, dts: i * 1500, dur: 1500, key: true }).collect();
    let (out, outs) = (temp("zeros"), [Out { stsd: like.stsd.clone(), like, samples }]);
    write(&clip(), &[Bytes::Memory(&bytes)], &outs, f64::INFINITY, &out, &|_| true).unwrap();
    intact(&out).unwrap();
    let mut b = std::fs::read(&out).unwrap();
    let n = b.len();
    b[n - 30..].fill(0);
    std::fs::write(&out, &b).unwrap();
    assert!(intact(&out).is_err());
    // stopped: nothing stays
    assert!(write(&clip(), &[Bytes::Memory(&bytes)], &outs, f64::INFINITY, &out, &|_| false).is_err() && !out.exists());
}

/// A long recording: places behind 4 GB need wide numbers
#[test]
fn the_index_of_a_long_file() {
    let like = like(true, 90_000);
    let o = Out { stsd: like.stsd.clone(), samples: vec![Sample { from: 0, at: 0, len: 10, pts: 0, dts: 0, dur: 1, key: true }], like };
    let t = times(&o).unwrap();
    let b = stbl_box(&o, &t, &[(5 << 32, 1)], true).unwrap();
    let c = down(&b, &(0..b.len()), &[b"stbl", b"co64"]).unwrap();
    assert_eq!(u64_at(&b, c.start + 8), Some(5 << 32));
}

#[test]
fn the_settings_are_changed_in_their_box() {
    let t = like(true, 90_000);
    let new = with_settings(&t.stsd, &bx(b"avcC", &[&[9; 11]])).unwrap();
    assert_eq!(settings(&new, b"avcC").unwrap()[8..], [9; 11]);
    assert_eq!(u32_at(&new, 0), Some(new.len() as u32));
    assert_eq!(boxes(&new, 16..new.len()).unwrap().len(), 1);
}
