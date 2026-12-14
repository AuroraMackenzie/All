//! Keep a Unix socket beside its index even when the full path cannot
//! fit into sockaddr_un.sun_path. The common path needs no extra thread.
use std::{
    ffi::CString,
    io,
    os::unix::{
        ffi::OsStrExt,
        net::{SocketAddr, UnixListener, UnixStream},
    },
    path::Path,
    thread,
};

fn with_path<T: Send>(path: &Path, call: fn(&Path) -> io::Result<T>) -> io::Result<T> {
    if SocketAddr::from_pathname(path).is_ok() {
        return call(path);
    }
    let (Some(parent), Some(file)) = (path.parent(), path.file_name()) else {
        return call(path);
    };
    let directory = CString::new(parent.as_os_str().as_bytes())?;
    let file = Path::new(file);
    SocketAddr::from_pathname(file)?;
    // A fresh Darwin thread owns the temporary working directory. No
    // process-wide chdir, global lock, symlink or shared temporary file.
    thread::scope(|scope| {
        thread::Builder::new()
            .spawn_scoped(scope, move || {
                unsafe extern "C" {
                    fn pthread_chdir_np(dir: *const libc::c_char) -> libc::c_int;
                }
                // SAFETY: directory has a terminating NUL and lives through this
                // call. The private cwd expires when this one-shot thread exits.
                let rc = unsafe { pthread_chdir_np(directory.as_ptr()) };
                if rc != 0 {
                    return Err(if rc > 0 { io::Error::from_raw_os_error(rc) } else { io::Error::last_os_error() });
                }
                call(file)
            })?
            .join()
            .map_err(|_| io::Error::other("Local socket worker failed"))?
    })
}
pub fn connect(path: &Path) -> io::Result<UnixStream> {
    with_path(path, |name| UnixStream::connect(name))
}
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    with_path(path, |name| UnixListener::bind(name))
}
