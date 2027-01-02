//! Cancel on the box of a copy (28 Dec 2026): the work of one copy runs inside `with`, and everything that starts ffmpeg for it asks `now`.
use std::cell::RefCell;
use std::sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc};

/// what the work of a cancelled copy ends with
pub const SAID: &str = "Copy cancelled";

thread_local! {
    static FLAG: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// `work` for a copy that ends early once `flag` is set
pub fn with<T>(flag: &Arc<AtomicBool>, work: impl FnOnce() -> T) -> T {
    let was = FLAG.with(|f| f.replace(Some(flag.clone())));
    let r = work();
    FLAG.with(|f| *f.borrow_mut() = was);
    r
}

/// what the work on this thread listens to, for a thread that helps it
pub fn flag() -> Option<Arc<AtomicBool>> {
    FLAG.with(|f| f.borrow().clone())
}
pub fn with_some<T>(flag: &Option<Arc<AtomicBool>>, work: impl FnOnce() -> T) -> T {
    match flag {
        Some(f) => with(f, work),
        None => work(),
    }
}

/// was the copy this thread works on cancelled?
pub fn now() -> bool {
    FLAG.with(|f| f.borrow().as_ref().is_some_and(|f| f.load(Relaxed)))
}

/// Drain the analysis pipe on another thread so a stalled decoder can still be reaped.
pub fn read<T: Send + 'static>(mut child: std::process::Child, consume: impl FnOnce(std::process::ChildStdout) -> T + Send + 'static) -> Option<T> {
    let out = child.stdout.take()?;
    let worker = std::thread::Builder::new().spawn(move || consume(out));
    let Ok(worker) = worker else { let _ = child.kill(); let _ = child.wait(); return None };
    let ok = wait(&mut child, now, |_| {}).is_ok_and(|s| s.success());
    let value = worker.join().ok()?;
    (ok && !now()).then_some(value)
}

/// Drain stdout independently. The caller still owns cancellation, progress and reaping
/// even when ffmpeg never writes another line.
pub fn wait(child: &mut std::process::Child, cancel: impl Fn() -> bool, tick: impl Fn(f64)) -> std::io::Result<std::process::ExitStatus> {
    use std::io::BufRead;
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(out) = child.stdout.take() {
        let reader = std::thread::Builder::new().spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                    if tx.send(us / 1e6).is_err() { break; }
                }
            }
        });
        if let Err(e) = reader { let _ = child.kill(); let _ = child.wait(); return Err(e); }
    }
    loop {
        if cancel() {
            let _ = child.kill();
            return child.wait();
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => (),
            Err(e) => { let _ = child.kill(); let _ = child.wait(); return Err(e); }
        }
        for t in rx.try_iter() { tick(t); }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_reaps_even_without_progress() {
        use std::process::{Command, Stdio};
        let name = std::thread::current().name().unwrap().to_owned();
        if std::env::var_os("ECHO_SILENT_FIXTURE").is_some() {
            std::thread::sleep(std::time::Duration::from_secs(5));
            return;
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name]).env("ECHO_SILENT_FIXTURE", "1")
            .stdout(Stdio::piped()).spawn().unwrap();
        let start = std::time::Instant::now();
        let status = wait(&mut child, || start.elapsed().as_millis() >= 100, |_| {}).unwrap();
        assert!(start.elapsed().as_secs() < 3);
        assert!(!status.success());
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn stopcopy_only_for_its_own_copy() {
        let flag = Arc::new(AtomicBool::new(true));
        assert!(!now());
        assert!(with(&flag, now));
        assert!(with(&flag, || !std::thread::spawn(now).join().unwrap()), "another thread's copy goes on");
        assert!(!now(), "over with the work");
    }
}
