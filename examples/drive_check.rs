//! Opt-in, image-backed validation of All.app. Mount discovery only queries
//! the OS mount table and volume root identities. The actual index roots,
//! settings and file operations are confined to this example's fixtures.
//! Run cargo run --locked --example drive_check -- --test-images after bundling.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
fn run(cmd: &mut Command) -> Vec<u8> {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}
struct Disk {
    file: PathBuf,
    label: String,
    at: Option<PathBuf>,
}
impl Disk {
    fn new(base: &Path, slug: &str, label: &str) -> Self {
        let file = base.join(format!("{slug}.dmg"));
        assert!(!file.exists());
        run(Command::new("/usr/bin/hdiutil")
            .args(["create", "-quiet", "-size", "32m", "-fs", "HFS+", "-nospotlight", "-volname", label])
            .arg(&file));
        Self { file, label: label.to_string(), at: None }
    }
    fn mount(&mut self) -> PathBuf {
        assert!(self.at.is_none());
        let spec = run(Command::new("/usr/bin/hdiutil")
            .args(["attach", "-plist", "-noautoopen", "-owners", "off", "-readwrite"])
            .arg(&self.file));
        let config = self.file.with_extension("plist");
        fs::write(&config, spec).unwrap();
        let data: Value = serde_json::from_slice(&run(Command::new("/usr/bin/plutil")
            .args(["-convert", "json", "-o", "-"])
            .arg(&config)))
        .unwrap();
        let location =
            data["system-entities"].as_array().unwrap().iter().find_map(|e| e["mount-point"].as_str()).unwrap();
        let path = PathBuf::from(location);
        self.at = Some(path.clone());
        assert_eq!(path, Path::new("/Volumes").join(&self.label));
        path
    }
    fn detach(&mut self) {
        if let Some(p) = &self.at {
            run(Command::new("/usr/bin/hdiutil").args(["detach", "-quiet"]).arg(p));
            self.at = None;
        }
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        if let Some(p) = &self.at {
            let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet"]).arg(p).status();
        }
    }
}
struct Search {
    app: Child,
    out: std::sync::mpsc::Receiver<String>,
}
impl Drop for Search {
    fn drop(&mut self) {
        drop(self.app.stdin.take());
        for _ in 0..50 {
            if self.app.try_wait().ok().flatten().is_some() {
                return;
            }
            sleep(Duration::from_millis(40));
        }
        let _ = self.app.kill();
        let _ = self.app.wait();
    }
}
impl Search {
    fn run(cmd: &Path, data: &Path, dirs: &[PathBuf]) -> Search {
        let mut client = Command::new(cmd);
        for d in dirs {
            client.arg("--root").arg(d);
        }
        let mut proc =
            client.arg("--data").arg(data).arg("--stdio").stdout(Stdio::piped()).stdin(Stdio::piped()).spawn().unwrap();
        let reader = BufReader::new(proc.stdout.take().unwrap());
        let (tx, out) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Self { app: proc, out }
    }
    fn ask(&mut self, x: Value) -> Value {
        let input = self.app.stdin.as_mut().unwrap();
        writeln!(input, "{x}").unwrap();
        input.flush().unwrap();
        let row = self.out.recv_timeout(Duration::from_secs(20)).expect("All did not return a response");
        serde_json::from_str(&row).unwrap()
    }
    fn check(&mut self, stage: &str, files: &[&str], bytes: u64, online: usize, first: Option<u64>) {
        let begin = Instant::now();
        loop {
            let v = self.ask(json!({"op":"status"}));
            let hits = self.ask(json!({"op":"all","q":"ext:txt"}));
            let dirs = self.ask(json!({"op":"all","q":"folder: exact:Inside"}));
            let mut names = Vec::new();
            if let Some(list) = hits["hits"].as_array() {
                for x in list {
                    names.push(x["path"].as_str().unwrap().rsplit('/').next().unwrap())
                }
            }
            names.sort();
            assert!(!names.contains(&"not-selected.txt"), "Scope leak");
            let ok = v["scope"] == "selected"
                && v["bytes"] == bytes
                && v["online"].as_array().is_some_and(|a| a.len() == online)
                && v["updating_volumes"] == false
                && hits["ok"] == true
                && names == files
                && dirs["ok"] == true
                && dirs["hits"][0]["size"].as_u64() == first;
            if ok {
                println!("PASS {stage} · {} online roots · {names:?} · {bytes} B · {:.1?}", online, begin.elapsed());
                break;
            }
            assert!(begin.elapsed() < Duration::from_secs(18), "timeout {stage}: {v}, {hits}, {dirs}");
            sleep(Duration::from_millis(40))
        }
    }
}
fn discover(a: &Path, b: &Path, want: &str) {
    let r = run(Command::new(env::current_exe().unwrap()).arg("mounts").arg(a).arg(b));
    assert_eq!(String::from_utf8(r).unwrap().trim(), want);
    println!("PASS automatic mount discovery · A/B = {want}");
}
fn main() {
    let args = env::args_os().collect::<Vec<_>>();
    if args.get(1).is_some_and(|x| x == "mounts") {
        fsearch::volumes::configure(&[]).unwrap();
        assert!(fsearch::volumes::automatic());
        for item in &args[2..] {
            print!("{}", u8::from(fsearch::volumes::online(item.as_encoded_bytes())))
        }
        return;
    }
    if args.len() != 2 || args[1] != "--test-images" {
        eprintln!("Use --test-images to create and mount temporary HFS+ test images.");
        return;
    }
    let cwd = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::create_dir_all(cwd.join("work")).unwrap();
    let exe = cwd.join("All.app/Contents/MacOS/All");
    let dir = cwd.join(format!("work/disk-probe-{}", std::process::id()));
    assert!(exe.is_file());
    fs::create_dir(&dir).unwrap();
    let a_tag = format!("All-QA-{}-A", std::process::id());
    let b_tag = format!("All-QA-{}-B", std::process::id());
    let path_a = Path::new("/Volumes").join(&a_tag);
    let path_b = Path::new("/Volumes").join(&b_tag);
    assert!(!path_a.exists() && !path_b.exists());
    let mut a = Disk::new(&dir, "A", &a_tag);
    let mut b = Disk::new(&dir, "B", &b_tag);
    let mut swap = Disk::new(&dir, "replacement", &b_tag);
    discover(&path_a, &path_b, "00");
    let a0 = a.mount();
    discover(&path_a, &path_b, "10");
    let b0 = b.mount();
    discover(&path_a, &path_b, "11");
    let first = a0.join("Chosen");
    let sub = first.join("Inside");
    let second = b0.join("Chosen");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(a0.join("not-selected.txt"), "excluded").unwrap();
    fs::write(b0.join("not-selected.txt"), "excluded").unwrap();
    fs::write(sub.join("alpha.txt"), "ALPHA").unwrap();
    fs::hard_link(sub.join("alpha.txt"), first.join("alias.txt")).unwrap();
    fs::write(second.join("beta.txt"), "BETAFIL").unwrap();
    let mut search = Search::run(&exe, &dir.join("data"), &[first.clone(), sub.clone(), second.clone()]);
    search.check("two volumes and nested roots", &["alias.txt", "alpha.txt", "beta.txt"], 12, 2, Some(5));
    fs::write(sub.join("alpha.txt"), "HELLO-TWELVE").unwrap();
    search.check("updated hard link", &["alias.txt", "alpha.txt", "beta.txt"], 19, 2, Some(12));
    b.detach();
    discover(&path_a, &path_b, "10");
    search.check("B ejected", &["alias.txt", "alpha.txt"], 12, 1, Some(12));
    swap.mount();
    fs::create_dir_all(&second).unwrap();
    fs::write(second.join("gamma.txt"), "XYZ").unwrap();
    discover(&path_a, &path_b, "11");
    search.check("different disk at B", &["alias.txt", "alpha.txt", "gamma.txt"], 15, 2, Some(12));
    swap.detach();
    search.check("replacement gone", &["alias.txt", "alpha.txt"], 12, 1, Some(12));
    b.mount();
    search.check("original B restored", &["alias.txt", "alpha.txt", "beta.txt"], 19, 2, Some(12));
    a.detach();
    discover(&path_a, &path_b, "01");
    search.check("A ejected", &["beta.txt"], 7, 1, None);
    b.detach();
    discover(&path_a, &path_b, "00");
    search.check("both ejected", &[], 0, 0, None);
    drop(search);
    assert!(a.at.is_none() && b.at.is_none() && swap.at.is_none());
    fs::remove_dir_all(&dir).unwrap();
    println!("PASS all image-backed live tests on shipped binary");
}
