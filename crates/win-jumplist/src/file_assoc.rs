//! Current-user Windows file association registration for MarkVerse.
//!
//! Registers MarkVerse in `HKCU\Software\Classes` and
//! `HKCU\Software\RegisteredApplications` (no administrator privileges
//! required) so that:
//! - Right-clicking `.md` / `.markdown` / `.mdown` / `.mkd` / `.mdx` files
//!   shows **MarkVerse** with its native icon under **Open with** (`打开方式`).
//! - **MarkVerse** appears in Windows **Settings -> Apps -> Default apps**,
//!   allowing the user to set MarkVerse as the default Markdown editor (which
//!   updates the top **Open (Enter)** action and file icons to `markverse-doc.ico`).
//! - Calling [`open_default_apps_settings`] opens the Windows Default Apps page
//!   directly to MarkVerse so the user can confirm default associations without
//!   violating Windows `UserChoice` hash protection.

/// ProgID registered for Markdown files opened by MarkVerse.
pub const MARKDOWN_PROG_ID: &str = "MarkVerse.md";

/// Application key name under `HKCU\Software\RegisteredApplications`.
pub const REGISTERED_APP_NAME: &str = "MarkVerse";

/// File extensions registered for Markdown documents.
pub const MARKDOWN_EXTENSIONS: &[&str] = &[".md", ".markdown", ".mdown", ".mkd", ".mdx"];

