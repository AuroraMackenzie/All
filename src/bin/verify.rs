//! Synthetic-only benchmark. The optional JSON report contains no user data.
use all_search::{
    catalog::Catalog,
    query::Plan,
    search::{Request, exact},
};
use fsearch::{
    index::Index,
    live::Live,
    walk::{Listing, NONE, RawEnt},
};
use std::{sync::Arc, time::Instant};
fn name(l: &mut Listing, s: &str, id: u32, i: u64) {
    let off = l.names.len() as u32;
    l.names.extend_from_slice(s.as_bytes());
    l.ents.push(RawEnt {
        identity: Default::default(),
        name_off: off,
        name_len: s.len() as u16,
        kind: (id != NONE) as u8,
        size: i % 1_500_000,
        mtime: 1700000000 + (i % 500000) as u32,
        child: id,
    });
}
fn fixture(n: usize) -> Arc<Catalog> {
    let mut root = Listing::default();
    let mut lists = Vec::new();
    let mut rand = 1189874u64;
    for j in 0..n.div_ceil(128) {
        let child = (j + 1) as u32;
        name(&mut root, &format!("group-{j}"), child, j as u64);
        let mut l = Listing { id: child, ..Default::default() };
        for i in j * 128..n.min((j + 1) * 128) {
            rand = rand.wrapping_mul(6364136223846793005).wrapping_add(1);
            let tag = (rand >> 40) as usize;
            let leading = [
                "client",
                "config",
                "lib",
                "main",
                "modules",
                "src",
                "FSearch",
                "data",
                "local",
                "App",
                "media",
                "article",
                "Code",
                "log",
                "tools",
                "build",
                "Debug",
                "file",
                "all",
                "design",
                "fetch",
                "冬季报告",
                "Cafe\u{301}",
                "résumé",
                "预算 方案",
                "Ångström",
                "软件工程",
                "straße",
                "2024 夏",
                "搜索工具",
                "文档",
                "index",
            ][tag % 32];
            let ext =
                ["rs", "ts", "json", "txt", "pdf", "md", "png", "jpg", "toml", "zip", "tar.gz", "csv"][(tag >> 5) % 12];
            let file = if i % 17 == 0 {
                format!("common-{}.{}", i % 100, ext)
            } else {
                format!("{leading}-{:x}-{:05}.{ext}", rand >> 36, i)
            };
            name(&mut l, &file, NONE, rand);
        }
        lists.push(l)
    }
    lists.push(root);
    let index = Index::build(lists, 0, 0, b"/group-0");
    let live = Live::new(index);
    let c = Catalog::live(&live);
    println!(
        "{} entries, {} distinct names, {:.1} MiB compressed base",
        live.base.n,
        live.base.u,
        live.base.bytes() as f64 / 1048576.
    );
    Arc::new(c)
}

fn typing(c: &Arc<Catalog>) {
    // Simulate edits and backspacing. Stop before and after common suffixes.
    let sequences = [
        "FSearch",
        "common-17.rs",
        "FSearch",
        "文档",
        "résumé",
        "预算 方案",
        "abc90def",
        "search-tools",
        "client-179",
        "app-45",
        "design",
        "ef74c",
        "café",
        "设计工程",
        "2024 夏",
        "common-1",
        "common-20",
        "index-1101",
        "工具",
        "nosuchneedle90210",
        "client-179",
    ];
    let mut times = vec![];
    let mut all = vec![];
    let mut digest = 0u64;
    for word in sequences {
        let mut prefix = String::new();
        let mut keys = Vec::new();
        for ch in word.chars() {
            prefix.push(ch);
            keys.push(prefix.clone())
        }
        let k = keys.len();
        if k > 4 {
            keys.extend_from_within(k - 3..k - 1)
        }
        for q in keys {
            let r = Request { query: q.clone(), ..Default::default() };
            let p = Plan::parse(&q, &r.opt, &r.filters).unwrap();
            let out = exact(c.clone(), &p, &r, true).unwrap();
            all.push(out.micros);
            if q.chars().count() >= 3 {
                times.push(out.micros)
            }
            digest = digest.rotate_left(7) ^ out.ids.len() as u64;
            for id in out.ids.iter() {
                digest = (digest ^ u64::from(id)).wrapping_mul(0x100_0000_01b3)
            }
        }
    }
    for (k, mut t) in [("all", all), ("3+", times)] {
        t.sort_unstable();
        println!(
            "TYPE {k} count={} p50={} µs p95={} µs total={} µs",
            t.len(),
            t[t.len() / 2],
            t[t.len() * 95 / 100],
            t.iter().sum::<u128>()
        )
    }
    println!("TYPING-DIGEST {digest:016x}");
}

