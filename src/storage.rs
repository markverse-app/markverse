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

/// Join a relative path (which may contain `/` separators, `.`, or `..`) onto
/// `base`, normalizing components so Windows verbatim (`\\?\`) base directories
/// produced by `fs::canonicalize` resolve relative links like `./assets/pic.png`
/// properly instead of failing Win32 path lookup.
pub fn join_relative_path(base: &Path, rel: &Path) -> PathBuf {
    use std::path::Component;
    if rel.is_absolute() {
        return rel.to_path_buf();
    }
    let mut out = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
            Component::RootDir | Component::Prefix(_) => return rel.to_path_buf(),
        }
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileEncoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Gb18030,
}

impl FileEncoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Gb18030 => "GB18030",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FileSnapshot {
    pub path: PathBuf,
    pub source: Arc<str>,
    pub encoding: FileEncoding,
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
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("文件读取时超过 32 MB"));
    }
    let (source, encoding) = decode_text_bytes(&bytes)?;
    Ok(FileSnapshot {
        path: fs::canonicalize(path)?,
        source: source.into(),
        encoding,
        created: metadata.created().ok().and_then(system_time_to_unix),
        modified: metadata.modified().ok().and_then(system_time_to_unix),
        permissions: metadata.permissions(),
        read_limit: limit,
    })
}

/// Decode a Markdown file's raw bytes into UTF-8 text and its detected encoding.
///
/// Supports:
/// - UTF-8 (with or without leading BOM)
/// - UTF-16 LE / UTF-16 BE (with BOM)
/// - GB18030 / GBK / GB2312 (common Chinese Windows ANSI encoding)
///
/// Rejects binary files (NUL bytes without UTF-16 BOM) and undecodable byte streams.
fn decode_text_bytes(bytes: &[u8]) -> io::Result<(String, FileEncoding)> {
    // 1. UTF-16 LE / UTF-16 BE with BOM (must precede NUL-byte binary check
    //    because UTF-16 naturally contains 0x00 bytes for ASCII characters).
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        if let Some(decoded) =
            encoding_rs::UTF_16LE.decode_without_bom_handling_and_without_replacement(rest)
        {
            return Ok((decoded.into_owned(), FileEncoding::Utf16Le));
        }
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF])
        && let Some(decoded) =
            encoding_rs::UTF_16BE.decode_without_bom_handling_and_without_replacement(rest)
    {
        return Ok((decoded.into_owned(), FileEncoding::Utf16Be));
    }

    // 2. Reject binary files (NUL bytes in the leading 8 KiB).
    let probe_len = bytes.len().min(8192);
    if bytes[..probe_len].contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "文件包含二进制数据，无法作为 Markdown 文档打开",
        ));
    }

    // 3. Fast path: valid UTF-8 (preserved byte-for-byte, including any leading BOM).
    if let Ok(text) = std::str::from_utf8(bytes) {
        let enc = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            FileEncoding::Utf8Bom
        } else {
            FileEncoding::Utf8
        };
        return Ok((text.to_owned(), enc));
    }

    // 4. Strict GB18030 (superset of GBK / GB2312).
    if let Some(decoded) =
        encoding_rs::GB18030.decode_without_bom_handling_and_without_replacement(bytes)
    {
        return Ok((decoded.into_owned(), FileEncoding::Gb18030));
    }

    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "文件编码不受支持或包含无法解析的二进制数据（支持 UTF-8 / UTF-16 / GBK / GB18030）",
    ))
}