/// Snapshot of MarkVerse's current-user Windows file association state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileAssociationStatus {
    /// Whether `HKCU\Software\Classes\MarkVerse.md\shell\open\command` and
    /// `HKCU\Software\RegisteredApplications\MarkVerse` are present.
    pub registered: bool,
    /// Whether the registered command matches the currently running executable.
    pub matches_current_exe: bool,
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn format_open_command(exe_path: &str) -> String {
    format!("\"{exe_path}\" \"%1\"")
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn format_background_open_command(exe_path: &str) -> String {
    format!("\"{exe_path}\" \"%V\"")
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn format_icon_location(exe_path: &str, icon_index: i32) -> String {
    format!("\"{exe_path}\",{icon_index}")
}

#[cfg(not(target_os = "windows"))]
pub fn file_association_status() -> FileAssociationStatus {
    FileAssociationStatus::default()
}

#[cfg(not(target_os = "windows"))]
pub fn register_markdown_associations() -> Result<(), String> {
    Err("Windows file association registration is only supported on Windows".into())
}

#[cfg(not(target_os = "windows"))]
pub fn unregister_markdown_associations() -> Result<(), String> {
    Err("Windows file association registration is only supported on Windows".into())
}

#[cfg(not(target_os = "windows"))]
pub fn open_default_apps_settings() -> Result<(), String> {
    Err("Windows Default Apps settings are only available on Windows".into())
}

#[cfg(not(target_os = "windows"))]
pub fn folder_context_menu_enabled() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn folder_context_menu_system_managed() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn register_folder_context_menu(_label: &str) -> Result<(), String> {
    Err("Windows folder context menu is only supported on Windows".into())
}

#[cfg(not(target_os = "windows"))]
pub fn unregister_folder_context_menu() -> Result<(), String> {
    Err("Windows folder context menu is only supported on Windows".into())
}

#[cfg(not(target_os = "windows"))]
pub fn find_registry_app_paths(_exe_names: &[&str]) -> Vec<std::path::PathBuf> {
    Vec::new()
}

#[cfg(target_os = "windows")]
pub fn file_association_status() -> FileAssociationStatus {
    imp::file_association_status()
}

#[cfg(target_os = "windows")]
pub fn register_markdown_associations() -> Result<(), String> {
    imp::register_markdown_associations()
}

#[cfg(target_os = "windows")]
pub fn unregister_markdown_associations() -> Result<(), String> {
    imp::unregister_markdown_associations()
}

#[cfg(target_os = "windows")]
pub fn open_default_apps_settings() -> Result<(), String> {
    imp::open_default_apps_settings()
}

#[cfg(target_os = "windows")]
pub fn folder_context_menu_enabled() -> bool {
    imp::folder_context_menu_enabled()
}

#[cfg(target_os = "windows")]
pub fn folder_context_menu_system_managed() -> bool {
    imp::folder_context_menu_system_managed()
}

#[cfg(target_os = "windows")]
pub fn register_folder_context_menu(label: &str) -> Result<(), String> {
    imp::register_folder_context_menu(label)
}

#[cfg(target_os = "windows")]
pub fn unregister_folder_context_menu() -> Result<(), String> {
    imp::unregister_folder_context_menu()
}

/// Queries Windows Registry `App Paths` (`HKCU`, `HKLM`, and `WOW6432Node`)
/// for each executable in `exe_names` and returns existing file paths in order.
#[cfg(target_os = "windows")]
pub fn find_registry_app_paths(exe_names: &[&str]) -> Vec<std::path::PathBuf> {
    imp::find_registry_app_paths(exe_names)
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{
        FileAssociationStatus, MARKDOWN_EXTENSIONS, MARKDOWN_PROG_ID, REGISTERED_APP_NAME,
        format_background_open_command, format_icon_location, format_open_command,
    };
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR},
            System::Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WRITE,
                REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
                RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
            },
            UI::{
                Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        },
        core::{HSTRING, PCWSTR},
    };

    const APP_ICON_INDEX: i32 = 0;
    const DOC_ICON_INDEX: i32 = 1;
    const CAPABILITIES_SUBKEY: &str = r"Software\MarkVerse\Capabilities";
    const APP_EXE_KEY: &str = r"Software\Classes\Applications\markverse.exe";
    const PROG_ID_KEY: &str = r"Software\Classes\MarkVerse.md";
    const REGISTERED_APPS_KEY: &str = r"Software\RegisteredApplications";
    const DIR_SHELL_KEY: &str = r"Software\Classes\Directory\shell\MarkVerse";
    const DIR_BG_SHELL_KEY: &str = r"Software\Classes\Directory\Background\shell\MarkVerse";

    struct RegKeyGuard(HKEY);

    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Handle was returned by `RegCreateKeyExW` or `RegOpenKeyExW`.
                let _ = unsafe { RegCloseKey(self.0) };
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn current_exe_display() -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let raw = exe.to_string_lossy();
        let cleaned = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        Ok(cleaned.to_owned())
    }

    fn create_hkcu_key(subkey: &str) -> Result<RegKeyGuard, String> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `wide` is NUL-terminated UTF-16 and `hkey` is a valid out pointer.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide.as_ptr()),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "RegCreateKeyExW({subkey}) failed: {:?}",
                WIN32_ERROR(status.0)
            ));
        }
        Ok(RegKeyGuard(hkey))
    }

    fn set_sz_value(subkey: &str, name: Option<&str>, value: &str) -> Result<(), String> {
        let key = create_hkcu_key(subkey)?;
        let name_wide = name.map(to_wide_null);
        let name_ptr = name_wide
            .as_ref()
            .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr()));
        let data_wide = to_wide_null(value);
        let bytes = unsafe {
            std::slice::from_raw_parts(data_wide.as_ptr().cast::<u8>(), data_wide.len() * 2)
        };
        // SAFETY: `key.0` is an open registry handle; `name_ptr` and `bytes` are valid for the call.
        let status = unsafe { RegSetValueExW(key.0, name_ptr, None, REG_SZ, Some(bytes)) };
        if status != ERROR_SUCCESS {
            return Err(format!(
                "RegSetValueExW({subkey}, {:?}) failed: {:?}",
                name,
                WIN32_ERROR(status.0)
            ));
        }
        Ok(())
    }

    fn read_sz_value(subkey: &str, name: Option<&str>) -> Option<String> {
        read_sz_value_in_root(HKEY_CURRENT_USER, subkey, name)
    }

    fn read_sz_value_in_root(root: HKEY, subkey: &str, name: Option<&str>) -> Option<String> {
        let wide_subkey = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: Standard read-only registry key open.
        let status = unsafe {
            RegOpenKeyExW(
                root,
                PCWSTR(wide_subkey.as_ptr()),
                None,
                KEY_READ,
                &mut hkey,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let key = RegKeyGuard(hkey);
        let name_wide = name.map(to_wide_null);
        let name_ptr = name_wide
            .as_ref()
            .map_or(PCWSTR::null(), |buf| PCWSTR(buf.as_ptr()));
        let mut value_type = REG_VALUE_TYPE::default();
        let mut byte_len = 0u32;
        // SAFETY: First call queries required buffer length.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name_ptr,
                None,
                Some(&mut value_type),
                None,
                Some(&mut byte_len),
            )
        };
        if status != ERROR_SUCCESS || byte_len < 2 {
            return None;
        }
        let mut buf = vec![0u8; byte_len as usize];
        // SAFETY: `buf` has at least `byte_len` bytes.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                name_ptr,
                None,
                Some(&mut value_type),
                Some(buf.as_mut_ptr()),
                Some(&mut byte_len),
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let u16_len = (byte_len as usize) / 2;
        let mut wide = Vec::with_capacity(u16_len);
        for &chunk in buf[..u16_len * 2].as_chunks::<2>().0 {
            wide.push(u16::from_le_bytes(chunk));
        }
        while wide.last() == Some(&0) {
            wide.pop();
        }
        Some(String::from_utf16_lossy(&wide))
    }

    fn delete_tree_if_present(subkey: &str) -> Result<(), String> {
        let wide = to_wide_null(subkey);
        // SAFETY: `wide` is NUL-terminated UTF-16.
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "RegDeleteTreeW({subkey}) failed: {:?}",
                WIN32_ERROR(status.0)
            ));
        }
        Ok(())
    }

    fn delete_value_if_present(subkey: &str, name: &str) -> Result<(), String> {
        let wide_subkey = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: Open key only to delete a single value if present.
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide_subkey.as_ptr()),
                None,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if status != ERROR_SUCCESS {
            return Err(format!(
                "RegOpenKeyExW({subkey}) failed: {:?}",
                WIN32_ERROR(status.0)
            ));
        }
        let key = RegKeyGuard(hkey);
        let wide_name = to_wide_null(name);
        // SAFETY: `key.0` is valid and `wide_name` is NUL-terminated UTF-16.
        let status = unsafe { RegDeleteValueW(key.0, PCWSTR(wide_name.as_ptr())) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "RegDeleteValueW({subkey}, {name}) failed: {:?}",
                WIN32_ERROR(status.0)
            ));
        }
        Ok(())
    }

    fn notify_shell_associations_changed() {
        // SAFETY: Standard Shell notification with NULL item pointers.
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }

    pub(super) fn folder_context_menu_system_managed() -> bool {
        read_sz_value_in_root(
            HKEY_LOCAL_MACHINE,
            &format!(r"{DIR_SHELL_KEY}\command"),
            None,
        )
        .is_some()
            || read_sz_value_in_root(
                HKEY_LOCAL_MACHINE,
                &format!(r"{DIR_BG_SHELL_KEY}\command"),
                None,
            )
            .is_some()
    }

    pub(super) fn find_registry_app_paths(exe_names: &[&str]) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for exe in exe_names {
            for (root, prefix) in [
                (
                    HKEY_CURRENT_USER,
                    r"Software\Microsoft\Windows\CurrentVersion\App Paths",
                ),
                (
                    HKEY_LOCAL_MACHINE,
                    r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
                ),
                (
                    HKEY_LOCAL_MACHINE,
                    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths",
                ),
            ] {
                let subkey = format!(r"{prefix}\{exe}");
                if let Some(raw) = read_sz_value_in_root(root, &subkey, None) {
                    let trimmed = raw.trim().trim_matches('"');
                    if !trimmed.is_empty() {
                        let pb = std::path::PathBuf::from(trimmed);
                        if pb.is_file() {
                            found.push(pb);
                        }
                    }
                }
            }
        }
        found
    }

    pub(super) fn folder_context_menu_enabled() -> bool {
        read_sz_value(&format!(r"{DIR_SHELL_KEY}\command"), None).is_some()
            || read_sz_value(&format!(r"{DIR_BG_SHELL_KEY}\command"), None).is_some()
            || folder_context_menu_system_managed()
    }

    pub(super) fn register_folder_context_menu(label: &str) -> Result<(), String> {
        let exe = current_exe_display()?;
        let app_icon = format_icon_location(&exe, APP_ICON_INDEX);
        let dir_cmd = format_open_command(&exe);
        let bg_cmd = format_background_open_command(&exe);

        set_sz_value(DIR_SHELL_KEY, None, label)?;
        set_sz_value(DIR_SHELL_KEY, Some("Icon"), &app_icon)?;
        set_sz_value(&format!(r"{DIR_SHELL_KEY}\command"), None, &dir_cmd)?;

        set_sz_value(DIR_BG_SHELL_KEY, None, label)?;
        set_sz_value(DIR_BG_SHELL_KEY, Some("Icon"), &app_icon)?;
        set_sz_value(&format!(r"{DIR_BG_SHELL_KEY}\command"), None, &bg_cmd)?;

        notify_shell_associations_changed();
        Ok(())
    }

    pub(super) fn unregister_folder_context_menu() -> Result<(), String> {
        delete_tree_if_present(DIR_SHELL_KEY)?;
        delete_tree_if_present(DIR_BG_SHELL_KEY)?;
        notify_shell_associations_changed();
        Ok(())
    }

    pub(super) fn file_association_status() -> FileAssociationStatus {
        let cmd = read_sz_value(&format!(r"{PROG_ID_KEY}\shell\open\command"), None);
        let cap = read_sz_value(REGISTERED_APPS_KEY, Some(REGISTERED_APP_NAME));
        let registered = cmd.is_some() && cap.is_some();
        let matches_current_exe = match (cmd, current_exe_display()) {
            (Some(actual), Ok(exe)) => actual.eq_ignore_ascii_case(&format_open_command(&exe)),
            _ => false,
        };
        FileAssociationStatus {
            registered,
            matches_current_exe,
        }
    }

    pub(super) fn register_markdown_associations() -> Result<(), String> {
        let exe = current_exe_display()?;
        let open_cmd = format_open_command(&exe);
        let app_icon = format_icon_location(&exe, APP_ICON_INDEX);
        let doc_icon = format_icon_location(&exe, DOC_ICON_INDEX);

        // 1. ProgID: HKCU\Software\Classes\MarkVerse.md
        set_sz_value(PROG_ID_KEY, None, "Markdown Document")?;
        set_sz_value(PROG_ID_KEY, Some("FriendlyTypeName"), "Markdown Document")?;
        set_sz_value(&format!(r"{PROG_ID_KEY}\DefaultIcon"), None, &doc_icon)?;
        set_sz_value(
            &format!(r"{PROG_ID_KEY}\shell\open\command"),
            None,
            &open_cmd,
        )?;

        // 2. Applications\markverse.exe (friendly name, app icon, supported types)
        set_sz_value(APP_EXE_KEY, Some("FriendlyAppName"), "MarkVerse")?;
        set_sz_value(APP_EXE_KEY, Some("ApplicationCompany"), "MarkVerse")?;
        set_sz_value(&format!(r"{APP_EXE_KEY}\DefaultIcon"), None, &app_icon)?;
        set_sz_value(
            &format!(r"{APP_EXE_KEY}\shell\open\command"),
            None,
            &open_cmd,
        )?;

        // 3. Per-extension OpenWithProgids & SupportedTypes
        for ext in MARKDOWN_EXTENSIONS {
            set_sz_value(&format!(r"{APP_EXE_KEY}\SupportedTypes"), Some(ext), "")?;
            set_sz_value(
                &format!(r"Software\Classes\{ext}\OpenWithProgids"),
                Some(MARKDOWN_PROG_ID),
                "",
            )?;
            let _ = create_hkcu_key(&format!(
                r"Software\Classes\{ext}\OpenWithList\markverse.exe"
            ))?;
        }

        // 4. Default Apps registration (Capabilities + RegisteredApplications)
        set_sz_value(CAPABILITIES_SUBKEY, Some("ApplicationName"), "MarkVerse")?;
        set_sz_value(
            CAPABILITIES_SUBKEY,
            Some("ApplicationDescription"),
            "Local-first Markdown editor",
        )?;
        set_sz_value(CAPABILITIES_SUBKEY, Some("ApplicationIcon"), &app_icon)?;
        let file_assoc_key = format!(r"{CAPABILITIES_SUBKEY}\FileAssociations");
        for ext in MARKDOWN_EXTENSIONS {
            set_sz_value(&file_assoc_key, Some(ext), MARKDOWN_PROG_ID)?;
        }
        set_sz_value(
            REGISTERED_APPS_KEY,
            Some(REGISTERED_APP_NAME),
            CAPABILITIES_SUBKEY,
        )?;

        notify_shell_associations_changed();
        Ok(())
    }

    pub(super) fn unregister_markdown_associations() -> Result<(), String> {
        delete_value_if_present(REGISTERED_APPS_KEY, REGISTERED_APP_NAME)?;
        delete_tree_if_present(r"Software\MarkVerse\Capabilities")?;
        delete_tree_if_present(PROG_ID_KEY)?;
        delete_tree_if_present(APP_EXE_KEY)?;
        for ext in MARKDOWN_EXTENSIONS {
            delete_value_if_present(
                &format!(r"Software\Classes\{ext}\OpenWithProgids"),
                MARKDOWN_PROG_ID,
            )?;
            delete_tree_if_present(&format!(
                r"Software\Classes\{ext}\OpenWithList\markverse.exe"
            ))?;
        }
        notify_shell_associations_changed();
        Ok(())
    }

    pub(super) fn open_default_apps_settings() -> Result<(), String> {
        let uri = HSTRING::from("ms-settings:defaultapps?registeredAppUser=MarkVerse");
        let verb = HSTRING::from("open");
        // SAFETY: Standard ShellExecuteW launch of a Windows Settings ms-settings URI.
        let result = unsafe { ShellExecuteW(None, &verb, &uri, None, None, SW_SHOWNORMAL) };
        if (result.0 as isize) <= 32 {
            let fallback = HSTRING::from("ms-settings:defaultapps");
            let fb = unsafe { ShellExecuteW(None, &verb, &fallback, None, None, SW_SHOWNORMAL) };
            if (fb.0 as isize) <= 32 {
                return Err(format!(
                    "ShellExecuteW(ms-settings:defaultapps) failed with code {}",
                    fb.0 as isize
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_open_command_and_icon_locations() {
        let exe = r"C:\Program Files\MarkVerse\markverse.exe";
        assert_eq!(
            format_open_command(exe),
            r#""C:\Program Files\MarkVerse\markverse.exe" "%1""#
        );
        assert_eq!(
            format_icon_location(exe, 0),
            r#""C:\Program Files\MarkVerse\markverse.exe",0"#
        );
        assert_eq!(
            format_icon_location(exe, 1),
            r#""C:\Program Files\MarkVerse\markverse.exe",1"#
        );
    }

    #[test]
    fn markdown_extensions_cover_standard_suffixes() {
        assert!(MARKDOWN_EXTENSIONS.contains(&".md"));
        assert!(MARKDOWN_EXTENSIONS.contains(&".markdown"));
        assert!(MARKDOWN_EXTENSIONS.iter().all(|ext| ext.starts_with('.')));
    }
}
