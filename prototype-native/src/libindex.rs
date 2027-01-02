//! The library as Echo saw it last, kept in Echo's own folder on the system drive: name, size, date and length of every clip. At the next start
//! the library is there from it at once, while the clips folder is read on a worker behind it (a big library on a hard disk took seconds: each
//! clip's length is a little file of its own). What differs by then is put right (`LibModel::settle`). Only a copy of what the clips folder says:
//! with it missing, broken or from another folder, everything is read as before. No window here.
use crate::library::{clip_of, Clip};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const HEAD: &str = "echo library 1";
/// a clip in the list: size, date (ns since 1970), length
pub type Seen = (u64, u64, Option<f64>);

pub fn file() -> PathBuf {
    echo_core::settings::data_dir().join("library-index.tsv")
}

pub fn ns(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

/// The list kept for `root`, in its order; None = there is none
pub fn read(at: &Path, root: &Path) -> Option<Vec<(String, Seen)>> {
    let t = std::fs::read_to_string(at).ok()?;
    // cut off in the middle (the PC lost its power): the last line says how many there are
    let mut lines = t.lines();
    if lines.next()? != HEAD || lines.next()? != root.to_str()? {
        return None;
    }
    let n: usize = t.ends_with('\n').then(|| t.lines().next_back())??.strip_prefix("end ")?.parse().ok()?;
    let mut v = Vec::with_capacity(n);
    for l in lines.take(n) {
        let mut p = l.split('\t');
        let (rel, size, time, dur) = (p.next()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?);
        v.push((rel.to_string(), (size, time, dur.parse().ok())));
    }
    (v.len() == n).then_some(v)
}

/// The library of the last time, newest first
pub fn clips(at: &Path, root: &Path) -> Vec<Clip> {
    let thumbs = root.join(".thumbs");
    read(at, root).unwrap_or_default().into_iter().filter_map(|(rel, (size, time, dur))| {
        let folder = rel.rsplit_once('/').map_or("", |r| r.0);
        // put together as Windows gives it, or the clip found in the folder would be another one
        let p = rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part));
        clip_of(&p, folder, &thumbs, size, SystemTime::UNIX_EPOCH + Duration::from_nanos(time), dur)
    }).collect()
}

/// What is known of each clip already, so its length isn't read again while it is the same file
pub fn known(at: &Path, root: &Path) -> HashMap<String, Seen> {
    read(at, root).unwrap_or_default().into_iter().collect()
}

pub fn rel_of(folder: &str, p: &Path) -> String {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if folder.is_empty() { name } else { format!("{folder}/{name}") }
}

/// The text of the list
pub fn text<'a>(root: &Path, clips: impl Iterator<Item = &'a Clip>) -> Option<String> {
    let mut t = format!("{HEAD}\n{}\n", root.to_str()?);
    let mut n = 0;
    for c in clips.filter(|c| c.cloud.is_none() && !c.gone.get()) {
        let rel = rel_of(&c.folder, &c.path);
        // (a name with a line break in it, on Linux: that one is read from the folder)
        if rel.contains(['\t', '\n', '\r', '\u{FFFD}']) { continue; }
        t += &format!("{rel}\t{}\t{}\t{}\n", c.size, ns(c.mtime), c.dur.map(|d| d.to_string()).unwrap_or_default());
        n += 1;
    }
    Some(t + &format!("end {n}\n"))
}

/// Writes the list when it isn't what's there already
pub fn keep(at: &Path, text: &str) {
    if std::fs::read(at).is_ok_and(|old| old == text.as_bytes()) { return; }
    let _ = crate::library::write_atomic(at, text);
}

