//! Native Windows taskbar Jump List helper for MarkVerse.
//!
//! Unlike GPUI's built-in `update_jump_list` (which hardcodes the category
//! `"Recent Folders"` and the yellow folder icon from `explorer.exe`), this
//! crate populates a localized recent-documents category (`最近` / `Recent`)
//! using MarkVerse's embedded Markdown document icon (`markverse.exe, 1`) and
//! standard user tasks (`新建窗口` with `markverse.exe, 0`).

pub mod clipboard;
pub mod file_assoc;
pub mod quicklook;
pub mod trash;
pub mod tray;

pub use clipboard::copy_file_to_clipboard;
pub use trash::move_to_trash;

pub use file_assoc::{
    FileAssociationStatus, MARKDOWN_EXTENSIONS, MARKDOWN_PROG_ID, REGISTERED_APP_NAME,
    file_association_status, find_registry_app_paths, folder_context_menu_enabled,
    folder_context_menu_system_managed, open_default_apps_settings, register_folder_context_menu,
    register_markdown_associations, unregister_folder_context_menu,
    unregister_markdown_associations,
};

use std::path::PathBuf;

/// A taskbar Jump List task entry (`title`, `description`, `cli_args`).
#[derive(Clone, Debug)]
pub struct JumpTask {
    pub title: String,
    pub description: String,
    pub args: String,
}

/// Updates the Windows taskbar Jump List for `app_id`.
///
/// On non-Windows targets this is a no-op.
#[cfg(not(target_os = "windows"))]
pub fn update_jump_list(
    _app_id: &str,
    _category_title: &str,
    _recent_files: &[PathBuf],
    _tasks: &[JumpTask],
) -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn update_jump_list(
    app_id: &str,
    category_title: &str,
    recent_files: &[PathBuf],
    tasks: &[JumpTask],
) -> Result<(), String> {
    imp::update_jump_list(app_id, category_title, recent_files, tasks)
}

