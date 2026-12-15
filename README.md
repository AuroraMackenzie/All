<div align="center">
  <p>
    <a href="docs/guides/en.md">English</a> ·
    <a href="docs/guides/es.md">Español</a> ·
    <a href="docs/guides/zh-Hans.md">简体中文</a> ·
    <a href="docs/guides/zh-Hant.md">繁體中文</a> ·
    <a href="docs/guides/it.md">Italiano</a> ·
    <a href="docs/guides/fr.md">Français</a> ·
    <a href="docs/guides/de.md">Deutsch</a> ·
    <a href="docs/guides/pt-BR.md">Português (Brasil)</a> ·
    <a href="docs/guides/ja.md">日本語</a> ·
    <a href="docs/guides/ko.md">한국어</a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/All-dark.png">
    <img src="docs/All-light.png" alt="All — Find files on your Mac and connected drives. Median for 101 distinct filename queries in a prepared synthetic index." width="100%">
  </picture>
  <p>
    <strong>macOS 13 or later</strong>　·　<a href="https://github.com/AuroraMackenzie/All/releases/tag/v1.1.0">v1.1.0</a>　·　Rust　·　<a href="LICENSE">AGPL-3.0-only</a>
  </p>
  <p>
    <a href="https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg"><strong>Download All-1.1.0.dmg</strong></a>　·
    <a href="#start-searching">Quick start</a>　·
    <a href="docs/Guide.md">Search reference</a>　·
    <a href="#the-1-ms-test">Benchmarks</a>　·
    <a href="docs/Build.md">Build from source</a>
  </p>
</div>

# All

Type part of a filename to search your Mac and connected drives in one window. All keeps a local index, updates it as files change and shows folder sizes alongside the results. It works offline.

- **One search across drives.** Connect a drive and All adds its mounted local volumes. Eject it and those results disappear. Press **⌘L** to index only the folders you choose.
- **Three ways to find a file.** Use **⌘1** for names and filters, **⌘2** for a spelling you half remember, or **⌘3** for a phrase inside a document.
- **Folder sizes you can sort immediately.** The index counts a hard-linked file once in each containing folder, including their common ancestors. A **≥** marks a known lower bound.
- **Work from the results.** Preview, reveal in Finder, copy paths, batch rename, bookmark searches or export a file list. Use the menu bar and global shortcut if you want quick access.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/Window-dark.png">
  <img src="docs/Window.png" width="100%" alt="The All search window showing Atlas files and folder sizes from an example file list">
</picture>

<sub>Real app window using the included [example file list](docs/Example.json). All names and locations are fictional.</sub>

## Start searching

1. [Download the disk image](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg) and compare it with the [SHA-256 checksum](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg.sha256).
2. Open the image, drag **All** into **Applications**, eject the image and launch All. The distributed build is ad hoc signed and has not been notarized by Apple. If macOS blocks it, you can [build the same source locally](docs/Build.md).
3. Start with a name. The text index continues building in the background. Choose **Tools → Show Index Status** to check progress.
4. The interface starts in English. Select **All → Language** to switch immediately. The setting persists across launches.

| In Name mode, type | To find |
|---|---|
| `report ext:pdf;docx !draft` | PDF and Word reports without “draft” in the filename |
| `folder: size:>1gb` | Folders with more than 1 GB of indexed contents |
| `fsi:>0` | Items on external drives in automatic mode |
| `<invoice\|receipt> dm:thisyear` | Invoices or receipts modified this year |
| `partial:` | Entries whose sizes are still incomplete |
| `ext:rs content:main` | Rust files containing “main” |

Press **Space** for Quick Look, **⌘R** to show a result in Finder and **⌥⌘C** to copy its path. Press **⌘/** for syntax and shortcuts. See the [full guide](docs/Guide.md) for more filters, offline lists, the CLI, JSON Lines and MCP.

## The 1 ms test

**All found 131,236,875 matches in a prepared archive of 149,985,000 synthetic files.** On an M3 Pro, `file: !ext:txt` took **0.741 ms at the median** and 14.011 ms at P95. Twenty of 31 warm queries finished within 1 ms. At 33 million files, all 31 did.

<a href="docs/Archive.gif"><img src="docs/Archive.gif" width="100%" alt="Full HD archive benchmark at 14 sizes, including the first call, warm timings and checks against every ordered result ID"></a>

[Archive test and raw samples](docs/Archives.md) · [Still image](docs/Archive.png) · [Lossless animation](docs/Archive.apng) · [Four-worker run](docs/Archive-4.gif)

The archive repeats filenames across distinct paths. With [20 million more varied files](docs/Benchmarks.md), the same filter found 18,332,755 matches in **0.190 ms at the median**. All 101 individual filename searches returned the intended file, with a median of **0.181 ms**.

Both tests time the query through construction of a scrollable result. Indexing, drawing and exporting paths take additional time. A [separate bitmap test](docs/Limit.gif) reached 234 million metadata rows in 0.972 ms on its fastest pass at that size. Three of 31 runs met the budget.

[Measurements and reproduction](docs/Benchmarks.md) · [Algorithms and research](docs/Algorithms.md)

## What changed in 1.1.0

The application now ships with ten interface languages and matching guides. Large filename indexes use selective substring lookups, while broad filters can keep millions of hits in a bitmap. The result table reads individual rows on demand. The disk image includes the app and an Applications shortcut.

[Release notes](https://github.com/AuroraMackenzie/All/releases/tag/v1.1.0) · [Compatibility and scope](docs/Compatibility.md)

## Privacy and contributions

The desktop app requires no account and starts no network listener. Local indexes, history and exported lists can contain private paths. Keep them out of commits and bug reports. To report a problem, use a [new issue](https://github.com/AuroraMackenzie/All/issues/new) with a synthetic example, the query, the expected result and the observed result.

All builds on the MIT-licensed FSearch engine and implements familiar [Everything search syntax](https://www.voidtools.com/support/everything/searching/) for macOS. See [the compatibility notes](docs/Compatibility.md) for differences. Contributions should include a reproducible test and preserve existing notices.

## License

All is licensed under the [GNU Affero General Public License, version 3 only](LICENSE). The original [FSearch grant](engine/LICENSE) and [third-party notices](docs/Notices.md) are included. The software comes without warranty.
