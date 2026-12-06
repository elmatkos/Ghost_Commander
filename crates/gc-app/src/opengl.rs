//! Picks the OpenGL library. On a normal Windows it always comes from System32, so a DLL planted
//! next to the exe is never loaded. WinPE has no GPU driver and no OpenGL: there the Mesa
//! `opengl32.dll` of the WinPE package, beside the exe, is used.
//!
//! Even there the two Mesa DLLs are loaded only when their SHA-256 matches the ones this version
//! was released with.
//!
//! This works because `opengl32.dll` is delay-loaded (build.rs): whatever is loaded here by full
//! path is what every later use gets.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64};

use gc_core::hash::hash_reader;
use windows::core::{w, HSTRING};
use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_FLAGS, LOAD_WITH_ALTERED_SEARCH_PATH};
use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

use crate::log;

/// The DLLs of the WinPE package (Mesa 26.2.5) and their SHA-256. Update both when Mesa is updated.
const MESA: [(&str, &str); 2] = [
    ("opengl32.dll", "c8511461ba71a0288750467e3be2f5c1c2bbbceaaf0ab5d8c496b0ba7302daa8"),
    ("libgallium_wgl.dll", "700e1fb7b9487d9d1c53752b03aeb040d22f3731b46aa254d88830b6279474de"),
];

/// Opens the Mesa DLLs in `dir` and checks their hashes. The returned handles forbid writing,
/// renaming and deleting, so the files cannot be swapped before they are loaded.
fn verified(dir: &Path) -> Result<Vec<File>, String> {
    const FILE_SHARE_READ: u32 = 1;
    MESA.iter()
        .map(|(name, expected)| {
            let path = dir.join(name);
            let file = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let digests = hash_reader(&file, &AtomicU64::new(0), &AtomicBool::new(false)).map_err(|e| format!("{}: {e}", path.display()))?;
            match digests {
                Some(d) if d.sha256.eq_ignore_ascii_case(expected) => Ok(file),
                _ => Err(format!("{} is not the file this version was released with.", path.display())),
            }
        })
        .collect()
}

/// WinPE is recognised by its `MiniNT` registry key, which only an administrator could add elsewhere.
fn is_winpe() -> bool {
    let mut key = HKEY::default();
    // SAFETY: constant key name; `key` is closed again when it was opened.
    unsafe {
        let found = RegOpenKeyExW(HKEY_LOCAL_MACHINE, w!(r"SYSTEM\CurrentControlSet\Control\MiniNT"), 0, KEY_READ, &mut key).is_ok();
        if found {
            let _ = RegCloseKey(key);
        }
        found
    }
}

fn load(dll: &Path, flags: LOAD_LIBRARY_FLAGS) {
    // SAFETY: NUL-terminated full path; the handle is intentionally kept for the whole run.
    match unsafe { LoadLibraryExW(&HSTRING::from(dll.as_os_str()), None, flags) } {
        Ok(_) => log::log(&format!("OpenGL library: {}", dll.display())),
        Err(e) => log::log(&format!("cannot load {}: {e}", dll.display())),
    }
}

/// Call once at start, before anything touches OpenGL.
pub fn load_opengl() {
    let bundled = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("opengl32.dll"))).filter(|p| p.is_file());
    match bundled {
        Some(mesa) if is_winpe() => {
            // Keep Mesa on its pure software rasteriser (its d3d12 back end needs DLLs WinPE lacks)
            // and limit the threads (the default, one per core, hung or powered off an 8-core AMD laptop).
            log::log("WinPE: bundled Mesa, software OpenGL (llvmpipe)");
            for (key, value) in [("GALLIUM_DRIVER", "llvmpipe"), ("MESA_D3D12_DEFAULT_ADAPTER_NAME", "none"), ("LP_NUM_THREADS", "4")] {
                if std::env::var_os(key).is_none() {
                    std::env::set_var(key, value);
                }
            }
            match verified(mesa.parent().unwrap_or(Path::new("."))) {
                // Its own folder is searched for what it needs (libgallium_wgl.dll).
                Ok(_locked) => load(&mesa, LOAD_WITH_ALTERED_SEARCH_PATH),
                // Without it there is no OpenGL and no window, so say why.
                Err(e) => {
                    log::log(&format!("bundled Mesa refused: {e}"));
                    // SAFETY: NUL-terminated strings that live for the call.
                    unsafe { MessageBoxW(None, &HSTRING::from(e), w!("Ghost Commander"), MB_OK | MB_ICONERROR) };
                    std::process::exit(1);
                }
            }
        }
        _ => load(&gc_core::safety::system32("opengl32.dll"), LOAD_LIBRARY_FLAGS(0)),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn other_files_are_refused() {
        let dir = std::env::temp_dir().join(format!("gc_mesa_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(super::verified(&dir).is_err()); // missing
        for (name, _) in super::MESA {
            std::fs::write(dir.join(name), "not mesa").unwrap();
        }
        assert!(super::verified(&dir).unwrap_err().contains("opengl32.dll"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
