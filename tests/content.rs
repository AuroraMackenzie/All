use all_search::{
    config::{Mode, Options, Prefs},
    search::{self, Cancel, Request},
};
use fsearch::{Grep, GrepMode};
use std::{
    fs,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    time::{Duration, Instant},
};

#[test]
fn typed_content_filters_and_cancellation() {
    let base =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("content-test-{}", std::process::id()));
    let selected = base.join("text");
    let data = base.join("data");
    fs::create_dir_all(&selected).unwrap();
    let plain = selected.join("word.txt");
    fs::write(&plain, "Sea AllFixture lake\nAllFixture\n").unwrap();
    fs::write(selected.join("longer.txt"), "AllFixture2").unwrap();
    fs::write(selected.join("different.txt"), "allfixture").unwrap();
    fs::write(
        selected.join("utf16.txt"),
        [0xfe, 0xff].into_iter().chain("云端\n海上月".encode_utf16().flat_map(u16::to_be_bytes)).collect::<Vec<_>>(),
    )
    .unwrap();
    fs::write(selected.join("latin.dat"), b"Fr\xFC hling").unwrap();
    let prefs = Prefs { roots: vec![selected], ..Default::default() };
    let cx = all_search::start(&data, &prefs).unwrap();
    let start = Instant::now();
    while !cx.engine.content_ready() {
        assert!(start.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(25))
    }
    let hits = |s: &str, mode: Mode, case: bool, word: bool, regex: bool| {
        let r = Request {
            query: s.into(),
            opt: Options { mode, case, word, regex, ..Default::default() },
            ..Default::default()
        };
        let res = search::execute(&cx, &r).unwrap();
        let mut out = res.rows().map(|row| (row.name().to_owned(), row.line)).collect::<Vec<_>>();
        out.sort();
        out
    };
    assert_eq!(hits("AllFixture", Mode::Content, false, false, false).len(), 3);
    assert_eq!(hits("AllFixture", Mode::Content, false, true, false).len(), 2);
    assert_eq!(hits("AllFixture", Mode::Content, true, true, false), vec![("word.txt".to_owned(), 1)]);
    assert_eq!(hits("AllF.xt(ure|remely)", Mode::Content, true, true, true).len(), 1);
    assert_eq!(hits("ext:txt content:海上月", Mode::Exact, false, false, false), vec![("utf16.txt".to_owned(), 2)]);
    assert_eq!(hits("ansicontent:Frü", Mode::Exact, false, false, false).len(), 1);
    let stale = Cancel::default();
    let next = stale.next();
    let mut g = Grep::new("AllFixture", GrepMode::Literal).unwrap();
    g.cancel = stale.clone();
    let stopped = fsearch::content::verify(&g, &[plain.as_os_str().as_bytes()], 10);
    assert!(stopped.files.is_empty());
    assert_eq!(stopped.read, 0);
    assert!(!stopped.complete);
    assert!(search::execute(&cx, &Request { query: "abc".into(), cancel: stale, ..Default::default() }).is_err());
    assert!(!next.stale());
    assert!(cx.engine.shutdown(Duration::from_secs(6)), "index workers did not stop");
    assert!(cx.engine.shutdown(Duration::ZERO));
    fs::remove_dir_all(&base).unwrap();
}
