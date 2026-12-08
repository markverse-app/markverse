//! Guarded local writes. All calls run on a worker, never during UI rendering.
use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
static TEMP_ID: AtomicU64 = AtomicU64::new(1);

/// Keep native filesystem paths intact; remove Windows transport prefixes only
/// in labels and tooltips.
pub fn display_path(path: &Path) -> String {
    let value = path.to_string_lossy();
    if let Some(unc) = value.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{unc}");
    }
    if let Some(disk) = value.strip_prefix("\\\\?\\")
        && disk.as_bytes().get(1..3) == Some(b":\\")
    {
        return disk.to_owned();
    }
    value.into_owned()
}

#[derive(Clone, Debug)]
pub struct FileSnapshot {
    pub path: PathBuf,
    pub source: Arc<str>,
    /// Unix epoch seconds (niche-optimized `NonZeroI64` keeps `FileSnapshot` compact).
    pub created: Option<std::num::NonZeroI64>,
    pub modified: Option<std::num::NonZeroI64>,
    permissions: Permissions,
    read_limit: u64,
}

impl FileSnapshot {
    pub(crate) fn with_read_limit(mut self, limit: u64) -> Self {
        self.read_limit = limit;
        self
    }
}

fn system_time_to_unix(st: SystemTime) -> Option<std::num::NonZeroI64> {
    st.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .and_then(std::num::NonZeroI64::new)
}

/// Format a Unix epoch timestamp in local time (`YYYY-MM-DD HH:MM`).
pub fn format_timestamp(secs: std::num::NonZeroI64) -> String {
    chrono::DateTime::from_timestamp(secs.get(), 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

pub fn open(path: &Path) -> io::Result<FileSnapshot> {
    open_bounded(path, MAX_FILE_BYTES)
}
pub(crate) fn open_bounded(path: &Path, limit: u64) -> io::Result<FileSnapshot> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::other("请选择普通 Markdown 文件；不跟随符号链接"));
    }
    if metadata.len() > limit {
        return Err(io::Error::other("文件超过 32 MB，未打开，原文件没有改动"));
    }
    let mut source = String::new();
    File::open(path)?
        .take(limit + 1)
        .read_to_string(&mut source)?;
    if source.len() as u64 > limit {
        return Err(io::Error::other("文件读取时超过 32 MB"));
    }
    Ok(FileSnapshot {
        path: fs::canonicalize(path)?,
        source: source.into(),
        created: metadata.created().ok().and_then(system_time_to_unix),
        modified: metadata.modified().ok().and_then(system_time_to_unix),
        permissions: metadata.permissions(),
        read_limit: limit,
    })
}

fn check(snapshot: &FileSnapshot) -> io::Result<()> {
    let current = open_bounded(&snapshot.path, snapshot.read_limit)?;
    if current.source != snapshot.source || current.permissions != snapshot.permissions {
        return Err(io::Error::other(
            "文件已被其他程序修改。请另存副本，避免覆盖外部更改",
        ));
    }
    Ok(())
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn write_temp(path: &Path, source: &str, permissions: Option<Permissions>) -> io::Result<Temp> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("文件路径没有目录"))?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    for _ in 0..100 {
        let name = parent.join(format!(
            ".markverse-native-{}-{}.tmp",
            std::process::id(),
            TEMP_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = match options.open(&name) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let temp = Temp(name);
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(source.as_bytes())?;
        file.sync_all()?;
        return Ok(temp);
    }
    Err(io::Error::other("无法创建用于安全保存的临时文件"))
}

pub fn save(snapshot: &FileSnapshot, source: Arc<str>) -> io::Result<FileSnapshot> {
    if snapshot.permissions.readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "文件只读；请另存副本",
        ));
    }
    check(snapshot)?;
    let temp = write_temp(&snapshot.path, &source, Some(snapshot.permissions.clone()))?;
    check(snapshot)?;
    fs::rename(&temp.0, &snapshot.path)?;
    let fresh_meta = fs::metadata(&snapshot.path).ok();
    Ok(FileSnapshot {
        path: snapshot.path.clone(),
        source,
        created: snapshot.created.or_else(|| {
            fresh_meta
                .as_ref()
                .and_then(|m| m.created().ok())
                .and_then(system_time_to_unix)
        }),
        modified: fresh_meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(system_time_to_unix)
            .or_else(|| system_time_to_unix(SystemTime::now())),
        permissions: snapshot.permissions.clone(),
        read_limit: snapshot.read_limit,
    })
}

pub fn create(path: &Path, source: Arc<str>) -> io::Result<FileSnapshot> {
    // Canonicalize the parent only: the destination must not already exist.
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("请输入文件名"))?;
    let path = fs::canonicalize(path.parent().unwrap_or(Path::new(".")))?.join(name);
    let temp = write_temp(&path, &source, None)?;
    if let Err(error) = fs::hard_link(&temp.0, &path) {
        if error.kind() == io::ErrorKind::AlreadyExists {
            return Err(io::Error::new(error.kind(), "此位置已有文件，请选择新名称"));
        }
        let mut dest = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|open_err| {
                if open_err.kind() == io::ErrorKind::AlreadyExists {
                    io::Error::new(open_err.kind(), "此位置已有文件，请选择新名称")
                } else {
                    error
                }
            })?;
        dest.write_all(source.as_bytes())?;
        dest.sync_all()?;
    }
    let meta = fs::metadata(&path)?;
    Ok(FileSnapshot {
        path,
        source,
        created: meta.created().ok().and_then(system_time_to_unix),
        modified: meta.modified().ok().and_then(system_time_to_unix),
        permissions: meta.permissions(),
        read_limit: MAX_FILE_BYTES,
    })
}

