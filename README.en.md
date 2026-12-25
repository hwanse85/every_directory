# Every Directory

[한국어](README.md) · **English**

A Windows and macOS desktop app that **finds work files scattered over many folders by name or content, shows them without opening them, and lets you organize and send them with undo**. It is built with React, Tauri 2 and Rust and runs without Node.js or a server. File names, contents and usage history never leave the PC.

The current version is 0.13.0, and this repository also contains features added after it. See the [version history](docs/version-history.md) for changes per version and the [office productivity plan](docs/office-productivity-plan.md) for the goals and verification of the work features (both in Korean). The user interface and the built-in help are in Korean.

## What it does

| Task | Features |
| --- | --- |
| **Find by name** | Parts of a name, Korean initial consonants (`ㅂㄱㅅ`), English acronyms (`mbr`), and document numbers without separators (`ABC123` → `ABC-123`). It also finds text typed with the wrong Korean/English keyboard layout, and supports wildcards, regular expressions and typo-tolerant search. |
| **Find by content** | Searches the text of Hangul (hwp, hwpx), Word, Excel and PowerPoint (including doc, xls, ppt), PDF and text files and shows the matching sentence. Files are read only after you turn it on, and the text stays on this PC. |
| **Narrow the scope** | Only the folder you are looking at, file types, and today / 7 days / 30 days / this year. Recent documents can be listed without a query. |
| **Check without opening** | `Space` previews Hangul, Office, PDF, image and media files and lists the contents of ZIP files. It says why a document is locked and who is editing it. |
| **Organize** | One to four explorer panes with tabs, folder tree, drag and drop, saved workspaces, batch rename (rules or a list from Excel), many folders at once, pasting a screenshot or copied text as a file, ZIP, image conversion, duplicate search, size analysis, folder comparison, open with another app, open a terminal here |
| **Undo mistakes** | `Ctrl/⌘+Z` reverts renames, moves, copies, deletions and new items, and they can be redone. When a name already exists, choose replace, keep both or skip. |
| **Collect and send** | Put files from several folders in a basket and copy them as one ZIP or gather them in one folder. Copy paths, including network addresses, export a file list that Excel opens, and use UU encoding where attachments are blocked. |
| **Handle versions** | List the versions of a document to find the newest, and duplicate it under the next version name (`_v2` → `_v3`, `Rev.A` → `Rev.B`, dates become today). |
| **Call from anywhere** | A [quick search window](docs/quick-search.md) opened with a global shortcut, and a clipboard history for text, images and files |
| **Company PCs** | The Windows Explorer context menu (document security and archive tools), network drives (SMB), WebDAV and cloud folders, settings transfer and department defaults, and a portable edition |

## Getting started

1. On the first run the app suggests the Documents, Desktop and Downloads folders. Connect them, or choose another folder with **검색할 폴더 연결** (Connect folder). Subfolders are indexed too.
2. Type part of a name or its initial consonants in the search box. Click a result to select it, double-click to open it with the default app, and press `Ctrl/⌘+Enter` to show it in an explorer pane.
3. Move and rename files in the explorer panes. Drives and folders that are not connected can also be opened through **이 PC** (This PC) in the sidebar or by typing a path; they are only left out of searches.
4. Press `F1` for the built-in help, which describes every feature and shortcut and can be searched.

| Shortcut | Action |
| --- | --- |
| `Ctrl/⌘+K` · `F3` | Go to the search box |
| `Ctrl/⌘+Shift+Space` | Open quick search from any program |
| `Space` | Preview |
| `Ctrl/⌘+Z` | Undo a file operation. Redo is `Ctrl+Y` on Windows and `⌘+Shift+Z` on macOS |
| `Ctrl/⌘+B` | Add to the basket |
| `Ctrl/⌘+Shift+D` | Duplicate as the next version |
| `F2` | Rename in the list |
| `F6` | Switch the active explorer pane |
| `F10` | Move to the search options or the pane's sort and view buttons. Press again for the top toolbar and the sidebar. On a Mac, hold `fn` if the F keys control brightness and sound |
| `Shift`+right-click | Windows Explorer context menu |
| `Ctrl/⌘+Shift+P` | Command palette |

Closing the window keeps the app in the tray (the menu bar on macOS). Choose **완전히 종료** (Quit completely) in the tray menu to stop it.

## Search

The default mode is **initial consonants + normal**. Words separated by spaces must all match (AND), and results are ordered by relevance.

| Input | Meaning |
| --- | --- |
| `ㅂㄱㅅ 2026` | Initial consonants and digits. Spaces and separators such as `_ - . [ ]` in names are skipped. |
| `report\|plan !draft` | Names with either word and without “draft”. Group with `< >`. |
| `"weekly report"` · `*.pdf` | Quoted phrase, wildcard |
| `ext:hwp,pdf` · `kind:문서` | Extension, kind of file. `file:`, `folder:` and `path:` are also available. |
| `size:>10mb` · `dm:>=2026-01-01` | Size, modified date. Also created `dc:`, accessed `da:`, attributes `attrib:`, macOS tags `tag:` |
| `content:budget` | Words in the text of documents. Turn on **본문** (Content) under the search box to search names and contents together. |

- A search is limited to 650 ms; partial results are marked as such. Measurements with 300,000 entries are in the [plan](docs/office-productivity-plan.md).
- Regular expressions use the Rust `regex` syntax, without look-around and backreferences.
- See the [comparison](docs/launcher-comparison-plan.md) with other launchers (Korean).

