//! Standalone CLI / JSONL / MCP tests. All roots are in work/.
use all_search::config::Prefs;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
fn base(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("work").join(format!("{}-{}", tag, std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}
fn messages(root: &Path, data: &Path, flag: &str, messages: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_All"))
        .current_dir(root)
        .arg("--root")
        .arg(root)
        .arg("--data")
        .arg(data)
        .arg("--wait-content")
        .arg(flag)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for msg in messages {
        writeln!(&mut stdin, "{msg}").unwrap()
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().lines().map(|s| serde_json::from_str(s).unwrap()).collect()
}
#[test]
fn mac_imageio_reports_fixture_dimensions() {
    let data = base("media-db");
    let assets = base("image-fixture");
    fs::write(assets.join("Sample.png"), include_bytes!("../docs/All.png")).unwrap();
    let res = messages(
        &assets,
        &data,
        "--stdio",
        &[
            json!({"op":"all","q":"pic: dimensions:512x512 orientation:square","id":72}),
            json!({"op":"all","q":"pic: width:>512","id":73}),
            json!({"op":"status","id":74}),
        ],
    );
    assert_eq!(res[0]["id"], 72);
    assert!(res[0]["hits"][0]["path"].as_str().unwrap().ends_with("Sample.png"));
    assert!(res[1]["hits"].as_array().unwrap().is_empty());
    assert_eq!(res[2]["scope"], "selected");
    assert_eq!(res[2]["online"][0], json!(&assets));
    fs::remove_dir_all(&data).unwrap();
    fs::remove_dir_all(&assets).unwrap();
}
#[test]
fn embedded_mcp_and_stdio_use_the_same_scope() {
    let temp = base("bridge");
    let root = temp.join("工程");
    let data = temp.join("data");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&data).unwrap();
    fs::write(root.join("Alpha.rs"), "fn AllSearchBeta() {}\n").unwrap();
    fs::write(temp.join("AlphaHidden.rs"), "fn AllSearchBeta() { }\n").unwrap();
    let mut prefs = Prefs::default();
    prefs.filters.insert("rustlang".into(), "ext:rs".into());
    prefs.record(root.join("Alpha.rs").to_str().unwrap());
    prefs.save(&data).unwrap();
    let res = messages(
        &root,
        &data,
        "--stdio",
        &[
            json!({"op":"all","q":"rustlang: runcount:1","id":1}),
            json!({"op":"all","q":"alpha","options":{"case":true},"id":2}),
            json!({"op":"search","q":"Alpha","id":3}),
            json!({"op":"all","q":"size:invalid","id":4}),
        ],
    );
    assert_eq!(res[0]["hits"].as_array().unwrap().len(), 1, "{res:?}");
    assert!(res[1]["hits"].as_array().unwrap().is_empty());
    assert_eq!(res[2]["hits"].as_array().unwrap().len(), 1);
    assert_eq!(res[3]["ok"], false);
    assert_eq!(res[3]["id"], 4);
    let rpc = |id: i64, method: &str, params: Value| json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
    let answer = messages(
        &root,
        &data,
        "--mcp",
        &[
            rpc(
                1,
                "initialize",
                json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"All local test","version":"1"}}),
            ),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            rpc(2, "tools/list", json!({})),
            rpc(3, "tools/call", json!({"name":"find_files","arguments":{"query":"Alpha","path":root}})),
            rpc(4, "tools/call", json!({"name":"grep","arguments":{"query":"AllSearchBeta","path":root}})),
        ],
    );
    assert_eq!(answer.len(), 4, "{answer:#?}");
    assert_eq!(answer[0]["result"]["serverInfo"]["name"], "all");
    assert!(answer[1]["result"]["tools"].as_array().unwrap().len() >= 3);
    for i in [2, 3] {
        let text = answer[i]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Alpha.rs") && !text.contains("AlphaHidden.rs"), "{text}")
    }
    fs::remove_dir_all(&temp).unwrap()
}
