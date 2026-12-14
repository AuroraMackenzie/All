use std::{fs, path::PathBuf, process::Command};
fn temp(label: &str) -> PathBuf {
    let dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("language-{}-{label}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn english_is_the_default_and_languages_do_not_change_search_or_private_text() {
    let dir = temp("results");
    let list = dir.join("list.json");
    let original = "搜索";
    fs::write(&list, r#"[{"path":"/Example/搜索.txt","size":123},{"path":"/Example/名前.pdf","size":2}]"#).unwrap();
    for code in ["", "en", "es", "zh-Hans", "zh-Hant", "it", "fr", "de", "pt-BR", "ja", "ko"] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_All"));
        c.arg("--data").arg(&dir).arg("--list").arg(&list);
        if !code.is_empty() {
            c.args(["--language", code]);
        }
        let o = c.args(["--query", original, "--json"]).output().unwrap();
        assert!(o.status.success(), "{code}: {}", String::from_utf8_lossy(&o.stderr));
        let r: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!(r["count"], 1);
        assert_eq!(r["hits"][0]["path"], "/Example/搜索.txt");
        assert_eq!(r["hits"][0]["size"], 123);
    }
    assert!(!dir.join("settings.json").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn errors_follow_the_selected_language_without_touching_the_catalog() {
    let dir = temp("errors");
    let list = dir.join("list.json");
    fs::write(&list, "[]").unwrap();
    let mut messages = std::collections::HashSet::new();
    for code in ["en", "es", "zh-Hans", "zh-Hant", "it", "fr", "de", "pt-BR", "ja", "ko"] {
        let out = Command::new(env!("CARGO_BIN_EXE_All"))
            .arg("--data")
            .arg(&dir)
            .arg("--list")
            .arg(&list)
            .args(["--language", code, "--query", "\"unfinished"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let s = String::from_utf8(out.stderr).unwrap();
        assert!(!s.contains("--language"), "{s}");
        assert!(messages.insert(s));
    }
    assert_eq!(messages.len(), 10);
    fs::remove_dir_all(dir).unwrap();
}