fn encode_text_bytes(source: &str, encoding: FileEncoding) -> Vec<u8> {
    match encoding {
        FileEncoding::Utf8 => source.as_bytes().to_vec(),
        FileEncoding::Utf8Bom => {
            if source.starts_with('\u{FEFF}') {
                source.as_bytes().to_vec()
            } else {
                let mut out = Vec::with_capacity(3 + source.len());
                out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
                out.extend_from_slice(source.as_bytes());
                out
            }
        }
        FileEncoding::Utf16Le => {
            let mut out = Vec::with_capacity(2 + source.len() * 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for u in source.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        FileEncoding::Utf16Be => {
            let mut out = Vec::with_capacity(2 + source.len() * 2);
            out.extend_from_slice(&[0xFE, 0xFF]);
            for u in source.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
        FileEncoding::Gb18030 => {
            let (encoded, _, _) = encoding_rs::GB18030.encode(source);
            encoded.into_owned()
        }
    }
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

fn write_temp(path: &Path, bytes: &[u8], permissions: Option<Permissions>) -> io::Result<Temp> {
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
        file.write_all(bytes)?;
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
    let encoded = encode_text_bytes(&source, snapshot.encoding);
    let temp = write_temp(&snapshot.path, &encoded, Some(snapshot.permissions.clone()))?;
    check(snapshot)?;
    fs::rename(&temp.0, &snapshot.path)?;
    let fresh_meta = fs::metadata(&snapshot.path).ok();
    Ok(FileSnapshot {
        path: snapshot.path.clone(),
        source,
        encoding: snapshot.encoding,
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
    let temp = write_temp(&path, source.as_bytes(), None)?;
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
        encoding: FileEncoding::Utf8,
        created: meta.created().ok().and_then(system_time_to_unix),
        modified: meta.modified().ok().and_then(system_time_to_unix),
        permissions: meta.permissions(),
        read_limit: MAX_FILE_BYTES,
    })
}

/// Atomic Save-As write used after the OS file dialog has explicitly confirmed
/// replacing any existing destination file. Refuses directories, symlinks, and
/// read-only destinations.
pub fn save_as(path: &Path, source: Arc<str>) -> io::Result<FileSnapshot> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("请输入文件名"))?;
    let path = fs::canonicalize(path.parent().unwrap_or(Path::new(".")))?.join(name);
    let existing_perms = match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if !meta.is_file() {
                return Err(io::Error::other(
                    "请选择普通 Markdown 文件；不覆盖目录或符号链接",
                ));
            }
            if meta.permissions().readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "目标文件为只读，无法替换",
                ));
            }
            Some(meta.permissions())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let temp = write_temp(&path, source.as_bytes(), existing_perms)?;
    fs::rename(&temp.0, &path)?;
    let meta = fs::metadata(&path)?;
    Ok(FileSnapshot {
        path,
        source,
        encoding: FileEncoding::Utf8,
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

fn is_ignored_dir(name: &str, show_hidden: bool) -> bool {
    matches!(
        name,
        "node_modules" | "target" | "dist" | "build" | "__pycache__" | ".git" | ".svn" | ".hg"
    ) || (!show_hidden && name.starts_with('.'))
}

fn is_markdown_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("md") || s.eq_ignore_ascii_case("markdown"))
}

/// Move a tree document without replacing an existing entry, even if another
/// process creates it during the drop. Never fall back to a clobbering rename.
pub fn move_document(root: &Path, source: &Path, folder: &Path) -> io::Result<PathBuf> {
    let root = fs::canonicalize(root)?;
    let folder = fs::canonicalize(folder)?;
    if !source.symlink_metadata()?.is_file() || !is_markdown_file(source) || !folder.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let source = fs::canonicalize(source)?;
    if !source.starts_with(&root) || !folder.starts_with(&root) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let target = folder.join(source.file_name().ok_or(io::ErrorKind::InvalidInput)?);
    if source != target {
        fs::hard_link(&source, &target)?;
        if let Err(error) = fs::remove_file(&source) {
            fs::remove_file(&target)?;
            return Err(error);
        }
    }
    Ok(target)
}

/// Lists a folder recursively for MarkVerse's file shelf:
/// - Folders first, then Markdown files, sorted naturally (case-insensitive).
/// - Automatically prunes hidden/build folders (unless `show_hidden` is enabled)
///   and any subdirectory subtree containing zero Markdown documents so the shelf
///   stays clean and every shown folder expands to real notes.
pub fn list_folder(folder: &Path) -> io::Result<Vec<FolderEntry>> {
    list_folder_with_options(folder, true, false)
}

