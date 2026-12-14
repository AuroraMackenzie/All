//! All's explicit index roots. The ordinary fsearch CLI keeps upstream defaults.
//! Synthetic ancestors preserve absolute paths without walking siblings or
//! crossing unselected volumes. This setting is fixed for an engine process.
use crate::{
    live::join,
    walk::{self, KIND_DIR, Listing, NONE, RawEnt},
};
use all_locale::tr;
use std::{os::unix::ffi::OsStrExt, path::PathBuf, sync::OnceLock};
static ROOTS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
pub fn configure(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() || paths.iter().any(|p| !p.is_absolute()) {
        return Err(tr!(ValidPathRequired).into());
    }
    let v: Vec<_> = paths.iter().map(|p| p.as_os_str().as_bytes().to_vec()).collect();
    if ROOTS.get() == Some(&v) {
        return Ok(());
    }
    ROOTS.set(v).map_err(|_| tr!(RestartRequired).into())
}
pub fn custom() -> bool {
    ROOTS.get().is_some()
}
pub fn paths() -> &'static [Vec<u8>] {
    static DISK: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    ROOTS.get().unwrap_or_else(|| DISK.get_or_init(|| vec![b"/".to_vec()]))
}
pub fn contains(p: &[u8]) -> bool {
    paths().iter().any(|r| r == b"/" || crate::engine::under(p, r)) && crate::volumes::contains(p)
}
type Preview<'a> = dyn FnMut(&mut Vec<Listing>, Vec<Vec<u8>>) + 'a;

