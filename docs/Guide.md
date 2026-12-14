# Search guide

[Quick start in ten languages](guides/en.md) · [Compatibility](Compatibility.md) · [Build](Build.md)

Open All and start typing. The status bar shows how many entries are ready. Choose **Tools → Show Index Status** to see active sources and pending documents. A name search can run while the text index is still building. Choose **All → Language** to change the display language immediately. Paths, saved expressions and query keywords stay the same.

## Choose where to search

By default, All searches the startup disk together with mounted, browsable local drives. A newly connected drive joins the results automatically. When a drive goes offline its entries leave the active view. Hover over the location in the status bar to inspect the current scope. During a long initial scan, results from finished locations may appear before the whole index is ready.

| Goal | Action |
|---|---|
| Index only one or more specific folders | Press **⌘L**. Choose local or external folders and confirm the restart. Add more folders from Tools. |
| Return to the default | Choose **Tools → Search This Mac and External Drives Automatically**. |
| Exclude an area across searches | Choose **Tools → Exclude Folders…**. |
| Search within a folder just for now | Use **⇧⌘L**, or select a folder and press **⇧⌘F**. Clear it with **Search → Remove Folder Filter**. |

A saved external folder stays selected while offline. All waits for it to return. Temporary filters change only the current view. Mounted network shares can be selected explicitly. Unmounted disks and hidden system volumes are out of scope. macOS may limit access to protected folders. Review file access for All under **System Settings → Privacy & Security** if items are missing. Reopen the app after a change and use the rebuild action in Tools if necessary.

## Read a folder size

The **Size** column uses the recursive logical byte total stored in the index. Click its heading to sort or choose **View → Show Sizes in Bytes**. KB, MB and GB use powers of 1,024. An example with two hard links makes the counting rule clear.

| Path | Indexed size |
|---|---:|
| `Studio/Drafts/photo.png` | 10 MB |
| `Studio/Final/photo.png`, a hard link to the same file | 10 MB |
| `Studio/Drafts` | 10 MB |
| `Studio/Final` | 10 MB |
| `Studio` | **10 MB** |

Overlapping index roots are merged. The crawler never descends through directory symlinks. Independent copies and APFS clones have separate identities and count separately. Disk allocation can differ because of compression or shared blocks.

A **≥** marks a known lower bound, for example after a permission error or an exclusion. Use `partial:` to find these rows. An upper bound, exact comparison or empty-folder check needs a complete total. A sufficient lower bound can still satisfy a greater-than query.

## Search by name

Press **⌘1**. Spaces combine requirements. Use `|` for alternatives, `!` for negation and `< >` to group terms. Quotation marks keep phrases and paths together. A star matches any sequence and `?` matches one character. Use the type menu to narrow the results or **⌥⌘F** for advanced options.

| Expression | Matches |
|---|---|
| `report ext:pdf;docx !draft` | PDF or Word reports without “draft” |
| `<budget\|contract> dm:thisyear` | Budgets or contracts modified this year |
| `fsi:0 ext:pdf` | PDFs on the startup disk in automatic mode |
| `fsi:>0` | Other indexed local drives in automatic mode |
| `folder: size:>1gb` | Folders with more than 1 GB of indexed content |
| `file: size:1mb..50mb` | Files from 1 through 50 MB |
| `in:"/Volumes/Example Disk/Studio" *.pdf` | PDFs in that folder and its descendants |
| `parent:"/Example/Studio"` | Direct children of the named folder |
| `*.jpg\|*.png` | JPEG or PNG names with those extensions |
| `case:README` · `exact:README.md` | Case-sensitive text or an entire filename |
| `regex:"^IMG_[0-9]+"` | Names beginning with IMG_ and digits |
| `folder: child:Cargo.toml` | Directories with a Cargo.toml child |
| `empty:` · `partial:` | Empty folders or incomplete totals |
| `pic: width:>3000` | Pictures wider than 3,000 pixels |
| `ext:rs content:main` | Direct, line-by-line text search in Rust files |
| `grep:TODO` · `sym:main` | Indexed text or symbol search |
| `file: dupe:` · `file: sizedupe:` | Files sharing a name or a size |
| `file: hashdupe:` | Same-sized candidates with matching SHA-256 digests |

`--status` lists the current sources. The zero-based `fsi:` number may change after a drive connection. Chosen folders are sorted by root path. For a permanent location use `in:` or choose an index folder. Narrow the scope before digest comparisons, since they read file data. Same name or size alone is weak evidence of duplicate content. All never deletes duplicates automatically.

## Fuzzy and content searches

**⌘2 · Fuzzy** accepts imperfect spelling and non-adjacent letters. Try `mian` for `main.rs`. FSearch-style expressions include `ext:rs,md`, `type:image`, `'exact`, `^prefix`, `suffix$`, `in:"/Volumes/Example Disk"`, `mtime:<7d`, `git:modified` and `limit:100`. Combined expressions beginning with `grep:`, `sym:` or `git:` use the FSearch grammar.

