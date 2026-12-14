//! Exercise the optional query-only loopback API with disposable files.
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};
const TOKEN: &str = "local-fixture-not-a-credential";
struct Service(Child, PathBuf, String);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = fs::remove_dir_all(&self.1);
    }
}
impl Service {
    fn new(kind: &str) -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("work/{kind}-{}", std::process::id()));
        let root = base.join("scope");
        fs::create_dir_all(root.join("照片")).unwrap();
        fs::write(root.join("照片/a.jpg"), b"123456789").unwrap();
        fs::hard_link(root.join("照片/a.jpg"), root.join("照片/alias.jpg")).unwrap();
        fs::write(base.join("outside.jpg"), b"outside").unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_All"))
            .arg("--root")
            .arg(&root)
            .arg("--data")
            .arg(base.join("data"))
            .args([format!("--{kind}"), "0".into()])
            .env("ALL_ACCESS_TOKEN", TOKEN)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut s = Self(child, base, String::new());
        let mut hello = String::new();
        BufReader::new(s.0.stdout.take().unwrap()).read_line(&mut hello).unwrap();
        let announce: Value = serde_json::from_str(&hello).expect("query endpoint ready");
        s.2 = announce["listening"].as_str().unwrap().to_string();
        assert!(s.2.starts_with("127.0.0.1:"));
        s
    }
    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(&self.2).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream
    }
}
#[test]
fn http_requires_token_and_paginates_metadata_only() {
    let s = Service::new("http");
    let fetch = |path: &str, key: &str| {
        let mut stream = s.connect();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {key}\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    };
    assert!(fetch("/?search=jpg", "wrong").starts_with("HTTP/1.1 401"));
    let page = |q: &str| {
        let body = fetch(q, TOKEN);
        assert!(body.starts_with("HTTP/1.1 200"), "{body}");
        serde_json::from_str::<Value>(body.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let result = page("/?search=folder%3A+%E7%85%A7%E7%89%87&json=1&size_column=1&path_column=1");
    assert_eq!(result["totalResults"], 1);
    assert_eq!(result["results"][0]["type"], "folder");
    assert_eq!(result["results"][0]["size"], "9");
    assert_eq!(result["results"][0]["name"], "照片");
    let result = page("/?s=ext%3Ajpg&j=1&c=1&o=1&sort=name");
    assert_eq!(result["totalResults"], 2);
    assert_eq!(result["results"].as_array().unwrap().len(), 1);
    assert_eq!(result["results"][0]["name"], "alias.jpg");
    assert!(fetch("/scope/a.jpg", TOKEN).starts_with("HTTP/1.1 404"));
}
#[test]
fn etp_query_session_shares_the_directory_totals() {
    let s = Service::new("etp");
    let mut stream = s.connect();
    let mut input = BufReader::new(stream.try_clone().unwrap());
    let mut send = |cmd: &str| {
        if !cmd.is_empty() {
            write!(stream, "{cmd}\r\n").unwrap()
        }
        let mut result = String::new();
        input.read_line(&mut result).unwrap();
        if result.as_bytes().get(3) == Some(&b'-') {
            loop {
                let mut l = String::new();
                assert_ne!(input.read_line(&mut l).unwrap(), 0);
                let last = l.starts_with("200 ");
                result.push_str(&l);
                if last {
                    break;
                }
            }
        }
        result
    };
    assert!(send("").starts_with("220 "));
    assert!(send("SITE EVERYTHING QUERY").starts_with("530 "));
    assert!(send("USER All").starts_with("331 "));
    assert!(send(&format!("PASS {TOKEN}")).starts_with("230 "));
    for cmd in [
        "SITE EVERYTHING SEARCH folder:",
        "SITE EVERYTHING SIZE_COLUMN 1",
        "SITE EVERYTHING PATH_COLUMN 1",
        "SITE EVERYTHING COUNT 10",
    ] {
        assert!(send(cmd).starts_with("200 "), "{cmd}")
    }
    let r = send("SITE EVERYTHING QUERY");
    for line in [" RESULT_COUNT 1\r\n", " SIZE 9\r\n", " FOLDER 照片\r\n", "200 End.\r\n"] {
        assert!(r.contains(line), "{r}")
    }
    assert!(send("EVERYTHING SEARCH ext:jpg").starts_with("200 "));
    assert!(send("EVERYTHING FILTER_SEARCH alias").starts_with("200 "));
    let r = send("EVERYTHING QUERY");
    assert!(r.contains(" RESULT_COUNT 1\r\n") && r.contains(" FILE alias.jpg\r\n"), "{r}");
    assert!(send("RETR a.jpg").starts_with("502 "));
    assert!(send("QUIT").starts_with("221 "));
}
