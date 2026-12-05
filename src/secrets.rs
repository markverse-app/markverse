//! Extensible secret storage abstraction for MarkVerse.
//!
//! Keeps sensitive credentials (S3 Secret Access Keys, AI Provider API Keys)
//! completely separate from plain `preferences.conf` so preferences remain safe
//! to inspect, back up, or share.
//!
//! - Production desktop builds use [`OsKeyringStore`] backed by the platform's
//!   native credential vault (macOS Keychain, Windows Credential Manager, or
//!   Linux Secret Service via pure-Rust `zbus`).
//! - Ephemeral `--preview` sessions and tests use [`MemorySecretStore`] and
//!   never touch the host keyring.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// Well-known secret key for the S3-compatible image storage secret access key.
pub const S3_SECRET_ACCESS_KEY: &str = "s3.secret_access_key";

/// Keyring entry name for an AI provider preset's API key (isolated per preset so
/// switching providers preserves previously saved keys).
pub fn ai_api_key_secret_name(preset_id: &str) -> String {
    format!("ai.{preset_id}.api_key")
}

/// Well-known service namespace used in the OS credential vault.
pub const KEYRING_SERVICE: &str = "MarkVerse";

/// Pluggable credential storage strategy.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str) -> Result<(), String>;

    fn has(&self, key: &str) -> bool {
        self.get(key)
            .ok()
            .flatten()
            .is_some_and(|v| !v.trim().is_empty())
    }
}

/// In-memory secret store used for `--preview` / ephemeral sessions and tests.
#[derive(Default)]
pub struct MemorySecretStore {
    entries: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        let guard = self
            .entries
            .lock()
            .map_err(|_| "密钥缓存锁异常".to_owned())?;
        Ok(guard.get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| "密钥缓存锁异常".to_owned())?;
        if value.is_empty() {
            guard.remove(key);
        } else {
            guard.insert(key.to_owned(), value.to_owned());
        }
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| "密钥缓存锁异常".to_owned())?;
        guard.remove(key);
        Ok(())
    }
}

/// Platform-native OS credential vault (`Keychain` / `Credential Manager` / `Secret Service`).
#[cfg(feature = "desktop")]
pub struct OsKeyringStore {
    service: String,
}

#[cfg(feature = "desktop")]
impl Default for OsKeyringStore {
    fn default() -> Self {
        Self::new(KEYRING_SERVICE)
    }
}

#[cfg(feature = "desktop")]
impl OsKeyringStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
}

#[cfg(feature = "desktop")]
impl SecretStore for OsKeyringStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(&self.service, key)
            .map_err(|e| format!("无法访问系统密钥链：{e}"))?;
        match entry.get_password() {
            Ok(secret) if !secret.is_empty() => Ok(Some(secret)),
            Ok(_) => Ok(None),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("读取系统密钥失败：{e}")),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        if value.is_empty() {
            return self.delete(key);
        }
        let entry = keyring::Entry::new(&self.service, key)
            .map_err(|e| format!("无法访问系统密钥链：{e}"))?;
        entry
            .set_password(value)
            .map_err(|e| format!("保存密钥到系统密钥链失败：{e}"))
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(&self.service, key)
            .map_err(|e| format!("无法访问系统密钥链：{e}"))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("删除系统密钥失败：{e}")),
        }
    }
}

/// Construct the appropriate secret store for the current runtime mode.
pub fn default_store(ephemeral: bool) -> Arc<dyn SecretStore> {
    if ephemeral {
        return Arc::new(MemorySecretStore::new());
    }
    #[cfg(feature = "desktop")]
    {
        Arc::new(OsKeyringStore::default())
    }
    #[cfg(not(feature = "desktop"))]
    {
        Arc::new(MemorySecretStore::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_secret_store_round_trip_and_delete() {
        let store = MemorySecretStore::new();
        assert_eq!(store.get(S3_SECRET_ACCESS_KEY).unwrap(), None);
        assert!(!store.has(S3_SECRET_ACCESS_KEY));

        store.set(S3_SECRET_ACCESS_KEY, "super-secret-key").unwrap();
        assert!(store.has(S3_SECRET_ACCESS_KEY));
        assert_eq!(
            store.get(S3_SECRET_ACCESS_KEY).unwrap().as_deref(),
            Some("super-secret-key")
        );

        // Empty set clears the key
        store.set(S3_SECRET_ACCESS_KEY, "").unwrap();
        assert_eq!(store.get(S3_SECRET_ACCESS_KEY).unwrap(), None);

        store.set("ai.openai", "sk-test").unwrap();
        store.delete("ai.openai").unwrap();
        assert_eq!(store.get("ai.openai").unwrap(), None);
    }
}