fn timed_ids(c: &Arc<Catalog>, query: &str) -> (u64, all_search::search::ResultIds) {
    let start = Instant::now();
    let r = Request { query: query.to_owned(), ..Default::default() };
    let plan = Plan::parse(&r.query, &r.opt, &r.filters).unwrap();
    let rows = exact(c.clone(), &plan, &r, true).unwrap();
    let nanos = start.elapsed().as_nanos() as u64;
    (nanos, rows.ids)
}
fn timed(c: &Arc<Catalog>, query: &str) -> (u64, Vec<u32>) {
    let (nanos, ids) = timed_ids(c, query);
    (nanos, ids.iter().collect())
}

fn sample(label: &str, ns: &[u64], hits: usize) -> serde_json::Value {
    let mut sorted = ns.to_vec();
    sorted.sort_unstable();
    let p50 = sorted[(sorted.len() * 50).div_ceil(100) - 1];
    let p95 = sorted[(sorted.len() * 95).div_ceil(100) - 1];
    println!(
        "SAMPLE {label:24} n={} hits={hits} p50={:.2} µs p95={:.2} µs",
        ns.len(),
        p50 as f64 / 1e3,
        p95 as f64 / 1e3
    );
    serde_json::json!({"case":label,"hits_per_query":hits,"p50_ns":p50,"p95_ns":p95,"ns":ns})
}

