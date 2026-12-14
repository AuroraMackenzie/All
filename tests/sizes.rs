use fsearch::{index::Index, live::Live};
use std::{
    collections::HashSet,
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, symlink},
    },
    path::{Path, PathBuf},
};
fn bytes(p: &Path) -> &[u8] {
    p.as_os_str().as_bytes()
}
fn oracle(p: &Path, set: &mut HashSet<(u64, u64)>) -> u64 {
    let mut n = 0;
    for r in fs::read_dir(p).unwrap().flatten() {
        let m = r.path().symlink_metadata().unwrap();
        if m.is_dir() {
            n += oracle(&r.path(), set)
        } else if m.is_file() && set.insert((m.dev(), m.ino())) {
            n += m.len()
        }
    }
    n
}
fn check(l: &Live, p: &Path, stage: &str) {
    let t = l.total_for(bytes(p)).unwrap_or_else(|| panic!("missing {}", p.display()));
    let expected = oracle(p, &mut HashSet::new());
    assert_eq!(t.bytes, expected, "{stage} {}", p.display());
    assert!(!t.partial);
    for entry in fs::read_dir(p).unwrap().flatten() {
        let x = entry.path();
        let m = x.symlink_metadata().unwrap();
        if m.is_dir() {
            check(l, &x, stage)
        }
        if m.is_file() {
            let t = l.total_for(bytes(&x)).unwrap_or_else(|| panic!("missing {}", x.display()));
            assert_eq!(t.bytes, m.len(), "{stage} {}", x.display())
        }
    }
}
#[test]
fn unique_recursive_live_and_persisted() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("sum-test-{}", std::process::id()));
    let root = data.join("test-volume");
    let a = root.join("alpha");
    let b = root.join("beta");
    let deep = a.join("child");
    fs::create_dir_all(&deep).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::create_dir(root.join("empty")).unwrap();
    let target = a.join("target");
    fs::write(&target, b"1234567").unwrap();
    let copy = b.join("independent");
    fs::copy(&target, &copy).unwrap();
    fs::hard_link(&target, a.join("same")).unwrap();
    fs::hard_link(&target, deep.join("again")).unwrap();
    fs::hard_link(&target, b.join("another")).unwrap();
    symlink(&target, b.join("ref")).unwrap();
    symlink(&root, b.join("loop")).unwrap();
    let huge = b.join("sparse");
    fs::File::create(&huge).unwrap().set_len((1 << 32) + 143).unwrap();
    let roots = all_search::config::roots(&[root.clone(), deep.clone(), a.clone(), root.clone()]).unwrap();
    assert_eq!(roots, vec![root.clone()]);
    fsearch::roots::configure(&roots).unwrap();
    let index = Index::build(fsearch::roots::scan(4), 0, 0, bytes(&root));
    let id = index.file_identity(index.lookup(bytes(&target)).unwrap());
    let m = target.metadata().unwrap();
    assert_eq!((id.ino, id.dev, id.links), (m.ino(), m.dev() as u32, m.nlink() as u32));
    let disk = data.join("index.bin");
    index.save(&disk).unwrap();
    drop(index);
    let mut l = Live::new(Index::load(&disk).unwrap());
    check(&l, &root, "cold load");
    assert_eq!(l.total_for(bytes(&root)).unwrap().bytes, (1 << 32) + 143 + 14);
    let old = all_search::catalog::Catalog::live(&l);
    fs::write(&target, b"123456789abcdef").unwrap();
    l.apply_dir(bytes(&a), false);
    check(&l, &root, "edit through alias");
    let id = l.base.lookup(bytes(&a)).unwrap();
    assert_eq!(old.size(id), 7, "previous snapshot is immutable");
    fs::remove_file(deep.join("again")).unwrap();
    l.apply_dir(bytes(&deep), false);
    check(&l, &root, "unlink");
    fs::hard_link(&copy, deep.join("new-link")).unwrap();
    l.apply_dir(bytes(&deep), false);
    check(&l, &root, "single -> shared");
    fs::write(deep.join("fresh"), b"1234").unwrap();
    l.apply_dir(bytes(&deep), false);
    check(&l, &root, "add");
    fs::rename(deep.join("fresh"), b.join("moved")).unwrap();
    l.apply_dir(bytes(&b), false);
    l.apply_dir(bytes(&deep), false);
    check(&l, &root, "move");
    fs::remove_file(b.join("another")).unwrap();
    l.apply_dir(bytes(&b), false);
    check(&l, &root, "unlink across branches");
    let sub = deep.join("nested");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("x"), b"small").unwrap();
    l.apply_dir(bytes(&deep), false);
    check(&l, &root, "subtree");
    fs::rename(&sub, b.join("new-name")).unwrap();
    l.apply_dir(bytes(&deep), false);
    l.apply_dir(bytes(&b), false);
    check(&l, &root, "rename tree");
    fs::remove_file(&huge).unwrap();
    l.apply_dir(bytes(&b), false);
    check(&l, &root, "remove sparse");
    let compact = Index::build(l.to_listings(), 2, 0, bytes(&root));
    compact.save(&disk).unwrap();
    let l = Live::new(Index::load(&disk).unwrap());
    check(&l, &root, "compaction");
    drop(l);
    fs::remove_dir_all(data).unwrap();
}
