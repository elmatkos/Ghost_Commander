//! The real Windows Explorer context menu (Open with, Send to, 7-Zip, Properties, ...) for
//! files and folders on disk, shown with the shell's own `IContextMenu`.

use std::path::PathBuf;

/// Shows the shell menu for `paths` (all in one folder) at the mouse position and runs the
/// chosen command. Blocks in the menu's own message loop until it is closed. The menu starts with
/// our own "Rename (F2)" item (the shell's Rename needs an Explorer window); `Ok(true)` means it
/// was chosen.
#[cfg(windows)]
pub fn show(hwnd: isize, paths: &[PathBuf]) -> Result<bool, String> {
    // SAFETY: plain Win32 / COM calls; every pointer comes from the shell and is used
    // only while the owning object is alive (see `Pidl` and the `menu` binding).
    unsafe { imp::show(windows::Win32::Foundation::HWND(hwnd as _), paths).map_err(|e| e.to_string()) }
}

#[cfg(not(windows))]
pub fn show(_hwnd: isize, _paths: &[PathBuf]) -> Result<bool, String> {
    Err("the shell menu is only available on Windows".into())
}

/// Drags `paths` out of the window (copy, move or shortcut, as the drop target and the keys
/// held decide). Must be called while the left button is down; blocks until it is released.
#[cfg(windows)]
pub fn drag(hwnd: isize, paths: &[PathBuf]) -> Result<(), String> {
    // SAFETY: as for `show`.
    unsafe { imp::drag(windows::Win32::Foundation::HWND(hwnd as _), paths).map_err(|e| e.to_string()) }
}

#[cfg(not(windows))]
pub fn drag(_hwnd: isize, _paths: &[PathBuf]) -> Result<(), String> {
    Err("drag and drop is only available on Windows".into())
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::mem::{size_of, ManuallyDrop};
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::ptr::null_mut;

    use windows::core::{Interface, PCSTR, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        BHID_DataObject, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, DefSubclassProc, IContextMenu, IContextMenu2, IShellFolder, RemoveWindowSubclass, SHBindToParent, SHParseDisplayName,
        SetWindowSubclass, CMF_NORMAL, CMINVOKECOMMANDINFO,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, DestroyMenu, GetCursorPos, InsertMenuW, SetForegroundWindow, TrackPopupMenuEx, MF_BYPOSITION, MF_SEPARATOR,
        MF_STRING, SW_SHOWNORMAL, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM,
    };

    const ID_FIRST: u32 = 1;
    const ID_LAST: u32 = 0x7FFF;
    /// Our own item, above the range the shell hands out.
    const ID_RENAME: u32 = 0x8000;
    const SUBCLASS_ID: usize = 0x6743; // "gC"

    /// Absolute item id list allocated by the shell.
    struct Pidl(*mut ITEMIDLIST);

    impl Drop for Pidl {
        fn drop(&mut self) {
            // SAFETY: allocated by SHParseDisplayName, freed exactly once.
            unsafe { CoTaskMemFree(Some(self.0 as *const c_void)) }
        }
    }

    unsafe fn parse(paths: &[PathBuf]) -> windows::core::Result<Vec<Pidl>> {
        let mut pidls = Vec::new();
        for path in paths {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let mut pidl = null_mut();
            SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None)?;
            pidls.push(Pidl(pidl));
        }
        Ok(pidls)
    }

    pub unsafe fn drag(hwnd: HWND, paths: &[PathBuf]) -> windows::core::Result<()> {
        let pidls = parse(paths)?;
        let ids: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| p.0 as *const _).collect();
        let items = SHCreateShellItemArrayFromIDLists(&ids)?;
        let data: IDataObject = items.BindToHandler(None, &BHID_DataObject)?;
        // No drop source of our own: the shell supplies one, with the usual drag image.
        SHDoDragDrop(hwnd, &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK)?;
        Ok(())
    }

    pub unsafe fn show(hwnd: HWND, paths: &[PathBuf]) -> windows::core::Result<bool> {
        let pidls = parse(paths)?;
        let mut folder: Option<IShellFolder> = None;
        let mut children: Vec<*const ITEMIDLIST> = Vec::new();
        for pidl in &pidls {
            let mut last = null_mut();
            let parent: IShellFolder = SHBindToParent(pidl.0, Some(&mut last))?;
            children.push(last);
            folder.get_or_insert(parent);
        }
        let Some(folder) = folder else { return Ok(false) };
        let menu: IContextMenu = folder.GetUIObjectOf(hwnd, &children, None)?;

        let hmenu = CreatePopupMenu()?;
        let result = (|| {
            menu.QueryContextMenu(hmenu, 0, ID_FIRST, ID_LAST, CMF_NORMAL)?;
            InsertMenuW(hmenu, 0, MF_BYPOSITION | MF_STRING, ID_RENAME as usize, windows::core::w!("Rename (F2)"))?;
            InsertMenuW(hmenu, 1, MF_BYPOSITION | MF_SEPARATOR, 0, PCWSTR::null())?;

            // "Send to" / "Open with" fill their submenus lazily and are owner-drawn: the
            // menu object has to see these messages, which arrive at our window.
            let menu2: Option<IContextMenu2> = menu.cast().ok();
            let hooked = menu2.as_ref().is_some_and(|m| SetWindowSubclass(hwnd, Some(forward_menu_messages), SUBCLASS_ID, m.as_raw() as usize).as_bool());

            let mut at = POINT::default();
            GetCursorPos(&mut at)?;
            let _ = SetForegroundWindow(hwnd);
            let chosen = TrackPopupMenuEx(hmenu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, hwnd, None);
            if hooked {
                let _ = RemoveWindowSubclass(hwnd, Some(forward_menu_messages), SUBCLASS_ID);
            }

            if chosen.0 as u32 == ID_RENAME {
                return Ok(true);
            }
            if chosen.0 > 0 {
                let info = CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd,
                    lpVerb: PCSTR((chosen.0 as u32 - ID_FIRST) as usize as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                menu.InvokeCommand(&info)?;
            }
            Ok(false)
        })();
        let _ = DestroyMenu(hmenu);
        result
    }

    unsafe extern "system" fn forward_menu_messages(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, menu2: usize) -> LRESULT {
        if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM) {
            // Borrowed from the caller, who keeps it alive: do not release it here.
            let menu2 = ManuallyDrop::new(IContextMenu2::from_raw(menu2 as *mut c_void));
            if menu2.HandleMenuMsg(msg, wparam, lparam).is_ok() {
                return LRESULT(if msg == WM_INITMENUPOPUP { 0 } else { 1 });
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

/// Opens `path` with whatever Windows has registered for it (the "open" verb): the image
/// viewer for a picture, the program itself for an `.exe`. Does not wait for it to finish.
#[cfg(windows)]
pub fn open(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |p: &std::path::Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() };
    let file = wide(path);
    // Programs expect to start in their own folder.
    let dir = path.parent().map(wide);
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    let result = unsafe {
        ShellExecuteW(HWND::default(), w!("open"), PCWSTR(file.as_ptr()), PCWSTR::null(), dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())), SW_SHOWNORMAL)
    };
    // Values above 32 mean success; below are error codes.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("Windows could not open it (code {})", result.0 as isize))
    }
}

#[cfg(not(windows))]
pub fn open(path: &std::path::Path) -> Result<(), String> {
    std::process::Command::new("xdg-open").arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}