/// Test distinct filenames before running any repeated searches. Each target
/// is picked at a fixed interval in entry order, on a different part of the
/// tree. Skip repeated common names and directories. Check each matched ID.
fn scale(c: &Arc<Catalog>, n: usize, build_us: u64, prime_us: u64, bytes: usize, path: &str) {
    use serde_json::json;
    assert!(n >= 10_000);
    let base = c.base.as_ref().unwrap();
    let mut times = Vec::new();
    let mut queries = vec![];
    for k in 0..101 {
        let start = 1 + (base.n - 1) * (k * 2 + 1) / 202;
        let (i, name) = (start..base.n)
            .find_map(|i| {
                if base.kind(i) & 3 != 0 {
                    return None;
                }
                let name = String::from_utf8_lossy(&base.name(i)).into_owned();
                (!name.starts_with("common-")).then_some((i, name))
            })
            .unwrap();
        let query = format!(r#""{name}""#);
        assert!(!queries.contains(&query));
        let (ns, ids) = timed(c, &query);
        assert_eq!(ids.as_slice(), &[i as u32], "wrong hit for {name}");
        times.push(ns);
        queries.push(query);
    }
    let unique = sample("distinct filenames", &times, 1);
    let mut repeated = Vec::new();
    for q in ["common-17.rs", "文档", "FSearch", "folder:", "folder: size:>1mb"] {
        let (first, reference) = timed(c, q);
        assert!(!reference.is_empty());
        let mut ns = Vec::new();
        for _ in 0..31 {
            let (elapsed, ids) = timed(c, q);
            assert_eq!(ids.as_slice(), reference.as_slice());
            ns.push(elapsed)
        }
        let mut sample = sample(q, &ns, reference.len());
        sample["first_ns"] = json!(first);
        repeated.push(sample)
    }
    // An independently evaluated filename oracle checks every included and
    // excluded item. Time only the real request through the returned result,
    // then verify all rows in order outside the timer. No cached answers.
    let q = "file: !ext:txt";
    let oracle: Vec<u32> =
        (1..base.n).filter(|&i| base.kind(i) & 3 != 1 && !base.name(i).ends_with(b".txt")).map(|i| i as u32).collect();
    let mut ns = vec![];
    let mut first = 0;
    for i in 0..32 {
        let (elapsed, ids) = timed_ids(c, q);
        assert!(ids.is_compact());
        assert_eq!(ids.len(), oracle.len());
        assert!(ids.iter().eq(oracle.iter().copied()));
        for &rank in &[0, oracle.len() / 2, oracle.len() - 1] {
            assert_eq!(ids.get(rank), Some(oracle[rank]))
        }
        if i == 0 { first = elapsed } else { ns.push(elapsed) }
    }
    let mut broad = sample(q, &ns, oracle.len());
    broad["first_ns"] = json!(first);
    broad["checks"] = json!(32);
    let output = json!({
        "broad":broad,
        "version":env!("CARGO_PKG_VERSION"), "corpus":"synthetic", "files":n,
        "directories":n.div_ceil(128), "distinct_names":base.u,"base_bytes":base.bytes(),
        "generate_build_us":build_us, "warm_up_us":prime_us, "sparse_postings_bytes":bytes,"folded_name_bytes":all_search::search::prepared_name_bytes(base),
        "timer":"Request, query parsing, matching and ranked IDs on a prepared in-memory index",
        "percentiles":"nearest rank", "distinct":unique,"queries":queries,"repeated":repeated
    });
    std::fs::write(path, serde_json::to_string_pretty(&output).unwrap() + "\n").unwrap();
}

fn main() {
    let n = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(200_000);
    let start = Instant::now();
    let c = fixture(n);
    let build_us = start.elapsed().as_micros() as u64;
    println!("Generate + build {:.3}s", build_us as f64 / 1e6);
    let warm = Instant::now();
    let bytes = all_search::search::prepare(c.base.as_ref().unwrap());
    let prime_us = warm.elapsed().as_micros() as u64;
    println!("Prepare {:.3}s, sparse postings {:.1} MiB", prime_us as f64 / 1e6, bytes as f64 / 1048576.);
    println!(
        "Normalized filename bank {:.1} MiB",
        all_search::search::prepared_name_bytes(c.base.as_ref().unwrap()) as f64 / 1048576.
    );
    if let Some(i) = std::env::args().position(|s| s == "--scale") {
        let file = std::env::args().nth(i + 1).expect("--scale requires an output JSON file");
        return scale(&c, n, build_us, prime_us, bytes, &file);
    }
    let mut tests = vec![
        "",
        "FSearch",
        "main",
        "文档",
        "报告",
        "预算 方案",
        "\"预算 方案\"",
        "résumé",
        "resume",
        "café",
        "angstrom",
        "strasse",
        "app-",
        "夏",
        "搜索",
        "case:App",
        "case:app",
        "abc",
        "0",
        "ext:pdf;md !doc",
        "folder:",
        "*.rs",
        "*.jpg|*.png",
        "*.tar.gz",
        "size:>1mb",
        "size:<100kb ext:csv",
        "!zip: !folder:",
        "<main|config> !ext:ts",
        "path:group-1/",
        "parent:/group-2",
        "dm:2023",
        "file:regex:\"^client-[a-f0-9]+\"",
        "exact:common-17.rs",
        "startwith:app",
        "endwith:.md",
        "wfn:main",
        "ww:main",
        "len:>15",
        "nosuchneedle90210",
        "!foo",
        "doc:",
        "filelist:\"group-3|group-9\"",
    ];
    tests.extend([
        "ef74c",
        "a78b1",
        "fd29",
        "build-a",
        "coconut",
        "ext:png FSearch",
        "13f3",
        "10b0",
        "Case:Code-1",
        "not:zip: foo",
        "日期",
        "index-11",
        "SEARCH",
        "'",
        "Ång",
        "STRASSE-",
        "app-f",
        "common-17.rs",
    ]);
    tests.extend([
        "folder: size:>1mb",
        "folder: size:0",
        "file: size:>1mb",
        "!folder: ext:csv",
        "in:/group-2",
        "parent:/*",
        "parent:/",
        "ext:tar.gz",
        "ext:md;pdf",
        "ext:rs !ext:csv",
        "file: !<main|client>",
        "Case:ext:RS",
        "doc:|pic:",
        "<size:>1kb size:<2mb> !folder:",
        "*.rs|*.json",
        "!*.rs !*.ts",
        "<folder:|code:> !ext:rs",
        "dm:>2000 file:",
        "dm:<2020",
        "!sizedupe:",
        "count:12",
        "folder: !empty:",
        "!.rs !pic:",
        "<*.rs|*.gz> size:1..100000",
    ]);
    tests.extend([
        "size:>100000 folder:",
        "ext:pdf size:<510kb",
        "ext:md dm:>2001",
        "size:1..5000 <folder:|ext:csv>",
        "folder: !size:0",
        "folder: dm:2023",
        "folder: size:>1000 dm:2023",
        "ext:rs file: size:100..41100",
        "size:>3 !dm:2023",
        "dm:2001..2050 size:0..1024100",
        "folder: dm:<2000",
        "ext:rs;png !size:1..5000",
    ]);
    tests.extend([
        "extension:rs",
        "extension:pdf;md",
        "shell:downloads",
        "size:>1000 dm:>2000 folder:",
        "!folder: <ext:pdf|ext:jpg> size:<150000",
        "<ext:rs|folder:> dm:>2000",
        "folder: size:>1mb !ext:csv",
    ]);
    let warm_only = std::env::args().any(|arg| arg == "--warm-only");
    let mut digest = 0u64;
    let mut rows = vec![];
    for q in &tests {
        let r = Request { query: q.to_string(), ..Default::default() };
        let p = Plan::parse(q, &r.opt, &r.filters).unwrap();
        let fast = exact(c.clone(), &p, &r, true).unwrap();
        digest = digest.rotate_left(7) ^ fast.ids.len() as u64;
        for id in fast.ids.iter() {
            digest = (digest ^ u64::from(id)).wrapping_mul(0x100_0000_01b3)
        }
        if warm_only {
            continue;
        }
        let basic = exact(c.clone(), &p, &r, false).unwrap();
        assert!(
            basic.ids == fast.ids,
            "{q}: ordered hits differ ({} vs {}) at {:?}",
            basic.len(),
            fast.len(),
            basic.ids.iter().zip(fast.ids.iter()).position(|(x, y)| x != y)
        );
        rows.push((q, fast.len(), basic.micros, fast.micros));
    }
    if !warm_only {
        println!("PASS {} / {} optimized vs exhaustive queries", tests.len(), tests.len())
    }
    println!("DIGEST {digest:016x} ({} ordered result sets)", tests.len());
    if std::env::args().any(|arg| arg == "--typing") {
        typing(&c)
    }
    for (q, n, a, b) in rows {
        println!("{q:?}\t{n} hits\t{a} µs full\t{b} µs fast")
    }
    for q in [
        "FSearch",
        "文档",
        "abc",
        "resume",
        "预算",
        "common-17.rs",
        "ef74c",
        "nosuchneedle90210",
        "*.rs",
        "ext:pdf;md !doc",
        "folder:",
        "folder: size:>1mb",
        "*.jpg|*.png",
        "parent:/group-2",
        "!folder: ext:csv",
    ] {
        let r = Request { query: q.into(), ..Default::default() };
        let p = Plan::parse(q, &r.opt, &r.filters).unwrap();
        let mut ts = Vec::new();
        for _ in 0..31 {
            let s = exact(c.clone(), &p, &r, true).unwrap();
            ts.push(s.micros)
        }
        ts.sort_unstable();
        println!("BENCH {q:?} p50={} µs p95={} µs (31 warm runs)", ts[15], ts[29]);
    }
}
