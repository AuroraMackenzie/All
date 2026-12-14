//! A hard link is a distinct search path but contributes only once to
//! common ancestors. A change through either alias must reach both postings.
use all_search::{
    config::{Mode, Options, Prefs},
    search::{self, Request},
};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};
fn wait(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > Duration::from_secs(7) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(40))
    }
    true
}
#[test]
fn edit_updates_content_for_links_in_different_directories() {
    let base =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("links-content-{}", std::process::id()));
    let a = base.join("tree/first");
    let b = base.join("tree/second");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let file = a.join("one.txt");
    let alias = b.join("two.txt");
    let same = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let edit = |path: &std::path::Path, text: &str| {
        fs::write(path, text).unwrap();
        fs::OpenOptions::new().write(true).open(path).unwrap().set_modified(same).unwrap();
    };
    edit(&file, "FirstVersion");
    fs::hard_link(&file, &alias).unwrap();
    for i in 0..640 {
        fs::write(a.join(format!("unrelated-{i}.txt")), format!("doc#{i:04}")).unwrap();
    }
    let prefs = Prefs { roots: vec![base.join("tree")], ..Default::default() };
    let cx = all_search::start(&base.join("data"), &prefs).unwrap();
    let names = |q: &str| {
        let r = search::execute(
            &cx,
            &Request {
                query: q.into(),
                opt: Options { mode: Mode::Content, ..Default::default() },
                ..Default::default()
            },
        )
        .unwrap();
        let mut out = r.rows().map(|r| r.name().to_string()).collect::<Vec<_>>();
        out.sort();
        out
    };
    let both = ["one.txt", "two.txt"];
    assert!(wait(|| cx.engine.content_ready()));
    assert_eq!(names("FirstVersion"), both);
    let original = cx.engine.total_for(b"/").unwrap().bytes;
    assert_eq!(original, 640 * 8 + 12);
    edit(&alias, "OtherVersion");
    let first = wait(|| cx.engine.status().overlay > 0 && names("OtherVersion") == both);
    let interim = names("OtherVersion");
    let counted = cx.engine.total_for(b"/").unwrap().bytes;
    edit(&file, "Finally a longer string");
    let second = wait(|| cx.engine.total_for(b"/").unwrap().bytes == original + 11 && names("longer string") == both);
    // Check again after the quiet-period sync, when temporary direct
    // reads of dirty files are no longer hiding stale segment metadata.
    std::thread::sleep(Duration::from_millis(2950));
    let results = names("longer string");
    let after = cx.engine.total_for(b"/").unwrap().bytes;
    assert!(cx.engine.shutdown(Duration::from_secs(5)));
    fs::remove_dir_all(base).unwrap();
    assert!(first, "same length {interim:?}");
    assert!(second, "different length {results:?}");
    assert_eq!(results, both);
    assert_eq!((counted, after), (original, original + 11));
}
