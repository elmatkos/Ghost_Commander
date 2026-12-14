# Ghost Commander

A fast dual-pane file manager for Windows (x64), written in Rust, in the tradition of Norton / Total / Midnight Commander. It also runs under WinPE.

**Download:** [latest release](https://github.com/elmatkos/Ghost_Commander/releases/latest) (signed exe; use the `winpe` zip for WinPE).

## Features

- Two panels with tabs, locked tabs, bookmarks, quick filter, command line and the Explorer context menu.
- Copy / move / delete as background jobs with progress, pause, speed limit and conflict handling.
- Rename with the mouse: two clicks about 1 s apart on a name, or hold the button for 2 s (also F2 / Shift+F6).
- Archives as folders: 7z, zip, tar.gz, tar.xz, tar (RAR and ISO disc images read only); packing into 7z, zip, tar.gz, tar.xz; asks for the password of protected zip, 7z and RAR archives.
- Viewers for text (syntax colors), hex, images, PDF, event logs, DOCX / ODT / RTF / MSG; built-in editor.
- Search (also inside archives), folder and file compare, checksums and their verification, folder sizes.
- FTP / FTPS client with saved sessions.
- DISM manager for mounting Windows images, System Info, themes.
- Drag files to other programs; click the path line to copy or edit it.

## Main keys

**F1** lists all shortcuts.

| Key | Action |
|---|---|
| F3 / F4 | View / edit |
| F5 / F6 | Copy / move |
| F7 / F8 | New folder / delete (Shift+F8 permanently) |
| F2 | Rename |
| Alt+F5 / Alt+F7 | Pack / search |
| Alt+F1 / Alt+F2 | Drive of the left / right panel |
| Ctrl+T / Ctrl+W | New / close tab |
| Ctrl+B / Ctrl+K | Bookmarks / compare folders |
| Ctrl+N / Ctrl+D | FTP / DISM manager |
| F9 | System Info |

## Build

`cargo run --release` (binary `ghost-commander`). Tests: `cargo test`.

Settings are stored in `%APPDATA%\Ghost Commander\`.

More about behaviour, limits, internals and the backlog: [docs/DETAILS.md](docs/DETAILS.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

RAR reading uses the `unrar` crate, which builds Rome's UnRAR source under its own license (it may not be used to re-create the RAR compression algorithm). The WinPE package adds Mesa llvmpipe software OpenGL (MIT).