/// The list for the next start, from the library as it is now (on a worker)
pub fn keep_later(root: &Path, lib: &crate::library::LibModel) {
    let all = lib.all();
    let Some(t) = text(root, all.iter().map(|c| &**c)) else { return };
    std::thread::spawn(move || keep(&file(), &t));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("echo-libindex-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("clips/FiveM/Heists")).unwrap();
        std::fs::create_dir_all(d.join("clips/.thumbs")).unwrap();
        d
    }

    #[test]
    fn the_library_of_the_last_time_is_the_same_library() {
        let d = place("same");
        let root = d.join("clips");
        std::fs::write(root.join("Clip 2026-12-01 10-00-00 (Echo).mp4"), b"1").unwrap();
        std::fs::write(root.join("FiveM/Heists/FiveM 2026-12-02 10-00-00 (Echo) (edit).mp4"), b"22").unwrap();
        std::fs::write(root.join(".thumbs/Clip 2026-12-01 10-00-00 (Echo).dur"), "61.25").unwrap();
        let real = crate::library::scan_with(&root, &HashMap::new());
        assert_eq!(real.len(), 2);
        let at = d.join("list.tsv");
        assert!(clips(&at, &root).is_empty(), "none kept yet");
        keep(&at, &text(&root, real.iter()).unwrap());
        let kept = clips(&at, &root);
        let all = |v: &[Clip]| v.iter().map(|c| (c.path.clone(), c.name.clone(), c.folder.clone(), c.game.clone(), c.shown.clone(), c.mtime, c.secs, c.size, c.dur, c.edited)).collect::<Vec<_>>();
        assert_eq!(all(&kept), all(&real));
        assert_eq!(kept.iter().find(|c| c.folder.is_empty()).unwrap().dur, Some(61.25));
        // the length comes from the list while the file is the same one, and from the folder when it isn't
        std::fs::write(root.join(".thumbs/Clip 2026-12-01 10-00-00 (Echo).dur"), "5").unwrap();
        let dur = |v: &[Clip]| v.iter().find(|c| c.folder.is_empty()).unwrap().dur;
        assert_eq!(dur(&crate::library::scan_with(&root, &known(&at, &root))), Some(61.25));
        std::fs::write(root.join("Clip 2026-12-01 10-00-00 (Echo).mp4"), b"changed").unwrap();
        assert_eq!(dur(&crate::library::scan_with(&root, &known(&at, &root))), Some(5.0));
        // another folder's list, a cut-off one and a broken one are none
        assert!(read(&at, &d).is_none());
        let t = std::fs::read_to_string(&at).unwrap();
        for bad in [&t[..t.len() - 3], &t[..t.len() / 2], "", "echo library 1\n"] {
            std::fs::write(&at, bad).unwrap();
            assert!(read(&at, &root).is_none(), "{bad:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_changed_since_is_put_right() {
        let d = place("settle");
        let root = d.join("clips");
        for n in ["a", "b", "c"] { std::fs::write(root.join(format!("{n}.mp4")), n).unwrap(); }
        let at = d.join("list.tsv");
        keep(&at, &text(&root, crate::library::scan_with(&root, &HashMap::new()).iter()).unwrap());
        std::fs::remove_file(root.join("a.mp4")).unwrap();
        std::fs::write(root.join("b.mp4"), "longer").unwrap();
        std::fs::write(root.join("new.mp4"), "n").unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let lib = crate::library::LibModel::new(clips(&at, &root), root.join(".thumbs"), tx);
        assert_eq!(lib.all().len(), 3);
        let c = lib.index_of_path(&root.join("c.mp4"));
        assert!(lib.settle(crate::library::scan_with(&root, &known(&at, &root))));
        let mut now: Vec<_> = lib.all().iter().map(|c| (c.name.clone(), c.size)).collect();
        now.sort();
        assert_eq!(now, [("b".to_string(), 6), ("c".to_string(), 1), ("new".to_string(), 1)]);
        assert_eq!(lib.index_of_path(&root.join("c.mp4")), c, "a clip keeps its number: a player may have it open");
        assert!(!lib.settle(crate::library::scan_with(&root, &HashMap::new())), "nothing new: nothing is drawn again");
        let _ = std::fs::remove_dir_all(&d);
    }
}
