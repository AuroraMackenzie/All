# Compatibility and provenance

All 1.1.0 is a native Rust application for macOS 13 and later on arm64. Its UI calls AppKit through Rust bindings. File events, metadata, previews and hotkeys use the corresponding system frameworks. Compilation and distribution also use macOS system tools. The DMG contains an ad hoc signed build.

## Search behavior

| Area | Coverage and limits |
|---|---|
| Names | [Everything-style expressions](https://www.voidtools.com/support/everything/searching/) include quoted phrases, Boolean groups, wildcards, negation and filters. Rust regular expressions omit backreferences and lookaround. |
| Paths and metadata | Parent and child filters, extensions, dates, permissions, open counts and sizes use macOS semantics. `frn:` uses an inode. `fsi:` refers to the current sorted source list. |
| Duplicate checks | Group by name, stem, size or other metadata. SHA-256 comparisons read same-sized candidates. Two paths to one file can both be searchable while directory totals count the file once. |
| Text and media | Image dimensions, orientation, color depth, title, artist, album and tags depend on available metadata. PDFKit can read PDF text layers. There is no OCR. Direct UTF-8 and UTF-16 scans are line-oriented. The byte-line guard is 16 MiB. `ansicontent:` interprets single-byte text without providing a Windows code-page emulator. |
| File lists | [EFU and CSV](https://www.voidtools.com/support/everything/file_lists/) accept common columns and Windows FILETIME. TXT, JSON and JSONL are supported. Repeated paths collapse. An absent offline directory total is estimated from listed paths. Without filesystem identity, distinct hard-link paths in exported lists cannot always be reconciled. Offline rows do not trigger disk mutations. |
| Interface | Native tables, sorting, Finder, Quick Look, batch rename, copy, move, Trash, bookmarks, custom filters, history, a menu bar item and a global shortcut. macOS controls protected folders, prompts and access rights. |
| Local integrations | The CLI, JSON Lines, MCP, and optional HTTP and ETP query subsets use the same scope checks. The listeners bind to loopback and require an access token. No file-transfer service, remote writes or network-wide sharing. |

## Drives, updates and sizes

- Automatic scope combines the startup disk and browsable local mounts under `/Volumes`. Select a mounted share explicitly. Unmounted, inaccessible and hidden auxiliary volumes are outside automatic coverage. Selecting folders replaces automatic scope. A missing saved root stays selected until it returns.
- Overlapping roots are collapsed. Directory symlinks are never traversed. A drive change hides stale entries while rebuilding the affected branch. The name and content indexes record volume identity to handle another volume appearing at the same path.
- Scans can prepare a searchable snapshot of completed roots while slower drives finish. Subsequent updates use FSEvents and local verification. A live filesystem may change between a query and opening a result.
- A total is the logical length of unique files, counted by device and inode per ancestor. Independent copies and APFS clones count separately. Allocation, compression and sparse files can make physical disk usage different. Incomplete totals are lower bounds. Predicates requiring an exact size or an upper bound exclude incomplete rows.
- In automatic mode the name index covers the accessible configured scope. Indexed content focuses on the home folder and local external drives. Selected mode uses the chosen roots. The text index skips binary files and some caches and ignored paths. Typical size limits are 1 MiB for ordinary files and 10 MiB for eligible repository text. Use `content:` in Name mode for a direct check. Fuzzy and indexed text search can return additional pages.

The [image-backed volume test](Build.md#check-volume-changes) verifies automatic discovery and runs the packaged app against selected folders. It covers ejection, a new volume at a previous mount path, reconnection and hard-link size updates. Physical device failure remains outside this test.

## Code and reference material

**FSearch 0.2.2** by Noah Dunnagan is the Rust implementation at upstream revision `4bc11cef48db33c45cff6578037cadb3a22bdd91`. Its [MIT grant](../engine/LICENSE) is preserved. The fork includes changes made for All in December 2026. The desktop and compatibility commands share the same engine.

| Source | Responsibility |
|---|---|
| `engine/src` | Compressed index, volume identity, crawling, FSEvents, fuzzy matching, text index, unique totals and live overlays |
| `src/compat` and `src/server.rs` | CLI, optional daemon, Git integration, use frequency, MCP and query handling |
| `src/query.rs`, `src/matcher.rs`, `src/dates.rs`, `src/meta.rs` | Query parsing, Unicode normalization, dates and metadata |
| `src/search.rs`, `src/catalog.rs`, `src/literal.rs`, `src/probe.rs`, `src/columns.rs`, `src/broad.rs`, `src/bitmap.rs` | Snapshots, sparse postings, result ranking, incremental search and compact results |
| `src/ui.rs`, `src/fileops.rs`, `src/lists.rs`, `src/list_job.rs` | AppKit, file operations, asynchronous import and export |
| `locale` | Ten validated message catalogs, display language and menu text |
| `engine/examples` and `src/bin` | Rust experiments, validation, distribution and benchmark tooling |

**Everything 1.4.1.1032** informed the search conventions. Static PE inspection used the rea project’s PE reader at revision `027df6593531350335d3bb51275d9f0b5dc3bce0`. The ARM64 image reported machine type `0xAA64` and the two outer installers reported `0x014C`. No Windows binaries were run or redistributed. This is an independent implementation of portable behavior. It does not reproduce the original proprietary source, Windows service, NTFS MFT/USN interfaces, drivers, Explorer extensions, tray code or Win32 IPC.

Testing covered synthetic data, isolated real directories, mount-table simulations, volume replacement, a live file change and native UI controls. Physical hot-unplug of several devices and execution on every supported macOS release have not been tested. See [benchmarks](Benchmarks.md) and [notices](Notices.md).
