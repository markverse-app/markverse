//! Versioned recovery journal. Never writes the user's document paths.
use crate::storage::{self, FileSnapshot};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const MAX_BYTES: usize = 64 * 1024 * 1024;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub original: String,
    #[serde(default, rename = "bufferVersion")]
    pub revision: u64,
    #[serde(default)]
    pub anchor: usize,
    #[serde(default)]
    pub head: usize,
    #[serde(default, rename = "scrollY")]
    pub scroll: f32,
    #[serde(default, rename = "sourceMode")]
    pub source_mode: bool,
    #[serde(default)]
    pub reading: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub schema: u8,
    #[serde(default, deserialize_with = "null_vec")]
    pub documents: Vec<Draft>,
    #[serde(default)]
    pub active: String,
    #[serde(default, deserialize_with = "null_vec")]
    pub recent: Vec<String>,
    #[serde(
        default,
        deserialize_with = "null_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub recent_viewed_at: BTreeMap<String, i64>,
    #[serde(default)]
    pub folder: String,
    #[serde(default = "yes")]
    pub sidebar: bool,
    #[serde(default)]
    pub outline: bool,
    #[serde(default)]
    pub reading: bool,
    #[serde(default, rename = "sourceMode")]
    pub source_mode: bool,
}
fn yes() -> bool {
    true
}
fn null_vec<'de, D, T>(de: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(de)?.unwrap_or_default())
}
fn null_map<'de, D, K, V>(de: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: Ord + Deserialize<'de>,
    V: Deserialize<'de>,
{
    Ok(Option::<BTreeMap<K, V>>::deserialize(de)?.unwrap_or_default())
}
impl Default for Session {
    fn default() -> Self {
        Self {
            schema: 2,
            documents: vec![],
            active: String::new(),
            recent: vec![],
            recent_viewed_at: BTreeMap::new(),
            folder: String::new(),
            sidebar: true,
            outline: false,
            reading: false,
            source_mode: false,
        }
    }
}
impl Session {
    pub fn parse(source: &str) -> io::Result<Self> {
        if source.len() > MAX_BYTES {
            return Err(io::Error::other("恢复文件超过 64 MiB，已保留原文件"));
        }
        let mut state: Self = serde_json::from_str(source).map_err(io::Error::other)?;
        if state.schema == 1 {
            for doc in &mut state.documents {
                doc.source_mode = state.source_mode;
                doc.reading = state.reading;
            }
            state.schema = 2;
        }
        state.validate()?;
        Ok(state)
    }
    pub fn validate(&self) -> io::Result<()> {
        if self.schema != 2 {
            return Err(io::Error::other("不支持的恢复版本，已保留原文件"));
        }
        if self.documents.len() > 100 || self.recent.len() > 20 || self.recent_viewed_at.len() > 20
        {
            return Err(io::Error::other("恢复最多支持 100 篇文档和 20 个最近路径"));
        }
        if self.folder.contains('\0')
            || self.recent.iter().any(|p| p.is_empty() || p.contains('\0'))
            || self
                .recent_viewed_at
                .iter()
                .any(|(p, &ts)| p.is_empty() || p.contains('\0') || ts <= 0)
        {
            return Err(io::Error::other("恢复路径无效，已保留原文件"));
        }
        let mut ids = HashSet::new();
        let mut paths = HashSet::new();
        let mut bytes = 0usize;
        for doc in &self.documents {
            bytes = bytes
                .saturating_add(doc.source.len())
                .saturating_add(doc.original.len());
            if doc.id.is_empty()
                || doc.name.is_empty()
                || !ids.insert(&doc.id)
                || (!doc.path.is_empty() && !paths.insert(&doc.path))
                || !doc.scroll.is_finite()
                || doc.scroll < 0.
                || doc.path.contains('\0')
            {
                return Err(io::Error::other("恢复数据无效，已保留原文件"));
            }
            if doc.dirty
                && (!doc.source.is_char_boundary(doc.anchor)
                    || !doc.source.is_char_boundary(doc.head))
            {
                return Err(io::Error::other("恢复光标不是有效文字边界"));
            }
        }
        if bytes > MAX_BYTES {
            return Err(io::Error::other("草稿超过 64 MiB，请先保存文档"));
        }
        Ok(())
    }
    pub fn encode(&self) -> io::Result<Arc<str>> {
        self.validate()?;
        let data = serde_json::to_string(self).map_err(io::Error::other)?;
        if data.len() > MAX_BYTES {
            return Err(io::Error::other("恢复文件超过 64 MiB，旧草稿未覆盖"));
        }
        Ok(data.into())
    }
}
pub struct Journal {
    path: PathBuf,
    snapshot: Option<FileSnapshot>,
}
/// Serializes idle and shutdown checkpoints. An older worker can never restore
/// an obsolete snapshot after a newer checkpoint has reached disk.
pub struct OrderedJournal {
    journal: Option<Journal>,
    generation: Option<u64>,
}
impl OrderedJournal {
    pub fn new(journal: Journal) -> Self {
        Self {
            journal: Some(journal),
            generation: None,
        }
    }
    pub fn write(&mut self, generation: u64, state: Session) -> io::Result<()> {
        if self.generation.is_some_and(|saved| saved >= generation) {
            return Ok(());
        }
        let journal = self
            .journal
            .take()
            .expect("journal returned after every write");
        match journal.write(state) {
            Ok(journal) => {
                self.journal = Some(journal);
                self.generation = Some(generation);
                Ok(())
            }
            Err((journal, error)) => {
                self.journal = Some(journal);
                Err(error)
            }
        }
    }
    /// Re-sync the journal's on-disk snapshot when the user explicitly retries
    /// a failed checkpoint. Refuses to adopt corrupt or unknown-schema files so
    /// foreign journals are never overwritten.
    pub fn refresh_if_valid(&mut self) -> io::Result<()> {
        let journal = self
            .journal
            .as_mut()
            .expect("journal returned after every write");
        journal.refresh_if_valid()
    }
}
impl Journal {
    /// Read the previous known data location only on first use. Subsequent
    /// checkpoints target the new path; the original is never renamed/deleted.
    pub fn load_with_fallback(
        path: PathBuf,
        previous: Option<PathBuf>,
    ) -> io::Result<(Self, Session)> {
        let (journal, state) = Self::load(path)?;
        if journal.snapshot.is_none()
            && let Some(previous) = previous
        {
            match storage::open_bounded(&previous, MAX_BYTES as u64) {
                Ok(snapshot) => return Ok((journal, Session::parse(&snapshot.source)?)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok((journal, state))
    }
    pub fn load(path: PathBuf) -> io::Result<(Self, Session)> {
        match storage::open_bounded(&path, MAX_BYTES as u64) {
            Ok(snapshot) => {
                let state = Session::parse(&snapshot.source)?;
                Ok((
                    Self {
                        path,
                        snapshot: Some(snapshot),
                    },
                    state,
                ))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((
                Self {
                    path,
                    snapshot: None,
                },
                Session::default(),
            )),
            Err(e) => Err(e),
        }
    }
    pub fn refresh_if_valid(&mut self) -> io::Result<()> {
        match storage::open_bounded(&self.path, MAX_BYTES as u64) {
            Ok(snapshot) => {
                Session::parse(&snapshot.source)?;
                self.snapshot = Some(snapshot);
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.snapshot = None;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
    pub fn write(mut self, state: Session) -> Result<Self, (Self, io::Error)> {
        let result = (|| {
            let data = state.encode()?;
            if let Some(parent) = self.path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    io::Error::new(
                        e.kind(),
                        format!(
                            "create_dir_all '{}' failed: {e}",
                            crate::storage::display_path(parent)
                        ),
                    )
                })?;
            }
            let write_res = if let Some(snapshot) = &self.snapshot {
                storage::save(snapshot, data)
            } else {
                storage::create(&self.path, data).map(|snap| snap.with_read_limit(MAX_BYTES as u64))
            };
            write_res.map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!(
                        "write '{}' failed: {e}",
                        crate::storage::display_path(&self.path)
                    ),
                )
            })
        })();
        match result {
            Ok(snapshot) => {
                self.snapshot = Some(snapshot);
                Ok(self)
            }
            Err(error) => Err((self, error)),
        }
    }
}
pub struct Restored {
    pub draft: Draft,
    pub file: Option<FileSnapshot>,
    pub conflict: bool,
}
pub fn restore(draft: Draft) -> Restored {
    let file = if draft.path.is_empty() {
        None
    } else {
        storage::open(Path::new(&draft.path)).ok()
    };
    let conflict = !draft.path.is_empty()
        && file
            .as_ref()
            .is_none_or(|f| draft.dirty && f.source.as_ref() != draft.original);
    let mut draft = draft;
    if let Some(file) = &file {
        draft.path = file.path.to_string_lossy().into_owned();
    }
    if !draft.dirty
        && let Some(file) = &file
    {
        draft.source = file.source.to_string();
        draft.original = draft.source.clone();
    }
    // A changed/missing destination cannot be saved until the user explicitly
    // chooses a new path. Retaining the buffer never grants overwrite consent.
    Restored {
        draft,
        file: if conflict { None } else { file },
        conflict,
    }
}
pub fn path() -> Option<PathBuf> {
    crate::preferences::path().and_then(|p| p.parent().map(|p| p.join("session.json")))
}

/// Legacy MarkGo session path checked read-only when upgrading to MarkVerse.
pub fn legacy_path() -> Option<PathBuf> {
    crate::preferences::legacy_path().and_then(|p| p.parent().map(|p| p.join("session.json")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_viewed_at_round_trips_and_remains_backward_compatible() {
        let legacy = r#"{"schema":2,"documents":[],"active":"","recent":["/notes/a.md"],"folder":"","sidebar":true,"outline":false}"#;
        let parsed = Session::parse(legacy).unwrap();
        assert_eq!(parsed.recent, vec!["/notes/a.md"]);
        assert!(parsed.recent_viewed_at.is_empty());

        let mut with_ts = parsed;
        with_ts
            .recent_viewed_at
            .insert("/notes/a.md".into(), 1_765_000_000);
        let encoded = with_ts.encode().unwrap();
        let decoded = Session::parse(&encoded).unwrap();
        assert_eq!(
            decoded.recent_viewed_at.get("/notes/a.md"),
            Some(&1_765_000_000)
        );

        let zh = crate::i18n::t(crate::preferences::UiLanguage::ZhCn);
        assert_eq!(zh.recent_relative_time(1_000, 1_030), "刚刚");
        assert_eq!(zh.recent_relative_time(1_000, 1_900), "15分前");
        assert_eq!(zh.recent_relative_time(1_000, 11_800), "3小时前");
        let en = crate::i18n::t(crate::preferences::UiLanguage::En);
        assert_eq!(en.recent_relative_time(1_000, 1_030), "now");
        assert_eq!(en.recent_relative_time(1_000, 1_900), "15m");
        assert_eq!(en.recent_relative_time(1_000, 11_800), "3h");
    }
}
