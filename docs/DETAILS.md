# Ghost Commander - detailed notes

A fast, modern, dual-pane file manager written in Rust. It follows the Norton / Total / Midnight Commander tradition and aims to keep every feature of those three while improving on them.


**Repo:** https://github.com/elmatkos/Ghost_Commander

## Goals

- Speed first: instant directory listing, no UI stalls, all I/O off the UI thread.
- Native archive support (7z, zip, tar, rar read) treated as folders, no external 7-Zip needed.
- ISO disc images open as folders too (Enter), and F5 copies files and folders out of them. UDF (Windows install media) and ISO 9660 with Rock Ridge or Joliet names are read directly, without mounting, so it works in WinPE. Read only; symbolic links are skipped.
- Built-in image viewer: opens the full image at native size if it fits the monitor, otherwise scales proportionally to 75% of the monitor *height* (wide-monitor friendly).
- Modern look (dark/light themes, crisp fonts, icons) without losing keyboard-first workflow.

## Stack

| Area | Choice |
|---|---|
| Language | Rust (stable) |
| UI | `egui`/`eframe` (OpenGL), `egui-phosphor` icons |
| Archives | `sevenz-rust2`, `zip`, `tar`, `flate2`, `lzma-rust2`, `unrar` (read only) |
| Images | `image` (png, jpeg, gif, bmp, webp, ico) |
| Hashes | `crc32fast`, `md-5`, `sha1`, `sha2` |
| FTP / FTPS | `suppaftp` + `rustls` (certificates checked against the Windows store), passwords saved with Windows DPAPI |
| Windows | `windows` / `windows-sys` (shell menu, `CopyFileExW`, SMBIOS, drives) |

## Structure

```
Ghost_Commander/
  Cargo.toml            (workspace)
  crates/
    gc-core/            file ops, background jobs, hashing, file types, Windows fs
    gc-archive/         archive providers (7z, zip, tar, rar and iso read) browsed as folders
    gc-sysinfo/         system information (SMBIOS, CPU, TPM, drives, ...)
    gc-ftp/             FTP / FTPS client, ftp:// link parsing, saved sessions
    gc-dism/            DISM image mounting: mounted-image query, WIM image list, background dism.exe jobs
    gc-app/             egui app: panels, viewers, themes, dialogs (binary ghost-commander)
```

## Roadmap

Done: dual panes, file operations with job queue, archives as folders (extract/pack), text and image viewers, checksums and verify, themes, System Info, fast copy, WinPE support, FTP / FTPS client, tabs, DISM manager.

Planned: file compare, sync dirs, multi-rename, bookmarks, plugins/commands config, SFTP.

## How to run

`cargo run --release` (binary `ghost-commander`). Tests: `cargo test`.

## Current state

Dual panes, keyboard navigation (arrows, PgUp/PgDn, Home/End, Tab, Enter, Backspace, Space/Insert to mark), F5 copy, F6 move, F7 new folder, F8 delete to the recycle bin (Shift+F8 permanent), Ctrl+1/Ctrl+2 drive picker, date column. All file operations are cancellable background jobs with progress. Name conflicts open a dialog (overwrite / skip / rename / cancel, optionally for all remaining).

Branding lives in `assets/` (`icon.ico` is embedded into the exe by `crates/gc-app/build.rs`, `logo_512.png` is shown in the About window, Help > About).

## TODO (backlog)
- Search: regular expressions, search results as a panel listing (feed to panel), saving the search settings.
- PDF viewer: text search and copying text (the Windows renderer gives pictures only; would need a text layer from a PDF library), continuous scrolling through all pages, thumbnails, rotate.
- Compare: highlight changes inside a line, edit / merge from the diff view, directory synchronisation (copy the differences), compare archives.
- **Multi-rename** (Ctrl+M): mask, counter, regex, preview before it runs. A history of visited folders.
- More panel columns (attributes), brief / full view, image thumbnails. Folder sizes inside archives and on FTP servers.
- Viewer: "Copy selection" button and Shift+click row selection if selecting with the mouse proves unreliable.
- Editor: find in files, bracket matching, block comments for XML / HTML.
- Still to test by hand: DISM window with UAC without admin rights, Ctrl+L and tab locks, closing tabs, minimizing the viewer / editor together with GC, copying code from the side viewer into the editor.
- FTP: implicit FTPS (port 990), SFTP, upload back after F4 on a server file, server-to-server copy, transfers in parallel with browsing (a transfer currently holds the connection).
- Copy: raise the parallel file cap from 4 to 8 (see the 2026-11-15 measurements in the copy section), re-test the one-file-at-a-time rule for spinning disks on cold data (after a reboot), check how parallel copying looks in the GUI.

