# Search speed and accuracy

[Download the 1080p GIF](Limit.gif) · [Lossless APNG](Limit.apng) · [Algorithms](Algorithms.md) · [Build](Build.md)

These results come from All 1.1.0 on one 12-core M3 Pro Mac with 18 GB of unified memory, running macOS 26.3.1 and Rust 1.100.1 in release mode. All filenames were generated. The directory test used only temporary files. A query ends when the application has its result set and can look up rows. Building the index, drawing the window, serializing millions of paths and checking answers happen outside the query timer.

For repeated backups, the [archive benchmark](Archives.md) runs a full indexed query at 14 sizes up to 149,985,000 files. It includes first calls, three worker configurations, exact result checks and a [1080p animation](Archive.gif).

## 1. Searching a prepared index

![Query times and accuracy](Benchmark.png)

The fixture holds **20,000,000 files**, 156,250 directories and 18,980,980 distinct names. Generation and index construction took 22.139 s. Preparing search structures took another 3.591 s. The base index occupied 1,565.3 MiB, normalized names 569.3 MiB and sparse postings 296.1 MiB. These component sizes exclude working memory. The generator models mixed text, case, accents, repeated names, numeric suffixes and extensions. A real directory tree can have a very different distribution.

| Name mode query | Hits | First (ms) | Median (ms) | P95 (ms) |
|---|---:|---:|---:|---:|
| 101 different quoted filenames | 1 each | — | 0.181 | 0.560 |
| `file: !ext:txt` | 18,332,755 | 0.456 | 0.190 | 0.249 |
| `folder:` | 156,250 | 0.591 | 0.027 | 0.041 |
| `folder: size:>1mb` | 156,250 | 2.797 | 0.335 | 0.397 |
| `common-17.rs` | 1,013 | 0.116 | 0.003 | 0.004 |
| `文档` | 588,853 | 123.122 | 0.249 | 0.381 |
| `FSearch` | 587,664 | 54.446 | 0.269 | 0.425 |

The distinct-name test visits 101 separate parts of the index before the repetition tests. Each quoted filename had to produce exactly the expected ID. All 101 succeeded, with 100 finishing within 1 ms. Every other row shows the first query separately, then nearest-rank percentiles for 31 more queries. Repeated name searches can reuse cached work. The large gap for short, common text shows how important that distinction is.

For `file: !ext:txt` the timer includes the request, parsing, execution, count and row lookup structure. Each invocation computes a fresh compact selection. The fastest warm run took **0.092375 ms**, and all 31 were within 1 ms. Outside the timer an independent scalar pass checks file kind and suffix. Every returned ID must agree in order on all 32 calls, including the first. Three result ranks are also checked directly. The other repeated queries are checked for agreement with their first answer.

[20 million files, all query texts and samples](results/20m.json) · [1 million files](results/1m.json) · [Generator and verifier](../src/bin/verify.rs)

## 2. How much metadata fits in a millisecond?

![Measured bitmap limits](Limit.png)

This separate stress test calls the app’s `Selection::filter` directly on two prepared bitmaps. Each bit represents one synthetic file. The operation keeps active files without a given extension, counts the matches and builds a row lookup table. No filename, path, parser, disk or UI work is included. This lets a much larger population fit in memory.

| Largest sampled input satisfying each condition | Rows | Matches | Best (ms) | Median (ms) | P95 (ms) | ≤ 1 ms |
|---|---:|---:|---:|---:|---:|---:|
| At least one warm run | 234,000,000 | 198,348,577 | 0.972042 | 1.093667 | 3.247708 | 3/31 |
| Median | 207,000,000 | 175,462,051 | 0.856000 | 0.941917 | 1.451542 | 17/31 |
| P95 | 62,000,000 | 52,553,721 | 0.179875 | 0.259000 | 0.368750 | 30/31 |
| Every warm run | 60,000,000 | 50,858,431 | 0.170417 | 0.251333 | 0.772500 | 31/31 |
| Largest input tried | 320,000,000 | 271,245,836 | 1.659125 | 1.973875 | 21.338750 | 0/31 |

The sweep sampled 25 sizes from 1 to 320 million, refining the observed thresholds in million-row steps. It records a first call separately at each size. For instance, at 234 million the first call took 16.192 ms. It then times 31 calls with a pair of 64-row blocks swapped before each call. Every output word and the total are compared with a separate scalar expression after every call. The fastest time for a given size is sensitive to background work, CPU frequency, page faults, scheduling and memory pressure. The measured cutoffs describe this run. They cannot establish a hardware limit or a speed ranking across products.

Each of the 27 frames in the [animation](Limit.gif) captures a native results view. They cover the application test, each size in execution order and the final summary, including runs over budget. Frames are held for reading. Playback time does not measure search latency.

[Raw times, including first calls and all failures to meet the budget](results/limit.json) · [Stress test](../src/bin/sweep.rs) · [Bitmap implementation](../src/bitmap.rs)

## 3. Other checks

- The [volume check](Build.md#check-volume-changes) verified mount detection, nested roots, hard-link updates and a replacement volume at the same path using the packaged app and temporary disk images.
- On a million-file fixture with 7,813 directories the optimized path matched the exhaustive path on 103 of 103 ordered result sets. The combined digest was `1449d0fca2f469ab`. The typing trace covered 190 steps, with median 0.396 ms and P95 8.740 ms. The 148 steps with at least three characters had median 0.041 ms and P95 2.768 ms. The trace digest was `1d340fbebfdef149`.
- The [live directory test](../tests/disk.rs) built two temporary roots with 18,432 files and 384 aliases. The initial name index including directory sizes took 116.845 ms. Mapping a saved 1,296,974-byte index and reading the total took 0.158 ms. An update shared across 192 directories became visible in 124.663 ms. The test checked logical totals before and after the write. Warm `folder:` and `folder: size:>0` medians were 1 and 3 microseconds over 51 runs.
- The synthetic tests measure the specified workloads. More expensive sorting, short first-time searches, regular expressions, full-text scans, file hashing, external storage and access prompts have different costs. Agreement on this test set gives no universal recall guarantee for arbitrary inputs.

## Reproduce

Use a fresh checkout and follow the [build instructions](Build.md). Reserve several GB of free memory for the 20-million-file run. The last command writes new benchmark artwork and replaces `docs/results/limit.json`. Run it in a disposable checkout to keep the published samples intact.

```sh
mkdir -p work
target/release/verify 1000000 --typing
target/release/verify 1000000 --scale work/1m.json
target/release/verify 20000000 --scale work/20m.json
cargo test --release --locked --test disk -- --ignored --nocapture
target/release/report work/20m.json --sweep
```

To render the original measurements again without timing a new sweep, run `target/release/report docs/results/20m.json --replay`. Rendering requires a logged-in macOS graphics session. Measurements use Rust’s monotonic `Instant` clock. Raw JSON preserves nanoseconds for comparisons and includes the selected names.
