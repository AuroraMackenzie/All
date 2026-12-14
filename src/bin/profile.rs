//! Opt-in local PGO experiment. Inputs and output are separated from the
//! shipping application. No install, rustup mutation, or background service.
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
const TARGET: &str = "aarch64-apple-darwin";
const HELP: &str = "profile [--profdata PATH] [--snapshot DIR] [--corpus FILE] [--text]\n\
Run an isolated PGO experiment in work/. Default inputs are synthetic and engine/src.\n\
--text allows reading the documents listed in a snapshot. Both --corpus and --text require --snapshot.\n\
Leaves release builds and All.app unchanged. Requires llvm-profdata matching rustc.";

fn check(c: &mut Command) -> io::Result<()> {
    let status = c.status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("{c:?} · {status}"))) }
}
fn output(c: &mut Command) -> io::Result<String> {
    let out = c.output()?;
    if !out.status.success() {
        return Err(io::Error::other(format!("{c:?} · {} · {}", out.status, String::from_utf8_lossy(&out.stderr))));
    }
    String::from_utf8(out.stdout).map_err(io::Error::other)
}
fn rust_tool() -> io::Result<PathBuf> {
    let prefix = output(Command::new("rustc").args(["--print", "sysroot"]))?;
    Ok(Path::new(prefix.trim()).join("lib/rustlib").join(TARGET).join("bin/llvm-profdata"))
}
fn regular_copy(from: &Path, to: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(from)?.is_file() {
        return Err(io::Error::other(format!("Expected a regular file · {}", from.display())));
    }
    let mut input = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(from)?;
    let mut dest = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?;
    io::copy(&mut input, &mut dest)?;
    Ok(())
}
fn copy_index(snapshot: &Path, snap: &Path, with_text: bool) -> io::Result<()> {
    fs::create_dir(snap)?;
    regular_copy(&snapshot.join("index.bin"), &snap.join("index.bin"))?;
    if fsearch::index::Index::load(&snap.join("index.bin")).is_none() {
        return Err(io::Error::other("Incompatible snapshot. Export it again with this version of All."));
    }
    fs::create_dir(snap.join("content"))?;
    if with_text {
        let src = snapshot.join("content");
        if !fs::symlink_metadata(&src)?.is_dir() {
            return Err(io::Error::other("Missing content directory in snapshot"));
        }
        for file in fs::read_dir(src)? {
            let file = file?;
            if file.file_type()?.is_file() && file.path().extension().is_none_or(|x| x != "tmp") {
                regular_copy(&file.path(), &snap.join("content").join(file.file_name()))?;
            }
        }
    }
    Ok(())
}
fn compile(base: &Path, flag: &str, rig: bool) -> io::Result<PathBuf> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let common = || {
        let mut c = Command::new(&cargo);
        c.env("CARGO_ENCODED_RUSTFLAGS", format!("-Ctarget-cpu=apple-m1\u{1f}{flag}"))
            .args(["build", "--release", "--locked", "--offline", "--target", TARGET, "--target-dir"])
            .arg(base);
        c
    };
    check(common().args(["--bin", "All", "--bin", "all-cli", "--bin", "verify"]))?;
    if rig {
        check(common().args(["--manifest-path", "engine/Cargo.toml", "--example", "rig"]))?
    }
    Ok(base.join(TARGET).join("release"))
}
fn digest(log: &str) -> io::Result<&str> {
    if !log.lines().any(|s| s.starts_with("PASS ")) {
        return Err(io::Error::other("Query verification failed"));
    }
    log.lines().find(|s| s.starts_with("DIGEST ")).ok_or_else(|| io::Error::other("Missing result digest"))
}
fn main() -> io::Result<()> {
    let mut argv = env::args_os().skip(1);
    let (mut profdata, mut snapshot, mut corpus, mut text) = (None, None, None, false);
    while let Some(key) = argv.next() {
        let mut next = || {
            argv.next()
                .map(PathBuf::from)
                .ok_or_else(|| io::Error::other(format!("Missing value for {key:?}")))?
                .canonicalize()
        };
        match key.to_str() {
            Some("--help" | "-h") => {
                println!("{HELP}");
                return Ok(());
            }
            Some("--profdata") => profdata = Some(next()?),
            Some("--snapshot") => snapshot = Some(next()?),
            Some("--corpus") => corpus = Some(next()?),
            Some("--text") => text = true,
            _ => return Err(io::Error::other(HELP)),
        }
    }
    if snapshot.is_none() && (corpus.is_some() || text) {
        return Err(io::Error::other(HELP));
    }
    let tool = if let Some(p) = profdata { p } else { rust_tool()? };
    if !tool.is_file() {
        return Err(io::Error::other(HELP));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize()?;
    env::set_current_dir(&root)?;
    fs::create_dir_all(root.join("work"))?;
    let base = root.join(format!("work/profile-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&base)?;
    let raw = base.join("raw");
    let merged = base.join("all.profdata");
    let snap = base.join("snapshot");
    fs::create_dir(&raw)?;
    if let Some(s) = &snapshot {
        copy_index(s, &snap, text)?
    }
    println!("Experiment directory · {}", base.display());
    let generate =
        compile(&base.join("generate"), &format!("-Cprofile-generate={}", raw.display()), snapshot.is_some())?;
    let instrument = |name: &str| {
        let mut c = Command::new(generate.join(name));
        c.env("LLVM_PROFILE_FILE", raw.join("%m-%p.profraw"));
        c
    };
    let training = output(instrument("verify").args(["50000", "--typing"]))?;
    fs::write(base.join("training.log"), &training)?;
    println!("{}", digest(&training)?);
    let mut app = instrument("All");
    let mut session = app
        .arg("--root")
        .arg(root.join("engine/src"))
        .arg("--data")
        .arg(base.join("data"))
        .args(["--wait-content", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = session.stdin.take().unwrap();
    let samples = [
        r#"{"op":"all","q":"*.rs"}"#,
        r#"{"op":"all","q":"folder:"}"#,
        r#"{"op":"all","q":"ext:rs size:>2KB"}"#,
        r#"{"op":"all","q":"文件"}"#,
        r#"{"op":"search","q":"lib"}"#,
        r#"{"op":"search","q":"qurey"}"#,
        r#"{"op":"grep","q":"grep:match","limit":20}"#,
        r#"{"op":"status"}"#,
    ];
    for sample in samples {
        writeln!(stdin, "{sample}")?
    }
    drop(stdin);
    let answer = session.wait_with_output()?;
    let result = std::str::from_utf8(&answer.stdout).map_err(io::Error::other)?;
    if !answer.status.success()
        || result.lines().count() != samples.len()
        || result.lines().any(|line| !serde_json::from_str::<serde_json::Value>(line).is_ok_and(|v| v["ok"] == true))
    {
        return Err(io::Error::other("Index or search failure during training"));
    }
    if snapshot.is_some() {
        let queries = base.join("corpus.json");
        let mut sampler = instrument("examples/rig");
        if let Some(c) = &corpus {
            regular_copy(c, &queries)?;
        } else {
            check(
                sampler
                    .env("HOME", root.join("engine/src"))
                    .arg(if text { "gen" } else { "gen-names" })
                    .arg(&snap)
                    .arg(&queries),
            )?;
        }
        check(
            instrument("examples/rig")
                .env("HOME", root.join("engine/src"))
                .arg("run")
                .arg(&snap)
                .arg(&queries)
                .arg(base.join("samples.json"))
                .arg(if text { "name,typing,grep" } else { "name,typing" }),
        )?;
    }
    check(Command::new(tool).args(["merge", "-o"]).arg(&merged).arg(&raw))?;
    let optimized = compile(&base.join("optimized"), &format!("-Cprofile-use={}", merged.display()), false)?;
    let end = output(Command::new(optimized.join("verify")).args(["50000", "--typing"]))?;
    fs::write(base.join("validation.log"), &end)?;
    if digest(&training)? != digest(&end)?
        || training.lines().find(|s| s.starts_with("TYPING-DIGEST "))
            != end.lines().find(|s| s.starts_with("TYPING-DIGEST "))
    {
        return Err(io::Error::other("Different results after optimization"));
    }
    println!("{}\nExperimental build · {}", digest(&end)?, optimized.display());
    Ok(())
}
