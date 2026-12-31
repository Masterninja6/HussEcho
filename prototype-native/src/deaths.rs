//! Where you died, on clips from the time when Echo watched some games itself (until 30 Dec 2026): <thumbs>/<stem>.deaths.json, a list of
//! seconds, drawn as red marks on the player's seek bar and the editor's ruler. Only read now.
use std::path::Path;

fn file(clip: &Path, thumbs: &Path) -> Option<std::path::PathBuf> {
    clip.file_stem().map(|s| thumbs.join(format!("{}.deaths.json", s.to_string_lossy())))
}

/// a clip's deaths (seconds into it), for the player and the editor
pub fn read(clip: &Path, thumbs: &Path) -> Vec<f32> {
    file(clip, thumbs)
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| serde_json::from_str::<Vec<f64>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|t| t as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_file_sits_next_to_the_bookmarks_and_reads_back() {
        let d = std::env::temp_dir().join(format!("echo-deaths-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let clip = std::path::Path::new("/clips/Ace.mp4");
        let f = super::file(clip, &d).unwrap();
        assert_eq!(f.file_name().unwrap(), "Ace.deaths.json");
        std::fs::write(&f, "[3.5,12]").unwrap();
        assert_eq!(super::read(clip, &d), vec![3.5, 12.0]);
        assert!(super::read(std::path::Path::new("/clips/Other.mp4"), &d).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
