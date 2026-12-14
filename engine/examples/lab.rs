//! Rust port of the original FSearch quality, rigstats and ABBA tools.
//! No sidecar interpreter. Fixtures use a stable seed and tracked filenames.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
    process::{Command, Stdio},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const HELP: &str = r#"lab gen <checkout> <count> <queries.json>
lab report <queries.json> <label=ranks.json>...
lab diff <queries.json> <a.json> <b.json> [kinds] [n] [better|worse]
lab fails <queries.json> <ranks.json> [kinds] [n]
lab rig <out.json> <queries.json[=folder]>...
lab stats <rig.json>... | lab stats --diff <a.json> <b.json>
lab abba <rig A> <rig B> <snapshot> <corpus> [rounds] [name,typing,grep]"#;
fn read<T: DeserializeOwned>(p: impl AsRef<Path>) -> Result<T> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
fn write(p: &str, v: &impl Serialize) -> Result<()> {
    fs::write(p, serde_json::to_vec_pretty(v)?)?;
    Ok(())
}
fn stem(s: &str) -> &str {
    s.rsplit_once('.').filter(|(l, _)| !l.is_empty()).map_or(s, |x| x.0)
}
fn base(s: &str) -> &str {
    s.rsplit('/').next().unwrap()
}
fn words(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut part = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        let split = part.chars().last().is_some_and(|p| {
            c.is_ascii_digit() != p.is_ascii_digit()
                || c.is_ascii_uppercase() && (p.is_ascii_lowercase() || it.peek().is_some_and(char::is_ascii_lowercase))
        });
        if (!c.is_ascii_alphanumeric() || split) && !part.is_empty() {
            out.push(part.to_lowercase());
            part.clear()
        }
        if c.is_ascii_alphanumeric() {
            part.push(c)
        }
    }
    if !part.is_empty() {
        out.push(part.to_lowercase())
    }
    out
}
struct Rng(u64);
impl Rng {
    fn pick(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x as usize % n
    }
    fn sample<T>(&mut self, mut v: Vec<T>, n: usize) -> Vec<T> {
        for i in 0..n.min(v.len()) {
            let j = i + self.pick(v.len() - i);
            v.swap(i, j)
        }
        v.truncate(n);
        v
    }
    fn typo(&mut self, s: &str, pos: usize) -> String {
        let mut a: Vec<char> = s.chars().collect();
        let old = a[pos].to_ascii_lowercase();
        let swap = a.get(pos + 1).is_some_and(|c| c.is_alphabetic() && c.to_ascii_lowercase() != old);
        let kind = self.pick(if swap { 4 } else { 3 });
        let mut c = (b'a' + self.pick(26) as u8) as char;
        if c == old {
            c = if c == 'z' { 'a' } else { (c as u8 + 1) as char }
        };
        match kind {
            0 => a[pos] = c,
            1 => a.insert(pos, c),
            2 => {
                a.remove(pos);
            }
            _ => a.swap(pos, pos + 1),
        }
        a.into_iter().collect()
    }
}
fn score(ranks: &[usize]) -> [f64; 3] {
    let n = ranks.len().max(1) as f64;
    let mut r = [0.; 3];
    for &x in ranks {
        if x == 1 {
            r[0] += 100. / n
        }
        if (1..=5).contains(&x) {
            r[1] += 100. / n
        }
        if x != 0 {
            r[2] += 1. / (x as f64 * n)
        }
    }
    r
}
fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_unstable_by(f64::total_cmp);
    v[((p * v.len() as f64) as usize).min(v.len() - 1)]
}
fn pair_mean(pairs: &[(f64, f64)]) -> (f64, f64) {
    let n = pairs.len().max(1) as f64;
    let (a, b) = pairs.iter().fold((0., 0.), |(sx, sy), (x, y)| (sx + x.max(0.001).ln(), sy + y.max(0.001).ln()));
    ((a / n).exp(), (b / n).exp())
}

