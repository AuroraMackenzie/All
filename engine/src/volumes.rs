//! One logical catalog for the startup disk and mounted local volumes.
//! Mount discovery reads the kernel table, never lists the contents of a
//! drive to decide whether it is attached. A saved index carries the exact
//! identities of its roots so reusing a mount name cannot mix two drives.
use crate::{index::Index, live::Live, walk::Listing};
use all_locale::tr;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ffi::{CStr, CString, OsStr},
    io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{OnceLock, RwLock},
};

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub struct Drive {
    pub path: Vec<u8>,
    device: u64,
    inode: u64,
    uuid: [u8; 16],
}

fn identity(p: &Path) -> Option<Drive> {
    let meta = p.symlink_metadata().ok()?;
    if !meta.is_dir() {
        return None;
    }
    let path = p.as_os_str().as_bytes().to_vec();
    let mut uuid = [0; 16];
    let mut request: libc::attrlist = unsafe { std::mem::zeroed() };
    request.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    request.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
    let mut value = [0u8; 20];
    let raw = CString::new(path.as_slice()).ok()?;
    let status =
        unsafe { libc::getattrlist(raw.as_ptr(), (&raw mut request).cast(), value.as_mut_ptr().cast(), value.len(), libc::FSOPT_NOFOLLOW as _) };
    if status == 0 && u32::from_ne_bytes(value[..4].try_into().ok()?) >= 20 {
        uuid.copy_from_slice(&value[4..])
    }
    Some(Drive { path, device: meta.dev(), inode: meta.ino(), uuid })
}
// All automatic-scope code uses the same mount directory. In tests only,
// a child process can provide a private directory to exercise real streams
// and filesystem operations without touching the host's mounted volumes.
#[cfg(test)]
static TEST_VOLUMES: OnceLock<Vec<u8>> = OnceLock::new();
#[inline]
pub(crate) fn directory() -> &'static [u8] {
    #[cfg(test)]
    if let Some(p) = TEST_VOLUMES.get() {
        return p;
    }
    b"/Volumes"
}
#[inline]
pub(crate) fn external_path(path: &[u8]) -> bool {
    path.strip_prefix(directory()).is_some_and(|r| r.starts_with(b"/"))
}
fn eligible(path: &Path, flags: u32) -> bool {
    path.parent() == Some(Path::new("/Volumes")) && flags & libc::MNT_LOCAL as u32 != 0 && flags & libc::MNT_DONTBROWSE as u32 == 0
}
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct MountPoint {
    path: PathBuf,
    source: Vec<u8>,
    fsid: [i32; 2],
}
// MNT_NOWAIT reads the kernel's mount table. Do not stat sleeping external
// disks just to discover that the set of mounts has not changed.
fn mount_table() -> io::Result<Vec<MountPoint>> {
    #[cfg(test)]
    if let Some(dir) = TEST_VOLUMES.get() {
        let mut all = Vec::new();
        for entry in std::fs::read_dir(OsStr::from_bytes(dir))? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() && !entry.file_name().as_bytes().starts_with(b".") {
                all.push(MountPoint { path: entry.path(), source: meta.ino().to_le_bytes().to_vec(), fsid: [meta.dev() as i32, meta.ino() as i32] });
            }
        }
        all.sort();
        return Ok(all);
    }
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut volumes = Vec::<libc::statfs>::with_capacity(count as usize + 16);
    let cap = (volumes.capacity() * std::mem::size_of::<libc::statfs>()).min(i32::MAX as usize);
    let n = unsafe { libc::getfsstat(volumes.as_mut_ptr(), cap as i32, libc::MNT_NOWAIT) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe { volumes.set_len((n as usize).min(volumes.capacity())) }
    let mut out = Vec::new();
    for v in &volumes {
        let bytes = unsafe { CStr::from_ptr(v.f_mntonname.as_ptr()) }.to_bytes();
        let path = Path::new(OsStr::from_bytes(bytes));
        if eligible(path, v.f_flags) {
            let source = unsafe { CStr::from_ptr(v.f_mntfromname.as_ptr()) }.to_bytes().to_vec();
            // Darwin's fsid_t is two contiguous int32_t fields. The libc
            // binding keeps the array private. Use it only for equality.
            let fsid = unsafe { std::mem::transmute::<libc::fsid_t, [i32; 2]>(v.f_fsid) };
            out.push(MountPoint { path: path.into(), source, fsid });
        }
    }
    out.sort_unstable();
    out.dedup_by(|a, b| a.path == b.path);
    Ok(out)
}
fn refresh_if_needed(
    cached: &mut Option<Vec<MountPoint>>,
    table: Vec<MountPoint>,
    force: bool,
    mut read: impl FnMut(&Path) -> Option<Drive>,
) -> Option<Vec<Drive>> {
    if !force && cached.as_ref() == Some(&table) {
        return None;
    }
    let next: Vec<_> = table.iter().filter_map(|m| read(&m.path)).collect();
    // A mount may still be settling. Retry if its root was not available.
    *cached = (next.len() == table.len()).then_some(table);
    Some(next)
}
#[cfg(test)]
fn attached() -> io::Result<Vec<Drive>> {
    Ok(refresh_if_needed(&mut None, mount_table()?, true, identity).unwrap())
}
struct Monitor {
    automatic: bool,
    selected: Vec<PathBuf>,
    table: std::sync::Mutex<Option<Vec<MountPoint>>>,
    current: RwLock<Vec<Drive>>,
    updating: RwLock<Vec<Vec<u8>>>,
}
static MONITOR: OnceLock<Monitor> = OnceLock::new();
pub fn configure(selected: &[PathBuf]) -> Result<(), String> {
    let automatic = selected.is_empty();
    let mut table = None;
    let current = if automatic {
        let next = mount_table().map_err(|e| tr!(MountError, e))?;
        refresh_if_needed(&mut table, next, true, identity).unwrap()
    } else {
        selected.iter().filter_map(|p| identity(p)).collect()
    };
    MONITOR
        .set(Monitor {
            automatic,
            selected: selected.to_vec(),
            table: std::sync::Mutex::new(table),
            current: RwLock::new(current),
            updating: Default::default(),
        })
        .map_err(|_| tr!(AlreadyConfigured).to_owned())
}
pub fn automatic() -> bool {
    MONITOR.get().is_some_and(|m| m.automatic)
}
pub(crate) fn watching() -> bool {
    MONITOR.get().is_some()
}
pub fn current() -> Vec<Drive> {
    MONITOR.get().map_or_else(Vec::new, |m| m.current.read().unwrap().clone())
}
pub fn busy() -> Vec<Vec<u8>> {
    MONITOR.get().map_or_else(Vec::new, |m| m.updating.read().unwrap().clone())
}
/// User-visible results must not refer to the old drive at a reused
/// mount point. Keep watching these paths while the new catalog is built.
pub fn updating(path: &[u8]) -> bool {
    MONITOR.get().is_some_and(|m| m.updating.read().unwrap().iter().any(|p| p == b"/" || crate::engine::under(path, p)))
}
pub fn online(root: &[u8]) -> bool {
    MONITOR.get().is_none_or(|m| m.current.read().unwrap().iter().any(|d| d.path == root))
}
pub fn contains(path: &[u8]) -> bool {
    let Some(m) = MONITOR.get() else { return true };
    if m.automatic && !external_path(path) {
        return true;
    }
    m.current.read().unwrap().iter().any(|d| crate::engine::under(path, &d.path) || d.path == b"/")
}
pub fn external_roots() -> Vec<Vec<u8>> {
    if !automatic() {
        return vec![];
    }
    current().into_iter().map(|d| d.path).collect()
}
pub(crate) fn probe(force: bool) {
    let Some(m) = MONITOR.get() else { return };
    let next = if m.automatic {
        let Ok(table) = mount_table() else { return };
        let Some(next) = refresh_if_needed(&mut m.table.lock().unwrap(), table, force, identity) else { return };
        next
    } else {
        // A selected directory can be renamed or removed on the same disk.
        // Check the root alone, and reuse the UUID when its identity is stable.
        let old = m.current.read().unwrap();
        m.selected
            .iter()
            .filter_map(|p| {
                if !force
                    && let Some(d) = old.iter().find(|d| d.path == p.as_os_str().as_bytes())
                    && let Ok(meta) = p.symlink_metadata()
                    && meta.is_dir()
                    && meta.dev() == d.device
                    && meta.ino() == d.inode
                {
                    return Some(d.clone());
                }
                identity(p)
            })
            .collect()
    };
    *m.current.write().unwrap() = next
}
pub(crate) fn changed(old: &[Drive], new: &[Drive]) -> BTreeSet<Vec<u8>> {
    old.iter().filter(|p| !new.contains(p)).chain(new.iter().filter(|p| !old.contains(p))).map(|p| p.path.clone()).collect()
}
pub(crate) fn mark_busy(paths: Vec<Vec<u8>>) {
    if let Some(m) = MONITOR.get() {
        *m.updating.write().unwrap() = paths
    }
}
/// Reuse the other disks' in-memory listings, without reopening their files.
/// Only the changed branches are enumerated. The caller publishes the rebuilt
/// mmap atomically after this finishes, then replays events during the scan.
pub(crate) fn rebuild(
    mut retained: Vec<Listing>,
    changed: &BTreeSet<Vec<u8>>,
    drives: &[Drive],
    threads: usize,
    stamp: (u64, u32),
    home: &[u8],
) -> Index {
    let added: Vec<_> = drives.iter().filter(|d| changed.contains(&d.path)).map(|d| d.path.clone()).collect();
    if changed.contains(b"/".as_slice()) {
        retained = crate::roots::scan(threads);
    } else if !added.is_empty() {
        crate::roots::graft(&mut retained, &added, threads);
    }
    Index::build(retained, stamp.0, stamp.1, home)
}
pub(crate) fn changes(live: &Live) -> BTreeSet<Vec<u8>> {
    changed(&live.base.sizes.drives, &current())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_mount_table_includes_local_project_disk_without_crawling() {
        let mounted = attached().unwrap();
        assert!(mounted.windows(2).all(|w| w[0].path < w[1].path));
        assert!(mounted.iter().all(|d| Path::new(OsStr::from_bytes(&d.path)).parent() == Some(Path::new("/Volumes"))));
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        if let Ok(relative) = here.strip_prefix("/Volumes") {
            let mount = Path::new("/Volumes").join(relative.components().next().unwrap());
            let expected = identity(&mount).unwrap();
            // Only require detection if this build itself lives on a
            // browsable local volume, never for a network checkout.
            let mut st: libc::statfs = unsafe { std::mem::zeroed() };
            let c = CString::new(mount.as_os_str().as_bytes()).unwrap();
            assert_eq!(unsafe { libc::statfs(c.as_ptr(), &raw mut st) }, 0);
            if eligible(&mount, st.f_flags) {
                assert!(mounted.contains(&expected));
                println!("project mount recognized")
            }
        }
        println!("{} visible local mount(s)", mounted.len());
    }
    #[test]
    fn idle_mount_poll_reuses_disk_identity_but_rechecks_after_events() {
        let mut cached = None;
        let here = std::env::current_dir().unwrap();
        let sample = identity(&here).unwrap();
        let mount = MountPoint { path: here, source: b"disk".to_vec(), fsid: [1, 3] };
        let mut reads = 0;
        let mut probe = |table, force| {
            refresh_if_needed(&mut cached, table, force, |_| {
                reads += 1;
                Some(sample.clone())
            })
        };
        assert!(probe(vec![mount.clone()], false).is_some());
        for _ in 0..120 {
            assert!(probe(vec![mount.clone()], false).is_none())
        }
        assert!(probe(vec![mount.clone()], true).is_some());
        let replacement = MountPoint { fsid: [1, 4], ..mount };
        assert!(probe(vec![replacement], false).is_some());
        assert_eq!(probe(vec![], false), Some(vec![]));
        assert_eq!(reads, 3);
    }
    #[test]
    fn local_visible_disks_only() {
        let local = libc::MNT_LOCAL as u32;
        assert!(eligible(Path::new("/Volumes/外接 SSD"), local));
        assert!(!eligible(Path::new("/Volumes/Share"), 0));
        assert!(!eligible(Path::new("/Volumes/Recovery"), local | libc::MNT_DONTBROWSE as u32));
        assert!(!eligible(Path::new("/System/Volumes/Data"), local));
        assert!(!eligible(Path::new("/"), local));
    }
    #[test]
    fn changed_disks_do_not_reread_retained_branches() {
        let base = std::env::temp_dir().join(format!("all-volumes-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let base = base.canonicalize().unwrap();
        let local = base.join("local");
        let a = base.join("外接甲");
        let b = base.join("External B");
        for dir in [&local, &a, &b] {
            std::fs::create_dir_all(dir).unwrap()
        }
        std::fs::write(local.join("saved"), b"abc").unwrap();
        std::fs::write(a.join("a.txt"), b"1234").unwrap();
        std::fs::write(b.join("b.txt"), b"12345").unwrap();
        std::fs::hard_link(a.join("a.txt"), a.join("another.txt")).unwrap();
        let path = |p: &Path| p.as_os_str().as_bytes().to_vec();
        let ls = crate::roots::list(&[path(&local)], 2);
        let mut state = Live::new(Index::build(ls, 7, 11, b""));
        let mut before = vec![];
        let mut cycle = |after: Vec<Drive>, expected: u64| {
            let paths = changed(&before, &after);
            let kept = state.to_listings_excluding(&paths);
            state = Live::new(rebuild(kept, &paths, &after, 2, (7, 11), b""));
            assert_eq!(state.total_for(&path(&base)).unwrap().bytes, expected);
            assert_eq!(state.total_for(&path(&local)).unwrap().bytes, 3);
            for p in [&a, &b] {
                assert_eq!(state.total_for(&path(p)).is_some(), after.iter().any(|d| d.path == path(p)));
            }
            before = after;
        };
        // The unreported edit would be observed if the unchanged disk
        // were crawled again. A real FSEvents stream applies it separately.
        std::fs::write(local.join("saved"), b"changed").unwrap();
        let da = identity(&a).unwrap();
        let db = identity(&b).unwrap();
        cycle(vec![da.clone()], 7);
        cycle(vec![da.clone(), db.clone()], 12);
        cycle(vec![db.clone()], 8);
        std::fs::rename(&b, base.join("removed")).unwrap();
        std::fs::create_dir(&b).unwrap();
        std::fs::write(b.join("different"), b"x").unwrap();
        let replaced = identity(&b).unwrap();
        assert_ne!(db, replaced);
        cycle(vec![replaced], 4);
        cycle(vec![], 3);
        std::fs::remove_dir_all(base).unwrap()
    }

    /// The only simulated input is the kernel's mount table. Enumeration,
    /// saving and replacing maps, FSEvents, both readers and the content
    /// worker are real. Process isolation keeps the test's global scope
    /// from interfering with other engine tests running in parallel.
    #[test]
    fn automatic_multi_volume_lifecycle() {
        use crate::{Engine, Grep, GrepMode, Options, Query};
        use std::{
            fs,
            time::{Duration, Instant},
        };
        if std::env::var_os("ALL_AUTOMATIC_CHILD").is_none() {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "volumes::tests::automatic_multi_volume_lifecycle", "--nocapture"])
                .env("ALL_AUTOMATIC_CHILD", "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&child.stdout);
            let stderr = String::from_utf8_lossy(&child.stderr);
            assert!(child.status.success() && stdout.contains("verified auto lifecycle"), "{stdout}\n{stderr}");
            print!("{stdout}");
            return;
        }
        let base = std::env::temp_dir().canonicalize().unwrap().join(format!("automatic-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let boot = base.join("Mac");
        let user = boot.join("Users/Test");
        let media = boot.join("Volumes");
        let a = media.join("SSD 甲");
        let b = media.join("Drive B");
        let db = base.join("db");
        let stored = base.join("unplugged");
        for d in [&user, &media, &db, &stored] {
            fs::create_dir_all(d).unwrap()
        }
        fs::write(user.join("local.txt"), b"StoneSignal:Local").unwrap();
        fs::write(stored.join("private.txt"), b"StoneSignal").unwrap();
        fs::create_dir(media.join(".hidden")).unwrap();
        fs::write(media.join(".hidden/ignored.txt"), b"StoneSignal").unwrap();
        TEST_VOLUMES.set(media.as_os_str().as_bytes().to_vec()).unwrap();
        crate::roots::configure(std::slice::from_ref(&boot)).unwrap();
        configure(&[]).unwrap();
        assert!(automatic() && current().is_empty());
        let open = || Engine::start(Options { dir: db.clone(), home: user.to_string_lossy().into_owned(), skip: Some(vec![db.clone()]) }).unwrap();
        let check = |e: &Engine, drives: usize, expected: &[&str], size: u64| {
            let t = Instant::now();
            let q = Query::parse("ext:txt", e.home()).unwrap();
            let filter = Query::parse("", e.home()).unwrap();
            let pattern = Grep::new("StoneSignal", GrepMode::Literal).unwrap();
            let mut wanted = expected.to_vec();
            wanted.sort();
            let mut report = String::new();
            loop {
                assert!(
                    t.elapsed() < Duration::from_secs(12),
                    "wanted {wanted:?} {size} B, active {} disks, content={}, busy={:?}, last={report}",
                    current().len(),
                    e.content_ready(),
                    busy()
                );
                if e.status().ready && current().len() == drives && busy().is_empty() && e.content_ready() && !e.replaying() {
                    let mut names =
                        e.search(&q).unwrap().into_iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
                    names.sort();
                    let (grep, indexed) = e.grep(&filter, &pattern).unwrap();
                    let mut contents = grep
                        .files
                        .iter()
                        .map(|f| String::from_utf8_lossy(f.path.rsplit(|&x| x == b'/').next().unwrap()).into_owned())
                        .collect::<Vec<_>>();
                    contents.sort();
                    let bytes = e.total_for(boot.as_os_str().as_bytes()).unwrap();
                    if names == wanted && contents == wanted && indexed && bytes.bytes == size && !bytes.partial {
                        println!("automatic: {drives} external, {wanted:?}, {size} bytes, {:.2?}", t.elapsed());
                        return;
                    }
                    report = format!("name {names:?}, content {contents:?}, indexed={indexed}, bytes={bytes:?}");
                }
                std::thread::sleep(Duration::from_millis(25))
            }
        };
        let e = open();
        check(&e, 0, &["local.txt"], 17);
        fs::create_dir(&a).unwrap();
        fs::write(a.join("one.txt"), "StoneSignal:A").unwrap();
        fs::hard_link(a.join("one.txt"), a.join("alias.txt")).unwrap();
        check(&e, 1, &["local.txt", "one.txt", "alias.txt"], 30);
        fs::create_dir(&b).unwrap();
        fs::write(b.join("two.txt"), "StoneSignal:BB").unwrap();
        check(&e, 2, &["local.txt", "one.txt", "alias.txt", "two.txt"], 44);
        fs::write(b.join("two.txt"), "StoneSignal:BBB").unwrap();
        check(&e, 2, &["local.txt", "one.txt", "alias.txt", "two.txt"], 45);
        fs::rename(&a, stored.join("original")).unwrap();
        check(&e, 1, &["local.txt", "two.txt"], 32);
        fs::rename(&b, stored.join("other")).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(b.join("fresh.txt"), "StoneSignal").unwrap();
        check(&e, 1, &["local.txt", "fresh.txt"], 28);
        assert!(e.shutdown(Duration::from_secs(7)));
        drop(e);
        fs::rename(stored.join("original"), &a).unwrap();
        probe(true);
        let e = open();
        check(&e, 2, &["local.txt", "one.txt", "alias.txt", "fresh.txt"], 41);
        fs::rename(&a, stored.join("original")).unwrap();
        fs::rename(&b, stored.join("replacement")).unwrap();
        check(&e, 0, &["local.txt"], 17);
        assert!(e.shutdown(Duration::from_secs(7)));
        drop(e);
        fs::remove_dir_all(&base).unwrap();
        println!("verified auto lifecycle");
    }
}
