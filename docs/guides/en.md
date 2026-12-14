# All 1.1.0

**English** · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 or later · [Download All-1.1.0.dmg](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

Open the disk image, drag **All** to Applications, then launch it from there. Use **All → Language** to change the interface. Your choice is saved. This build has a local signature and has not been notarized by Apple.

## Choose where to search

All starts with your Mac and adds mounted local drives as you connect them. Names become searchable before the content index is finished. Check **Tools → Show Index Status** to see what is ready. If a protected folder is missing, check the app’s file access in System Settings.

- Press **⌘L** to index only one or more folders. An offline folder stays selected until it returns. Use **Tools → Search This Mac and External Drives Automatically** to restore automatic coverage.
- Press **⇧⌘L** to narrow this window without changing the index. Use **Search → Remove Folder Filter** to undo the filter.
- To skip a folder across searches, choose **Tools → Exclude Folders…**.

## Try a search

**⌘1 · Name** accepts parts of filenames, quoted phrases and the filters below. **⌘2 · Fuzzy** can find `main.rs` from `mian`. **⌘3 · Content** searches indexed text.

| Search | What you get |
|---|---|
| `report ext:pdf;docx !draft` | Reports without “draft” in the name |
| `folder: size:>1gb` | Folders whose indexed contents exceed 1 GB |
| `fsi:>0` | External volumes in automatic mode |
| `ext:rs content:main` | Rust files containing “main” |
| `file: hashdupe:` | Files with matching SHA-256 digests. Narrow the scope first. |

## Read results

**Size** comes from the index. A hard-linked file counts once per containing folder, including shared ancestors. Overlapping roots are merged. Symlinked directories are not followed. **≥** marks a lower bound. Use `partial:` to find incomplete totals and **View → Show Sizes in Bytes** to inspect the byte count.

Press **Space** to preview a selected result, **⌘R** to reveal it in Finder, **⌥⌘C** to copy its path and **⌘D** to bookmark a search. **⌘E** exports results. **⇧⌘O** opens a saved list. The **History** menu lets you pause recording or clear previous searches.

Search history, local indexes and exports can contain personal paths. Keep them private. No account or background service installation is needed.

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
