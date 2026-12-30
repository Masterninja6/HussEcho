//! Windows, "Run as administrator" together with "Start with Windows": the scheduled task that starts Echo at sign-in (adminrun.rs), as a
//! whole description instead of `schtasks`' few options. Task Scheduler fills in what isn't said, and its defaults are made for small
//! jobs at night: no start on battery, ended when the charger is pulled (with the replay buffer and a running Record), ended after 72
//! hours, and below normal priority, so a game that uses the processor takes the recorder's first (K7 check, 23 Dec 2026).
//!
//! A Windows that doesn't take the description gets the task the way it was made before. The task is made again at each start with
//! administrator rights, so the ones already there put themselves right.

/// the task's description. `user` = who signs in ("PC\name"). `at_logon` = it also starts at sign-in
#[cfg_attr(not(windows), allow(dead_code))]
pub fn xml(exe: &str, user: &str, at_logon: bool) -> String {
    let (exe, user) = (escaped(exe), escaped(user));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger><Enabled>{at_logon}</Enabled><UserId>{user}</UserId></LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id='Author'><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context='Author'>
    <Exec><Command>{exe}</Command><Arguments>--autostart</Arguments></Exec>
  </Actions>
</Task>
"#
    )
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// UTF-16 with its mark, the way `schtasks /XML` reads it
#[cfg_attr(not(windows), allow(dead_code))]
fn bytes(xml: &str) -> Vec<u8> {
    std::iter::once(0xFEFF).chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect()
}

/// Makes the task from the description; false = Windows didn't take it. `run` = one call of schtasks, true = it worked.
#[cfg(windows)]
pub fn make(task: &str, exe: &str, at_logon: bool, run: impl Fn(&[&str]) -> bool) -> bool {
    use std::io::Write;
    let env = |n: &str| std::env::var(n).unwrap_or_default();
    let (domain, name, root) = (env("USERDOMAIN"), env("USERNAME"), env("SystemRoot"));
    if name.is_empty() || root.is_empty() {
        return false;
    }
    let user = if domain.is_empty() { name } else { format!("{domain}\\{name}") };
    // not in the user's own temp folder: a program without administrator rights could swap the file there before Windows reads it
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let file = std::path::Path::new(&root).join(r"Temp").join(format!("echo-task-{}-{now}.xml", std::process::id()));
    let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(&file) else { return false };
    let wrote = f.write_all(&bytes(&xml(exe, &user, at_logon))).is_ok();
    drop(f);
    let path = file.to_string_lossy();
    let ok = wrote && run(&["/Create", "/TN", task, "/XML", path.as_ref(), "/F"]);
    let _ = std::fs::remove_file(&file);
    // opening the app by hand starts the task without a question then (28 Dec 2026). schtasks can't give that right: it skips the
    // description's SecurityDescriptor
    if ok {
        if let Err(e) = echo_core::winutil::user_may_start(task) {
            echo_core::recorder::log_line(&format!("admin: the user can't start the task without a question - {e}"));
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_task_runs_on_battery_for_days_at_normal_priority() {
        let x = xml(r"C:\Games & Co\EchoClip.exe", r"PC\Anna <x>", true);
        for part in [
            "<DisallowStartIfOnBatteries>false</", "<StopIfGoingOnBatteries>false</", "<ExecutionTimeLimit>PT0S</", "<Priority>4</",
            "<RunLevel>HighestAvailable</", "<MultipleInstancesPolicy>IgnoreNew</",
            r"<Command>C:\Games &amp; Co\EchoClip.exe</Command><Arguments>--autostart</", r"<UserId>PC\Anna &lt;x&gt;</",
            "<LogonTrigger><Enabled>true</",
        ] {
            assert!(x.contains(part), "{part} in {x}");
        }
        // every element that is opened is closed again
        let count = |w: &str| x.matches(w).count();
        assert_eq!(count("<") - 1, count("</") * 2, "only the first line has no end");
        // not with Windows: the task is only there to be opened by hand
        assert!(xml("e.exe", "a", false).contains("<LogonTrigger><Enabled>false</"));
    }

    /// Windows' task service answers and only misses the task (0x80070002): the way there is right
    #[cfg(windows)]
    #[test]
    fn the_right_goes_to_a_task_by_its_name() {
        let e = echo_core::winutil::user_may_start("HussEcho no such task").expect_err("there is none");
        assert!(e.contains("80070002"), "{e}");
    }

    #[cfg(windows)]
    #[test]
    fn the_users_number_is_the_one_windows_says() {
        let out = std::process::Command::new("whoami").args(["/user", "/fo", "csv", "/nh"]).output().expect("whoami");
        let sid = echo_core::winutil::user_sid().expect("a number");
        assert!(String::from_utf8_lossy(&out.stdout).contains(&format!("\"{sid}\"")), "{sid}");
    }

    #[test]
    fn schtasks_gets_utf_16() {
        assert_eq!(bytes("<é"), [0xFF, 0xFE, b'<', 0, 0xE9, 0]);
    }
}
