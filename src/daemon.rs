//! Background mode: `--daemon` starts a detached copy of md-serve, `--stop` / `--status`
//! manage it through a PID file. One instance per port; `--kill-all` stops them all.
//!
//! The daemon is a re-executed child process (not a `fork()`), started in a new session
//! with stdin closed and stdout/stderr appended to a log file. The child writes the PID
//! file itself once it is listening, which doubles as the "ready" signal for the parent.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(15);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(100);

/// Directory for PID and log files: `$XDG_RUNTIME_DIR/md-serve`, else `$TMPDIR/md-serve-<uid>`.
pub fn state_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("md-serve"),
        // SAFETY: getuid has no preconditions and cannot fail.
        _ => std::env::temp_dir().join(format!("md-serve-{}", unsafe { libc::getuid() })),
    }
}

pub fn default_pid_file(port: u16) -> PathBuf {
    state_dir().join(format!("{port}.pid"))
}

/// Default log file: the PID file with a `.log` extension (`3000.pid` -> `3000.log`).
/// A PID file not ending in `.pid` gets `.log` appended, so the two never collide.
pub fn log_file_for(pid_file: &Path) -> PathBuf {
    if pid_file.extension().is_some_and(|ext| ext == "pid") {
        pid_file.with_extension("log")
    } else {
        let mut log = pid_file.as_os_str().to_owned();
        log.push(".log");
        PathBuf::from(log)
    }
}

/// Pid recorded in `pid_file`, if that process is still alive and is md-serve.
pub fn running_pid(pid_file: &Path) -> Option<i32> {
    let pid: i32 = fs::read_to_string(pid_file).ok()?.trim().parse().ok()?;
    (pid > 0 && is_alive(pid) && is_md_serve(pid)).then_some(pid)
}

fn is_alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists and we may signal it.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Guards against stale PID files whose number was reused by an unrelated process.
#[cfg(target_os = "linux")]
fn is_md_serve(pid: i32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/comm"))
        .map(|comm| comm.trim() == "md-serve")
        .unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
fn is_md_serve(_pid: i32) -> bool {
    true
}

/// Create the parent directory of a PID/log file (private to the user when it's ours).
fn ensure_parent(file: &Path) -> io::Result<()> {
    match file.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir),
        _ => Ok(()),
    }
}

/// Written by the serving process once it is listening.
pub fn write_pid_file(pid_file: &Path) -> io::Result<()> {
    ensure_parent(pid_file)?;
    fs::write(pid_file, format!("{}\n", std::process::id()))
}

/// Removed by the serving process on shutdown, unless another instance has taken it over.
pub fn remove_pid_file(pid_file: &Path) {
    let ours = fs::read_to_string(pid_file)
        .map(|s| s.trim() == std::process::id().to_string())
        .unwrap_or(false);
    if ours {
        let _ = fs::remove_file(pid_file);
    }
}

/// Start a detached server. `serve_args` are the arguments for the foreground server
/// (directory, host, port); the PID file argument is appended here. `stop_cmd` is the
/// command shown to the user for stopping it again.
pub fn start(
    serve_args: &[OsString],
    url: &str,
    pid_file: &Path,
    log_file: &Path,
    stop_cmd: &str,
) -> i32 {
    if let Some(pid) = running_pid(pid_file) {
        eprintln!(
            "md-serve is already running (pid {pid}, pid file {})",
            pid_file.display()
        );
        return 1;
    }
    let _ = fs::remove_file(pid_file); // stale

    let log = ensure_parent(log_file)
        .and_then(|_| OpenOptions::new().create(true).append(true).open(log_file));
    let log = match log {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Cannot open log file {}: {e}", log_file.display());
            return 1;
        }
    };
    let log_len = log.metadata().map(|m| m.len()).unwrap_or(0);

    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            eprintln!("Cannot locate the md-serve executable: {e}");
            return 1;
        }
    };

    let mut cmd = Command::new(exe);
    cmd.args(serve_args)
        .arg("--pid-file")
        .arg(pid_file)
        .stdin(Stdio::null())
        .stdout(log.try_clone().expect("duplicate log file handle"))
        .stderr(log);
    // SAFETY: setsid is async-signal-safe; it detaches the child from our terminal so it
    // survives the shell exiting and never receives the terminal's SIGHUP/SIGINT.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            eprintln!("Cannot start md-serve in the background: {e}");
            return 1;
        }
    };

    // Wait until the child reports it is listening (PID file), or dies.
    let started = Instant::now();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            eprintln!("md-serve failed to start ({status}). Log output:");
            eprint!("{}", log_since(log_file, log_len));
            return 1;
        }
        if running_pid(pid_file) == Some(child.id() as i32) {
            println!(
                "md-serve running in the background at {url} (pid {})",
                child.id()
            );
            println!("  log:  {}", log_file.display());
            println!("  stop: {stop_cmd}");
            return 0;
        }
        if started.elapsed() > START_TIMEOUT {
            println!(
                "md-serve started (pid {}) but is not listening yet; check {}",
                child.id(),
                log_file.display()
            );
            return 0;
        }
        sleep(POLL);
    }
}