**Performance: caching and acceleration everywhere possible**
- Directory listings: read big folders (tens of thousands of entries, network shares) on a worker thread and keep a cache of listings; measured on this PC: 5 000 entries 14 ms, 36 000 entries 160 ms (warm) / 700 ms (cold). Incremental refresh instead of a full re-read.
- Cache icons, thumbnails and decoded images (LRU, optional on-disk thumbnail cache).
- Use modern CPU features wherever it pays off, with runtime detection and scalar fallback: AVX2/AVX-512 for search and compare, SHA-NI and PCLMULQDQ/CRC32 instructions for hashing, AES-NI, SIMD image resize/decode, BMI2. Applies to core and to every later feature (archives, hashing, compare, search).
- Parallelism: rayon for hashing, search, directory sizing; large-file copy with unbuffered/overlapped I/O; NTFS MFT/USN fast search.
- Measure first: benchmark suite (`criterion`) before and after each optimization.

**Release**
- Releases are signed (Certum certificate, signtool + RFC 3161 timestamp) and published as `ghost-commander-vX-windows-x64.zip` and `-winpe-x64.zip`. Still open: an installer and a CI signing step.

## Compare, bookmarks, folder sizes

- **Ctrl+K** (Tools > Compare folders) compares the folders of both panels, optionally with all sub-folders: only left, only right, different, same (filter checkboxes with counts). Files differ when size or time (2 s or more) differ; "Compare content" also reads same-size files byte by byte. Enter / double click on a different pair opens the file compare, "Mark differences in panels" marks the differing items of both panels.
- **Ctrl+Shift+K** (Tools > Compare files) shows two text files side by side with the differences coloured (changed / only left / only right, line numbers). N / P (or the buttons) jump to the next / previous difference, "Ignore white space" and "Ignore case" are checkboxes. Uses the cursor files of both panels, or two marked files of the active panel. Binary files are compared byte by byte; files over 16 MB are not compared.
- **Ctrl+B** (Tools > Bookmarks) lists bookmarked folders: Enter / double click shows one in the active panel, Ins adds the current folder, Del removes, the arrows reorder. Saved in `settings.toml`.
- **Folder sizes**: Space on a folder marks it and works out its size (counted in parallel, shown instead of `<DIR>`); **Alt+Shift+Enter** does it for the marked folders or, with nothing marked, for all folders of the panel. Sorting by size then uses them.
- **Extension column**: Config > Options > "Show the extension in its own column" splits the name and the extension; click the Ext heading (or Ctrl+F4) to sort by it.

## Copy jobs, editor and caching (v0.37.0)