pub fn list_folder_with_options(
    folder: &Path,
    prune_empty: bool,
    show_hidden: bool,
) -> io::Result<Vec<FolderEntry>> {
    fn walk(
        path: &Path,
        depth: usize,
        prune_empty: bool,
        show_hidden: bool,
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
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            let entry_path = entry.path();
            if kind.is_dir() {
                if !is_ignored_dir(&name, show_hidden) {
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
            let sub_docs = walk(&dir_path, depth + 1, prune_empty, show_hidden, result)?;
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
    walk(folder, 0, prune_empty, show_hidden, &mut result)?;
    Ok(result)
}

/// Moves a file or directory to the OS Recycle Bin / Trash instead of permanently unlinking it.
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    if !path.try_exists()? {
        return Err(io::Error::new(io::ErrorKind::NotFound, "文件不存在"));
    }

    #[cfg(all(target_os = "windows", feature = "desktop"))]
    {
        markverse_win_jumplist::move_to_trash(path).map_err(io::Error::other)
    }

    #[cfg(all(target_os = "windows", not(feature = "desktop")))]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let clean_target = display_path(path).replace('/', "\\");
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
            .env("MV_TRASH_TARGET", clean_target)
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if !output.status.success() {
            let err = match std::str::from_utf8(&output.stderr) {
                Ok(s) => s.trim().to_owned(),
                Err(_) => encoding_rs::GBK.decode(&output.stderr).0.trim().to_owned(),
            };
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
    fn tree_move_preserves_bytes_and_never_replaces_another_document() {
        let root = std::env::temp_dir().join(format!(
            "markverse-move-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let folder = root.join("归档");
        fs::create_dir_all(&folder).unwrap();
        let source = root.join("笔记.md");
        let target = folder.join("笔记.md");
        fs::write(&source, b"# draft\r\n").unwrap();
        fs::write(&target, b"existing").unwrap();
        assert_eq!(
            move_document(&root, &source, &folder).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&target).unwrap(), b"existing");
        assert!(move_document(&root, &source, root.parent().unwrap()).is_err());
        fs::remove_file(&target).unwrap();
        let moved = move_document(&root, &source, &folder).unwrap();
        assert!(!source.exists());
        assert_eq!(moved, fs::canonicalize(&target).unwrap());
        move_document(&root, &moved, &root).unwrap();
        assert!(!target.exists());
        assert_eq!(fs::read(&source).unwrap(), b"# draft\r\n");
        fs::remove_dir_all(root).unwrap();
    }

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

    #[test]
    fn decodes_utf8_bom_utf16_and_gbk_while_rejecting_binary() {
        // UTF-8 with BOM is preserved byte-for-byte.
        let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
        utf8_bom.extend_from_slice("# 标题\n正文".as_bytes());
        assert_eq!(
            decode_text_bytes(&utf8_bom).unwrap(),
            ("\u{FEFF}# 标题\n正文".into(), FileEncoding::Utf8Bom)
        );

        // UTF-16 LE with BOM (common Windows Notepad / PowerShell output).
        let mut utf16_le = vec![0xFF, 0xFE];
        for u in "# 你好\r\n世界".encode_utf16() {
            utf16_le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(
            decode_text_bytes(&utf16_le).unwrap(),
            ("# 你好\r\n世界".into(), FileEncoding::Utf16Le)
        );

        // UTF-16 BE with BOM.
        let mut utf16_be = vec![0xFE, 0xFF];
        for u in "# Hello".encode_utf16() {
            utf16_be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(
            decode_text_bytes(&utf16_be).unwrap(),
            ("# Hello".into(), FileEncoding::Utf16Be)
        );

        // GBK / GB18030 Chinese Markdown.
        let (gbk_bytes, _, had_err) = encoding_rs::GB18030.encode("# 中文文档\r\n这是 GBK 编码。");
        assert!(!had_err);
        assert_eq!(
            decode_text_bytes(&gbk_bytes).unwrap(),
            (
                "# 中文文档\r\n这是 GBK 编码。".into(),
                FileEncoding::Gb18030
            )
        );

        // Binary / invalid bytes are cleanly rejected.
        assert!(decode_text_bytes(&[0xFF]).is_err());
        assert!(decode_text_bytes(b"PNG\x00\x01\x02binary").is_err());
    }

    #[test]
    fn save_preserves_utf8_bom_utf16_and_gb18030_encodings() {
        let dir = std::env::temp_dir().join(format!("markverse-enc-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);

        // UTF-8 BOM round-trip even if edited text omits leading \u{FEFF}
        let p_bom = dir.join("bom.md");
        let mut raw_bom = vec![0xEF, 0xBB, 0xBF];
        raw_bom.extend_from_slice("old".as_bytes());
        fs::write(&p_bom, &raw_bom).unwrap();
        let snap = open(&p_bom).unwrap();
        assert_eq!(snap.encoding, FileEncoding::Utf8Bom);
        save(&snap, Arc::from("updated")).unwrap();
        let after = fs::read(&p_bom).unwrap();
        assert!(after.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(&after[3..], b"updated");

        // UTF-16 LE round-trip
        let p_u16 = dir.join("u16.md");
        let raw_u16 = encode_text_bytes("你好", FileEncoding::Utf16Le);
        fs::write(&p_u16, &raw_u16).unwrap();
        let snap = open(&p_u16).unwrap();
        assert_eq!(snap.encoding, FileEncoding::Utf16Le);
        save(&snap, Arc::from("世界")).unwrap();
        let after = fs::read(&p_u16).unwrap();
        assert!(after.starts_with(&[0xFF, 0xFE]));
        assert_eq!(
            decode_text_bytes(&after).unwrap(),
            ("世界".into(), FileEncoding::Utf16Le)
        );

        // GB18030 round-trip
        let p_gbk = dir.join("gbk.md");
        let raw_gbk = encode_text_bytes("中文初稿", FileEncoding::Gb18030);
        fs::write(&p_gbk, &raw_gbk).unwrap();
        let snap = open(&p_gbk).unwrap();
        assert_eq!(snap.encoding, FileEncoding::Gb18030);
        save(&snap, Arc::from("中文修改")).unwrap();
        let after = fs::read(&p_gbk).unwrap();
        assert!(
            std::str::from_utf8(&after).is_err(),
            "must stay GB18030, not UTF-8"
        );
        assert_eq!(
            decode_text_bytes(&after).unwrap(),
            ("中文修改".into(), FileEncoding::Gb18030)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_as_creates_new_and_atomically_replaces_existing_file() {
        let dir =
            std::env::temp_dir().join(format!("markverse-save-as-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let target = dir.join("doc.md");
        let _ = fs::remove_file(&target);

        let first = save_as(&target, Arc::from("# v1\n")).unwrap();
        assert_eq!(first.source.as_ref(), "# v1\n");

        // Programmatic `create` still refuses to overwrite existing files.
        assert!(create(&target, Arc::from("# blocked\n")).is_err());

        // Explicit `save_as` atomically replaces the existing file.
        let replaced = save_as(&target, Arc::from("# v2\n")).unwrap();
        assert_eq!(replaced.source.as_ref(), "# v2\n");
        assert_eq!(fs::read_to_string(&target).unwrap(), "# v2\n");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_folder_respects_show_hidden_and_still_ignores_git_and_non_md() {
        let dir =
            std::env::temp_dir().join(format!("markverse-hidden-dir-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".agents")).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join(".empty")).unwrap();
        fs::write(dir.join(".agents").join("SKILL.md"), "# Skill\n").unwrap();
        fs::write(dir.join(".git").join("notes.md"), "# Ignored\n").unwrap();
        fs::write(dir.join(".env"), "SECRET=1\n").unwrap();
        fs::write(dir.join("README.md"), "# Root\n").unwrap();

        let hidden_off = list_folder_with_options(&dir, true, false).unwrap();
        assert!(hidden_off.iter().any(|e| e.name == "README.md"));
        assert!(!hidden_off.iter().any(|e| e.name == ".agents"));
        assert!(!hidden_off.iter().any(|e| e.name == "SKILL.md"));

        let hidden_on = list_folder_with_options(&dir, true, true).unwrap();
        assert!(hidden_on.iter().any(|e| e.directory && e.name == ".agents"));
        assert!(
            hidden_on
                .iter()
                .any(|e| !e.directory && e.name == "SKILL.md")
        );
        assert!(!hidden_on.iter().any(|e| e.name == ".git"));
        assert!(!hidden_on.iter().any(|e| e.name == ".env"));
        // `.empty` has no Markdown files, so `prune_empty = true` still prunes it.
        assert!(!hidden_on.iter().any(|e| e.name == ".empty"));

        let _ = fs::remove_dir_all(&dir);
    }
}
