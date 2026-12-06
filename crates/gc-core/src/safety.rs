//! Small guards against untrusted input: names that come from archives, servers and checksum files,
//! full paths of Windows programs, and the Mark-of-the-Web of downloaded files.

use std::path::{Path, PathBuf};

/// True when `name` is one plain path component that stays inside the folder it is joined to.
pub fn safe_name(name: &str) -> bool {
    // Names made only of dots and spaces are `.`, `..` or something Windows trims to them.
    !name.trim_end_matches(['.', ' ']).is_empty() && !name.chars().any(|c| matches!(c, '/' | '\\' | ':') || c.is_control())
}

/// Full path of a program in System32, so nothing with the same name elsewhere can be started.
#[cfg(windows)]
pub fn system32(relative: &str) -> PathBuf {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 260];
    // SAFETY: the length passed is the length of the buffer.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let dir = if n > 0 && n < buf.len() { String::from_utf16_lossy(&buf[..n]) } else { r"C:\Windows\System32".to_owned() };
    PathBuf::from(dir).join(relative)
}

#[cfg(not(windows))]
pub fn system32(relative: &str) -> PathBuf {
    PathBuf::from(relative)
}

fn zone_stream(file: &Path) -> PathBuf {
    let mut s = file.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    s.into()
}

/// The Mark-of-the-Web of `file`, when it has one.
pub fn zone_of(file: &Path) -> Option<Vec<u8>> {
    if !cfg!(windows) {
        return None;
    }
    std::fs::read(zone_stream(file)).ok()
}

/// Marks `file` as coming from elsewhere. Best effort: FAT and exFAT have no streams.
pub fn set_zone(file: &Path, zone: &[u8]) {
    if !cfg!(windows) || !file.is_file() {
        return;
    }
    // Writing a stream touches the file time, so it is put back.
    let modified = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    if std::fs::write(zone_stream(file), zone).is_ok() {
        if let Some(t) = modified {
            let _ = std::fs::OpenOptions::new().write(true).open(file).and_then(|f| f.set_modified(t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_names_are_refused() {
        for bad in ["", ".", "..", "...", ".. ", " ", "a/b", r"..\x", "C:x", "f:stream", "a\0b", "a\r\nb"] {
            assert!(!safe_name(bad), "{bad:?}");
        }
        for good in ["a", ".gitignore", "a..b", "name with space", "č.txt"] {
            assert!(safe_name(good), "{good:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn zone_round_trip_keeps_the_time() {
        let f = std::env::temp_dir().join(format!("gc_zone_{}.txt", std::process::id()));
        std::fs::write(&f, "x").unwrap();
        assert!(zone_of(&f).is_none());
        let before = std::fs::metadata(&f).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        set_zone(&f, b"[ZoneTransfer]\r\nZoneId=3\r\n");
        assert_eq!(zone_of(&f).unwrap(), b"[ZoneTransfer]\r\nZoneId=3\r\n");
        assert_eq!(std::fs::metadata(&f).unwrap().modified().unwrap(), before);
        assert_eq!(std::fs::read(&f).unwrap(), b"x");
        std::fs::remove_file(&f).unwrap();
    }
}
