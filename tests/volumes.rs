use all_search::{
    config::Prefs,
    search::{self, Request},
};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
fn wait(msg: &str, done: impl Fn() -> bool) {
    let t = Instant::now();
    while !done() {
        assert!(t.elapsed() < Duration::from_secs(10), "{msg}");
        thread::sleep(Duration::from_millis(30))
    }
    println!("{msg} in {}ms", t.elapsed().as_millis())
}
#[test]
fn unavailable_selection_is_kept_and_rejoins() {
    let base =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("volume-test-{}", std::process::id()));
    let selected = base.join("USB 模拟盘/索引目录");
    let ejected = base.join("offline");
    let data = base.join("db");
    fs::create_dir_all(&selected).unwrap();
    fs::write(base.join("USB 模拟盘/secret.txt"), "never included").unwrap();
    fs::write(selected.join("one.txt"), "abcd").unwrap();
    let prefs = Prefs { roots: vec![selected.clone()], ..Default::default() };
    let cx = all_search::start(&data, &prefs).unwrap();
    let paths =
        || search::execute(&cx, &Request::default()).unwrap().rows().map(|r| r.name().to_owned()).collect::<Vec<_>>();
    wait("initial", || cx.engine.status().ready);
    assert_eq!(paths(), vec!["one.txt"]);
    let status = || cx.request(&json!({"op":"status"})).unwrap();
    let ready = status();
    assert_eq!(ready["searchable"], 1);
    assert_eq!(ready["bytes"], 4);
    assert_eq!(ready["partial"], false);
    assert!(ready["full_disk_access"].is_null());
    fs::rename(&selected, &ejected).unwrap();
    wait("selected root went offline", || fsearch::volumes::current().is_empty() && paths().is_empty());
    assert_eq!(status()["scope"], "selected");
    assert_eq!(status()["searchable"], 0);
    assert_eq!(status()["partial"], true);
    let combined = all_search::config::adding(&prefs.roots, std::slice::from_ref(&ejected)).unwrap();
    assert_eq!(combined.len(), 2);
    assert!(combined.contains(&selected));
    assert!(combined.contains(&ejected));
    fs::create_dir_all(&selected).unwrap();
    fs::write(selected.join("two.txt"), "changed").unwrap();
    wait("new identity at original path", || paths() == ["two.txt"]);
    assert_eq!(cx.engine.total_for(b"/").unwrap().bytes, 7);
    fs::remove_dir_all(&selected).unwrap();
    wait("unplug", || fsearch::volumes::current().is_empty() && paths().is_empty());
    fs::rename(&ejected, &selected).unwrap();
    wait("original returns", || paths() == ["one.txt"]);
    assert_eq!(cx.engine.total_for(b"/").unwrap().bytes, 4);
    assert!(cx.engine.shutdown(Duration::from_secs(6)), "index workers did not stop");
    assert!(cx.engine.shutdown(Duration::ZERO));
    fs::remove_dir_all(&base).unwrap();
}
