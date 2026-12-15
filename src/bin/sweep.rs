//! The same Selection::filter call used by All. Rows are packed synthetic
//! *metadata* only. The first panel uses the separate full-index benchmark.
//! Each completed step is captured from its native AppKit view.
use super::*;
use all_search::bitmap::Selection;
use serde_json::json;
use std::{hint::black_box, time::Instant};
const BUDGET: u64 = 1_000_000;
const MAX: u64 = 320;
const TRIALS: usize = 31;
const AMBER: u32 = 0xa84c19;

#[inline]
fn mix(x: u64) -> u64 {
    let x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

fn measure(millions: u64) -> Value {
    let rows = millions * 1_000_000;
    let n = rows as usize / 64;
    let (mut active, mut txt, mut expected) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    let mut target = 0u64;
    for i in 0..n as u64 {
        let seed = i.wrapping_mul(9);
        let a = !(mix(seed + 1) & mix(seed + 2) & mix(seed + 3) & mix(seed + 4) & mix(seed + 5));
        let b = mix(seed + 6) & mix(seed + 7) & mix(seed + 8);
        let keep = a ^ (a & b);
        active.push(a);
        txt.push(b);
        expected.push(keep);
        target += keep.count_ones() as u64;
    }
    let mut ns = Vec::with_capacity(TRIALS);
    let mut cold = 0;
    for trial in 0..=TRIALS {
        // Permute entire 64-row blocks each time. Answers differ but the
        // number of matches stays constant. Outside the timed region.
        let pair = (trial * 1171 % n, (n - 1) - trial * 227 % n);
        active.swap(pair.0, pair.1);
        txt.swap(pair.0, pair.1);
        expected.swap(pair.0, pair.1);
        let begin = Instant::now();
        let hits = black_box(Selection::filter(black_box(&active), black_box(&txt), true));
        let elapsed = begin.elapsed().as_nanos() as u64;
        assert_eq!(hits.len() as u64, target);
        assert!(hits.words() == expected, "unexpected bitmap at {rows} rows");
        for rank in [0, hits.len() / 2, hits.len() - 1] {
            let id = hits.get(rank).unwrap() as usize;
            assert_ne!(expected[id / 64] & (1 << (id % 64)), 0);
        }
        if trial == 0 { cold = elapsed } else { ns.push(elapsed) }
    }
    let mut sorted = ns.clone();
    sorted.sort_unstable();
    let best = sorted[0];
    let median = sorted[15];
    let p95 = sorted[29];
    let passed = ns.iter().filter(|&&x| x <= BUDGET).count();
    println!(
        "VERIFIED {millions:3} M rows | {target:9} hits | best {best:8} ns | median {median:8} ns | P95 {p95:8} ns | {passed:2}/{TRIALS} under 1 ms"
    );
    json!({"files":rows,"hits":target,"ns":ns,"first_ns":cold,"best_ns":best,"p50_ns":median,"p95_ns":p95,"within_budget":passed})
}
fn largest<'a>(stages: &'a [Value], stat: &str) -> Option<&'a Value> {
    stages.iter().filter(|v| value(v, stat) <= BUDGET).max_by_key(|v| value(v, "files"))
}
fn next(stages: &[Value]) -> Option<u64> {
    let max = stages.iter().map(|d| value(d, "files") / BUDGET).max().unwrap_or(0);
    if max < 20 {
        return Some(match max {
            0 => 1,
            1 => 5,
            5 => 10,
            _ => 20,
        });
    }
    for stat in ["best_ns", "p50_ns", "p95_ns"] {
        let lo = largest(stages, stat).map_or(0, |v| value(v, "files") / BUDGET);
        let hi = stages.iter().map(|s| value(s, "files") / BUDGET).filter(|&n| n > lo).min();
        if let Some(hi) = hi {
            if hi > lo + 1 {
                return Some((lo + hi) / 2);
            }
        } else if lo < MAX {
            return Some((lo * 2).min(MAX));
        }
    }
    None
}
pub(super) unsafe fn panel(dir: &Path, title: &str, heading: &str) -> View {
    let v = View::new(960., 540., 0xffffff);
    v.bar(0., 0., 960., 112., 0xe9f8f6);
    v.icon(19., 10., 93., &dir.join("All.png"));
    v.text(121., 20., 15., 0.35, BLUE, &format!("ALL   {}      /      1 ms TEST", env!("CARGO_PKG_VERSION")));
    v.text(-919., 20., 15., 0.30, BLUE, title);
    v.text(119., 44., 35., 0.46, INK, heading);
    v
}
fn best(row: &Value) -> u64 {
    row["ns"].as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).min().unwrap()
}
pub(super) unsafe fn label(v: &View, y: f64, first: &str) {
    for (x, t) in [(40., first), (-460., "Matches"), (-612., "Fastest"), (-765., "Median"), (-918., "P95")] {
        v.text(x, y, 15., 0.31, MUTED, t)
    }
}
pub(super) unsafe fn line(v: &View, y: f64, name: &str, hits: u64, row: &Value, selected: bool) {
    let ink = if selected { BLUE } else { INK };
    let weight = if selected { 0.31 } else { 0.0 };
    v.bar(40., y, 878., 1., RULE);
    v.text(40., y + 10., 18., weight, ink, name);
    v.text(-460., y + 10., 18., weight, ink, &count(hits));
    for (x, t) in [(-612., best(row)), (-765., value(row, "p50_ns")), (-918., value(row, "p95_ns"))] {
        v.text(x, y + 10., 18., weight, if t > BUDGET { AMBER } else { ink }, &ms(t))
    }
}
unsafe fn introduction(v: &View, data: &Value) {
    label(v, 135., "Index query");
    for (i, (title, row)) in [
        ("101 distinct filenames", &data["distinct"]),
        ("file: !ext:txt", &data["broad"]),
        ("folder:", &data["repeated"][3]),
        ("folder: size:>1mb", &data["repeated"][4]),
        ("文档", &data["repeated"][1]),
    ]
    .into_iter()
    .enumerate()
    {
        line(v, 164. + i as f64 * 45., title, value(row, "hits_per_query"), row, i == 1);
    }
    v.bar(40., 389., 878., 1., RULE);
    v.text(
        40.,
        412.,
        18.,
        0.31,
        INK,
        "Every distinct query found its file. The large filter matched the reference in every position.",
    );
    v.text(
        40.,
        447.,
        16.,
        0.,
        MUTED,
        "The first row tests different names. Other rows show 31 runs after one warm-up.",
    );
    v.text(
        40.,
        474.,
        16.,
        0.,
        MUTED,
        "Includes query parsing and the complete addressable result. Excludes indexing, display and verification.",
    );
    v.text(
        40.,
        502.,
        14.,
        0.24,
        BLUE,
        "Next    •    How many prepared metadata rows can the bitmap filter process in 1 ms?",
    );
}
unsafe fn progress(v: &View, stages: &[Value]) {
    let r = stages.last().unwrap();
    let median = value(r, "p50_ns");
    let color = if median <= BUDGET { BLUE } else { AMBER };
    v.text(40., 130., 16., 0.31, INK, &format!("{} matches", count(value(r, "hits"))));
    v.text(
        -918.,
        130.,
        16.,
        0.31,
        color,
        &format!("{} median     /     {} of 31 within 1 ms", ms(median), value(r, "within_budget")),
    );
    v.bar(40., 166., 878., 9., 0xe7eeef);
    v.bar(40., 166., (median as f64 / 2e6).min(1.) * 878., 9., color);
    v.bar(478., 160., 2., 21., INK);
    v.text(40., 185., 13., 0.16, MUTED, "0 ms");
    v.text(463., 185., 13., 0.31, INK, "1 ms");
    v.text(-918., 185., 13., 0.16, MUTED, "2 ms +");
    label(v, 228., "File metadata rows");
    for (i, row) in stages.iter().rev().take(5).enumerate() {
        line(v, 255. + i as f64 * 41., &count(value(row, "files")), value(row, "hits"), row, i == 0);
    }
    v.bar(40., 460., 878., 1., RULE);
    v.text(
        40.,
        477.,
        16.,
        0.2,
        INK,
        "Two input masks    →    Visible files excluding TXT    →    Full result bitmap, count and row lookup.",
    );
    v.text(
        40.,
        504.,
        14.,
        0.05,
        MUTED,
        "Synthetic metadata only. All output bits verified after each timed run. One warm-up per size.",
    );
}
unsafe fn summary(v: &View, stages: &[Value], data: &Value) {
    v.text(40., 135., 17., 0.28, BLUE, "FULL INDEX    /    file: !ext:txt");
    let r = &data["broad"];
    v.text(
        40.,
        166.,
        27.,
        0.36,
        INK,
        &format!("{} matches from {} files", count(value(r, "hits_per_query")), count(value(data, "files"))),
    );
    v.text(
        40.,
        207.,
        17.,
        0.1,
        MUTED,
        &format!(
            "Fastest {}     ·     Median {}     ·     P95 {}     ·     31 timed runs",
            ms(best(r)),
            ms(value(r, "p50_ns")),
            ms(value(r, "p95_ns"))
        ),
    );
    v.text(40., 263., 17., 0.28, BLUE, "BITMAP FILTER    /    Largest tested input within 1 ms");
    for (i, (name, key)) in [("Fastest run", "best_ns"), ("Median", "p50_ns"), ("P95", "p95_ns")].iter().enumerate() {
        let y = 302. + i as f64 * 44.;
        v.bar(40., y - 5., 878., 1., RULE);
        v.text(40., y + 5., 18., 0.21, INK, name);
        if let Some(r) = largest(stages, key) {
            v.text(-420., y + 5., 18., 0.3, INK, &format!("{} rows", count(value(r, "files"))));
            v.text(-735., y + 5., 18., 0.3, INK, &format!("{} matches", count(value(r, "hits"))));
            v.text(-918., y + 5., 18., 0.3, BLUE, &ms(value(r, key)));
        } else {
            v.text(345., y + 5., 18., 0., MUTED, "No passing size")
        }
    }
    v.bar(40., 429., 878., 1., RULE);
    v.text(
        40.,
        450.,
        16.,
        0.2,
        INK,
        "All output bits verified. The bitmap test works on prepared synthetic file metadata only.",
    );
    v.text(
        40.,
        477.,
        15.,
        0.,
        MUTED,
        "The timings exclude disk traversal, index setup, verification and drawing. Playback pauses for readability.",
    );
    v.text(40., 504., 14., 0.26, BLUE, "All    /    Reproduction commands and raw timings in docs/Benchmarks.md");
}

