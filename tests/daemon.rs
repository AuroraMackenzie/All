//! Daemon tests use only explicitly saved fixture roots. The subprocess is
//! always joined, including when an assertion fails.
#[path = "../src/compat/socket.rs"]
mod socket;
use all_search::config::{self, Prefs};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn ask(sock: &Path, req: Value) -> Value {
    let start = Instant::now();
    let mut s = loop {
        if let Ok(s) = socket::connect(sock) {
            break s;
        }
        assert!(start.elapsed() < Duration::from_secs(9), "local socket timeout");
        std::thread::sleep(Duration::from_millis(60))
    };
    s.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
    writeln!(s, "{req}").unwrap();
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}
#[test]
fn legacy_cli_respects_the_saved_scope_and_shares_the_index() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data = root.join("work").join(format!("d{}", std::process::id()));
    let fixture = data.with_file_name(format!("scope{}", std::process::id()));
    let selected = fixture.join("only");
    fs::create_dir_all(&selected).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(selected.join("alpha.rs"), "abcd").unwrap();
    fs::write(fixture.join("alpha-outer.rs"), "outside").unwrap();
    let mut p = Prefs { roots: vec![selected], ..Default::default() };
    p.filters.insert("rustlang".into(), "ext:rs".into());
    p.save(&data).unwrap();
    let bin = env!("CARGO_BIN_EXE_all-cli");
    let info = Command::new(bin).arg("--help").output().unwrap();
    assert!(
        String::from_utf8_lossy(&info.stderr).contains("ALL_DATA_DIR"),
        "this helper must recognize a chosen scope before it can run"
    );
    config::prepare(root, &data, &mut p).unwrap();
    let mut srv =
        Server(Command::new(bin).env("ALL_DATA_DIR", &data).arg("serve").stdin(Stdio::null()).spawn().unwrap());
    let sock = data.join("q.sock");
    let query = |v: Value| ask(&sock, v);
    let at = Instant::now();
    loop {
        let v = query(json!({"op":"status"}));
        if v["ok"] == true {
            assert_eq!(v["scope"], "selected");
            break;
        }
        assert!(at.elapsed() < Duration::from_secs(10), "{v}");
        std::thread::sleep(Duration::from_millis(45))
    }
    for r in [json!({"op":"all","q":"rustlang:"}), json!({"op":"search","q":"alpha"})] {
        let v = query(r);
        let hits = v["hits"].as_array().unwrap();
        assert_eq!(hits.len(), 1, "{v}");
        assert!(hits[0]["path"].as_str().unwrap().ends_with("only/alpha.rs"));
    }
    assert!(config::cache_dir(&data, &p).join("index.bin").is_file());
    let next = fixture.join("different");
    fs::create_dir_all(&next).unwrap();
    p.roots = vec![next];
    p.save(&data).unwrap();
    let start = Instant::now();
    while srv.0.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(6), "old daemon still scanning an unselected folder");
        std::thread::sleep(Duration::from_millis(35))
    }
    drop(srv);
    fs::remove_dir_all(&data).unwrap();
    fs::remove_dir_all(&fixture).unwrap()
}

// A portable app and its private index can live in a deeply nested folder.
// The socket must stay beside those settings, without changing the process cwd.
#[test]
fn long_portable_paths_keep_the_daemon_in_the_selected_directory() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("deep-socket-{}", std::process::id()));
    let data = root.join("本地索引 ".repeat(12)).join("data");
    let selected = root.join("files");
    fs::create_dir_all(&selected).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(selected.join("unique-local-socket.rs"), "sample").unwrap();
    let p = Prefs { roots: vec![selected], ..Default::default() };
    p.save(&data).unwrap();
    let bin = env!("CARGO_BIN_EXE_all-cli");
    let mut daemon =
        Server(Command::new(bin).env("ALL_DATA_DIR", &data).arg("serve").stdin(Stdio::null()).spawn().unwrap());
    let start = Instant::now();
    while !data.join("q.sock").exists() {
        assert!(daemon.0.try_wait().unwrap().is_none(), "daemon could not create its socket");
        assert!(start.elapsed() < Duration::from_secs(9), "no local socket at a long path");
        std::thread::sleep(Duration::from_millis(25));
    }
    loop {
        let client = Command::new(bin).env("ALL_DATA_DIR", &data).arg("status").current_dir(&root).output().unwrap();
        assert!(client.status.success(), "{}", String::from_utf8_lossy(&client.stderr));
        let value: Value = serde_json::from_slice(&client.stdout).unwrap();
        if value["ok"] == true {
            assert_eq!(value["scope"], "selected", "{value}");
            assert_eq!(value["roots"], json!([root.join("files")]));
            break;
        }
        assert!(value["error"].as_str().is_some_and(|s| s.starts_with("Indexing names")), "{value}");
        assert!(start.elapsed() < Duration::from_secs(15), "{value}");
        std::thread::sleep(Duration::from_millis(60));
    }
    drop(daemon);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn deep_socket_paths_are_thread_local() {
    let cwd = std::env::current_dir().unwrap();
    let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("socket-cwd-{}", std::process::id()));
    std::thread::scope(|scope| {
        for i in 0..4 {
            let directory = parent.join(format!("{}-{i}", "directory-".repeat(12)));
            let cwd = &cwd;
            scope.spawn(move || {
                fs::create_dir_all(&directory).unwrap();
                let path = directory.join("q.sock");
                let listener = socket::bind(&path).unwrap();
                assert_eq!(&std::env::current_dir().unwrap(), cwd);
                let mut client = socket::connect(&path).unwrap();
                writeln!(client, "{i}").unwrap();
                let (incoming, _) = listener.accept().unwrap();
                incoming.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut line = String::new();
                BufReader::new(incoming).read_line(&mut line).unwrap();
                assert_eq!(line.trim(), i.to_string());
                assert!(path.exists());
            });
        }
    });
    assert_eq!(std::env::current_dir().unwrap(), cwd);
    fs::remove_dir_all(parent).unwrap();
}
