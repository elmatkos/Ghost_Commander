# unrar_sys 0.5.8, with UnRAR 7.23

Copy of the crates.io crate `unrar_sys` 0.5.8, because its bundled UnRAR 7.0.9 is older than the
fix of CVE-2025-8088 (UnRAR 7.13) and no newer crate exists. `vendor/unrar` is the official source
`https://www.rarlab.com/rar/unrarsrc-7.2.7.tar.gz` (SHA-256
01D903A7DCF413CB2925696D7796E48E38D471F79BFE7EF3AD2AEBF6C12DBEFD) with the crate's own four-file
patch set re-applied; `build.rs` also compiles `largepage.cpp` and `motw.cpp`.
The UnRAR license is in `vendor/unrar/license.txt`.

Remove this folder once the crate ships a fixed UnRAR.
