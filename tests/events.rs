//! Actual APFS events, standalone CLI replay, export, overlap and cross-root links.
use all_search::{
    catalog::Row,
    config::{self, Mode, Options, Prefs},
    search::{self, Request},
    server::Ctx,
};
use std::{
    fs,
    os::unix::{ffi::OsStrExt, fs::symlink},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
fn wait(what: &str, ok: impl Fn() -> bool) {
    let at = Instant::now();
    while !ok() {
        assert!(at.elapsed() < Duration::from_secs(12), "timeout waiting for {what}");
        std::thread::sleep(Duration::from_millis(20))
    }
    println!("{what} · {} ms", at.elapsed().as_millis())
}
fn query(cx: &Ctx, q: &str, mode: Mode) -> Vec<Row> {
    search::execute(cx, &Request { query: q.into(), opt: Options { mode, ..Default::default() }, ..Default::default() })
        .unwrap()
        .rows()
        .collect()
}
fn total(cx: &Ctx, p: &Path) -> u64 {
    cx.engine.total_for(p.as_os_str().as_bytes()).map_or(u64::MAX, |t| t.bytes)
}
fn cli(roots: &[PathBuf], data: &Path, query: &str) -> serde_json::Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_All"));
    for root in roots {
        cmd.arg("--root").arg(root);
    }
    let ret = cmd.arg("--data").arg(data).arg("--query").arg(query).arg("--json").output().unwrap();
    assert!(ret.status.success(), "{}", String::from_utf8_lossy(&ret.stderr));
    serde_json::from_slice(&ret.stdout).unwrap()
}
#[test]
fn scoped_events_and_replay() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("events-{}", std::process::id()));
    let a = base.join("area-A");
    let b = base.join("area-B");
    let c = a.join("child");
    let d = b.join("folder");
    fs::create_dir_all(&c).unwrap();
    fs::create_dir_all(&d).unwrap();
    let p = c.join("main.rs");
    let q = d.join("across.rs");
    fs::write(&p, b"fn AllFixture() {}\n").unwrap();
    let initial = fs::metadata(&p).unwrap().len();
    fs::hard_link(&p, &q).unwrap();
    symlink(&a, base.join("folder-link")).unwrap();
    symlink(&a, d.join("cycle")).unwrap();
    fs::write(base.join("do-not-index.txt"), "outside").unwrap();
    fs::write(a.join("excluded.dat"), b"excluded file").unwrap();
    let roots = config::roots(&[a.clone(), c.clone(), b.clone(), base.join("folder-link")]).unwrap();
    assert_eq!(roots, vec![a.clone(), b.clone()]);
    let db = base.join("data");
    let prefs = Prefs { roots: roots.clone(), exclude: vec![a.join("excluded.dat")], ..Default::default() };
    let cx = all_search::start(&db, &prefs).unwrap();
    let epoch = Arc::new(AtomicUsize::new(0));
    let changed = epoch.clone();
    cx.engine.on_change(move |_| {
        changed.fetch_add(1, Ordering::Release);
    });
    wait("name index", || cx.engine.status().ready);
    wait("history", || !cx.engine.replaying());
    assert_eq!(query(&cx, "fsi:0 ext:rs", Mode::Exact)[0].name(), "main.rs");
    assert_eq!(query(&cx, "fsi:1 ext:rs", Mode::Exact)[0].name(), "across.rs");
    assert_eq!(query(&cx, "fsi:0..1 ext:rs", Mode::Exact).len(), 2);
    assert!(query(&cx, "fsi:2", Mode::Exact).is_empty());
    let inode = std::os::unix::fs::MetadataExt::ino(&fs::metadata(&p).unwrap());
    assert_eq!(query(&cx, &format!("ext:rs frn:{inode}"), Mode::Exact).len(), 2);
    assert_eq!(total(&cx, &a), initial);
    assert_eq!(total(&cx, &b), initial);
    assert!(cx.engine.total_for(a.as_os_str().as_bytes()).unwrap().partial);
    assert_eq!(total(&cx, &base), initial);
    let before = cx.snapshot().unwrap();
    assert!(Arc::ptr_eq(&before, &cx.snapshot().unwrap()), "unchanged queries must reuse their immutable snapshot");
    let all = query(&cx, "", Mode::Exact);
    assert_eq!(all.len(), 5, "{all:#?}");
    assert_eq!(query(&cx, "folder: size:>0", Mode::Exact).len(), 2);
    assert_eq!(query(&cx, "ext:rs", Mode::Exact).len(), 2);
    assert_eq!(query(&cx, "do-not-index", Mode::Exact).len(), 0);
    assert_eq!(query(&cx, "excluded", Mode::Exact).len(), 0);
    for req in [
        serde_json::json!({"op":"grep","file":base.join("do-not-index.txt"),"pattern":"outside"}),
        serde_json::json!({"op":"git","path":&base}),
        serde_json::json!({"op":"search","in":&base,"q":"do-not-index"}),
        serde_json::json!({"op":"open","path":base.join("do-not-index.txt")}),
        serde_json::json!({"op":"grep","file":a.join("excluded.dat"),"pattern":"excluded"}),
    ] {
        assert!(cx.request(&req).is_err(), "scope leak for {req}")
    }
    assert!(query(&cx, "chld", Mode::Fuzzy).iter().any(|r| r.name() == "child" && r.size == initial));
    assert!(query(&cx, "chld size:>1", Mode::Fuzzy).iter().any(|r| r.name() == "child" && r.size == initial));
    fs::remove_file(a.join("excluded.dat")).unwrap();
    wait("partial flag cleared", || !cx.engine.total_for(a.as_os_str().as_bytes()).unwrap().partial);
    assert!(!Arc::ptr_eq(&before, &cx.snapshot().unwrap()));
    fs::write(a.join("excluded.dat"), "still hidden").unwrap();
    wait("partial flag restored", || cx.engine.total_for(a.as_os_str().as_bytes()).unwrap().partial);
    wait("content", || cx.engine.content_ready());
    let hits = query(&cx, "AllFixture", Mode::Content);
    assert_eq!(hits.len(), 2, "{hits:#?}");
    assert_eq!(query(&cx, "sym:AllFixture", Mode::Exact).len(), 2);
    assert_eq!(query(&cx, "grep:AllFixture", Mode::Exact).len(), 2);
    let raw = cx.request(&serde_json::json!({"op":"search","q":"child","limit":30})).unwrap();
    assert!(raw["hits"].as_array().unwrap().iter().any(|v| v["kind"] == "dir" && v["size"] == initial));
    let before = epoch.load(Ordering::Acquire);
    fs::write(&p, b"fn AllSyncNow() { let x = 17; }\n").unwrap();
    let n = p.metadata().unwrap().len();
    wait("hardlink write", || epoch.load(Ordering::Acquire) > before && total(&cx, &d) == n && total(&cx, &a) == n);
    assert_eq!(total(&cx, &base), n);
    fs::write(d.join("new.txt"), "1234567").unwrap();
    wait("new file", || total(&cx, &d) == n + 7);
    let fresh = c.join("moved.txt");
    fs::rename(d.join("new.txt"), &fresh).unwrap();
    wait("move between roots", || total(&cx, &d) == n && total(&cx, &a) == n + 7);
    fs::hard_link(&fresh, d.join("new-alias")).unwrap();
    wait("link to previously unique", || total(&cx, &b) == n + 7 && total(&cx, &base) == n + 7);
    fs::remove_file(&fresh).unwrap();
    wait("unlink single alias", || total(&cx, &a) == n && total(&cx, &base) == n + 7);
    let renamed = a.join("renamed");
    fs::rename(&c, &renamed).unwrap();
    wait("directory rename", || total(&cx, &renamed) == n && total(&cx, &c) == u64::MAX);
    let after = query(&cx, "folder: size:>0", Mode::Exact);
    assert!(after.iter().any(|r| r.name() == "renamed" && r.size == n));
    fs::remove_dir_all(&d).unwrap();
    wait("directory removal", || total(&cx, &b) == 0 && total(&cx, &base) == n);
    let offline = base.join("live.efu");
    all_search::lists::export(&offline, after.clone()).unwrap();
    let rows = all_search::lists::load(&offline).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|r| r.name() == "folder" && r.size == n + 7));
    let cli_db = base.join("cli-data");
    let first = cli(&roots, &cli_db, "folder: renamed");
    assert_eq!(first["hits"][0]["size"], n);
    fs::write(renamed.join("immediate"), "123456789").unwrap();
    let second = cli(&roots, &cli_db, "folder: renamed");
    assert_eq!(second["hits"][0]["size"], n + 9, "{second}");
    assert!(cx.engine.shutdown(Duration::from_secs(6)), "index workers did not stop");
    assert!(cx.engine.shutdown(Duration::ZERO));
    let snapshot = cx.snapshot().unwrap();
    let visible = (0..snapshot.len() as u32).filter(|&id| snapshot.valid(id)).count();
    assert_eq!(snapshot.searchable_len(), visible);
    fs::remove_dir_all(base).unwrap()
}