#[derive(Serialize, Deserialize)]
struct Case {
    kind: String,
    q: String,
    want: Vec<String>,
    target: String,
}
#[derive(Deserialize)]
struct Rank {
    rank: usize,
    top: Vec<String>,
}
fn gen_cases(root: &str, n: usize, out: &str) -> Result<()> {
    let ls = Command::new("git").args(["-C", root, "ls-files", "-z"]).output()?;
    if !ls.status.success() {
        return Err(String::from_utf8_lossy(&ls.stderr).to_string().into());
    }
    let files = String::from_utf8_lossy(&ls.stdout);
    let mut count = 0;
    let mut names = BTreeMap::new();
    let mut siblings = BTreeMap::<String, Vec<&str>>::new();
    let mut pairs = BTreeMap::new();
    let mut candidates = vec![];
    let pair = |f: &str| f.rsplit('/').take(2).collect::<Vec<_>>().join("/").to_lowercase();
    for f in files.split('\0').filter(|p| !p.is_empty()) {
        if !Path::new(root).join(f).symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        count += 1;
        let k = base(f);
        *names.entry(k.to_lowercase()).or_insert(0) += 1;
        siblings.entry(stem(k).to_lowercase()).or_default().push(f);
        *pairs.entry(pair(f)).or_insert(0) += 1;
        if k.len() <= 40
            && k.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && k.bytes().all(|v| v.is_ascii_alphanumeric() || b"._-".contains(&v))
            && stem(k).bytes().filter(u8::is_ascii_alphabetic).count() >= 3
        {
            candidates.push(f)
        }
    }
    candidates.sort_unstable();
    let (unique, mut dup): (Vec<_>, Vec<_>) = candidates.into_iter().partition(|f| names[&base(f).to_lowercase()] == 1);
    dup.retain(|f| f.contains('/') && pairs[&pair(f)] == 1);
    let mut rng = Rng(7);
    let mut cases: Vec<Case> = Vec::new();
    let mut add = |kind: &str, q: String, want: &[&str], f: &str| {
        if !q.is_empty() && !cases.iter().rev().take(12).any(|e| e.q == q) {
            let mut want: Vec<_> = want.iter().map(|w| w.to_string()).collect();
            want.sort();
            want.dedup();
            cases.push(Case { kind: kind.into(), q, want, target: f.into() })
        }
    };
    for f in rng.sample(unique, n) {
        let name = base(f);
        let s = stem(name);
        let exact = [f];
        let mut same = siblings[&s.to_lowercase()].as_slice();
        if same.len() > 4 {
            same = &exact
        }
        let w = words(s);
        let letters: Vec<_> = s.match_indices(|c: char| c.is_ascii_alphabetic()).map(|(i, _)| i).collect();
        add("exact", name.into(), &exact, f);
        if s != name {
            add("stem", s.into(), same, f)
        }
        add("typo-first", rng.typo(s, letters[0]), same, f);
        let mid = letters[1 + rng.pick(letters.len() - 2)];
        add("typo-mid", rng.typo(s, mid), same, f);
        add("typo-last", rng.typo(s, *letters.last().unwrap()), same, f);
        if s.len() <= 4 || s.len() >= 8 {
            let p = letters[rng.pick(letters.len())];
            add(if s.len() <= 4 { "typo-short" } else { "typo-long" }, rng.typo(s, p), same, f)
        }
        if s.len() >= 8 {
            let mut pos = rng.sample(letters, 2);
            pos.sort_unstable();
            let v = rng.typo(s, pos[1]);
            add("typo2", rng.typo(&v, pos[0]), same, f)
        }
        if s.len() >= 6 {
            add("partial", s[..(s.len() * 3).div_ceil(5)].into(), same, f)
        }
        if w.len() >= 2 {
            add("words", w.join(" "), same, f);
            add("abbrev", w.iter().map(|x| &x[..x.len().min(3)]).collect(), same, f);
            if s.contains(['_', '-', '.', ' ']) {
                add("concat", w.concat(), same, f);
                add("camel", w.iter().map(|x| x[..1].to_ascii_uppercase() + &x[1..]).collect(), same, f)
            } else {
                add("snake", w.join("_"), same, f)
            }
        }
        if let Some((parents, _)) = f.rsplit_once('/') {
            let dirs: Vec<_> = parents.split('/').collect();
            let d = *dirs.last().unwrap();
            add("path", format!("{d}/{name}"), &exact, f);
            add("path-stem", format!("{d}/{s}"), same, f);
            add("dir-word", format!("{} {}", dirs[rng.pick(dirs.len())], w[rng.pick(w.len())]), same, f);
            if dirs.len() > 1 {
                add("path-frag", format!("{}/{s}", dirs[rng.pick(dirs.len() - 1)]), same, f)
            }
            let dl: Vec<_> = d.chars().enumerate().filter_map(|(i, c)| c.is_alphabetic().then_some(i)).collect();
            if d.chars().count() >= 5 && !dl.is_empty() {
                let i = dl[rng.pick(dl.len())];
                add("path-typo", format!("{}/{s}", rng.typo(d, i)), same, f);
            }
            add("fullpath", f.into(), &exact, f)
        }
    }
    for f in rng.sample(dup, n / 2) {
        let d = base(f.rsplit_once('/').unwrap().0);
        add("dup-path", format!("{d}/{}", base(f)), &[f], f);
        add("dup-words", format!("{d} {}", stem(base(f))), &[f], f)
    }
    println!("{count} files, {} queries", cases.len());
    write(out, &cases)
}