**⌘3 · Content** searches indexed text, with regular expression and whole-word options in Search. Many searches initially show one excerpt per file. Request more results from View if a plus sign appears beside the count. Indexing skips binary formats and some large files. See [coverage limits](Compatibility.md) for details.

## Use a result

| Task | Shortcut |
|---|---|
| Focus search, advanced search, clear | ⌘F, ⌥⌘F, ⌘K |
| Select a result, open, show in Finder | ↓, ⌘O, ⌘R |
| Quick Look, information | Space or ⌘Y, ⌘I |
| Copy full path, copy name | ⌥⌘C, ⇧⌘C |
| Rename, move to Trash | ⇧⌘R, ⌘⌫ |
| Bookmark search, new window | ⌘D, ⌘N |
| Export results, export selection, open list, cancel list operation | ⌘E, ⇧⌘E, ⇧⌘O, ⌘. |
| Index settings, save index | ⌘, and ⇧⌘S |
| Keep on top, increase, decrease, reset text size | ⌥⌘T, ⌘=, ⌘−, ⌥⌘0 |
| Syntax and shortcuts | ⌘/ |

Right-click for copy, move and rename actions. Batch rename supports regular expressions, capture groups and a `{n}` counter. Review the preview before confirming. Operate on parent folders and their children separately so that moving the parent leaves no stale child paths.

View controls columns, ordering, folder priority, row density, the menu bar item and the global **⌃⌥Space** shortcut. The last two are off initially. With a persistent menu item the window can hide while the app stays open. Use **⌘Q** to quit. Bookmarks store the active query and related options. History can be paused or cleared.

## Offline file lists

Import EFU, CSV, TXT, JSON or JSONL. Filter the imported rows and export the current order or selection. Disk actions on offline rows are disabled. Import and export run in the background. A plus sign beside the count means more matches are available. Retrieve them before exporting if you want a larger set.

TXT stores one path per line. Prefer JSON for filenames containing line breaks. EFU carries names, sizes, modification and creation times and attributes. CSV also carries access times. JSON and JSONL preserve incomplete-size flags. Offline totals depend on the listed paths and available identity information. An exported path list alone cannot reliably distinguish hard links.

## Data and privacy

Under `/Applications`, on a read-only disk image or in App Translocation, All uses `~/Library/Application Support/All`. A writable portable copy can keep its data in `.all` beside the app. Store the application on the Mac if you want to keep using it after ejecting a drive. An index, history, bookmarks, settings and exports can contain private paths. Avoid committing or sharing them.

Changed scopes use separate index caches. To start over, quit All and any command-line services, then move the active data directory somewhere safe. A new directory starts with default settings and empty history. Moving only the app leaves the previous index behind.

## Command line

Run the examples from the directory containing `All.app`. The first query uses the small [example list](Example.json) in this repository.

```sh
All.app/Contents/MacOS/All --help
All.app/Contents/MacOS/All --data "$PWD/work/example" --list "$PWD/docs/Example.json" --query atlas --json
All.app/Contents/MacOS/All --status
All.app/Contents/MacOS/All --query 'folder: size:>1gb' --sort size --desc --limit 50 --json --metadata
All.app/Contents/MacOS/All --root "$PWD/src" --query 'ext:rs !test' --export "$PWD/files.efu"
All.app/Contents/MacOS/All --list "$PWD/files.efu" --query 'size:>4kb'
All.app/Contents/MacOS/All --mode fuzzy --query 'mian.rs'
All.app/Contents/MacOS/All --mode content --wait-content --query 'fn main'
All.app/Contents/Helpers/all-cli --help
```

Repeat `--root` for several index roots. `--within` narrows the current query, `--auto` selects automatic scope and `--data` chooses a separate writable data directory. JSON uses indexed fields by default. Include `--metadata` to fetch more attributes, such as creation or access times, which can otherwise be zero. Live exports other than TXT attempt to fill these fields.

`--stdio` accepts one JSON object per line. Try the following after choosing a scope.

```jsonl
{"op":"status"}
{"op":"all","q":"folder:","limit":50}
{"op":"search","q":"main"}
```

`--mcp` opens an MCP session over standard input and output. The bundled `all-cli` exposes FSearch-style arguments, local daemon, MCP and benchmark commands. It shares bundled settings by default and accepts `ALL_DATA_DIR`.

The desktop app starts no listener and installs no login item. Explicit `--http PORT` or `--etp PORT` options start a query-only service on loopback. Provide a random secret of at least 16 bytes via `ALL_ACCESS_TOKEN`. Keep credentials out of URLs, history and logs. HTTP uses a Bearer authorization header with a request such as `GET /search?search=atlas&count=50`. ETP uses the username `all` and the same secret. Neither service transfers files.
