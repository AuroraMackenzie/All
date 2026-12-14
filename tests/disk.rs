//! Real-directory benchmark. It generates its own files below work/ and
//! never scans the user's home. Run with --release --test disk -- --ignored.
use all_search::{
    config::{self, Mode, Options, Prefs},
    search::{self, Request},
};
use std::{
    fs, io,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
const GROUPS: usize = 192;
const FILES: usize = 96;
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn wait(mut ok: impl FnMut() -> bool) {
    let at = Instant::now();
    while !ok() {
        assert!(at.elapsed() < Duration::from_secs(45));
        std::thread::sleep(Duration::from_millis(8))
    }
}
#[test]
#[ignore = "creates a temporary tree of 18,432 files for disk and cached-query measurements"]
fn compare_real_tree_and_index() -> io::Result<()> {
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base = project.join("work").join(format!("measured-{}", std::process::id()));
    fs::create_dir_all(base.parent().unwrap())?;
    fs::create_dir(&base)?;
    let _guard = Scratch(base.clone());
    let db = base.join("state");
    let a = base.join("本机");
    let b = base.join("USB");
    for r in [&a, &b] {
        fs::create_dir(r)?
    }
    let dir = |i: usize| if i < GROUPS / 2 { &a } else { &b }.join(format!("group-{i:03}"));
    let leaf = |i: usize, j: usize| {
        dir(i).join(format!("文档-{i:03}-{j:03}.{}", if j.is_multiple_of(3) { "txt" } else { "bin" }))
    };
    let bytes = |i: usize, j: usize| 32 + (17 * i + j) % 200;
    let t = Instant::now();
    let mut total = 0u64;
    let mut expected = std::collections::HashMap::new();
    for i in 0..GROUPS {
        fs::create_dir(dir(i))?;
        let mut sum = 0;
        for j in 0..FILES {
            let n = bytes(i, j);
            let data = vec![b'x'; n];
            fs::write(leaf(i, j), data)?;
            sum += n as u64
        }
        total += sum;
        fs::hard_link(leaf(i, 0), dir(i).join("local-link.dat"))?;
        fs::hard_link(leaf(0, 0), dir(i).join("same-physical-file.dat"))?;
        expected.insert(format!("group-{i:03}"), sum + if i == 0 { 0 } else { bytes(0, 0) as u64 });
    }
    println!("setup: {:?}, {} files plus {} aliases", t.elapsed(), GROUPS * FILES, GROUPS * 2);
    let roots = config::roots(&[a.clone(), dir(55), b.clone(), a.clone()]).unwrap();
    assert_eq!(roots.len(), 2);
    let prefs = Prefs { roots, ..Default::default() };
    let t = Instant::now();
    let cx = all_search::start(&db, &prefs).unwrap();
    wait(|| cx.engine.status().ready);
    println!("fresh name index including directory sizes: {:?} ({} entries)", t.elapsed(), cx.engine.status().entries);
    let aggregate = || cx.engine.total_for(b"/").unwrap().bytes;
    assert_eq!(aggregate(), total);
    let exact = |q: &str| search::execute(&cx, &Request { query: q.into(), ..Default::default() }).unwrap();
    let result = exact("folder:");
    assert_eq!(result.len(), GROUPS);
    for row in result.rows() {
        assert_eq!(row.size, expected[row.name()]);
        assert!(!row.partial, "{}", row.path)
    }
    let snapshot = cx.snapshot().unwrap();
    assert_eq!(exact("ext:txt").len(), GROUPS * FILES.div_ceil(3));
    assert_eq!(exact("文档-112").len(), FILES);
    assert_eq!(exact("*.dat").len(), GROUPS * 2);
    assert_eq!(exact("fsi:0 ext:txt").len(), GROUPS / 2 * FILES.div_ceil(3));
    assert_eq!(exact("fsi:1 folder:").len(), GROUPS / 2);
    assert_eq!(exact("fsi:0..1").len(), exact("").len());
    assert_eq!(cx.snapshot().unwrap().searchable_len(), exact("").len());
    assert_eq!(cx.snapshot().unwrap().scope_total().unwrap(), fsearch::sizes::Total { bytes: total, partial: false });
    assert_eq!(exact("folder: size:>0").len(), GROUPS);
    let restricted = Request {
        opt: Options { within: Some(dir(122)), mode: Mode::Exact, ..Default::default() },
        ..Default::default()
    };
    assert_eq!(search::execute(&cx, &restricted).unwrap().len(), FILES + 2);
    wait(|| cx.engine.content_ready());
    search::prime(&cx);
    for q in ["folder:", "folder: size:>0", "ext:txt", "文档-112", "local-link.dat"] {
        let mut ts = Vec::new();
        for _ in 0..51 {
            let res = exact(q);
            ts.push(res.micros);
            std::hint::black_box(res);
        }
        ts.sort_unstable();
        println!("warm {q:?}: p50 {} µs, p95 {} µs (51 runs)", ts[25], ts[48])
    }
    let path = config::cache_dir(&db, &prefs).join("index.bin");
    let t = Instant::now();
    let idx = fsearch::index::Index::load(&path).unwrap();
    assert_eq!(idx.total(0).bytes, total);
    println!("map saved {} byte index and read total: {:?}", fs::metadata(path)?.len(), t.elapsed());
    let t = Instant::now();
    fs::write(leaf(0, 0), vec![b'a'; 12345])?;
    let change = 12345 - bytes(0, 0) as u64;
    wait(|| {
        aggregate() == total + change
            && cx
                .engine
                .total_for(dir(191).as_os_str().as_bytes())
                .is_some_and(|v| v.bytes == expected["group-191"] + change)
    });
    println!("one modification shared across {} directories: {:?}", GROUPS, t.elapsed());
    let newer = exact("folder:");
    assert!(!Arc::ptr_eq(&snapshot, &newer.catalog));
    for row in newer.rows() {
        assert_eq!(row.size, expected[row.name()] + change)
    }
    for row in result.rows() {
        assert_eq!(row.size, expected[row.name()])
    }
    println!("all logical totals checked across both roots before and after the write");
    assert!(cx.engine.shutdown(Duration::from_secs(6)), "index workers did not stop");
    assert!(cx.engine.shutdown(Duration::ZERO));
    Ok(())
}
