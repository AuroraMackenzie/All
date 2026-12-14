//! The same path can refer to different file contents when another drive
//! takes a previous mount point. Keep all writes in a controlled project fixture.
use all_search::config::{self, Prefs};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};
fn ask(data: &Path, mode: &str, q: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_All"))
        .arg("--data")
        .arg(data)
        .args(["--mode", mode, "--wait-content", "--json", "--query", q])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let r: Value = serde_json::from_slice(&output.stdout).unwrap();
    r["hits"].as_array().unwrap().iter().map(|v| v["path"].as_str().unwrap().to_owned()).collect()
}
fn write_same_time(path: &Path, s: &str) {
    fs::write(path, s).unwrap();
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();
}
#[test]
fn cached_drive_swapped_at_same_path_with_matching_size_and_mtime() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("swap-{}", std::process::id()));
    let data = root.join("index");
    let local = root.join("Local");
    let disk = root.join("Drive 甲");
    let prev = root.join("Offline");
    for d in [&data, &local, &disk] {
        fs::create_dir_all(d).unwrap()
    }
    fs::write(local.join("local.txt"), "LocalNeedle").unwrap();
    fs::write(root.join("excluded.txt"), "LocalNeedle").unwrap();
    let article = disk.join("article.txt");
    write_same_time(&article, "AlphaOldNeedle");
    fs::write(disk.join("old.txt"), b"old").unwrap();
    let p = Prefs { roots: config::roots(&[local.clone(), disk.clone()]).unwrap(), ..Default::default() };
    p.save(&data).unwrap();
    assert_eq!(ask(&data, "content", "AlphaOldNeedle").len(), 1);
    fs::rename(&disk, &prev).unwrap();
    fs::create_dir(&disk).unwrap();
    write_same_time(&article, "OmegaNewNeedle");
    fs::write(disk.join("new.txt"), b"present").unwrap();
    let found = ask(&data, "content", "OmegaNewNeedle");
    assert_eq!(
        found,
        vec![article.to_str().unwrap()],
        "a different mounted directory must replace old content postings"
    );
    assert_eq!(ask(&data, "content", "LocalNeedle").len(), 1);
    assert!(ask(&data, "content", "AlphaOldNeedle").is_empty());
    assert_eq!(ask(&data, "exact", "new.txt").len(), 1);
    assert!(ask(&data, "exact", "old.txt").is_empty());
    fs::remove_dir_all(&disk).unwrap();
    assert_eq!(ask(&data, "exact", "").len(), 1, "selected scope when one volume is missing");
    fs::rename(&prev, &disk).unwrap();
    assert_eq!(ask(&data, "content", "AlphaOldNeedle").len(), 1);
    fs::remove_dir_all(root).unwrap();
}

// A same-length save can preserve mtime, including atomic saves that swap
// the inode. Both variants must invalidate the file's old posting list.
#[test]
fn preserved_modification_time_does_not_hide_a_text_edit() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("in-place-{}", std::process::id()));
    let data = root.join("index");
    let folder = root.join("text");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&data).unwrap();
    let file = folder.join("book.txt");
    write_same_time(&file, "AlphaOldNeedle");
    let p = Prefs { roots: vec![folder], ..Default::default() };
    p.save(&data).unwrap();
    let expected = vec![file.to_string_lossy().into_owned()];
    assert_eq!(ask(&data, "content", "AlphaOldNeedle"), expected);
    write_same_time(&file, "OmegaNewNeedle");
    let inplace = ask(&data, "content", "OmegaNewNeedle");
    let temp = root.join("replacement");
    write_same_time(&temp, "DeltaNowNeedle");
    fs::rename(temp, &file).unwrap();
    let replaced = ask(&data, "content", "DeltaNowNeedle");
    let old = ask(&data, "content", "AlphaOldNeedle");
    fs::remove_dir_all(root).unwrap();
    assert_eq!(inplace, expected, "same-inode overwrite, same length and mtime");
    assert_eq!(replaced, expected, "atomic rename, same length and mtime");
    assert!(old.is_empty());
}
