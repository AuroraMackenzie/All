use all_search::{catalog::Row, lists};
use std::{fs, path::PathBuf};
fn folder(label: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("work/{label}-{}", std::process::id()));
    fs::create_dir_all(&p).unwrap();
    p
}
fn entries() -> Vec<Row> {
    vec![
        Row { path: "/archive/空目录".into(), kind: 1, ..Default::default() },
        Row { path: "/archive/照片".into(), kind: 1, size: 4294967307, ..Default::default() },
        Row {
            path: "/archive/照片/\"雪\", 2026\n计划.jpg".into(),
            size: 4294967307,
            modified: 1_700_000_000,
            ..Default::default()
        },
    ]
}
#[test]
fn offline_roundtrip_preserves_known_zero_and_exact_bytes() {
    let base = folder("lists");
    let file = base.join("photo.efu");
    assert_eq!(lists::export(&file, entries().into_iter()).unwrap(), 3);
    let rows = lists::load(&file).unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows[0].folder() && !rows[0].partial && rows[0].size == 0, "known empty directory: {:?}", rows[0]);
    assert!(rows[1].folder() && !rows[1].partial);
    assert_eq!(rows[1].size, 4294967307);
    assert_eq!(rows[2].name(), "\"雪\", 2026\n计划.jpg");
    assert_eq!(rows[2].modified, 1700000000);
    assert!(rows.iter().all(|r| !r.source.is_empty()));
    fs::remove_dir_all(base).unwrap()
}
#[test]
fn json_lists_remain_offline_and_deduplicate() {
    let base = folder("json-lists");
    for suffix in ["json", "jsonl"] {
        let file = base.join(format!("目录.{suffix}"));
        let mut items = entries();
        items[1].partial = true;
        items.push(items[2].clone());
        assert_eq!(lists::export(&file, items.into_iter()).unwrap(), 4);
        let back = lists::load(&file).unwrap();
        assert_eq!(back.len(), 3);
        assert!(back[1].partial);
        assert_eq!(back[2].path, entries()[2].path);
        assert_eq!(back[2].source, file.to_string_lossy());
    }
    fs::remove_dir_all(base).unwrap()
}
#[test]
fn live_exports_get_file_details_without_changing_the_folder_total() {
    use std::{os::macos::fs::MetadataExt, process::Command};
    let base = folder("export-meta");
    let root = base.join("root");
    let dir = root.join("范围");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("甲"), "17 logical bytes!").unwrap();
    fs::hard_link(dir.join("甲"), dir.join("别名")).unwrap();
    let meta = fs::symlink_metadata(&dir).unwrap();
    let search = || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_All"));
        c.arg("--root").arg(&root).arg("--data").arg(base.join("db")).args(["--query", "folder:", "--json"]);
        c
    };
    for ext in ["efu", "csv", "json", "jsonl"] {
        let dest = base.join(format!("清单.{ext}"));
        let result = search().arg("--export").arg(&dest).output().unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let rows = lists::load(&dest).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].size, 17);
        assert_eq!(rows[0].created, meta.st_birthtime(), "missing birth time in {ext}");
        assert_eq!(rows[0].flags() & 16, 16);
        if ext != "efu" {
            assert!(rows[0].accessed > 0)
        }
    }
    let result = search().arg("--metadata").output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let v: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(v["hits"][0]["created"], meta.st_birthtime());
    assert_eq!(v["hits"][0]["size"], 17);
    assert_eq!(v["hits"][0]["attributes"], 16);
    // Imported paths can happen to exist on the local disk. Never stat
    // such a path to fill an empty date and rewrite the imported snapshot.
    let offline = base.join("offline.json");
    let row = Row { path: dir.to_string_lossy().into_owned(), size: 300, kind: 1, ..Default::default() };
    lists::export(&offline, [row]).unwrap();
    let back = base.join("offline.efu");
    let old = Command::new(env!("CARGO_BIN_EXE_All"))
        .arg("--data")
        .arg(base.join("db"))
        .arg("--list")
        .arg(offline)
        .args(["--query", "folder:", "--metadata", "--json"])
        .arg("--export")
        .arg(&back)
        .output()
        .unwrap();
    assert!(old.status.success());
    let imported = lists::load(&back).unwrap();
    assert_eq!(imported[0].size, 300);
    assert_eq!(imported[0].created, 0);
    fs::remove_dir_all(base).unwrap();
}
#[test]
fn cancelled_export_keeps_the_previous_file_and_no_partial_output() {
    let base = folder("stop-export");
    let dest = base.join("名单.csv");
    fs::write(&dest, "previous").unwrap();
    // Imported rows must be inert, even on a matching local path.
    let rows = entries().into_iter().map(|r| Row { source: "old".into(), ..r });
    let v = lists::export_results(&dest, rows, |n| n < 2);
    assert!(v.unwrap_err().contains("canceled"));
    assert_eq!(fs::read_to_string(&dest).unwrap(), "previous");
    assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn mac_backslashes_are_filename_characters_and_offline_paths_stay_offline() {
    let base = folder("slashes");
    let row = Row { path: "/archive/A\\B\\".into(), size: 28, ..Default::default() };
    assert_eq!(row.name(), "A\\B\\");
    let path = base.join("chars.efu");
    lists::export(&path, [row.clone()]).unwrap();
    let found = lists::load(&path).unwrap();
    assert_eq!(found[0].name(), row.name());
    assert_eq!(found[0].path, row.path);
    assert!(!found[0].folder());
    let foreign = base.join("foreign.csv");
    fs::write(&foreign, "Filename,Size,Attributes\r\nC:\\Archive\\,,16\r\nC:\\Archive\\File,42,32\r\n").unwrap();
    let found = lists::load(&foreign).unwrap();
    assert_eq!(found[0].size, 42);
    assert!(found[0].folder() && found[0].partial);
    fs::remove_dir_all(base).unwrap()
}

#[test]
fn list_read_can_stop_early_in_every_format() {
    let base = folder("stop-list");
    for ext in ["json", "jsonl", "txt", "efu", "csv"] {
        let path = base.join(format!("list.{ext}"));
        lists::export(&path, entries()).unwrap();
        let err = lists::load_with(&path, |n| n < 2).unwrap_err();
        assert!(err.contains("canceled"), "{ext} {err}");
    }
    let path = base.join("foreign.efu");
    fs::write(&path, "Filename,Size,Attributes\n/,,16\n/A,,16\n/A/B,9,32\n/A/B,12,32\n/A/C,44,32\n/A\\NotInA,5,32\n")
        .unwrap();
    let r = lists::load(&path).unwrap();
    assert_eq!(r[0].size, 61);
    assert_eq!(r[1].size, 56);
    assert!(r[0].partial && r[1].partial);
    assert_eq!(r.len(), 5);
    fs::remove_dir_all(base).unwrap();
}