pub fn stop(pid_file: &Path) -> i32 {
    let Some(pid) = running_pid(pid_file) else {
        let _ = fs::remove_file(pid_file); // stale or missing
        println!(
            "md-serve is not running (no live process in {})",
            pid_file.display()
        );
        return 1;
    };
    terminate(&[(pid, pid_file.to_path_buf())])
}

/// Stop every background server that has a PID file in the default state directory.
pub fn stop_all() -> i32 {
    let dir = state_dir();
    let mut pid_files: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|ext| ext == "pid"))
                .collect()
        })
        .unwrap_or_default();
    pid_files.sort();

    let mut running = Vec::new();
    for pid_file in pid_files {
        match running_pid(&pid_file) {
            Some(pid) => running.push((pid, pid_file)),
            None => {
                let _ = fs::remove_file(&pid_file); // stale
            }
        }
    }
    if running.is_empty() {
        println!("No background md-serve is running");
        return 0;
    }
    terminate(&running)
}

/// SIGTERM all `(pid, pid_file)` pairs, then wait for them to exit (in parallel).
fn terminate(targets: &[(i32, PathBuf)]) -> i32 {
    let mut code = 0;
    let mut pending = Vec::new();
    for (pid, pid_file) in targets {
        // SAFETY: plain kill(2) on a pid verified to belong to md-serve.
        if unsafe { libc::kill(*pid, libc::SIGTERM) } == 0 {
            pending.push((*pid, pid_file));
        } else {
            eprintln!("Cannot stop pid {pid}: {}", io::Error::last_os_error());
            code = 1;
        }
    }

    let started = Instant::now();
    while !pending.is_empty() {
        pending.retain(|(pid, pid_file)| {
            if is_alive(*pid) {
                return true;
            }
            let _ = fs::remove_file(pid_file);
            println!("md-serve stopped (pid {pid}, {})", describe(pid_file));
            false
        });
        if started.elapsed() > STOP_TIMEOUT {
            for (pid, _) in &pending {
                eprintln!(
                    "md-serve (pid {pid}) did not exit within {STOP_TIMEOUT:?}; try: kill -9 {pid}"
                );
            }
            return 1;
        }
        sleep(POLL);
    }
    code
}

/// "port 3000" for default PID files (`<port>.pid`), otherwise the PID file path.
fn describe(pid_file: &Path) -> String {
    let in_state_dir = pid_file.parent() == Some(state_dir().as_path());
    match pid_file.file_stem().and_then(|s| s.to_str()) {
        Some(stem) if in_state_dir && stem.parse::<u16>().is_ok() => format!("port {stem}"),
        _ => pid_file.display().to_string(),
    }
}

pub fn status(pid_file: &Path, log_file: &Path) -> i32 {
    match running_pid(pid_file) {
        Some(pid) => {
            println!("md-serve is running (pid {pid})");
            println!("  log: {}", log_file.display());
            0
        }
        None => {
            println!("md-serve is not running");
            3 // like `systemctl status` / LSB: program is not running
        }
    }
}

