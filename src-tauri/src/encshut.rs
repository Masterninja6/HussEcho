//! Ends the Windows graphics encoder the way Media Foundation asks for: no more pictures, forget the ones inside, shut down, and only
//! then let go of it. Before 27 Dec 2026 it was only let go of. NVIDIA's encoder can still have work on one of Windows' threads then
//! (RTWorkQ.DLL), which used memory that was gone: Echo crashed in ntdll.dll, on NVIDIA cards only. The order is tested everywhere.

use std::sync::atomic::AtomicBool;

/// switch `off:encoder_shutdown`: the encoder is only let go of, as before
pub static OFF: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// no more pictures come
    End,
    /// the pictures still inside are thrown away
    Flush,
    /// its threads and its event queue stop
    Shutdown,
}

/// Does the parts in order. One that fails doesn't keep the next ones from being done: the last one is what counts.
/// Returns the first thing that went wrong.
pub fn end(mut part: impl FnMut(Part) -> Result<(), String>) -> Option<String> {
    let mut bad = None;
    for p in [Part::End, Part::Flush, Part::Shutdown] {
        if let Err(x) = part(p) {
            bad.get_or_insert(format!("{p:?}: {x}"));
        }
    }
    bad
}

/// Held next to the encoder from the moment it exists, so a start that fails halfway ends it too
#[cfg(windows)]
pub struct Ender(pub windows::Win32::Media::MediaFoundation::IMFTransform, pub fn(&str));

#[cfg(windows)]
impl Drop for Ender {
    fn drop(&mut self) {
        use windows::core::Interface;
        use windows::Win32::Media::MediaFoundation::{IMFShutdown, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_END_OF_STREAM};
        if OFF.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let since = std::time::Instant::now();
        let bad = end(|p| {
            // SAFETY: calls on the encoder this holds, from the thread that feeds it. Nobody uses it after the last one.
            unsafe {
                match p {
                    Part::End => self.0.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0),
                    Part::Flush => self.0.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0),
                    Part::Shutdown => self.0.cast::<IMFShutdown>().and_then(|s| s.Shutdown()),
                }
            }
            .map_err(|x| x.to_string())
        });
        let ms = since.elapsed().as_millis();
        if bad.is_some() || ms > 300 {
            (self.1)(&format!("gpu: the encoder ended in {ms} ms{}", bad.map(|x| format!(" ({x})")).unwrap_or_default()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_encoder_is_always_shut_down_and_that_comes_last() {
        for fails in [None, Some(Part::End), Some(Part::Flush), Some(Part::Shutdown)] {
            let mut did = vec![];
            let bad = end(|p| {
                did.push(p);
                if fails == Some(p) { Err("no".into()) } else { Ok(()) }
            });
            assert_eq!(did, [Part::End, Part::Flush, Part::Shutdown]);
            assert_eq!(bad, fails.map(|p| format!("{p:?}: no")));
        }
    }

    /// the encoder is held by its Ender before anything can fail, and the Ender goes before the rest of the encoder
    #[test]
    fn the_recorder_holds_it_from_the_start() {
        let src = include_str!("gpucap.rs");
        let (made, first) = (src.find("let mft = picked.ok_or").unwrap(), src.find("let attrs = mft.GetAttributes()").unwrap());
        assert!(src[made..first].contains("encshut::Ender(mft.clone(), log)"));
        assert!(src.contains("struct Encoder {\n    /// goes first"));
    }
}
