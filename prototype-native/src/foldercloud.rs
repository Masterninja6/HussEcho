//! HussEcho: a folder (a NAS share) becomes the cloud without a click (29 Dec 2026). Whoever sets the PC up leaves its path in
//! `connect-folder.txt` in Echo's data folder. The next start connects it the way Settings > Your cloud > Folder / NAS does, once, and the
//! file goes: every check of that way is made (the folder is there, it isn't the clips folder, it can be written).

use echo_core::recorder::{self, Recorder};

const FILE: &str = "connect-folder.txt";

/// what the file says: the path, without the mark Windows' editors put in front and without empty lines around it
fn asked(text: &str) -> Option<String> {
    let p = text.trim_start_matches('\u{feff}').trim();
    (!p.is_empty() && !p.contains('\n')).then(|| p.to_string())
}

/// is this folder one of the accounts already? Windows doesn't mind which slash, an end slash or the case
fn known(roots: &[String], path: &str) -> bool {
    let same = |s: &str| s.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    roots.iter().any(|r| same(r) == same(path))
}

/// At start, with the recorder made and this Echo the one that runs
pub fn at_start(rec: &'static Recorder) {
    let file = echo_core::settings::data_dir().join(FILE);
    let Ok(text) = std::fs::read_to_string(&file) else { return };
    let _ = std::fs::remove_file(&file);
    let Some(path) = asked(&text) else { return };
    // (rclone's first run and a share that answers slowly take seconds: not on the window's thread)
    let _ = std::thread::Builder::new().name("connect-folder".into()).spawn(move || {
        let roots: Vec<String> = rec.settings().cloud_accounts.iter().filter(|a| a.provider == "folder").map(|a| a.root.clone()).collect();
        if known(&roots, &path) {
            recorder::log_line("cloud: the folder left to connect is connected already");
            return;
        }
        let extra = std::collections::HashMap::from([("path".to_string(), path.clone())]);
        match rec.cloud_connect("folder", "", "", "", &extra) {
            Ok(_) => {
                recorder::log_line(&format!("cloud: connected the folder {path}"));
                crate::rec_core::sync_soon();
            }
            Err(e) => recorder::log_line(&format!("cloud: the folder {path} couldn't be connected: {e}")),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_names_one_folder() {
        assert_eq!(asked("\u{feff}\\\\nas\\Clips\r\n").as_deref(), Some("\\\\nas\\Clips"));
        assert_eq!((asked(""), asked(" \r\n"), asked("a\nb")), (None, None, None));
    }

    #[test]
    fn a_folder_is_only_connected_once() {
        let have = ["\\\\NAS\\Clips\\".to_string()];
        assert!(known(&have, "//nas/clips") && known(&have, "\\\\nas\\Clips"));
        assert!(!known(&have, "\\\\nas\\Clips2") && !known(&[], "D:\\x"));
    }
}