#[derive(Clone, Debug)]
pub struct FolderEntry {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub directory: bool,
    pub doc_count: usize,
}

fn is_ignored_dir(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "node_modules" | "target" | "dist" | "build" | "__pycache__" | ".git"
        )
}

fn is_markdown_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("md") || s.eq_ignore_ascii_case("markdown"))
}

/// Lists a folder recursively for MarkVerse's file shelf:
/// - Folders first, then Markdown files, sorted naturally (case-insensitive).
/// - Automatically prunes hidden/build folders and any subdirectory subtree
///   containing zero Markdown documents so the shelf stays clean and every
///   shown folder expands to real notes.
pub fn list_folder(folder: &Path) -> io::Result<Vec<FolderEntry>> {
    list_folder_with_options(folder, true)
}

pub fn list_folder_with_options(folder: &Path, prune_empty: bool) -> io::Result<Vec<FolderEntry>> {
    fn walk(
        path: &Path,
        depth: usize,
        prune_empty: bool,
        result: &mut Vec<FolderEntry>,
    ) -> io::Result<usize> {
        if depth > 8 || result.len() >= 2000 {
            return Ok(0);
        }
        let read_dir = match fs::read_dir(path) {
            Ok(rd) => rd,
            Err(_) if depth > 0 => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut dirs: Vec<(String, PathBuf)> = Vec::new();
        let mut files: Vec<(String, PathBuf)> = Vec::new();
        for entry in read_dir.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let entry_path = entry.path();
            if kind.is_dir() {
                if !is_ignored_dir(&name) {
                    dirs.push((name, entry_path));
                }
            } else if kind.is_file() && is_markdown_file(&entry_path) {
                files.push((name, entry_path));
            }
        }
        dirs.sort_by_key(|a| a.0.to_lowercase());
        files.sort_by_key(|a| a.0.to_lowercase());

        let mut total_docs = 0usize;
        for (name, dir_path) in dirs {
            if result.len() >= 2000 {
                break;
            }
            let insert_at = result.len();
            result.push(FolderEntry {
                path: dir_path.clone(),
                name,
                depth,
                directory: true,
                doc_count: 0,
            });
            let sub_docs = walk(&dir_path, depth + 1, prune_empty, result)?;
            if prune_empty && sub_docs == 0 {
                // Prune directories that contain no Markdown files anywhere inside
                result.truncate(insert_at);
            } else {
                result[insert_at].doc_count = sub_docs;
                total_docs += sub_docs;
            }
        }
        for (name, file_path) in files {
            if result.len() >= 2000 {
                break;
            }
            result.push(FolderEntry {
                path: file_path,
                name,
                depth,
                directory: false,
                doc_count: 0,
            });
            total_docs += 1;
        }
        Ok(total_docs)
    }
    let mut result = vec![];
    walk(folder, 0, prune_empty, &mut result)?;
    Ok(result)
}

/// Moves a file or directory to the OS Recycle Bin / Trash instead of permanently unlinking it.
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    if !path.try_exists()? {
        return Err(io::Error::new(io::ErrorKind::NotFound, "文件不存在"));
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = if path.is_dir() {
            "Add-Type -AssemblyName Microsoft.VisualBasic; \
             [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory(\
             $env:MV_TRASH_TARGET, 'OnlyErrorDialogs', 'SendToRecycleBin')"
        } else {
            "Add-Type -AssemblyName Microsoft.VisualBasic; \
             [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile(\
             $env:MV_TRASH_TARGET, 'OnlyErrorDialogs', 'SendToRecycleBin')"
        };
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("MV_TRASH_TARGET", display_path(path))
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(io::Error::other(if err.is_empty() {
                "无法移动到回收站".to_owned()
            } else {
                err
            }));
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;

        let output = Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "tell application \"Finder\" to delete POSIX file (item 1 of argv)",
                "-e",
                "end run",
                "--",
            ])
            .arg(path)
            .output()?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(io::Error::other(if err.is_empty() {
                "无法移动到废纸篓".to_owned()
            } else {
                err
            }));
        }
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::process::Command;

        let gio = Command::new("gio").arg("trash").arg(path).output();
        match gio {
            Ok(out) if out.status.success() => return Ok(()),
            _ => {}
        }
        let put = Command::new("trash-put").arg(path).output()?;
        if !put.status.success() {
            let err = String::from_utf8_lossy(&put.stderr).trim().to_owned();
            return Err(io::Error::other(if err.is_empty() {
                "无法移动到回收站".to_owned()
            } else {
                err
            }));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_folder_sorts_dirs_first_and_prunes_non_markdown_subdirs() {
        let root = std::env::temp_dir().join(format!(
            "markverse-folder-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("z-notes")).unwrap();
        fs::create_dir_all(root.join("a-openvpn-empty")).unwrap();
        fs::write(root.join("a-openvpn-empty/client.ovpn"), "cfg").unwrap();
        fs::write(root.join("z-notes/guide.md"), "# Guide").unwrap();
        fs::write(root.join("alpha.md"), "# Alpha").unwrap();

        let entries = list_folder(&root).unwrap();
        let _ = fs::remove_dir_all(&root);

        assert_eq!(entries.len(), 3);
        assert!(entries[0].directory);
        assert_eq!(entries[0].name, "z-notes");
        assert_eq!(entries[0].doc_count, 1);
        assert!(!entries[1].directory);
        assert_eq!(entries[1].name, "guide.md");
        assert_eq!(entries[1].depth, 1);
        assert!(!entries[2].directory);
        assert_eq!(entries[2].name, "alpha.md");
        assert_eq!(entries[2].depth, 0);
    }
}