fn ranks(path: &str, n: usize) -> Result<Vec<Rank>> {
    let r: Vec<Rank> = read(path)?;
    if r.len() != n {
        return Err(format!("{path}: {} ranks for {n} queries", r.len()).into());
    }
    Ok(r)
}
fn evaluate(action: &str, args: &[String]) -> Result<()> {
    let queries: Vec<Case> = read(&args[0])?;
    if action == "report" {
        let mut runs = vec![];
        print!("{:12} {:>5}", "kind", "n");
        for a in &args[1..] {
            let (name, file) = a.split_once('=').unwrap_or(("run", a));
            runs.push(ranks(file, queries.len())?);
            print!("  {name}   top1%  top5%    MRR")
        }
        println!();
        let kinds: BTreeSet<_> = queries.iter().map(|q| q.kind.as_str()).collect();
        for kind in kinds.into_iter().chain(["ALL"]) {
            let ids: Vec<_> = queries.iter().enumerate().filter(|(_, q)| kind == "ALL" || kind == q.kind).map(|(i, _)| i).collect();
            print!("{kind:12} {:5}", ids.len());
            for r in &runs {
                let [a, b, c] = score(&ids.iter().map(|&i| r[i].rank).collect::<Vec<_>>());
                print!("      {a:6.1} {b:6.1} {c:6.3}")
            }
            println!()
        }
        return Ok(());
    }
    let a = ranks(&args[1], queries.len())?;
    let b = if action == "diff" { Some(ranks(&args[2], queries.len())?) } else { None };
    let opts = &args[2 + usize::from(b.is_some())..];
    let max = opts.get(1).map(|n| n.parse()).transpose()?.unwrap_or(20usize);
    let (mut shown, mut better, mut worse) = (0, 0, 0);
    for (i, q) in queries.iter().enumerate() {
        if opts.first().is_some_and(|s| !s.is_empty() && !s.split(',').any(|k| k == q.kind)) {
            continue;
        }
        let x = &a[i];
        let y = b.as_ref().map_or(x, |r| &r[i]);
        if b.is_some() {
            if y.rank == x.rank {
                continue;
            }
            let dir = if x.rank == 0 || (y.rank != 0 && y.rank < x.rank) {
                better += 1;
                "better"
            } else {
                worse += 1;
                "worse"
            };
            if opts.get(2).is_some_and(|s| s != dir) {
                continue;
            }
        } else if x.rank == 1 {
            continue;
        }
        if shown >= max {
            continue;
        }
        shown += 1;
        println!("{:12} {:?} {} -> {} want={} top={:?}", q.kind, q.q, x.rank, y.rank, q.target, &y.top[..y.top.len().min(2)]);
    }
    if b.is_some() {
        println!("better {better} worse {worse}")
    }
    Ok(())
}
fn corpus(out: &str, sets: &[String]) -> Result<()> {
    let mut names = vec![];
    let mut typing = vec![];
    let mut rng = Rng(3);
    for spec in sets {
        let (path, dir) = spec.split_once('=').unwrap_or((spec, ""));
        if dir.contains('"') {
            return Err("unsupported quote in scoped folder".into());
        }
        let scope = if dir.is_empty() { String::new() } else { format!("in:\"{dir}\" ") };
        let queries: Vec<Case> = read(path)?;
        let mut seen = BTreeMap::new();
        let mut stems = 0;
        for q in queries {
            let n = seen.entry(q.kind.clone()).or_insert(0);
            if *n < 12 {
                *n += 1;
                names.push(serde_json::json!({"cat":q.kind,"q":format!("{scope}{}",q.q)}))
            }
            if q.kind != "stem" || q.q.chars().count() < 8 || stems >= 8 {
                continue;
            }
            let mut s = q.q;
            if stems % 2 == 1 {
                let k = 1 + rng.pick(s.chars().count() - 2);
                if s.chars().nth(k).is_some_and(char::is_alphabetic) {
                    s = rng.typo(&s, k)
                }
            }
            let mut p = scope.clone();
            typing.push(
                s.chars()
                    .map(|c| {
                        p.push(c);
                        p.clone()
                    })
                    .collect::<Vec<_>>(),
            );
            stems += 1;
        }
    }
    println!("{} queries, {} typing runs", names.len(), typing.len());
    write(out, &serde_json::json!({"names":names,"typing":typing,"grep":[]}))
}
#[derive(Default)]
struct Sample {
    kind: String,
    cat: String,
    times: Vec<f64>,
    digests: BTreeSet<String>,
    unstable: bool,
}
type Samples = BTreeMap<String, Sample>;
fn append(into: &mut Samples, path: impl AsRef<Path>) -> Result<()> {
    let rows: BTreeMap<String, Value> = read(path)?;
    for (k, v) in rows {
        let Some(t) = v["ms"].as_array() else { continue };
        if t.is_empty() {
            continue;
        }
        let r = into.entry(k).or_default();
        r.kind = v["kind"].as_str().ok_or("missing kind")?.into();
        r.cat = v["cat"].as_str().ok_or("missing category")?.into();
        r.digests.insert(v["digest"].to_string());
        r.unstable |= v["unstable"] == true;
        r.times.extend(t.iter().filter_map(Value::as_f64));
        if r.times.is_empty() {
            return Err("missing timing values".into());
        }
    }
    Ok(())
}
fn stats(paths: &[String]) -> Result<()> {
    if paths.first().is_some_and(|x| x == "--diff") {
        if paths.len() != 3 {
            return Err(HELP.into());
        }
        let mut a = Samples::new();
        let mut b = Samples::new();
        append(&mut a, &paths[1])?;
        append(&mut b, &paths[2])?;
        compare(a, b, false);
        return Ok(());
    }
    let mut groups = BTreeMap::<String, Vec<f64>>::new();
    for p in paths {
        let mut s = Samples::new();
        append(&mut s, p)?;
        for (k, mut v) in s {
            let mut m = pct(&mut v.times, 0.5);
            if v.kind == "typing" {
                m /= k.split_whitespace().next_back().unwrap_or("").chars().count().max(1) as f64
            }
            for cat in [v.cat.as_str(), "ALL"] {
                groups.entry(format!("{} {cat}", v.kind)).or_default().push(m)
            }
        }
    }
    for (k, mut t) in groups {
        let [a, b, c, d] = [0.5, 0.9, 0.99, 1.0].map(|p| pct(&mut t, p));
        println!("{k:22} n={:4}  p50 {a:7.3}  p90 {b:7.3}  p99 {c:7.3}  max {d:7.3}", t.len())
    }
    Ok(())
}