/// Log output written after byte offset `from` (what this start attempt produced).
fn log_since(log_file: &Path, from: u64) -> String {
    let bytes = fs::read(log_file).unwrap_or_default();
    String::from_utf8_lossy(bytes.get(from as usize..).unwrap_or_default()).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;

    #[test]
    fn log_file_sits_next_to_pid_file() {
        assert_eq!(
            log_file_for(Path::new("/run/x/3000.pid")),
            Path::new("/run/x/3000.log")
        );
        // never the same file as the PID file
        assert_eq!(
            log_file_for(Path::new("/run/server.log")),
            Path::new("/run/server.log.log")
        );
        assert_eq!(
            log_file_for(Path::new("/run/server")),
            Path::new("/run/server.log")
        );
    }

    #[test]
    fn default_pid_file_is_per_port_in_state_dir() {
        assert_eq!(default_pid_file(4000), state_dir().join("4000.pid"));
    }

    #[test]
    fn describe_uses_port_for_default_pid_files() {
        assert_eq!(describe(&default_pid_file(3000)), "port 3000");
        assert_eq!(
            describe(Path::new("/elsewhere/3000.pid")),
            "/elsewhere/3000.pid"
        );
        assert_eq!(
            describe(&state_dir().join("custom.pid")),
            state_dir().join("custom.pid").display().to_string()
        );
    }

    #[test]
    fn running_pid_ignores_missing_garbage_and_dead() {
        let dir = TempDir::new();
        let pid_file = dir.path().join("x.pid");
        assert_eq!(running_pid(&pid_file), None, "missing file");

        fs::write(&pid_file, "not a number").unwrap();
        assert_eq!(running_pid(&pid_file), None, "garbage");

        fs::write(&pid_file, "0").unwrap();
        assert_eq!(
            running_pid(&pid_file),
            None,
            "pid 0 would mean our process group"
        );

        let mut child = Command::new("true").spawn().unwrap();
        let dead = child.id();
        child.wait().unwrap();
        fs::write(&pid_file, dead.to_string()).unwrap();
        assert_eq!(running_pid(&pid_file), None, "exited process");
    }

    /// A live process that is not md-serve (pid reuse) must never be reported or killed.
    #[cfg(target_os = "linux")]
    #[test]
    fn running_pid_rejects_unrelated_live_process() {
        let dir = TempDir::new();
        let pid_file = dir.path().join("x.pid");
        let mut other = Command::new("sleep").arg("30").spawn().unwrap();
        fs::write(&pid_file, other.id().to_string()).unwrap();

        assert_eq!(running_pid(&pid_file), None);
        assert_eq!(stop(&pid_file), 1);
        assert!(
            is_alive(other.id() as i32),
            "unrelated process must survive"
        );
        assert!(!pid_file.exists(), "stale pid file is cleaned up");

        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn write_and_remove_pid_file_only_removes_our_own() {
        let dir = TempDir::new();
        let pid_file = dir.path().join("nested/dir/x.pid");

        write_pid_file(&pid_file).unwrap();
        let written = fs::read_to_string(&pid_file).unwrap();
        assert_eq!(written.trim(), std::process::id().to_string());

        fs::write(&pid_file, "1").unwrap(); // taken over by another instance
        remove_pid_file(&pid_file);
        assert!(
            pid_file.exists(),
            "must not delete another instance's pid file"
        );

        write_pid_file(&pid_file).unwrap();
        remove_pid_file(&pid_file);
        assert!(!pid_file.exists());
    }

    #[test]
    fn terminate_stops_process_and_removes_pid_file() {
        let dir = TempDir::new();
        let pid_file = dir.path().join("x.pid");
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = child.id() as i32;
        fs::write(&pid_file, pid.to_string()).unwrap();

        // Reap the child in the background, otherwise it lingers as a zombie and
        // still counts as alive for kill(pid, 0).
        let reaper = std::thread::spawn(move || child.wait());
        assert_eq!(terminate(&[(pid, pid_file.clone())]), 0);
        assert!(!pid_file.exists());
        assert!(
            !reaper.join().unwrap().unwrap().success(),
            "killed by SIGTERM"
        );
    }

    #[test]
    fn stop_without_pid_file_reports_not_running() {
        let dir = TempDir::new();
        assert_eq!(stop(&dir.path().join("none.pid")), 1);
    }

    #[test]
    fn log_since_returns_only_new_output() {
        let dir = TempDir::new();
        let log = dir.write("x.log", "old line\n");
        let from = fs::metadata(&log).unwrap().len();
        fs::write(&log, "old line\nnew line\n").unwrap();
        assert_eq!(log_since(&log, from), "new line\n");
        assert_eq!(log_since(&dir.path().join("missing.log"), 0), "");
    }
}