pub(super) unsafe fn run(d: &Value, dir: &Path, frames_only: bool) {
    let work = dir.parent().unwrap().join("work/film");
    fs::create_dir_all(&work).unwrap();
    let mut frames = vec![];
    let mut stages = vec![];
    let result = dir.join("results/limit.json");
    fs::create_dir_all(result.parent().unwrap()).unwrap();
    let mut capture = |v: &View, delay: u16| {
        let file = work.join(format!("{:02}.png", frames.len()));
        v.capture(&file);
        frames.push((file, delay));
    };
    let v =
        panel(dir, "01    /    APPLICATION", &format!("Search across {} synthetic files", count(value(d, "files"))));
    introduction(&v, d);
    capture(&v, 500);
    let replay = if frames_only {
        let data: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
        data["stages"].as_array().unwrap().clone()
    } else {
        Vec::new()
    };
    while let Some(m) = next(&stages) {
        let row = if frames_only { replay[stages.len()].clone() } else { measure(m) };
        assert_eq!(value(&row, "files"), m * BUDGET);
        confirm(&row, TRIALS);
        assert_eq!(value(&row, "best_ns"), best(&row));
        stages.push(row);
        objc2::rc::autoreleasepool(|_| {
            let v = panel(
                dir,
                &format!("02    /    BITMAP FILTER     ·     STEP {:02}", stages.len()),
                &format!("{} synthetic metadata rows", count(m * BUDGET)),
            );
            progress(&v, &stages);
            capture(&v, 155)
        });
    }
    let data = json!({"version":env!("CARGO_PKG_VERSION"),"timing":"Selection::filter, two prepared file metadata masks, with count and row lookup table",
        "budget_ns":BUDGET,"trials":TRIALS,"permuted_blocks":true,"stages":stages});
    if !frames_only {
        fs::write(result, serde_json::to_string_pretty(&data).unwrap() + "\n").unwrap();
    }
    let v = panel(dir, "03    /    VERIFIED RESULTS", "One millisecond on this Mac");
    summary(&v, &stages, d);
    capture(&v, 700);
    fs::copy(&frames.last().unwrap().0, dir.join("Limit.png")).unwrap();
    super::film::encode(dir, &frames);
}