#[cfg(target_os = "windows")]
mod imp {
    use super::JumpTask;
    use std::{collections::HashSet, path::PathBuf};
    use windows::{
        Win32::{
            Foundation::{PROPERTYKEY, RPC_E_CHANGED_MODE},
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize, StructuredStorage::PROPVARIANT,
            },
            UI::{
                Controls::INFOTIPSIZE,
                Shell::{
                    Common::{IObjectArray, IObjectCollection},
                    DestinationList, EnumerableObjectCollection, ICustomDestinationList,
                    IShellLinkW,
                    PropertiesSystem::IPropertyStore,
                    ShellLink,
                },
            },
        },
        core::{GUID, HSTRING, Interface},
    };

    /// `System.Title` (`PKEY_Title`, `{F29F85E0-4FF9-1068-AB91-08002B27B3D9}`, 2).
    const PKEY_TITLE: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9),
        pid: 2,
    };

    /// 0-based icon index inside `markverse.exe`:
    /// - `0` = `1 ICON "markverse.ico"` (application icon, used for tasks)
    /// - `1` = `2 ICON "markverse-doc.ico"` (Markdown document icon, used for recent `.md` files)
    const APP_ICON_INDEX: i32 = 0;
    const DOC_ICON_INDEX: i32 = 1;

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Paired with a successful `CoInitializeEx` on this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    fn init_com() -> Result<ComGuard, String> {
        // SAFETY: Standard per-thread COM initialization on Windows.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(ComGuard(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(ComGuard(false))
        } else {
            Err(format!("CoInitializeEx failed: {hr:?}"))
        }
    }

    fn normalize_key(raw: &str) -> String {
        let trimmed = raw.trim();
        let stripped = if let Some(unc) = trimmed.strip_prefix("\\\\?\\UNC\\") {
            format!("\\\\{unc}")
        } else if let Some(disk) = trimmed.strip_prefix("\\\\?\\") {
            if disk.as_bytes().get(1..3) == Some(b":\\") {
                disk.to_owned()
            } else {
                trimmed.to_owned()
            }
        } else {
            trimmed.to_owned()
        };
        stripped.replace('/', "\\").to_ascii_lowercase()
    }

    fn create_shell_link(
        exe_path: &HSTRING,
        args: &str,
        description: &str,
        icon_index: i32,
        title: &str,
    ) -> Result<IShellLinkW, String> {
        // SAFETY: COM is initialized on the calling thread and all interface
        // pointers are managed by `windows` RAII wrappers.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;
            link.SetPath(exe_path)
                .map_err(|e| format!("SetPath failed: {e}"))?;
            link.SetArguments(&HSTRING::from(args))
                .map_err(|e| format!("SetArguments failed: {e}"))?;
            link.SetDescription(&HSTRING::from(description))
                .map_err(|e| format!("SetDescription failed: {e}"))?;
            link.SetIconLocation(exe_path, icon_index)
                .map_err(|e| format!("SetIconLocation failed: {e}"))?;
            let store: IPropertyStore = link
                .cast()
                .map_err(|e| format!("QueryInterface(IPropertyStore) failed: {e}"))?;
            let prop = PROPVARIANT::from(title);
            store
                .SetValue(&PKEY_TITLE, &prop)
                .map_err(|e| format!("SetValue(PKEY_TITLE) failed: {e}"))?;
            store
                .Commit()
                .map_err(|e| format!("IPropertyStore::Commit failed: {e}"))?;
            Ok(link)
        }
    }

    pub(super) fn update_jump_list(
        app_id: &str,
        category_title: &str,
        recent_files: &[PathBuf],
        tasks: &[JumpTask],
    ) -> Result<(), String> {
        let _com = init_com()?;
        let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let exe_path = HSTRING::from(exe.as_os_str());

        // SAFETY: COM is initialized on this thread; all Shell COM objects are
        // released before `ComGuard` drops.
        unsafe {
            let list: ICustomDestinationList =
                CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("CoCreateInstance(DestinationList) failed: {e}"))?;

            if !app_id.is_empty() {
                list.SetAppID(&HSTRING::from(app_id))
                    .map_err(|e| format!("SetAppID failed: {e}"))?;
            }

            let mut max_slots = 0u32;
            let user_removed: IObjectArray = list
                .BeginList(&mut max_slots)
                .map_err(|e| format!("BeginList failed: {e}"))?;

            let mut removed_keys = HashSet::new();
            let removed_count = user_removed.GetCount().unwrap_or(0);
            for i in 0..removed_count {
                if let Ok(link) = user_removed.GetAt::<IShellLinkW>(i) {
                    let mut buf = [0u16; INFOTIPSIZE as usize];
                    if link.GetDescription(&mut buf).is_ok() {
                        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                        let desc = String::from_utf16_lossy(&buf[..len]);
                        if !desc.is_empty() {
                            removed_keys.insert(normalize_key(&desc));
                        }
                    }
                }
            }

            // Recent Markdown documents category ("最近" / "Recent") with Markdown document icon.
            let recent_collection: IObjectCollection =
                CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER).map_err(
                    |e| format!("CoCreateInstance(EnumerableObjectCollection) failed: {e}"),
                )?;

            let mut seen = HashSet::new();
            let limit = (max_slots as usize).clamp(1, 10);
            let mut added = 0usize;
            for path in recent_files {
                if added >= limit {
                    break;
                }
                let raw = path.to_string_lossy();
                let key = normalize_key(&raw);
                if key.is_empty() || removed_keys.contains(&key) || !seen.insert(key) {
                    continue;
                }
                let display = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| raw.into_owned());
                let full = path.to_string_lossy();
                let args = format!("\"{full}\"");
                let link = create_shell_link(&exe_path, &args, &full, DOC_ICON_INDEX, &display)?;
                recent_collection
                    .AddObject(&link)
                    .map_err(|e| format!("AddObject(recent) failed: {e}"))?;
                added += 1;
            }

            if added > 0 {
                list.AppendCategory(&HSTRING::from(category_title), &recent_collection)
                    .map_err(|e| format!("AppendCategory failed: {e}"))?;
            }

            // User tasks ("任务" -> "新建窗口") with MarkVerse app icon.
            if !tasks.is_empty() {
                let task_collection: IObjectCollection =
                    CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)
                        .map_err(|e| {
                            format!("CoCreateInstance(EnumerableObjectCollection) failed: {e}")
                        })?;
                for task in tasks {
                    let link = create_shell_link(
                        &exe_path,
                        &task.args,
                        &task.description,
                        APP_ICON_INDEX,
                        &task.title,
                    )?;
                    task_collection
                        .AddObject(&link)
                        .map_err(|e| format!("AddObject(task) failed: {e}"))?;
                }
                list.AddUserTasks(&task_collection)
                    .map_err(|e| format!("AddUserTasks failed: {e}"))?;
            }

            list.CommitList()
                .map_err(|e| format!("CommitList failed: {e}"))?;
        }
        Ok(())
    }
}
