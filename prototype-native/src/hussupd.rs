//! HussEcho's own updates (30 Dec 2026): the newest release on Huss's GitHub page carries update.json ({version, notes, pub_date, url,
//! signature}, made by packaging/windows/release.sh). The card, the download, the signature check and the restart are the original's
//! (setup.rs); nothing about this PC is sent. Only a copy that HussEcho's installer put there asks (setup::can_self_update).
use serde_json::Value;

const FILE: &str = "https://github.com/Masterninja6/HussEcho/releases/latest/download/update.json";
pub const PAGE: &str = "https://github.com/Masterninja6/HussEcho/releases";
/// the public half of the key release.sh signs with
pub const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEh1c3NFY2hvClJXUldSQks5M0RhZDRDNUJQS1VpakdXZFRzWTdKaWlINnRxRnB2VTVuWEdzVnZFblkzNGNRUUFCCg==";
/// native_ui.json: the version the popup told about
const TOLD: &str = "update_told";

/// update.json's text -> what is on offer. None = nothing usable in it
fn read(text: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    ["version", "url", "signature"].iter().all(|k| v[k].as_str().is_some_and(|s| !s.is_empty())).then_some(v)
}

/// On a worker: the newest version, None = no file there. ECHO_UPDATE_FILE = another address, to try a release before it's out (its
/// signature is checked all the same)
pub fn ask(cur: &str) -> Result<Option<Value>, String> {
    let from = std::env::var("ECHO_UPDATE_FILE").unwrap_or_else(|_| FILE.into());
    let (code, body) = crate::lib_net::request("GET", &from, vec![], None, 30)?;
    match code {
        200 => {}
        404 => return Ok(None),
        _ => return Err(format!("GitHub answered {code}")),
    }
    let v = read(&body).ok_or("the answer couldn't be read")?;
    tell(v["version"].as_str().unwrap_or(""), cur);
    Ok(Some(v))
}

/// The popup in the corner, once per version. Not over a game: the next check, two hours later at most, says it then
fn tell(new: &str, cur: &str) {
    if !crate::setup::ver_gt(new, cur) || crate::lib_fx::ui_get(TOLD).as_str() == Some(new) || !crate::popup::can_show() || echo_core::recorder::detect_game().is_some() {
        return;
    }
    crate::lib_fx::ui_set(TOLD, new.into());
    crate::popup::show(crate::popup::Kind::Other, &crate::i18n::named(format!("Echo {new} is here")), &crate::i18n::named("Open Echo and click Install".into()), true, "");
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_whole_answer_counts() {
        assert!(super::read(r#"{"version":"1.0.1","url":"https://x/y.exe","signature":"abc","notes":""}"#).is_some());
        assert!(super::read(r#"{"version":"1.0.1","url":"https://x/y.exe"}"#).is_none());
        assert!(super::read("<html>").is_none());
    }

    /// sign.js and the app agree, and a changed file is refused
    #[test]
    fn signed_by_huss() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata");
        let sig = std::fs::read_to_string(dir.join("signed.txt.sig")).unwrap();
        crate::setup::verify(&dir.join("signed.txt"), &sig).unwrap();
        let other = std::env::temp_dir().join(format!("hussupd-{}", std::process::id()));
        std::fs::write(&other, b"something else").unwrap();
        assert!(crate::setup::verify(&other, &sig).is_err());
        let _ = std::fs::remove_file(&other);
    }
}
