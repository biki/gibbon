//! Child processes with a time limit and a stop. A network command (fetch,
//! pull, push, the reads of `gh`) can hang on a slow or dead remote, and
//! while one runs the tab refuses other operations.
//!
//! Each command runs in a process group of its own, so that a stop also
//! reaches the programs it starts (`ssh` under `git`, `git` under `gh`).

use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};

/// A command that runs now, by the folder it runs in.
struct Running {
    dir: PathBuf,
    pid: i32,
    stopped: Arc<AtomicBool>,
}

static RUNNING: Mutex<Vec<Running>> = Mutex::new(Vec::new());

/// The message of a command that `stop_in` ended.
pub const STOPPED: &str = "Stopped.";

/// Run `cmd` in `dir` and collect its output. After `limit`, or after
/// `stop_in(dir)`, it ends with an error. Like `Command::output`, a command
/// that fails is not an error here: look at its status.
pub fn output(mut cmd: Command, dir: &Path, limit: Duration) -> Result<Output> {
    cmd.current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let child = cmd.spawn()?;
    let pid = child.id() as i32;
    let stopped = Arc::new(AtomicBool::new(false));
    let timed_out = Arc::new(AtomicBool::new(false));
    lock().push(Running {
        dir: dir.to_path_buf(),
        pid,
        stopped: stopped.clone(),
    });
    let (done, wait) = channel::<()>();
    let watchdog = {
        let timed_out = timed_out.clone();
        std::thread::spawn(move || {
            if let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(limit) {
                timed_out.store(true, Ordering::SeqCst);
                kill_group(pid);
            }
        })
    };
    let out = child.wait_with_output();
    let _ = done.send(());
    let _ = watchdog.join();
    lock().retain(|r| r.pid != pid);
    let out = out?;
    if stopped.load(Ordering::SeqCst) {
        bail!(STOPPED);
    }
    if timed_out.load(Ordering::SeqCst) {
        bail!(
            "It took longer than {} and was stopped.",
            minutes(limit.as_secs())
        );
    }
    Ok(out)
}

/// Stop the commands that run in `dir`. Returns whether one ran.
pub fn stop_in(dir: &Path) -> bool {
    let running = lock();
    let mut any = false;
    for r in running.iter().filter(|r| r.dir == dir) {
        r.stopped.store(true, Ordering::SeqCst);
        kill_group(r.pid);
        any = true;
    }
    any
}

fn lock() -> std::sync::MutexGuard<'static, Vec<Running>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

fn kill_group(pid: i32) {
    // SAFETY: kill only sends a signal. The negative pid is the process
    // group that `output` made.
    unsafe { libc::kill(-pid, libc::SIGTERM) };
}

/// "5 minutes", "1 minute", "30 seconds".
fn minutes(secs: u64) -> String {
    match secs {
        60 => "1 minute".into(),
        s if s % 60 == 0 => format!("{} minutes", s / 60),
        s => format!("{s} seconds"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_command_that_hangs_ends_at_the_limit() {
        let dir = std::env::temp_dir();
        let mut cmd = Command::new("sleep");
        cmd.arg("30");
        let start = Instant::now();
        let err = output(cmd, &dir, Duration::from_millis(300)).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(err.to_string().contains("longer than"), "{err}");
    }

    #[test]
    fn a_stop_ends_the_command_of_its_folder_only() {
        let dir = std::env::temp_dir().join(format!("gibbon-stop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let worker = {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let mut cmd = Command::new("sleep");
                cmd.arg("30");
                output(cmd, &dir, Duration::from_secs(60))
            })
        };
        // Wait until it runs.
        let start = Instant::now();
        while !lock().iter().any(|r| r.dir == dir) {
            assert!(start.elapsed() < Duration::from_secs(5), "never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!stop_in(&std::env::temp_dir().join("elsewhere")));
        assert!(stop_in(&dir));
        let err = worker.join().unwrap().unwrap_err();
        assert_eq!(err.to_string(), STOPPED);
        assert!(start.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_quick_command_gives_its_output() {
        let mut cmd = Command::new("echo");
        cmd.arg("hi");
        let out = output(cmd, &std::env::temp_dir(), Duration::from_secs(5)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hi");
    }

    #[test]
    fn limits_read_as_words() {
        assert_eq!(minutes(300), "5 minutes");
        assert_eq!(minutes(60), "1 minute");
        assert_eq!(minutes(45), "45 seconds");
    }
}