- Running copy / move jobs have **Pause / Resume** and a **speed limit** (No limit, 1 ... 250 MB/s) next to Cancel; the limit applies to the whole job and can be changed while it runs.
- The "File exists" dialog shows the size and time of the existing file and has **Overwrite if newer (N)**: the file is replaced only when the source is newer, otherwise it is skipped (with "Apply to all" this is decided per file). For files inside archives and on FTP servers the age cannot be compared, so it overwrites.
- Editor: **Regex** checkbox in Find / Replace (Rust regex syntax, `$1` groups in the replacement, `^` / `$` match at every line), **Ctrl+/** comments or uncomments the selected lines (`//`, `#`, `;`, `::`, `'` by language), **Enter** keeps the indentation (one level deeper after `{ ( [` or `:`).
- Panels follow the folder through the Windows change notification instead of polling its time, so a file that grows or is overwritten is noticed too (at most every 300 ms). Archives opened lately (8 of them) are kept in memory: opening one again is instant unless it changed on disk.

## Progress window, streaming copy / delete, logging (v0.38.0)

- F5 / F6 / F8 open a **progress window**: percentage bar, a graph of the recent speed, bytes (files for a delete) done, speed and time left, "Files: x of y" and the files being worked on right now (one per worker thread; copies show the percentage of each file). **Hide** closes it; the bottom bar then keeps the percentage, Pause / limit / Cancel and a **Show progress** button.
- Copy and permanent delete **start at once** while one thread still walks the folders: until the walk ends the window and the bottom bar read "Calculating..." instead of a percentage. A delete runs on several threads (one on a spinning disk), counts progress in files, removes read-only files and folder links, and deletes the folders last.
- Panels re-read a changing folder (a copy into it) on a worker thread, at most every 300 ms (less often for big folders), so the window stays usable.
- Config > Options: "Show x of y free of the current drive under the buttons" (a line under the drive buttons) and **Diagnostics**: write `gc.log` (off by default). Command line: `--log` (or `/log`) switches it on, `--no-log` forces it off.

## Drag out and the path line (v0.39.0)
Drag a file or folder from a panel with the left button to another program or to Explorer; dragging a marked row takes all marked items. It is the normal Windows drag and drop (`SHDoDragDrop` with the shell's data object), so the target and the keys held decide between copy, move and shortcut (Ctrl copies, Shift moves; dropping on a folder of the same drive moves by default, as in Explorer). Disk items only, not items inside archives or on FTP servers. A program running as administrator cannot receive drops from a non-elevated one and the other way round (a Windows rule).

Click the path line above a panel: it becomes a text box with the whole path selected. Ctrl+C copies it; type another path and press Enter to go there (a file path shows the file in its folder, a relative path starts from the current folder); Esc, Tab or a click elsewhere leave things as they were.

## Themes and file icons

Config > Themes opens the theme editor (live preview). Built-in themes: Dark, Light, Ghost, Norton Classic. Custom themes are TOML files in `%APPDATA%\Ghost Commander\themes\`; the editor saves them there, and the selected theme is remembered in `settings.toml`.

A theme sets the semantic colors (background, text, cursor, folders, marked, errors), a color and an icon per file type (`folder`, `archive`, `image`, `audio`, `video`, `document`, `code`, `text`, `executable`, `config`, `other`), and optional `extensions` overrides (e.g. `mkv = "video"`). An icon is a built-in name (Phosphor icon font: `folder`, `archive`, `star`, ...) or any single character. Minimal custom theme:

```toml
name = "Mine"
dark = true
background = "#101820"
text = "#e0e0e0"
accent = "#2a5db0"
dir = "#7fd1ff"
marked = "#ffd166"
error = "#ff6b6b"

[types.archive]
color = "#ff9f43"
icon = "package"

[extensions]
mkv = "video"
```

## Archives

Enter on any other file opens it with its Windows default program (pictures in the photo app, `.exe` runs, ...); Enter on a `.zip`, `.7z`, `.rar` (read only), `.tar`, `.tar.gz` (`.tgz`) or `.tar.xz` (`.txz`) opens it as a folder (browse, `..` leaves it); F5 extracts the marked items (or the one under the cursor) into the other panel's folder, with the same progress, cancel and conflict dialog as file copies. Names that could escape the destination (`..`, drive letters) are never listed or extracted. Archives inside archives open too: the inner file is extracted to a scratch folder in the background (header shows a spinner) and removed on exit. Archives open off the UI thread, and zip extraction runs on all cores. Alt+F5 packs the marked items (or the one under the cursor), with an editable target folder and name, into a new `.7z`, `.zip`, `.tar.gz` or `.tar.xz` (xz compresses on all cores) in the other panel's folder (never overwrites; adding to an existing archive is not supported yet). Password-protected zip (ZipCrypto and AES), 7z and RAR archives ask for the password when a file is copied, viewed or opened, or already on opening when the list of files is encrypted too; the password is checked first, kept in memory only and never saved. Packing does not encrypt. Browsing archives stays read-only. RAR archives are read through the UnRAR library (extraction only; no RAR creation exists, by licence). Tarballs are streams, so listing a big `.tar.gz` or `.tar.xz` reads it completely once. A downloaded archive passes its Mark-of-the-Web on to the extracted files, so Windows SmartScreen warns about programs from it as it does after Explorer extraction. The bundled UnRAR is newer than the one in the `unrar` crate (see `vendor/unrar_sys/README.md`).

## Context menu and Delete

Right click on files or folders on disk shows the real Windows Explorer menu (Open with, Send to, 7-Zip, Properties, ...); a right click on an unmarked row acts on that row only, on a marked row on all marked. Inside archives a small built-in menu offers Open and Extract. `Del` / `Shift+Del` work like F8 / Shift+F8. Whenever a viewer, the editor, the event log or the PDF viewer is open (each is a window of its own over GC), Ghost Commander shows a message in the middle of its window and waits; "Show that window" brings the viewer back. **Search** (Alt+F7 or Tools > Search): a window with the folder, file name patterns (`*` and `?`, several separated by `;`; a word without wildcards matches names containing it), optional text to look for in the files (UTF-8, UTF-16 with BOM and Windows-1250 files; binary files and files over 64 MB are skipped), Match case, Subfolders and Inside archives (names and text of the files inside zip, 7z, tar and rar archives, entries up to 16 MB). It runs on a worker thread, hits appear while it works (first matching line shown with its number); Enter / double click shows the file in the active panel, F3 views it, F4 edits it, Stop ends the search. F3 on a `.pdf` file opens the **PDF viewer** (`pdf_viewer.rs`): pages are rendered by the PDF renderer that is part of Windows 10 / 11 (`Windows.Data.Pdf`, no extra files; not available in WinPE, where it says so) on a worker thread and shown fitted to the window width; +/- zoom, 0 fit width, Up / Down and PgUp / PgDn scroll and turn pages at the page ends (Config > Options > PDF viewer: with the option on, the arrow keys also continue on the next / previous page; with it off they stop at the page edges), Left / Right / Home / End and the Page box jump between pages. F3 on a `.evtx` file opens the **event log viewer** (`evtx_viewer.rs`): the file is parsed by the pure-Rust `evtx` crate on a worker thread (any PC, also WinPE, also logs of another machine, e.g. `Windows\System32\winevt\Logs` of a mounted WIM), up to 400,000 events; a table with level colours, time, source and event ID, sortable by a click on a column title, filters for level, event ID list, source and text, Up / Down / PgUp / PgDn / Home / End select (the list scrolls with the selection), and the selected event below as syntax-coloured XML with the formatted message (via the Windows event log API) when this PC knows the provider; Copy XML and Export shown to CSV (`<file>.filtered.csv` next to the log). F3 opens a read-only text viewer (first 8 MB; `.docx`, `.odt`, `.rtf` documents and Outlook `.msg` mails (subject, addresses, date, attachment names, body) open as plain text: paragraphs, headings as `#` lines, list items, tables as rows with ` | `, no layout or pictures; it opens as a window of its own exactly over the GC window - resize, maximize or minimize it independently, GC underneath is not touched, but minimizing it minimizes GC too and restoring either restores both; scrolls with the mouse wheel and with Up/Down, PgUp/PgDn or Space, Home/End, Left/Right; long lines can be wrapped (Wrap checkbox, remembered; the editor has it too, with line numbers kept per logical line); a file that changes on disk is reloaded about once a second and the view stays at the end when it was there (Auto-reload checkbox, remembered; handy for logs); F7 / Ctrl+F finds (F3 next, Shift+F3 previous, match case), Ctrl+G goes to a line; text that is not UTF-8 is shown as Windows-1250 and UTF-16 with BOM is understood; a file with NUL bytes opens as a hex dump (H toggles hex / text for any file, Ctrl+G takes a hex offset there); source files are syntax-coloured: C, C++ (`.c .h .cpp .cc .cxx .hpp ...`), C# (`.cs`), PowerShell (`.ps1 .psm1 .psd1`), Rust, Python, UEFI Shell scripts (`.nsh`), VBScript (`.vbs`), HTA / WSF as HTML, log files (`.log`: timestamps, ERROR / WARN / INFO / DEBUG words, paths, GUIDs, hex numbers), JSON, XML / HTML (`.xml .xaml .html .csproj .config ...`), INI-like (`.ini .cfg .conf .inf .toml .reg`), Markdown and batch (`.bat .cmd`), by a small built-in highlighter in `syntax.rs` that colours only the rows on screen, with block comments, here-strings and verbatim strings carried across lines, light and dark colour sets; also for files inside archives, which are extracted to a scratch folder first, as for F4 and Enter), or the image viewer for png, jpg, gif, bmp, webp and ico (own window: native size if it fits the monitor, otherwise scaled to 75% of the monitor height; Left/Right browse the folder's images, `+` / `-` zoom, `0` resets, drag pans; Esc, Q or F3 closes it), F4 opens the built-in editor (`editor.rs`, a window of its own like the viewer): the same syntax colours, line numbers, Tab inserts spaces, Ctrl+S saves, own undo / redo (Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z, buttons; typing in a burst is one step; replace and Tab are covered), Ctrl+G go to line, Ctrl+F3 (or the button) opens the system file dialog and shows the chosen file in a viewer on the right half of the editor window (resizable splitter, syntax colours, hex for binary files, find / go to in its own toolbar, arrow keys / PgUp / PgDn scroll it while the editor text is not focused; select text with the mouse and Ctrl+C to copy code into the editor; Other file... and Close view buttons), an encoding and a line-end choice in the toolbar (UTF-8, UTF-8 BOM, UTF-16 LE/BE, Windows-1250; changing one makes the next save convert the file), PgUp/PgDn move by a page, every file opens at line 1, Ctrl+F opens find / replace (F3 = next, match case option, replace all), Esc closes (asks when the file has unsaved changes); it keeps the file's encoding and line endings (LF / CRLF); bytes that are not valid UTF-8 open as Windows-1250. Files over 2 MB and binary files open in Notepad instead.

## Menu, drive buttons and status line

The menu bar has Config (Options..., Themes...) and Help (About). Config > Options switches the drive buttons on or off (and the free-space bar under each drive); settings live in `%APPDATA%\Ghost Commander\settings.toml`. With drive buttons on, every panel gets a row of pills (type icon, letter, used-space bar, details on hover) plus `\` (root of the drive) and `..` (parent folder). The drive list is refreshed by a background thread, so a disconnected network drive cannot freeze the window. Under each list a status line shows `marked / all in files, dirs` as in Total Commander (folder sizes are not calculated).

## System Info

Info > System Info (F9) shows a scrollable summary in the style of EFI Commander's F9 view (crate `gc-sysinfo`): system and board (SMBIOS), BIOS and EC version, boot mode, Secure Boot, TPM, BIOS passwords, CPU with speed, cores, threads and the SIMD/crypto features it offers (SSE4.2, AVX2, AVX-512, SHA, AES, ...), memory with every installed module, GPUs and displays, battery, drives and the Windows build. Rows a machine does not expose are left out. The data is gathered on a worker thread; Copy puts it all on the clipboard as text. `cargo run -p gc-sysinfo --example dump` prints the same without the GUI.

## Tabs

Each side has a tab strip under the drive buttons, every tab in a thin frame: click a tab to switch, `+` opens a new tab in the same folder, the red square x on the active tab (or a middle click on any tab) closes it. Keyboard: Ctrl+T new tab, Ctrl+W close, Ctrl+Tab / Ctrl+Shift+Tab next / previous tab of the active side. Both sides reopen their tabs (and the shown one) at the next start (`left_tabs`, `right_tabs`, `left_tab`, `right_tab` in `settings.toml`). The last tab of a side cannot be closed. **Locked tabs**: Ctrl+L or right click a tab > Lock. A locked tab has an orange frame and a lock icon and keeps its folder: when you go anywhere else in it (Enter, Backspace, drive buttons, `cd`, opening an archive or a server), that place opens in a new tab next to it and the locked tab shows its folder again. Locks are remembered (a `*` before the folder in `left_tabs` / `right_tabs`).

## DISM manager

Tools > DISM manager (Ctrl+D) is a GUI for mounting Windows images (crate `gc-dism`, it drives `dism.exe`):

- **Mount**: pick a `.wim` / `.esd` / `.swm` (or press *Use file under cursor*), choose the image from the list (read from the file itself, no admin rights needed) and a mount folder. The folder is created when it does not exist; it must be empty. Optional read-only mount. The suggested folder is `mount` next to the image.
- **Always knows what is mounted**: the state is read from Windows (`Get-WindowsImage -Mounted`) at start, whenever the window opens, after every job and every five minutes, so images mounted by other tools or before a restart show up too. Ghost Commander additionally remembers when it mounted an image (`dism_mounts.toml` in `%APPDATA%\Ghost Commander\`).
- **Badge in the menu bar**: after *Help* a highlighted *n WIM mounted* button appears while something is mounted (red when a mount needs a remount), and *DISM working 42%* while a job runs. Hover lists the mounts, a click opens the manager.
- **Update / commit**: files added to the mounted folder are saved with *Commit (keep mounted)*, or *Commit and unmount*; *Discard and unmount* (asks first) drops all changes. Panels and tabs showing the folder move out of it first. *Remount* revives a mount interrupted by a reboot, *Clean up orphaned mounts* runs `/Cleanup-Wim`. *Show in panel* opens the mount in the active panel.
- **Administrator**: DISM needs it. When Ghost Commander is not elevated, each job asks for approval (UAC) and its output is followed live (progress bar and log); mounted Windows images are also often unreadable without elevation. `cargo run -p gc-dism --example probe -- <wim> <new mount folder>` runs mount, commit and unmount against the real DISM. `dism.exe` and the other Windows programs are always started from System32, and nothing that runs elevated is read from a file. Without administrator rights, a path containing `%` is refused.

## Sorting and quick filter

Click a column heading (Name, Size, Date) to sort, click again to reverse; Ctrl+F3 sorts by name, Ctrl+F4 by extension, Ctrl+F5 by date, Ctrl+F6 by size. Folders always stay on top. Ctrl+F opens the quick filter under the list: typing narrows the panel to names containing the text (case-insensitive), Enter keeps the filtered list and gives the keyboard back, Esc clears it; entering another folder clears it too.

Ctrl+H (or Tools > Checksums) calculates CRC-32, MD5, SHA-1 and SHA-256 of the marked files, or of the file under the cursor, in one read pass; several files are hashed in parallel. Paste a checksum into "Compare with" and the matching value lights up. Folders are skipped and files inside archives are not supported yet. "Save .crc" writes `name.ext.crc` next to each file, one SFV-style line `name.ext 1A2B3C4D`.

Enter on a `.crc`, `.sfv`, `.md5`, `.sha1` or `.sha256` file verifies it: every file it lists (looked up next to the checksum file) is hashed in parallel and shown as OK, FAILED (with expected and actual value) or MISSING. SFV, `md5sum`/`sha256sum` and bare-hash files are understood; the algorithm follows the hash length. Listed names must stay inside that folder: absolute paths, network paths and `..` are not checked.

Panels refresh themselves when files appear, disappear or are renamed in the shown folder (checked once a second); Ctrl+R refreshes at once. Shift+F4 asks for a name, creates an empty file there and opens it in the editor.

The bottom line shows only the shortcuts for the modifier keys you hold: plain keys normally, the Shift ones while Shift is held, likewise Ctrl and Alt. Only as many as fit the window width are shown.

F1 opens a Help window listing every function key and shortcut, grouped by modifier (function keys, Shift, Alt, Ctrl, FTP, moving around, mouse). Alt+F1 / Alt+F2 (and Ctrl+1 / Ctrl+2) pick a drive for the left / right panel. About now lives only in the Help menu. F9 opens System Info (scroll it with Up / Down / PgUp / PgDn / Home / End); the theme editor is in Config > Themes.

Copy and move (across drives) hand each file to Windows (`CopyFileExW`): the copy runs in the kernel, a network share can copy server to server, ReFS clones instead of copying, and timestamps, attributes and alternate streams are kept. Files of 256 MiB and more bypass the system cache so the RAM is not flushed. Up to four files are copied at once; if the source or target is a spinning disk (detected by the seek-penalty flag) one at a time, so the disk head does not thrash. On a test machine (SSD to SSD) 8000 small files went from 30 s to 4.4 s and a 3 GB file from 1.07 s to 0.9 s. `cargo run --release -p gc-core --example bench_copy -- <source> <destination folder>` times a copy; set `GC_COPY_THREADS=1` to force one file at a time. Moves on one drive are still instant renames.

Measured 2026-11-15 on a workstation with C: (4 TB NVMe PCIe 4 x4), D: (RAID 0 of four NVMe PCIe 4 x4), E: (the same with smaller drives) and F:, G: (SATA HDDs), with `bench_copy`. One 4 GiB file: between C:, D: and E: 2.3 to 6.7 GB/s (D: best, writing to C: slowest at 2.4 to 3.0 GB/s); every pair that touches F: or G: runs at the disk's own 222 to 251 MB/s. 3000 small files (44 MiB, data still in the system cache), forcing 1, 2, 4, 8, 16 files at once (`GC_COPY_THREADS`) from C: to D:: 3.98 s, 2.41 s, 1.61 s, 1.20 s, 1.05 s. On the HDD pairs 4 files at once were 2.6 times faster than one (F: to C: 1.71 s against 4.47 s), but from cache, so the head movement a spinning disk dislikes was not exercised; that is why the one-at-a-time rule stays until it is tested on cold data.

## Copy, Move, Rename and the command line

F5 / F6 between folders on disk open a dialog with the target in an editable field. For one item the text is the exact target: change the folder, the file name, or both (a new name, a folder that does not exist yet, and F6 into the same folder with a new name is a rename). If the text names another existing folder (or ends with `\`), the item goes into it under its own name; for several items the text is the folder they go into (created when missing). The dialog shows the result before you press OK and refuses an impossible target (same file, folder into itself). The server dialogs (F5 / F6 with an FTP panel) have editable local / remote folders too.

F2 or Shift+F6 renames the item under the cursor: one field with the whole name, extension included, selected so typing replaces it. A right click on a file or folder opens the Explorer menu with our own **Rename (F2)** on top (the shell's own Rename needs an Explorer window); on a server panel the same item is in its small menu and renames over FTP.

Under the panels there is a command line: `folder>` and a text field. Typing any letter starts it (a lone Space still marks files), Enter runs the command in a new console window (`cmd /K`, so the output stays readable) in the folder the active panel shows, Up / Down browse the history, Esc clears it, Tab gives the keyboard back to the panel. `cd <folder>` changes the panel's folder instead. It needs a folder on disk (not an archive or a server).

## FTP / FTPS

Net > FTP connect (Ctrl+N) opens the connection window. Paste a link such as `ftp://mato:secret@lenovo-ts.com/pub` (or `ftps://` for explicit TLS) and press Enter: the active panel becomes that server. A login with special characters is written percent-encoded (`@` as `%40`, `:` as `%3A`, `/` as `%2F`). A link without a login (`ftp://lenovo-ts.com`) uses the saved session of that host when there is one, else logs in anonymously. `ghost-commander ftp://user:pass@host/dir` connects the left panel at start. Downloaded files are marked as coming from the internet (Mark-of-the-Web). Server file names that could leave the target folder are ignored and noted in the connection log. A password in a command line link is not written to `gc.log`.

"Save as session" (or New in the list) keeps a server under a name: host, port, user, password, start folder, FTPS and "accept self-signed certificate". Sessions live in `%APPDATA%\Ghost Commander\ftp_sessions.toml`; passwords are encrypted with Windows DPAPI, so the file works only for your Windows account on that PC (where DPAPI is missing, e.g. WinPE, passwords are not saved).

A server panel behaves like a folder: Enter / Backspace browse (the root of the server has no `..` and Backspace stays there; the panel header has a **Disconnect** button, also in the Net menu, and the drive buttons / Alt+F1 / Alt+F2 leave the server too), F5 downloads into the other panel's folder, and F5 in a local panel uploads into a server shown in the other panel (F6 moves, deleting the source only after everything arrived; folders are copied recursively, name conflicts open the usual overwrite / skip / rename dialog). F7 makes a folder and F8 deletes on the server (the cursor lands on a new folder). F3 / Enter on a file downloads it to a scratch folder and views / opens it; F4 opens a local copy (it is not uploaded back). Listing and transfers run on worker threads, a dropped connection is reopened on next use, and Cancel aborts a transfer. Drive buttons and Alt+F1 / Alt+F2 leave the server.

The **Log** button in the header of a server panel (and Net > FTP connection log) shows every step of every connection: name lookup, TCP, server banner, TLS handshake, login, each folder read, transfers and all errors with the full server answer. It opens by itself when a connect fails, keeps filling while you browse, and has Copy and Clear. Passwords are never written to it. FTPS uses one TLS session for the control and the data connections (many servers, e.g. FileZilla Server and vsftpd with `require_ssl_reuse`, insist on that); for a self-signed server certificate tick "Accept self-signed / mismatching certificate" in the session.

Live round trip test against a server: `GC_FTP_TEST_URL=ftp://user:pass@127.0.0.1:2121/ cargo test -p gc-ftp --test live`.

## Remembered folders

Both panels reopen the folders they showed when the app was closed (`left_dir`, `right_dir` in `settings.toml`; a folder that no longer exists falls back to the current folder). While a panel shows an archive or a server, the folder it was opened from is remembered.

**Vanished drives (Config > Options > When a drive disappears):** by default a panel keeps showing the path of a removed drive (USB stick, share) and loads it again when it returns; the other choice (`switch_on_missing_drive = true`) jumps to the nearest existing parent folder or another drive (C: first).

The window position, size and maximized state are remembered too (`win_pos`, `win_size`, `win_maximized` in `settings.toml`).

## Running under WinPE (v0.19.6+)

The same exe runs in WinPE; only the package differs (`ghost-commander-vX-winpe-x64.zip`):

- `ghost-commander.exe` is built with a static C runtime (`.cargo/config.toml`), so no VC++ redistributable is needed. `dxgi.dll` and `tbs.dll` (GPU and TPM rows of System Info) are delay-loaded and skipped when WinPE lacks them.
- WinPE has no GPU driver and no OpenGL, so the zip carries Mesa's software OpenGL: `opengl32.dll` + `libgallium_wgl.dll` (Mesa 26.2.5 MSVC release from `pal1000/mesa-dist-win`, not stored in the repo). They are used only in WinPE (registry key `HKLM\SYSTEM\CurrentControlSet\Control\MiniNT`) and only when their SHA-256 matches the values in `crates/gc-app/src/opengl.rs` (otherwise a message and exit), with `GALLIUM_DRIVER=llvmpipe` and `LP_NUM_THREADS=4` (unless already set; one thread per core hung an 8-core AMD laptop). On a normal Windows `opengl32.dll` always comes from System32, as do the DLLs loaded at start, so a DLL placed beside the exe is ignored; the WinPE package therefore does not give software OpenGL there.
- The theme is pinned to egui's dark/light mode, otherwise WinPE's system theme overrode the chosen one on the first frame.
- `gc.log` next to the exe (off by default: start with `--log` or tick Config > Options > Diagnostics) records startup steps, the OpenGL renderer, panics, crashes and UI stalls longer than 5 s.
- Tested on Lenovo L13 G3 AMD and L16 G2 Intel, WinPE 10.0.26100 booted from SCCM.

## License

Dual-licensed under either of [MIT](../LICENSE-MIT) or [Apache-2.0](../LICENSE-APACHE), at your option.

Third-party notes: RAR reading uses the `unrar` crate, which builds Rome's UnRAR source under its own license (it may not be used to re-create the RAR compression algorithm). The WinPE package (not stored in this repo) adds Mesa llvmpipe software OpenGL (MIT).
