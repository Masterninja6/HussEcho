//! A clip that came in from another app as a link: one video on the drive with a name in both apps' folders (the app's
//! importrun.rs). It takes no room of its own, and Windows gives it the video's old creation date. So the day it came in is noted
//! next to its picture, `<name>.came` in .thumbs. Without that note "delete clips older than 30 days" would take a whole import
//! at its next run, and the Storage limit would throw away clips that free nothing.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// the note of the clip `p`: in the clips folder's .thumbs, a few folders up at most
fn note_of(p: &Path) -> Option<PathBuf> {
    let name = format!("{}.came", p.file_stem()?.to_string_lossy());
    p.ancestors().skip(1).take(5).map(|d| d.join(".thumbs")).find(|t| t.is_dir()).map(|t| t.join(name))
}

/// makes `to` a second name of the video `from` and notes today. An error = nothing was made: another drive, a drive that
/// can't do it (exFAT, most network folders), or a OneDrive folder, where a link comes apart when it's synced
pub fn link(from: &Path, to: &Path) -> Result<(), String> {
    let onedrive = |p: &Path| p.components().any(|c| c.as_os_str().to_string_lossy().to_lowercase().starts_with("onedrive"));
    if onedrive(from) || onedrive(to) {
        return Err("a OneDrive folder".into());
    }
    let note = note_of(to).ok_or("no .thumbs folder")?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // the note first: a link without it would count as an old clip
    std::fs::write(&note, now.to_string()).map_err(|e| e.to_string())?;
    std::fs::hard_link(from, to).map_err(|e| {
        let _ = std::fs::remove_file(&note);
        e.to_string()
    })
}

/// when a linked clip came in (seconds). None = it isn't one
pub fn came(p: &Path) -> Option<u64> {
    std::fs::read_to_string(note_of(p)?).ok()?.trim().parse().ok()
}

/// the video is still in the other app's folder too, so deleting this clip frees nothing
pub fn takes_no_room(p: &Path) -> bool {
    came(p).is_some() && names(p) > 1
}

#[cfg(unix)]
fn names(p: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).map_or(1, |m| m.nlink())
}

#[cfg(windows)]
fn names(p: &Path) -> u64 {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let Ok(f) = std::fs::File::open(p) else { return 1 };
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle belongs to `f`, which is open until the end of this function, and `i` is a struct of the right kind.
    let ok = unsafe { GetFileInformationByHandle(HANDLE(f.as_raw_handle() as _), &mut i) }.is_ok();
    if ok { i.nNumberOfLinks as u64 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linked_clip_is_new_and_takes_no_room_until_the_other_app_drops_it() {
        let d = std::env::temp_dir().join(format!("echo-sharedfile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (medal, clips) = (d.join("Medal"), d.join("Echo"));
        std::fs::create_dir_all(&medal).unwrap();
        std::fs::create_dir_all(clips.join("CS2")).unwrap();
        let (a, b) = (medal.join("a.mp4"), clips.join("CS2").join("Ace.mp4"));
        std::fs::write(&a, b"video").unwrap();
        assert!(link(&a, &b).is_err() && !b.exists(), "nowhere to note it: no link");
        std::fs::create_dir_all(clips.join(".thumbs")).unwrap();
        link(&a, &b).unwrap();
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
        assert!(came(&b).unwrap() + 60 >= now && super::super::came_in(&b) + 60 >= now);
        assert!(takes_no_room(&b) && !takes_no_room(&a), "the other app's own file isn't ours to judge");
        // the way Echo writes a clip anew: a new file takes its place
        std::fs::write(clips.join("CS2").join("new.tmp"), b"smaller").unwrap();
        std::fs::rename(clips.join("CS2").join("new.tmp"), &b).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"video");
        assert!(!takes_no_room(&b));
        // a name that is taken stays as it is, and leaves no note behind
        let c = clips.join("CS2").join("Clutch.mp4");
        std::fs::write(&c, b"mine").unwrap();
        assert!(link(&a, &c).is_err() && came(&c).is_none() && std::fs::read(&c).unwrap() == b"mine");
        let _ = std::fs::remove_dir_all(&d);
    }
}