fn compare(mut a: Samples, mut b: Samples, speed: bool) {
    let mut groups = BTreeMap::<String, Vec<(f64, f64)>>::new();
    let mut total = vec![];
    let mut diff = vec![];
    let keys: BTreeSet<_> = a.keys().chain(b.keys()).cloned().collect();
    for k in keys {
        let (Some(x), Some(y)) = (a.get_mut(&k), b.get_mut(&k)) else {
            diff.push(k);
            continue;
        };
        if x.unstable || y.unstable || x.digests != y.digests || x.digests.len() != 1 {
            diff.push(k)
        }
        if speed {
            let pair = (pct(&mut x.times, 0.5), pct(&mut y.times, 0.5));
            total.push(pair);
            groups.entry(format!("{} {}", x.kind, x.cat)).or_default().push(pair);
        }
    }
    if speed {
        groups.insert("overall".into(), total);
        for (k, pairs) in groups {
            let (a, b) = pair_mean(&pairs);
            println!("{k:20} {:3} A {a:8.3} ms B {b:8.3} ms B/A {:6.3}", pairs.len(), b / a)
        }
    }
    println!("{} queries with different, missing or unstable results", diff.len());
    for k in diff {
        println!("  {k}")
    }
}
fn abba(args: &[String]) -> Result<()> {
    let rounds = args.get(4).map(|n| n.parse::<usize>()).transpose()?.unwrap_or(1);
    if rounds == 0 {
        return Err("at least one round needed".into());
    }
    let mut data = [Samples::new(), Samples::new()];
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../work").join(format!("compare-{}", std::process::id()));
    fs::create_dir_all(tmp.parent().unwrap())?;
    fs::create_dir(&tmp)?;
    let result = (|| -> Result<()> {
        let out = tmp.join("scores.json");
        for _ in 0..rounds {
            for i in [0, 1, 1, 0] {
                let mut cmd = Command::new(&args[i]);
                cmd.arg("run").args(&args[2..4]).arg(&out);
                if let Some(k) = args.get(5) {
                    cmd.arg(k);
                }
                if !cmd.stdout(Stdio::null()).status()?.success() {
                    return Err("rig failed".into());
                }
                append(&mut data[i], &out)?;
                fs::remove_file(&out)?;
            }
        }
        let [a, b] = data;
        compare(a, b, true);
        Ok(())
    })();
    fs::remove_dir_all(tmp)?;
    result
}
fn main() -> Result<()> {
    let a: Vec<_> = env::args().skip(1).collect();
    let Some((action, args)) = a.split_first() else { return Err(HELP.into()) };
    match (action.as_str(), args.len()) {
        ("gen", 3) => gen_cases(&args[0], args[1].parse()?, &args[2]),
        ("report" | "fails", 2..) | ("diff", 3..) => evaluate(action, args),
        ("rig", 2..) => corpus(&args[0], &args[1..]),
        ("stats", 1..) => stats(args),
        ("abba", 4..=6) => abba(args),
        _ => Err(HELP.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acronyms_typos_and_names() {
        assert_eq!(words("HTTPRequest2_xml-GraphQL"), ["http", "request", "2", "xml", "graph", "ql"]);
        let mut rng = Rng(7);
        for x in 0..80 {
            assert_ne!(rng.typo("file", x % 4), "file");
        }
        assert_eq!(stem("lib.tar.gz"), "lib.tar");
        assert_eq!(stem(".gitignore"), ".gitignore");
    }
    #[test]
    fn score_exact_missing_and_top_five() {
        let s = score(&[1, 0, 2, 5, 6]);
        assert!((s[0] - 20.).abs() < 1e-8);
        assert!((s[1] - 60.).abs() < 1e-8);
        assert!((s[2] - (1. + 0.5 + 0.2 + 1. / 6.) / 5.).abs() < 1e-8);
    }
    #[test]
    fn percentiles_and_cross_run_comparison() {
        let mut x = vec![0.7, 0.3, 0.6, 0.4];
        assert_eq!(pct(&mut x, 0.5), 0.6);
        let (a, b) = pair_mean(&[(2., 1.), (8., 4.)]);
        assert!((a - 4.).abs() < 1e-10 && (b - 2.).abs() < 1e-10);
    }
}
