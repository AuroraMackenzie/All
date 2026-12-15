//! A separate archive benchmark using the production parser and index reader.
//! The only inputs are synthetic. Never open the user's index or folders.
use super::*;
use all_search::{
    catalog::Catalog,
    query::Plan,
    search::{self, Request},
};
use fsearch::{index::Index, live::Live};
use serde_json::json;
use std::{sync::Arc, time::Instant};
#[path = "archive_fixture.rs"]
mod fixture;
use fixture::{BYTES, WIDTH};

const SIZES: &[usize] = &[
    1_000_000,
    5_000_000,
    10_000_000,
    20_000_000,
    30_000_000,
    33_000_000,
    34_000_000,
    40_000_000,
    60_000_000,
    80_000_000,
    100_000_000,
    120_000_000,
    140_000_000,
    149_985_000,
];
const TRIALS: usize = 31;
const BUDGET: u64 = 1_000_000;
const QUERY: &str = "file: !ext:txt";

// Build a small independent reference list of accepted slots. Walk every
// file in the actual index to validate that it follows that arrangement.
// Later calls expand the ordered answer from these slots during validation.
fn oracle(b: &Index) -> Vec<usize> {
    let names = (0..WIDTH).map(fixture::file).collect::<Vec<_>>();
    let keep = names.iter().enumerate().filter_map(|(i, n)| (!n.ends_with(".txt")).then_some(i)).collect::<Vec<_>>();
    for k in 1..b.d {
        assert_eq!(&*b.name(k), fixture::directory(k - 1).as_bytes());
        assert_eq!(b.kind(k) & 3, 1);
        let start = b.d + (k - 1) * WIDTH;
        let end = (start + WIDTH).min(b.n);
        assert_eq!(b.children(k as u32), start..end);
        for (i, name) in (start..end).zip(&names) {
            assert_eq!(b.kind(i) & 3, 0);
            assert_eq!(b.parent(i), k as u32);
            assert_eq!(&*b.name(i), name.as_bytes());
            assert_eq!(b.size_of(i), BYTES);
        }
    }
    keep
}

fn measure(files: usize) -> Value {
    let clock = Instant::now();
    let index = fixture::build(files);
    let live = Live::new(index);
    let c = Arc::new(Catalog::live(&live));
    drop(live);
    let b = c.base.as_ref().unwrap();
    assert_eq!(c.scope_total().unwrap().bytes, files as u64 * BYTES);
    for i in 1..b.d {
        assert_eq!(c.size(i as u32), b.children(i as u32).len() as u64 * BYTES)
    }
    let built = clock.elapsed().as_micros() as u64;
    let start = Instant::now();
    search::prepare(b);
    let prepared = start.elapsed().as_micros() as u64;
    let keep = oracle(b);
    let hits = (files / WIDTH) * keep.len() + keep.partition_point(|&i| i < files % WIDTH);
    let expected_id = |row: usize| b.d + (row / keep.len()) * WIDTH + keep[row % keep.len()];
    let mut samples = [0u64; TRIALS + 1];
    for elapsed in &mut samples {
        let begin = Instant::now();
        let req = Request { query: std::hint::black_box(QUERY).to_owned(), ..Default::default() };
        let plan = Plan::parse(&req.query, &req.opt, &req.filters).unwrap();
        let result = std::hint::black_box(search::exact(c.clone(), &plan, &req, true).unwrap());
        *elapsed = begin.elapsed().as_nanos() as u64;

        // Keep all checks out of the timed interval. Each sample performs
        // the real operation again and is followed by full ID validation.
        assert!(result.ids.is_compact());
        assert_eq!(result.ids.len(), hits);
        let reference = (0..files.div_ceil(WIDTH)).flat_map(|group| {
            let first = b.d + group * WIDTH;
            let count = (b.n - first).min(WIDTH);
            keep[..keep.partition_point(|&slot| slot < count)].iter().map(move |slot| (first + slot) as u32)
        });
        assert!(result.ids.iter().eq(reference), "ordered IDs changed");
        assert_eq!(result.ids.get(hits), None);
        for rank in [0, hits / 4, hits / 2, 3 * hits / 4, hits - 1] {
            let id = expected_id(rank);
            assert_eq!(result.ids.get(rank), Some(id as u32));
            let offset = id - b.d;
            let path = format!("/{}/{}", fixture::directory(offset / WIDTH), fixture::file(offset % WIDTH));
            assert_eq!(c.path(id as u32), path);
            assert_eq!(b.lookup(path.as_bytes()), Some(id as u32));
        }
    }
    let ns = &samples[1..];
    let mut sorted = ns.to_vec();
    sorted.sort_unstable();
    let (best, median, p95) = (sorted[0], sorted[15], sorted[29]);
    let passing = ns.iter().filter(|&&v| v <= BUDGET).count();
    println!(
        "VERIFIED {files:>9} files · {hits:>9} matches · best {best} ns · median {median} ns · P95 {p95} ns · {passing}/{TRIALS} within 1 ms"
    );
    json!({"files":files,"directories":b.d-1,"entries":b.n,"distinct_names":b.u,"logical_index_bytes":b.bytes(),"fixture_us":built,"prepare_us":prepared,
      "first_ns":samples[0],"ns":ns,"best_ns":best,"p50_ns":median,"p95_ns":p95,"within_budget":passing,"hits":hits,"verified_calls":TRIALS+1})
}

