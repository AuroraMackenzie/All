# Searching 149,985,000 indexed files

[Full HD GIF](Archive.gif) · [Lossless APNG](Archive.apng) · [Still image](Archive.png) · [Raw samples](results/archive.json) · [Other workloads](Benchmarks.md)

The question was how many files All could filter in 1 ms on one Mac. We ran `file: !ext:txt` against 14 prepared indexes. The largest contained **149,985,000 synthetic files**. All found **131,236,875 matches** in **0.741 ms at the median**. Of 31 warm calls, 20 finished within 1 ms. The 95th percentile was 14.011 ms. The largest sampled index where **all 31 warm calls** met the budget held **33 million files**.

![The complete set of 14 archive sizes, showing hit counts, timings and checks in All’s native benchmark view](Archive.gif)

## What the clock measured

A 12-core M3 Pro with 18 GB of unified memory ran macOS 26.3.1. The Rust 1.100.1 release build used the [1.1.0 search engine](https://github.com/AuroraMackenzie/All/tree/v1.1.0/src) and the [archive benchmark](../src/bin/archive.rs) added on `main`. The application and the tagged installer are unchanged.

Each timer starts before creating a new request. It covers parsing, executing the query, counting the matches and building a compact result that supports direct row lookup. The engine reads the prepared file and extension masks on every call. A reusable output buffer is overwritten. Index preparation, verification, enumerating all the paths, disk scanning and painting the screen are outside the timer.

The first call is separate. The best, median and P95 values are the first, 16th and 30th fastest of the following 31 calls. The animation holds each native view long enough to read it. Use the recorded values to judge latency.

| Files | Matches | First (ms) | Best (ms) | Median (ms) | P95 (ms) | ≤ 1 ms |
|---:|---:|---:|---:|---:|---:|---:|
| 1,000,000 | 875,000 | 0.122291 | 0.005333 | 0.005792 | 0.009833 | 31/31 |
| 5,000,000 | 4,375,000 | 0.057209 | 0.020583 | 0.022291 | 0.057584 | 31/31 |
| 10,000,000 | 8,750,000 | 0.252083 | 0.040250 | 0.042041 | 0.090625 | 31/31 |
| 20,000,000 | 17,500,000 | 0.339291 | 0.079958 | 0.090083 | 0.235500 | 31/31 |
| 30,000,000 | 26,250,000 | 0.763625 | 0.116541 | 0.122750 | 0.132833 | 31/31 |
| 33,000,000 | 28,875,000 | 0.715875 | 0.127125 | 0.130750 | 0.353750 | 31/31 |
| 34,000,000 | 29,750,000 | 0.484333 | 0.247833 | 1.205166 | 23.940042 | 12/31 |
| 40,000,000 | 35,000,000 | 1.595042 | 0.236291 | 0.602125 | 26.634167 | 18/31 |
| 60,000,000 | 52,500,000 | 2.042125 | 0.256125 | 0.381500 | 16.440750 | 20/31 |
| 80,000,000 | 70,000,000 | 1.763542 | 0.383459 | 1.401125 | 12.815500 | 12/31 |
| 100,000,000 | 87,500,000 | 4.169500 | 0.461791 | 1.875500 | 30.632000 | 4/31 |
| 120,000,000 | 105,000,000 | 2.488209 | 0.528416 | 1.044750 | 14.292792 | 14/31 |
| 140,000,000 | 122,500,000 | 33.122708 | 0.632875 | 0.969667 | 32.746834 | 17/31 |
| 149,985,000 | 131,236,875 | 1.197875 | 0.638583 | 0.741458 | 14.011375 | 20/31 |

The [bitmap loop](../src/bitmap.rs) uses one thread below 524,288 words and partitions larger masks across a worker pool. The transition falls between the 33 and 34 million samples. Waiting for workers, other processes, memory pressure and CPU frequency can affect the tail. The sizes were tested in increasing order, with a full verification pass between calls. These observations cannot establish a physical upper limit or an ordering across computers.

## Worker count

Two more sweeps changed only the requested Rayon pool size. Every size returned exactly the same ordered IDs. At the largest size, the four-worker run recorded the fastest single call at **0.572916 ms**. The default had a lower median and more calls within budget. Each row is one run on the same machine, so scheduling differences are still possible.

| Configuration at 149,985,000 files | First (ms) | Best (ms) | Median (ms) | P95 (ms) | ≤ 1 ms |
|---|---:|---:|---:|---:|---:|
| [Default](results/archive.json) | 1.197875 | 0.638583 | 0.741458 | 14.011375 | 20/31 |
| [Four workers](results/archive-4.json) | 2.805416 | 0.572916 | 1.490084 | 20.764666 | 10/31 |
| [One worker](results/archive-1.json) | 4.713792 | 0.700083 | 1.732417 | 20.952333 | 3/31 |

[Watch the four-worker run in full HD](Archive-4.gif) · [Inspect its largest sample](Archive-4.png)

## The data and the checks

- Each full snapshot contains 10,000 basenames shared across directories. Each path is distinct. The largest fixture has 14,998 full directories, a final directory with 5,000 files and a root. Together they give 150,000,000 entries and 25,000 distinct names. Each file has 4,096 logical bytes. This models repeated backups. For more diverse file names, see the [20 million file test](Benchmarks.md#1-searching-a-prepared-index).
- The [fixture writer](../src/bin/archive_fixture.rs) uses the normal dictionary builder and streams the repeated columns to a temporary index. A sparse region represents the synthetic zero identities. The normal loader opens the result. At six smaller sizes, including partial snapshots, the test compares the complete index byte for byte with the standard builder.
- At the largest default sample the logical index size was 3,350,638,458 bytes. Writing and loading the fixture and checking folder totals took 8.823 seconds. Preparing query structures took another 0.360 seconds. These setup costs depend on the repeated names and generated data. Scanning an actual drive has different costs.
- Before timing, the verifier checks every directory, file name, parent, kind and size against the generator. A separate suffix test derives the reference order. After every query it checks the count and compares every result ID in order. It also checks five individual ranks and their paths in both directions, plus the first out-of-bounds rank. All **1,344 queries** passed across the three sweeps. Hard links and mount changes have a [separate test](Build.md#check-volume-changes).
- The [extension table](../src/broad.rs) has a 64 MiB budget, up to 16 suffixes and a guard at 150 million total entries. This is the largest test that fits that guard. Other queries and larger indexes can use a different plan. The separate [234 million row measurement](Benchmarks.md#2-how-much-metadata-fits-in-a-millisecond) isolates two prepared masks.

## Reproduce

Use a fresh checkout of `main` and follow the [build setup](Build.md). The test requires a logged-in macOS graphics session, a few GB of free disk space and enough memory to map the index. It creates only synthetic inputs. It replaces `docs/results/archive.json` and the three default `Archive` images in the checkout.

```sh
cargo test --locked --bin report
cargo build --release --locked --bin report
target/release/report --archive
```

To test a different pool, run `RAYON_NUM_THREADS=4 target/release/report --archive` or change the value to `1`. Save the result of each sweep before starting another. To render the published default timings without running a new benchmark, run `target/release/report --archive --replay` with the original `docs/results/archive.json` in place.