## File operations

- **Undo** remembers the last 50 operations made in this app while it is running. Undoing a copy or a new item keeps the created file in the trash. Work done in the Windows context menu, Explorer or Finder cannot be undone here.
- When a **name already exists**, the app asks before changing anything. If you replace a file, the old one is kept in the trash.
- **Deleted** items go to `.every-directory-trash` in the connected folder and can be restored from the app trash. Locations that are not connected use the operating system's trash.
- Connected folders and their parents cannot be moved or deleted, and a folder cannot be moved into itself.
- If an operation on several items stops midway, only the finished items are changed, and undo reverts that part too.
- Symbolic links, `.git`, `node_modules` and the app's own working and trash folders are not indexed.

| Item | Limit |
| --- | --- |
| Items per operation | 5,000 |
| Basket | 200 items |
| Preview | 256 KB of text, tables of 300 rows and 60 columns |
| Content search | 20 MB per file, the first 64 KB of text; 256 MB in total, most recently changed documents first |
| ZIP extraction | 10,000 entries and 500 MB; encrypted ZIP files are not supported |
| Image conversion | 50 files at a time, 50 MB and 40 megapixels each, output up to 8192 px |
| Size analysis, duplicates, comparison | 100,000 files, 4 GiB of content, 120 seconds |
| Clipboard history | 2,000 items and 200 MB, 1–60 days (10 by default) |

The text of documents protected by a password or a document security program cannot be read; the app tells you why. Scanned documents are not converted to text (no OCR). Documents that OneDrive or iCloud keeps only online are not downloaded and are found by name only.

## Settings and data

- The index and settings are kept in the operating system's application data folder (`com.everydirectory.desktop`). `EVERY_DIRECTORY_DATA` selects another location. The portable edition uses `portable-data` beside the executable.
- In addition to live change notifications, network drives are checked right after the app starts and every five minutes after that.
- **설정 옮기기** (Settings transfer) exports connected folders, settings, layout, saved searches and favorites to one file and imports them on another PC. Recent queries, the clipboard history and file contents are not included.
- Name an exported file `every-directory-defaults.json` and put it in one of these places to give new users the same settings on their first run:
  - the folder of the executable
  - `%PROGRAMDATA%\Every Directory\` on Windows, `/Library/Application Support/Every Directory/` on macOS
  - the path in the environment variable `EVERY_DIRECTORY_DEFAULTS` (only that file is read when it is set)
- On the first run, connected folders are imported from `~/.every-directory/index.json` of the old web version if it exists. That file is not changed.

## Building

You need Node.js 22.23.4, 24.22.1 or 26.12.1 (`.nvmrc` pins 24.22.1), stable Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Users of a packaged app do not need any of these.

```sh
npm ci
npm run desktop:dev
```

| Package | Command | Result |
| --- | --- | --- |
| Current operating system | `npm run desktop:build` | `src-tauri/target/release/bundle/` |
| macOS DMG and ZIP without Finder automation | `npm run desktop:build -- --bundles app`, then `npm run desktop:package:mac` | `bundle/macos/`, `bundle/dmg/` |
| Windows x64 installer | `npm run desktop:build:windows` | `-setup.exe` |

- Cross-compiling for Windows on macOS also needs `cargo-xwin`, LLVM/LLD, NSIS and the `x86_64-pc-windows-msvc` target.
- The Windows package is for 64-bit Windows 10 and 11. The installer does not contain the WebView2 runtime; install it first if it is missing.
- Local macOS builds use an ad-hoc signature. See [release signing](docs/release-signing.md) (Korean) for signing, notarization and updates.
- Builds that passed the privacy checks are available as artifacts of [Actions](https://github.com/hwanse85/every_directory/actions) runs.

## Verification

```sh
npm run build
npm test
npm run test:rust
npm run test:e2e
npm run licenses:check
npm run privacy:check -- --history
```

- `test:rust` uses real temporary files to check searching, file operations and undo, document reading, ZIP, image conversion and path boundaries. `npm test` covers UI calculations and the web-compatible code.
- `test:e2e` builds a verification app and operates the interface in the real WebView: 22 suites on macOS and 25 on Windows, with a separate data folder and sample files. Run a single suite with, for example, `node scripts/test-e2e.mjs undo`.
- The verification feature (`smoke-test`) is not part of release builds.
- `.github/workflows/` runs the tests and builds the packages on macOS and Windows.

Index performance is measured separately with 300,000 synthetic entries. Run `measure` with the folder created by `make`.

```sh
cd src-tauri
cargo run --release --example index_cost -- make /tmp/index-cost
cargo run --release --example index_cost -- measure /tmp/index-cost/data
```

## Legacy web version

`npm run dev:web` serves the same interface from the old Node server at `http://127.0.0.1:5173/`. Features that only the desktop app has are hidden. See the [legacy web record](docs/legacy-web.md) (Korean).

## Privacy in the public repository

Build scripts replace developer home, temporary, project and Rust toolchain paths with generic ones. CI checks the sources, commit emails and unpacked executables before uploading artifacts. Installers, local indexes, verification output and environment files do not belong in Git. See the [privacy policy and checks](docs/privacy.md).

If you cloned the repository before the privacy cleanup, make a fresh clone. Pushing an old branch can bring removed information back.

## License

Notices for the open-source components are in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) and in the app's settings. The repository has no license that grants rights to the application as a whole yet. See [licensing details](docs/licensing.md).
