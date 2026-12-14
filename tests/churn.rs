//! Repeatable filesystem mutation test with an independent system-stat oracle.
use all_search::{
    catalog::Catalog,
    query::Plan,
    search::{self, Request},
};
use fsearch::{index::Index, live::Live};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, symlink},
    },
    path::{Path, PathBuf},
    sync::Arc,
};
fn bytes(p: &Path) -> &[u8] {
    p.as_os_str().as_bytes()
}
fn oracle(path: &Path, keys: &mut HashSet<(u64, u64)>) -> u64 {
    let meta = path.symlink_metadata().unwrap();
    if meta.is_dir() {
        fs::read_dir(path).unwrap().map(|v| oracle(&v.unwrap().path(), keys)).sum()
    } else if meta.is_file() && keys.insert((meta.dev(), meta.ino())) {
        meta.len()
    } else {
        0
    }
}
fn check(l: &Live, folders: &[PathBuf], step: usize) {
    for dir in folders {
        let want = oracle(dir, &mut HashSet::new());
        let got = l.total_for(bytes(dir)).unwrap_or_else(|| panic!("missing directory at {step} {}", dir.display()));
        assert_eq!((got.bytes, got.partial), (want, false), "step {step} {}", dir.display());
        for item in fs::read_dir(dir).unwrap().flatten() {
            let path = item.path();
            let m = path.symlink_metadata().unwrap();
            if m.is_file() {
                assert_eq!(l.total_for(bytes(&path)).unwrap().bytes, m.len(), "step {step} {}", path.display())
            }
        }
    }
}
#[test]
fn churn_links_across_renames_rescans_and_compactions() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("work/random-{}", std::process::id()));
    let root = base.join("root");
    let dirs = ["", "甲", "乙", "甲/子目录", "乙/3", "甲/子目录/深层"]
        .map(|s| if s.is_empty() { root.clone() } else { root.join(s) });
    let mut files = BTreeSet::new();
    for (i, d) in dirs.iter().enumerate() {
        fs::create_dir_all(d).unwrap();
        for j in 0..4 {
            let path = d.join(format!("data-{j}.txt"));
            fs::write(&path, vec![i as u8; 8 + j]).unwrap();
            files.insert(path);
        }
    }
    symlink(&root, dirs[5].join("loop")).unwrap();
    fsearch::roots::configure(std::slice::from_ref(&root)).unwrap();
    let mut live = Live::new(Index::build(fsearch::roots::scan(4), 0, 0, bytes(&root)));
    let old = Arc::new(Catalog::live(&live));
    let mut rng = 1145131u64;
    let mut pick = |n: usize| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        (rng >> 32) as usize % n
    };
    for step in 0..700usize {
        let a = files.iter().nth(pick(files.len())).unwrap().clone();
        let d = &dirs[pick(dirs.len())];
        let b = d.join(format!("test-{step:04}.md"));
        let mut changed = vec![];
        match pick(9) {
            0 | 1 => {
                fs::hard_link(&a, &b).unwrap();
                files.insert(b);
                changed.push(d.as_path())
            }
            2 | 3 => {
                fs::write(&a, vec![8; pick(220)]).unwrap();
                changed.push(a.parent().unwrap())
            }
            4 => {
                fs::rename(&a, &b).unwrap();
                files.remove(&a);
                files.insert(b);
                changed.extend([a.parent().unwrap(), d.as_path()])
            }
            5 if files.len() > 8 => {
                fs::remove_file(&a).unwrap();
                files.remove(&a);
                changed.push(a.parent().unwrap())
            }
            6 => {
                let t = base.join("replace");
                fs::write(&t, vec![4; pick(250)]).unwrap();
                fs::rename(t, &a).unwrap();
                changed.push(a.parent().unwrap())
            }
            7 => {
                live.apply_dir(bytes(d), true);
            }
            _ => {
                fs::write(&b, b"short").unwrap();
                files.insert(b);
                changed.push(d.as_path())
            }
        }
        if pick(2) == 1 {
            changed.reverse()
        }
        for p in changed {
            live.apply_dir(bytes(p), false);
            if pick(3) == 0 {
                live.apply_dir(bytes(p), false);
            }
        }
        check(&live, &dirs, step);
        if step % 43 == 0 {
            let fresh = Index::build(live.to_listings(), 1, 0, bytes(&root));
            let path = base.join("snap.bin");
            fresh.save(&path).unwrap();
            live = Live::new(Index::load(&path).unwrap());
            check(&live, &dirs, step);
        }
        if step % 23 == 0 {
            let request = Request { query: "folder:".into(), ..Default::default() };
            let plan = Plan::parse(&request.query, &request.opt, &request.filters).unwrap();
            let output = search::exact(Arc::new(Catalog::live(&live)), &plan, &request, true).unwrap();
            assert_eq!(output.len(), dirs.len() - 1, "folder count step {step}");
            for row in output.rows() {
                assert_eq!(row.size, oracle(Path::new(&row.path), &mut HashSet::new()), "result step {step}")
            }
        }
    }
    let first = old.base.as_ref().unwrap().lookup(bytes(&root)).unwrap();
    assert_eq!(old.size(first), 228, "the original snapshot never changes");
    fs::remove_dir_all(base).unwrap()
}