pub fn scan(n: usize) -> Vec<Listing> {
    startup(n, None)
}
pub(crate) fn startup(n: usize, preview: Option<&mut Preview<'_>>) -> Vec<Listing> {
    let sources = if paths().len() == 1 && (paths()[0] == b"/" || crate::volumes::automatic()) {
        let external = crate::volumes::external_roots();
        if external.is_empty() && paths()[0] == b"/" {
            return walk::scan_disk(n);
        }
        let mut sources = vec![paths()[0].clone()];
        sources.extend(external);
        sources
    } else if crate::volumes::watching() {
        crate::volumes::current().into_iter().map(|d| d.path).collect()
    } else {
        paths().to_vec()
    };
    let mut all = vec![Listing::default()];
    append_with(&mut all, &sources, n, true, preview, &walk::scan_with);
    all
}
pub(crate) fn list(roots: &[Vec<u8>], n: usize) -> Vec<Listing> {
    scan_roots(roots, n, false)
}
fn scan_roots(roots: &[Vec<u8>], n: usize, progress: bool) -> Vec<Listing> {
    let mut all = vec![Listing::default()];
    append_roots(&mut all, roots, n, progress);
    all
}
pub(crate) fn graft(all: &mut Vec<Listing>, roots: &[Vec<u8>], n: usize) {
    append_roots(all, roots, n, true)
}
/// Use one shared worker budget even with many external drives. Slow devices
/// enumerate concurrently with local storage. Commit in source order so
/// parallel completion cannot affect the rank of identical filenames.
fn append_roots(all: &mut Vec<Listing>, roots: &[Vec<u8>], n: usize, progress: bool) {
    append_with(all, roots, n, progress, None, &walk::scan_with);
}
/// At most one provisional catalog, and only when a subsequent root is
/// substantially slower. The completed prefix is handed back in memory.
/// No drive is enumerated twice or reported as finished before it is ready.
fn append_with(
    all: &mut Vec<Listing>,
    roots: &[Vec<u8>],
    n: usize,
    progress: bool,
    mut preview: Option<&mut Preview<'_>>,
    scan: &(impl Fn(&[u8], usize, bool) -> Vec<Listing> + Sync),
) {
    use std::{sync::mpsc, time::Duration};
    all.sort_unstable_by_key(|l| l.id);
    let sources = roots.iter().filter(|r| !walk::blocked(r)).map(Vec::as_slice).collect::<Vec<_>>();
    let n = n.max(1);
    let mut done = 0;
    for chunk in sources.chunks(n.min(4)) {
        if let [r] = chunk
            && (preview.is_none() || sources.len() == 1)
        {
            merge(all, r, scan(r, n, progress), sources.len() > 1);
            done += 1;
            continue;
        }
        std::thread::scope(|scope| {
            let count = chunk.len();
            let scans: Vec<_> = chunk
                .iter()
                .enumerate()
                .map(|(i, &r)| {
                    let pool = n / count + usize::from(i < n % count);
                    let (tx, rx) = mpsc::sync_channel(1);
                    scope.spawn(move || {
                        crate::no_materialize();
                        let _ = tx.send(scan(r, pool, progress));
                    });
                    (r, rx)
                })
                .collect();
            for (root, rx) in scans {
                let listing = if done > 0 && preview.is_some() {
                    match rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(files) => files,
                        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("volume worker stopped"),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if let Some(f) = preview.take() {
                                f(all, sources[done..].iter().map(|s| s.to_vec()).collect());
                                all.sort_unstable_by_key(|l| l.id);
                            }
                            rx.recv().expect("volume worker stopped")
                        }
                    }
                } else {
                    rx.recv().expect("volume worker stopped")
                };
                merge(all, root, listing, true);
                done += 1;
            }
        });
    }
}
fn merge(all: &mut Vec<Listing>, root: &[u8], mut ls: Vec<Listing>, order: bool) {
    let mut id = 0usize;
    let mut abs = b"/".to_vec();
    for name in root.split(|b| *b == b'/').filter(|s| !s.is_empty()) {
        abs = join(&abs, name);
        let next = all.len();
        let l = &mut all[id];
        if let Some(e) = l.ents.iter_mut().find(|e| &l.names[e.name_off as usize..][..e.name_len as usize] == name) {
            if e.child != NONE {
                id = e.child as usize;
                continue;
            }
            // The outer root stopped at a mount. A second explicit
            // selection may authorize the mount or just one branch of it.
            e.kind &= !walk::FLAG_MOUNT;
            e.child = next as u32;
            id = next;
            all.push(Listing { id: id as u32, partial: abs != *root, ..Default::default() });
            continue;
        }
        let attr = crate::live::lstat(&abs);
        l.ents.push(RawEnt {
            identity: Default::default(),
            name_off: l.names.len() as u32,
            name_len: name.len() as u16,
            kind: KIND_DIR,
            size: 0,
            mtime: attr.map_or(0, |a| a.mtime),
            child: next as u32,
        });
        l.names.extend_from_slice(name);
        id = next;
        all.push(Listing { id: id as u32, partial: abs != *root, ..Default::default() });
    }
    let offset = all.len() as u32 - 1;
    if order {
        ls.sort_unstable_by_key(|l| l.id)
    }
    // IDs are contiguous even when parallel enumeration produced them out of order.
    for l in &mut ls {
        for e in &mut l.ents {
            if e.child != NONE {
                e.child += offset;
            }
        }
        if l.id != 0 {
            l.id += offset;
        }
    }
    for mut l in ls {
        if l.id == 0 {
            l.id = id as u32;
            all[id] = l;
        } else {
            all.push(l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{index::Index, live::Live};
    use std::fs;
    #[test]
    fn grouped_volume_scans_are_deterministic_and_deduplicate_linked_children() {
        let here = std::env::temp_dir().canonicalize().unwrap().join(format!("all-batch-scan-{}", std::process::id()));
        fs::create_dir(&here).unwrap();
        let plain = here.join("not-selected");
        fs::write(&plain, b"must not appear").unwrap();
        let shared = here.join("shared-file");
        fs::write(&shared, [1u8; 33]).unwrap();
        let mut roots = Vec::new();
        for i in 0..7 {
            let r = here.join(format!("模拟 卷 {i}"));
            let sub = r.join("selected");
            fs::create_dir_all(sub.join("empty")).unwrap();
            fs::hard_link(&shared, sub.join("linked")).unwrap();
            fs::write(sub.join("extra"), vec![0; i + 1]).unwrap();
            fs::write(r.join("private"), b"must not appear").unwrap();
            roots.push(sub.as_os_str().as_bytes().to_vec());
        }
        let check = |jobs| {
            let ls = scan_roots(&roots, jobs, true);
            let state = Live::new(Index::build(ls, 1, 1, b""));
            assert!(state.total_for(plain.as_os_str().as_bytes()).is_none());
            assert_eq!(state.total_for(here.as_os_str().as_bytes()).unwrap().bytes, 61);
            let mut paths = Vec::new();
            for i in 1..state.base.n {
                let mut p = Vec::new();
                state.base.path(i, &mut p);
                assert!(!p.ends_with(b"/private"));
                paths.push((p.clone(), state.total_for(&p).unwrap()));
            }
            paths.sort_by(|a, b| a.0.cmp(&b.0));
            for (i, p) in roots.iter().enumerate() {
                assert_eq!(state.total_for(p).unwrap().bytes, 34 + i as u64)
            }
            paths
        };
        let single = check(1);
        for n in [2, 4, 8] {
            assert_eq!(check(n), single)
        }
        // Model a slow external disk without mounting or changing a real one.
        // It waits for the local result to become searchable, with a deadline
        // so a regression fails the test rather than hanging indefinitely.
        let (release, wait) = std::sync::mpsc::channel();
        let wait = std::sync::Mutex::new(wait);
        let mut all = vec![Listing::default()];
        let visits = std::sync::atomic::AtomicUsize::new(0);
        let mut previews = 0;
        append_with(
            &mut all,
            &roots,
            8,
            false,
            Some(&mut |prefix, busy| {
                let ready = Live::lazy(Index::build(std::mem::take(prefix), 1, 1, b""));
                assert_eq!(busy, roots[1..]);
                assert_eq!(ready.total_for(&roots[0]).unwrap().bytes, 34);
                assert!(ready.total_for(&roots[1]).is_none());
                *prefix = ready.to_listings();
                previews += 1;
                release.send(()).unwrap();
            }),
            &|path, n, progress| {
                visits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if path == roots[1] {
                    wait.lock().unwrap().recv_timeout(std::time::Duration::from_secs(6)).unwrap();
                }
                walk::scan_with(path, n, progress)
            },
        );
        assert_eq!(previews, 1);
        assert_eq!(visits.load(std::sync::atomic::Ordering::Relaxed), roots.len());
        let full = Live::new(Index::build(all, 1, 1, b""));
        assert_eq!(full.total_for(here.as_os_str().as_bytes()).unwrap().bytes, 61);
        for (i, p) in roots.iter().enumerate() {
            assert_eq!(full.total_for(p).unwrap().bytes, 34 + i as u64);
        }
        assert_eq!(full.base.n, single.len() + 1);
        fs::remove_dir_all(here).unwrap();
    }
}
