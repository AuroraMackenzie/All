//! The optional FSearch-compatible daemon uses All's shared engine, query
//! handlers, exclusions, permissions and saved root selection. No second
//! database is built when the desktop application already owns the index.
use super::socket;
use all_search::{
    config,
    server::{daemon_signals, handle},
};
use std::{
    io::Write,
    os::fd::AsRawFd,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    time::Duration,
};
pub fn socket_path(dir: &Path) -> PathBuf {
    dir.join("q.sock")
}
fn stamp(dir: &Path) -> Option<(u64, i64, i64)> {
    let m = std::fs::metadata(dir.join("settings.json")).ok()?;
    Some((m.ino(), m.mtime(), m.mtime_nsec()))
}
pub fn serve(dir: PathBuf) {
    let Ok(mut lock) =
        std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(dir.join("socket.lock"))
    else {
        return;
    };
    if !try_lock(&lock) {
        eprintln!("All helper already running");
        return;
    }
    let _ = lock.set_len(0).and_then(|_| write!(lock, "{}", std::process::id()));
    let mut stamp_before = stamp(&dir);
    let setup = config::saved_profile(&dir);
    let Ok(prefs) = setup else {
        eprintln!("invalid All settings: {:?}", setup.err());
        return;
    };
    let selected = config::cache_dir(&dir, &prefs);
    let sock = socket_path(&dir);
    if let Ok(file) = sock.symlink_metadata() {
        if !file.file_type().is_socket() {
            eprintln!("retaining non-socket at {}", sock.display());
            return;
        }
        if std::fs::remove_file(&sock).is_err() {
            return;
        }
    }
    let listener = match socket::bind(&sock) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {e}", sock.display());
            return;
        }
    };
    if let Err(e) = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600)) {
        eprintln!("socket permissions: {e}");
        return;
    }
    daemon_signals();
    let cx = match all_search::start(&dir, &prefs) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    let mut fd = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    loop {
        let ready = unsafe { libc::poll(&raw mut fd, 1, 900) };
        if ready < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            break;
        }
        let stamp_now = stamp(&dir);
        if stamp_now != stamp_before {
            let Ok(next) = config::saved_profile(&dir) else { break };
            if config::cache_dir(&dir, &next) != selected || prefs.filters != next.filters || prefs.runs != next.runs {
                break;
            }
            stamp_before = stamp_now
        }
        if ready <= 0 {
            continue;
        }
        if fd.revents & libc::POLLIN == 0 {
            break;
        }
        if let Ok((conn, _)) = listener.accept() {
            let cx = cx.clone();
            std::thread::spawn(move || handle(conn, &cx));
        }
    }
    if sock.symlink_metadata().is_ok_and(|m| m.file_type().is_socket()) {
        let _ = std::fs::remove_file(&sock);
    }
}
fn try_lock(f: &std::fs::File) -> bool {
    unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(f), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

/// Stop the daemon serving `dir`, if one is running, and wait until it has
/// let go of the socket lock. One already on its way out (say, after a
/// launchd bootout) is just waited for.
pub fn stop(dir: &Path) -> Result<(), String> {
    let path = dir.join("socket.lock");
    let Ok(lock) = std::fs::File::open(&path) else { return Ok(()) };
    let mut killed = None;
    for _ in 0..300 {
        if try_lock(&lock) {
            return Ok(());
        }
        if killed.is_none() {
            killed = std::fs::read_to_string(&path).ok().and_then(|s| s.trim().parse::<i32>().ok()).filter(|&p| p > 1);
            if let Some(pid) = killed {
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(match killed {
        Some(pid) => format!("daemon {pid} did not exit"),
        None => "a daemon is running but did not record its pid; stop it by hand".into(),
    })
}

/// Connect to the daemon, starting it if it isn't running.
pub fn connect(dir: &Path) -> std::io::Result<UnixStream> {
    let sock = socket_path(dir);
    match socket::connect(&sock) {
        Ok(s) => return Ok(s),
        // Do not start a daemon for an invalid address.
        Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => {
            return Err(std::io::Error::new(e.kind(), format!("{}: {e}", sock.display())));
        }
        Err(_) => {}
    }
    let log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("daemon.log"))?;
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    // Own session: closing the terminal that started it doesn't kill it.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    // Set here too, so the daemon a search starts needn't restart itself
    // in it (main.rs `space_efficient`): 4 ms off that first answer.
    cmd.env("MallocSpaceEfficient", "1");
    cmd.arg("serve").stdin(std::process::Stdio::null()).stdout(log.try_clone()?).stderr(log).spawn()?;
    for _ in 0..1500 {
        std::thread::sleep(Duration::from_millis(2));
        if let Ok(s) = socket::connect(&sock) {
            return Ok(s);
        }
    }
    socket::connect(&sock)
}