fn validate(row: &Value, files: usize) {
    let ns = row["ns"].as_array().unwrap();
    confirm(row, TRIALS);
    let measured = ns.iter().map(|x| x.as_u64().unwrap());
    assert_eq!(value(row, "files"), files as u64);
    assert_eq!(value(row, "entries"), (files + files.div_ceil(WIDTH) + 1) as u64);
    assert_eq!(value(row, "verified_calls"), (TRIALS + 1) as u64);
    assert_eq!(value(row, "best_ns"), measured.clone().min().unwrap());
    assert_eq!(value(row, "within_budget"), measured.filter(|&n| n <= BUDGET).count() as u64);
    let accepted = |len: usize| (0..len).filter(|&i| !fixture::file(i).ends_with(".txt")).count();
    assert_eq!(value(row, "hits"), ((files / WIDTH) * accepted(WIDTH) + accepted(files % WIDTH)) as u64);
}

const AMBER: u32 = 0xa84c19;
fn largest<'a>(rows: &'a [Value], stat: &str) -> Option<&'a Value> {
    rows.iter().rev().find(|row| value(row, stat) <= BUDGET)
}
unsafe fn capture(dir: &Path, work: &Path, frames: &mut Vec<(PathBuf, u16)>, rows: &[Value], last: bool) {
    let frame = work.join(format!("{:02}.png", frames.len()));
    let delay = objc2::rc::autoreleasepool(|_| {
        let (view, delay) = if last {
            let v = sweep::panel(dir, "ARCHIVE    /    RESULTS", "How many files finished within 1 ms?");
            v.text(40., 132., 18., 0.26, INK, "Largest tested archive for each timing criterion");
            for (x, t) in
                [(40., "Criterion"), (-418., "Indexed files"), (-611., "Matches"), (-772., "Time"), (-918., "≤ 1 ms")]
            {
                v.text(x, 178., 15., 0.32, MUTED, t)
            }
            for (i, (title, stat)) in [
                ("Fastest single run", "best_ns"),
                ("Median", "p50_ns"),
                ("95th percentile", "p95_ns"),
                ("First call", "first_ns"),
            ]
            .iter()
            .enumerate()
            {
                let y = 208. + i as f64 * 44.;
                let color = if i == 1 { BLUE } else { INK };
                v.bar(40., y, 878., 1., RULE);
                v.text(40., y + 10., 18., 0.28, color, title);
                if let Some(r) = largest(rows, stat) {
                    v.text(-418., y + 10., 18., 0.29, color, &count(value(r, "files")));
                    v.text(-611., y + 10., 18., 0.15, color, &count(value(r, "hits")));
                    v.text(-772., y + 10., 18., 0.29, color, &ms(value(r, stat)));
                    let passed = if i == 3 { "1 / 1".into() } else { format!("{} / 31", value(r, "within_budget")) };
                    v.text(-918., y + 10., 18., 0.17, color, &passed)
                } else {
                    v.text(-918., y + 10., 18., 0.13, MUTED, "No passing sample")
                }
            }
            v.bar(40., 384., 878., 1., RULE);
            v.text(
                40.,
                404.,
                17.,
                0.24,
                BLUE,
                "file: !ext:txt     ·     Synthetic snapshots with distinct paths and repeated filenames",
            );
            v.text(
                40.,
                438.,
                16.,
                0.,
                MUTED,
                "Every ordered result checked after timing. First call counted separately from 31 trials.",
            );
            v.text(
                40.,
                475.,
                15.,
                0.18,
                MUTED,
                "Timing includes parsing, search, match count and row lookup table. Index setup and drawing excluded.",
            );
            v.text(40., 503., 14., 0.27, BLUE, "All   /   Methods and every sample in docs/Archives.md");
            (v, 850)
        } else if let Some(r) = rows.last() {
            let v = sweep::panel(
                dir,
                &format!("ARCHIVE    /    {:02} of {:02}", rows.len(), SIZES.len()),
                &format!("{} synthetic files", count(value(r, "files"))),
            );
            let median = value(r, "p50_ns");
            let ink = if median <= BUDGET { BLUE } else { AMBER };
            v.text(40., 127., 18., 0.28, ink, &format!("Median    {}", ms(median)));
            v.text(443., 130., 14., 0.20, MUTED, "1 ms");
            v.text(-918., 127., 17., 0.22, INK, &format!("{} of 31 runs within 1 ms", value(r, "within_budget")));
            v.bar(40., 163., 878., 9., 0xe7eeef);
            v.bar(40., 163., (median as f64 / 2e6).min(1.) * 878., 9., ink);
            v.bar(478., 157., 2., 21., INK);
            sweep::label(&v, 199., "Indexed files");
            for (j, row) in rows.iter().rev().take(5).enumerate() {
                sweep::line(&v, 228. + j as f64 * 41., &count(value(row, "files")), value(row, "hits"), row, j == 0);
            }
            v.bar(40., 434., 878., 1., RULE);
            v.text(
                40.,
                448.,
                16.,
                0.25,
                BLUE,
                &format!(
                    "First call    {}      ·      {} snapshot folders      ·      {} checks passed",
                    ms(value(r, "first_ns")),
                    count(value(r, "directories")),
                    value(r, "verified_calls")
                ),
            );
            v.text(40.,477.,15.,0.1,MUTED,"file: !ext:txt     ·     Repeated names across different paths. Every matching file ID checked in order.");
            v.text(
                40.,
                503.,
                14.,
                0.1,
                MUTED,
                "M3 Pro    /    Prepared synthetic index    /    Timing excludes loading, verification and display.",
            );
            (v, 225)
        } else {
            let v = sweep::panel(dir, "ARCHIVE    /    METHOD", "A full query on a prepared file index");
            v.text(40., 139., 26., 0.40, BLUE, QUERY);
            v.text(
                40.,
                183.,
                18.,
                0.08,
                INK,
                "Keep files without the .txt extension. The path of every file is unique.",
            );
            let lines = [
                ("01", "Load", "Open an index of synthetic archives. Folder names differ. Filenames repeat."),
                ("02", "Time", "Parse the query, find the matches, count them and build the row lookup table."),
                ("03", "Check", "Compare each result ID in order, then look up five full paths by row number."),
                ("04", "Repeat", "Show the first call separately and measure 31 more runs at each size."),
            ];
            for (i, (num, title, body)) in lines.iter().enumerate() {
                let y = 233. + i as f64 * 53.;
                v.bar(40., y, 878., 1., RULE);
                v.text(40., y + 14., 17., 0.24, BLUE, num);
                v.text(87., y + 13., 18., 0.28, INK, title);
                v.text(190., y + 14., 16., 0.04, INK, body);
            }
            v.text(
                40.,
                476.,
                15.,
                0.25,
                MUTED,
                "All 1.1.0    /    M3 Pro    /    Release build    /    No personal files or paths",
            );
            v.text(
                40.,
                503.,
                14.,
                0.08,
                MUTED,
                "Each frame is held for reading. Recorded times exclude fixture creation, index setup and drawing.",
            );
            (v, 550)
        };
        view.capture(&frame);
        delay
    });
    frames.push((frame, delay));
}
pub(super) unsafe fn run(dir: &Path, replay: bool) {
    let work = dir.parent().unwrap().join("work").join(format!("archive-frames-{}", std::process::id()));
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(dir.join("results")).unwrap();
    let file = dir.join("results/archive.json");
    let mut rows = Vec::new();
    let mut frames = Vec::new();
    let prior: Option<Value> =
        if replay { Some(serde_json::from_slice(&fs::read(&file).unwrap()).unwrap()) } else { None };
    if let Some(prior) = &prior {
        assert_eq!(prior["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(prior["query"], QUERY);
        assert_eq!(prior["stages"].as_array().unwrap().len(), SIZES.len());
    } else {
        for n in [10_001, 250_000, 640_129] {
            fixture::cross_check(n);
            println!("BYTE MATCH   {n} files");
        }
    }
    capture(dir, &work, &mut frames, &rows, false);
    for (i, &n) in SIZES.iter().enumerate() {
        let row = if let Some(data) = &prior { data["stages"][i].clone() } else { measure(n) };
        validate(&row, n);
        rows.push(row);
        if !replay {
            fs::write(work.join("progress.json"), serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
        }
        capture(dir, &work, &mut frames, &rows, false);
    }
    capture(dir, &work, &mut frames, &rows, true);
    film::encode(&work, &frames);
    if !replay {
        let payload = json!({"version":env!("CARGO_PKG_VERSION"),"corpus":"synthetic snapshots with repeated names and distinct paths",
           "query":QUERY,"budget_ns":BUDGET,"files_per_full_snapshot":WIDTH,"bytes_per_file":BYTES,
           "timing":"Request, Plan::parse and exact result construction on a prepared production index",
           "validation":"Every ordered result ID, count, five path round trips and out-of-bounds select on each call",
           "stages":rows});
        fs::write(&file, serde_json::to_string_pretty(&payload).unwrap() + "\n").unwrap();
    }
    fs::copy(&frames.last().unwrap().0, dir.join("Archive.png")).unwrap();
    for ext in ["gif", "apng"] {
        fs::copy(work.join(format!("Limit.{ext}")), dir.join(format!("Archive.{ext}"))).unwrap();
    }
}
#[cfg(test)]
mod tests {
    use super::fixture;
    #[test]
    fn timed_results_match_the_oracle_with_a_short_last_directory() {
        let n = 110_033;
        super::validate(&super::measure(n), n);
    }
    #[test]
    fn streamed_catalog_is_byte_identical_to_the_index_builder() {
        for count in [10_000, 10_001, 30_063, 120_009, 250_000, 640_129] {
            fixture::cross_check(count);
        }
    }
}
