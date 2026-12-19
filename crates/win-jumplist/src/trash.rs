//! Native Windows Recycle Bin helper using Win32 `SHFileOperationW`.
//!
//! Replaces spawning `powershell.exe` + `Microsoft.VisualBasic.FileIO.FileSystem`,
//! which is slow, rejects `\\?\` extended-length paths with `FileNotFoundException`,
//! and emits GBK-encoded error text on Chinese Windows.

use std::path::Path;

/// Strip `\\?\` / `\\?\UNC\` extended-length prefixes and normalize slashes
/// because `SHFileOperationW` rejects `\\?\` verbatim paths.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn clean_win_trash_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{unc}")
    } else if let Some(disk) = raw.strip_prefix("\\\\?\\") {
        disk.to_owned()
    } else {
        raw.into_owned()
    };
    stripped.replace('/', "\\")
}

/// Moves a file or directory to the Windows Recycle Bin natively.
#[cfg(not(target_os = "windows"))]
pub fn move_to_trash(_path: &Path) -> Result<(), String> {
    Err("Windows Recycle Bin helper is only available on Windows".into())
}

#[cfg(target_os = "windows")]
pub fn move_to_trash(path: &Path) -> Result<(), String> {
    imp::move_to_trash(path)
}

#[cfg(target_os = "windows")]
mod imp {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, path::Path};
    use windows::{
        Win32::UI::Shell::{
            FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
            SHFILEOPSTRUCTW, SHFileOperationW,
        },
        core::PCWSTR,
    };

    pub(super) fn move_to_trash(path: &Path) -> Result<(), String> {
        let clean = super::clean_win_trash_path(path);
        // `SHFileOperationW` requires a double-NUL-terminated UTF-16LE path list.
        let mut wide: Vec<u16> = OsStr::new(&clean).encode_wide().collect();
        wide.push(0);
        wide.push(0);

        let mut op = SHFILEOPSTRUCTW {
            hwnd: Default::default(),
            wFunc: FO_DELETE,
            pFrom: PCWSTR::from_raw(wide.as_ptr()),
            pTo: PCWSTR::null(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
            fAnyOperationsAborted: Default::default(),
            hNameMappings: std::ptr::null_mut(),
            lpszProgressTitle: PCWSTR::null(),
        };

        // SAFETY: `wide` stays alive for the entire synchronous `SHFileOperationW` call
        // and is properly double-NUL-terminated.
        let code = unsafe { SHFileOperationW(&mut op) };
        if code != 0 {
            return Err(format!("无法移动到回收站 (Windows 错误码: 0x{code:X})"));
        }
        if op.fAnyOperationsAborted.as_bool() {
            return Err("移动到回收站操作已取消".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::clean_win_trash_path;
    use std::path::Path;

    #[test]
    fn clean_win_trash_path_strips_verbatim_prefixes_and_normalizes_slashes() {
        assert_eq!(
            clean_win_trash_path(Path::new(r"\\?\C:\Users\测试\test.md")),
            r"C:\Users\测试\test.md"
        );
        assert_eq!(
            clean_win_trash_path(Path::new(r"\\?\UNC\server\share\notes/test.md")),
            r"\\server\share\notes\test.md"
        );
        assert_eq!(
            clean_win_trash_path(Path::new("C:/Users/demo/test.md")),
            r"C:\Users\demo\test.md"
        );
    }
}
