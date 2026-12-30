//! Opening folders: "Show in folder" on a clip (the file manager with the clip selected) and every "Open folder"
//! button. Linux tries the file manager over D-Bus, the Flatpak's portal and xdg-open, and copies the path with a toast
//! when nothing opens it (17 Dec 2026: the Flatpak on a desktop without a portal did nothing).

pub fn show_in_folder(p: &std::path::Path) {
    #[cfg(windows)]
    {
        if !echo_core::winutil::confirmed_standard_user() {
            shell_folder(p);
            return;
        }
        use std::os::windows::process::CommandExt;
        if let (Some(d), Some(f)) = (p.parent(), p.file_name()) {
            if own_explorer(d, Some(&f.to_string_lossy())) {
                return;
            }
        }
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }
    #[cfg(not(windows))]
    {
        // the file manager opens WITH the clip selected (org.freedesktop.FileManager1.ShowItems - Dolphin, Nautilus,
        // Nemo, Thunar), then the Flatpak's OpenURI portal: echo-core's linuxutil::show_in_folder. 17 Dec 2026: this was a
        // second copy (dbus-send, then xdg-open) that never tried the portal's folder opener, and when nothing answered
        // the button did nothing. Then xdg-open on the folder; if that fails too the folder's path is copied and Echo says so.
        let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        std::thread::spawn(move || {
            if echo_core::linuxutil::show_in_folder(&p) {
                return;
            }
            if let Some(d) = p.parent() {
                open_dir_fallback(d);
            }
        });
    }
}

/// Every "Open folder" button (the library's, Settings > Open clips folder, a sidebar folder's, Screenshots'): Windows
/// = Explorer; Linux = the Flatpak's portal, xdg-open, else the path is copied with a toast. 17 Dec 2026: four of them
/// ran a bare xdg-open and did nothing where it fails (the Flatpak on a desktop without a portal).
pub fn open_folder(d: &std::path::Path) {
    #[cfg(windows)]
    if !echo_core::winutil::confirmed_standard_user() {
        shell_folder(d);
    } else if !own_explorer(d, None) {
        let _ = std::process::Command::new("explorer").arg(d).spawn();
    }
    #[cfg(not(windows))]
    {
        let d = d.to_path_buf();
        std::thread::spawn(move || {
            if echo_core::linuxutil::in_flatpak() && echo_core::linuxutil::show_in_folder(&d) {
                return;
            }
            open_dir_fallback(&d);
        });
    }
}

/// Ask the existing desktop shell to show the folder. No association command, PATH lookup,
/// command line or elevated child. For one selected item the absolute PIDL is enough.
#[cfg(windows)]
fn shell_folder(path: &std::path::Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
    if !echo_core::winutil::explorer_is_lower() { return; }
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    std::thread::spawn(move || {
        // SAFETY: this new thread owns the apartment, PIDL and terminated string for these calls.
        unsafe {
            if CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) < 0 { return; }
            let pidl = ILCreateFromPathW(wide.as_ptr());
            if !pidl.is_null() {
                SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0);
                ILFree(pidl);
            }
            CoUninitialize();
        }
    });
}

/// 28 Dec 2026: Arke is the file explorer Windows opens folders with here. It only takes a window of Explorer's over once that one is
/// there (an administrator's program doesn't get the user's own choice), so Explorer flashed up first: Arke is asked itself.
/// false = it isn't picked or isn't running, Explorer does it. Started from here it would run as administrator, so that's left to Explorer
#[cfg(windows)]
fn own_explorer(dir: &std::path::Path, file: Option<&str>) -> bool {
    use std::os::windows::process::CommandExt;
    let Some(exe) = handler().as_deref().and_then(arke_in) else { return false };
    if !echo_core::winutil::processes().iter().any(|p| p.2 == "arke.exe") {
        return false;
    }
    // SAFETY: only says that any program may come to the front now, after the user's click here
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows_sys::Win32::UI::WindowsAndMessaging::ASFW_ANY) };
    std::process::Command::new(exe).arg("--api").arg(arke_open(dir, file)).creation_flags(0x0800_0000) // no console window
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().is_ok()
}

/// the line it takes: this folder, with the clip selected
#[cfg(any(windows, test))]
fn arke_open(dir: &std::path::Path, file: Option<&str>) -> String {
    let mut v = serde_json::json!({ "v": 1, "cmd": "open", "path": dir.to_string_lossy().replace('/', "\\") });
    if let Some(f) = file {
        v["select"] = serde_json::json!([f]);
    }
    v.to_string()
}

/// Arke's program out of the command Windows opens folders with (`"C:\…\arke.exe" "%1"`)
#[cfg(any(windows, test))]
fn arke_in(cmd: &str) -> Option<std::path::PathBuf> {
    let exe = std::path::PathBuf::from(cmd.trim().strip_prefix('"')?.split('"').next()?);
    (exe.file_name()?.eq_ignore_ascii_case("arke.exe") && exe.exists()).then_some(exe)
}

/// what this Windows user opens folders with; None = Explorer
#[cfg(windows)]
fn handler() -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let key: Vec<u16> = r"Software\Classes\Folder\shell\open\command".encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: a NUL-terminated key that outlives the call, no name = its default value; len is the buffer's size in bytes.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), std::ptr::null(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) };
    (r == 0).then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
}

/// xdg-open on a folder (waits for it: run on a worker), else its path on the clipboard and a toast
#[cfg(not(windows))]
fn open_dir_fallback(d: &std::path::Path) {
    let opened = std::process::Command::new("xdg-open").arg(d).stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
    if !opened {
        let dir = d.to_string_lossy().to_string();
        echo_core::recorder::log_line("folder: no file manager, portal or xdg-open answered - path copied");
        if crate::lib_net::copy_text(&dir).is_ok() {
            crate::rec_core::push(crate::rec_core::Ev::Toast(format!("Couldn't open the folder - its path is copied: {dir}")));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_folder_goes_to_the_picked_file_explorer() {
        let d = std::env::temp_dir().join(format!("echo-arke-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("Arke.exe");
        assert_eq!(super::arke_in(&format!("\"{}\" \"%1\"", exe.display())), None, "it isn't there any more");
        std::fs::write(&exe, "").unwrap();
        assert_eq!(super::arke_in(&format!("\"{}\" \"%1\"", exe.display())), Some(exe));
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(super::arke_in(r"%SystemRoot%\Explorer.exe"), None);
        let v: serde_json::Value = serde_json::from_str(&super::arke_open(std::path::Path::new(r"G:\EchoClips/PS4"), Some("Don't \"x\".mp4"))).unwrap();
        assert_eq!(v, serde_json::json!({ "v": 1, "cmd": "open", "path": r"G:\EchoClips\PS4", "select": ["Don't \"x\".mp4"] }));
    }

    /// every folder / link opener goes through this file or weblink.rs, so none can skip the fallback again
    #[test]
    fn no_bare_xdg_open_outside_the_helpers() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut bad = Vec::new();
        for e in std::fs::read_dir(&src).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if !n.ends_with(".rs") || n == "folders.rs" || n == "weblink.rs" {
                continue;
            }
            let t = std::fs::read_to_string(e.path()).unwrap();
            if t.lines().any(|l| l.contains("Command::new(\"xdg-open\")") && !l.trim_start().starts_with("//")) {
                bad.push(n);
            }
        }
        assert!(bad.is_empty(), "bare xdg-open in {bad:?}");
    }
}
