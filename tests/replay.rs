//! A one-shot invocation must catch directory events that have not yet
//! crossed FSEvents' history/live boundary when the saved catalog is opened.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};
fn ask(a: &Path, b: &Path, data: &Path) -> (u64, String) {
    let now = Instant::now();
    let child = Command::new(env!("CARGO_BIN_EXE_All"))
        .arg("--root")
        .arg(a)
        .arg("--root")
        .arg(b)
        .arg("--data")
        .arg(data)
        .args(["--query", "folder: test-replay", "--json"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&child.stderr);
    assert!(child.status.success(), "{log}");
    let r: serde_json::Value = serde_json::from_slice(&child.stdout).unwrap();
    assert_eq!(r["count"], 1, "{r}");
    (
        r["hits"][0]["size"].as_u64().unwrap(),
        format!("{}ms {}", now.elapsed().as_millis(), log.trim().replace('\n', " | ")),
    )
}
#[test]
fn immediate_offline_file_changes_are_visible_after_reopen() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("replay-{}", std::process::id()));
    let a = root.join("main");
    let b = root.join("外接盘");
    let sub = a.join("test-replay");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(sub.join("first"), [0; 32]).unwrap();

    let mut failures = 0;
    let mut expected = 32;
    for i in 1..=16 {
        let db = root.join(format!("db-{i}"));
        assert_eq!(ask(&a, &b, &db).0, expected);

        let group = (i - 1) / 4;
        let change = sub.join(format!("new-{group}"));
        let moved = b.join(format!("moved-{group}"));
        match i % 4 {
            1 => fs::write(&change, [1u8; 9]).unwrap(),
            2 => fs::write(&change, vec![2; 20 + i]).unwrap(),
            3 => fs::rename(&change, &moved).unwrap(),
            _ => {
                fs::remove_file(sub.join("first")).unwrap();
                fs::rename(&moved, sub.join("first")).unwrap();
                fs::write(sub.join("first"), vec![3; 52 + i]).unwrap();
            }
        }
        expected = fs::read_dir(&sub).unwrap().map(|r| r.unwrap().metadata().unwrap().len()).sum();
        let (n, log) = ask(&a, &b, &db);
        println!("trial {i:2} expected {expected:3}, got {n:3} · {log}");
        if n != expected {
            failures += 1
        }
    }
    fs::remove_dir_all(root).unwrap();
    assert_eq!(failures, 0, "{failures} stale results in 16 rapid restarts");
}
