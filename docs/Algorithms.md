# How All searches a large index

A lookup for a particular filename and a filter that keeps nine files out of ten have different costs. All selects a plan for the query, checks that the plan can preserve the requested order and scope, and falls back to the general matcher whenever a shortcut does not apply. [Measurements](Benchmarks.md) show the time spent on each workload.

## Finding a substring without scanning every filename

A literal such as `field-guide-2026` contains several overlapping eight-byte windows. For each window All hashes its five four-byte pieces and keeps the smallest hash, mapped to one of 32,768 buckets. The index stores the distinct normalized names that contribute to each bucket. A page represents 65,536 possible name IDs, so each posting uses a 16-bit slot within its page.

A name that contains the whole normalized query must contain every window of the query. Identical windows always select the same bucket, including when a hash ties. A missing bucket proves that no such name exists. Otherwise the search takes the two least frequent distinct buckets available and intersects their sorted postings. It can use one when only one exists. A common bucket or a collision can admit unrelated names. The final substring comparison against the entire normalized name rejects them. Each matching name expands to its actual filesystem entries.

This is the local fingerprint idea explored by Schleimer, Wilkerson and Aiken in [Winnowing, SIGMOD 2003](https://theory.stanford.edu/~aiken/publications/papers/sigmod03.pdf). The original problem was document similarity. All uses a specific eight-byte window and exact verification for filename search. GitHub’s [engineering account of code search](https://github.blog/engineering/architecture-optimization/the-technology-behind-githubs-new-code-search/) describes a related production design using sparse, variable-length grams and inverted lists. GitHub’s selection rule and distributed workload differ from All’s on-device index.

The window length is in normalized UTF-8 **bytes**. Shorter input, a crowded list, a list still being built or an exhausted memory budget all have other evaluation paths. The engine can scan the normalized names or decode them as needed. A bounded cache permits incremental typing to refine recent results. Every current query still applies visibility, deleted-entry masks and new live entries. Cases such as alternative sort orders, path expressions and case-sensitive filters have their own eligibility checks.

[Fingerprint selection](../src/probe.rs) · [Literal execution and ranking](../src/literal.rs) · [Query planner](../src/search.rs) · [Ordered comparison tests](../tests/ranking.rs)

## Selecting millions of results

For `file: !ext:txt`, take a bitmap of visible files and clear the bits that denote text files. On arm64, All processes two 64-bit words per NEON vector. It writes each selected vector and counts the bits while the data is still in registers. Sixteen vectors form a 2,048-bit block. At most 128 bits accumulate in each byte lane before widening, which keeps the sum within range. The partial final block has a scalar path. When no other search or window owns a result, one buffer can be reused. Each pass overwrites all words and recomputes counts.

The journal article by Lemire and colleagues, [Roaring bitmaps, Software: Practice and Experience 48(4)](https://doi.org/10.1002/spe.2560) ([open manuscript](https://arxiv.org/pdf/1709.07821)), studies population counting and set operations over different container types. All uses its own dense masks for frequent extensions and separate sparse postings for selective searches. The vector instructions, storage format, thresholds and timings here are specific to this implementation.

The desktop index caps the prepared extension table at 16 suffixes and 64 MiB for the file and extension masks, with a guard at 150 million total entries. The [archive benchmark](Archives.md) reaches that boundary with 149,985,000 files, 14,999 directories and a root. A different expression, an unavailable suffix, a requested limit or an incompatible sort order uses another plan. The much larger [standalone stress test](../src/bin/sweep.rs) supplies its two masks directly, without constructing a complete catalogue. This distinction matters when estimating the memory needed for hundreds of millions of real files.

[Fast path and eligibility](../src/broad.rs) · [Rust NEON implementation](../src/bitmap.rs) · [Scalar and live checks](../tests/broad.rs)

## Jumping to a result deep in the list

To display result 10,000,000, the table needs the location of the ten-millionth set bit. All stores the prefix count before each block in a four-byte entry. Binary search locates the block and a scan of at most 32 words finds the requested row. This directory costs about 1.56% on top of a full bitmap. The search time grows logarithmically in the number of blocks, with a small bounded scan inside one block.

Two useful comparisons are [Laws et al., SPIDER, SEA 2024](https://drops.dagstuhl.de/entities/document/10.4230/LIPIcs.SEA.2024.21) and [Kurpicz, Rigi-Luperti and Sanders, ESA 2026](https://doi.org/10.4230/LIPIcs.ESA.2026.8). They study how to trade auxiliary space, memory access and rank/select latency, including structures with constant-time guarantees. All rebuilds its smaller directory on every fresh selection and uses binary search. The papers’ specific complexity bounds and experimental numbers belong to their own structures.

## Directory sizes and live changes

Sizes are computed while indexing. Each real file is identified by device and inode within its volume. For a file shared between two subdirectories, each subdirectory includes the file and their common ancestors include it once. A query reads the prepared total. File events invalidate affected state, including the other paths of shared files. A missing permission, an unscanned subdirectory or an unavailable volume can make the total incomplete. Such rows show a lower bound, and exact or upper-bound searches treat the unknown part conservatively.

[Directory checks](../tests/sizes.rs) · [Changes across roots](../tests/disk.rs) · [Volume replacement](../tests/swap.rs)

## What the experiments changed

Two development comparisons helped choose the current defaults. Each pair used the same synthetic query set on the same machine. These were successive engineering runs with other activity on the system. They show how the builds behaved as a whole and cannot isolate a single instruction’s effect.

| Workload | Earlier build, median / P95 | Selected build, median / P95 |
|---|---:|---:|
| 101 distinct names among 10 million files | [One bucket](results/one-bucket.json) · 0.450 / 2.918 ms | [Two buckets and sparse visibility checks](results/two-buckets.json) · 0.066 / 0.343 ms |
| Exclude `txt` across 20 million files | [Parallel filter](results/parallel-filter.json) · 2.276 / 23.756 ms | [Single-core filter at this size](results/20m.json) · 0.190 / 0.249 ms |

On selective searches, fewer candidates mean fewer random name reads. For medium-sized dense bitmaps, waiting for a sleeping thread pool can dominate the scan. The current code uses a single thread below 524,288 64-bit words and partitions larger inputs. A different CPU, memory layout or query mix could favor different cutoffs. The independent checks in [the benchmark report](Benchmarks.md) are what tie these design choices to the shipped search results.
