//! Secure provider credential storage.
//!
//! Resolution order (see `resolve_api_key`):
//! 1. Environment variables (`OPENAI_API_KEY` / `ANTHROPIC_API_KEY` or the
//!    configured `api_key_env`) — explicit operator override, useful in CI.
//! 2. OS credential store (Windows Credential Manager / macOS Keychain /
//!    Linux Secret Service) via the `keyring` crate.
//!
//! Secrets are never written to SQLite/config files by this application and
//! are never returned by any API (presence checks return booleans only).

use std::collections::HashMap;
use std::sync::Mutex;

pub const KEYRING_SERVICE: &str = "zcode-rust";

pub trait CredentialStore: Send + Sync {
    fn get(&self, provider: &str) -> Result<Option<String>, String>;
    fn set(&self, provider: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, provider: &str) -> Result<bool, String>;
    fn describe(&self) -> &str;
}

/// In-memory store for tests and short-lived sessions.
#[derive(Default)]
pub struct MemoryCredentialStore {
    map: Mutex<HashMap<String, String>>,
}
impl CredentialStore for MemoryCredentialStore {
    fn get(&self, provider: &str) -> Result<Option<String>, String> {
        Ok(self.map.lock().unwrap().get(provider).cloned())
    }
    fn set(&self, provider: &str, secret: &str) -> Result<(), String> {
        self.map
            .lock()
            .unwrap()
            .insert(provider.to_string(), secret.to_string());
        Ok(())
    }
    fn delete(&self, provider: &str) -> Result<bool, String> {
        Ok(self.map.lock().unwrap().remove(provider).is_some())
    }
    fn describe(&self) -> &str {
        "memory"
    }
}

/// Store that refuses everything (ZCODE_CREDENTIAL_STORE=none).
pub struct NoopCredentialStore;
impl CredentialStore for NoopCredentialStore {
    fn get(&self, _provider: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn set(&self, _provider: &str, _secret: &str) -> Result<(), String> {
        Err("credential storage is disabled (ZCODE_CREDENTIAL_STORE=none)".into())
    }
    fn delete(&self, _provider: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn describe(&self) -> &str {
        "none"
    }
}

/// OS keyring-backed store (Windows Credential Manager, macOS Keychain,
/// Linux Secret Service via the `keyring` crate).
pub struct KeyringCredentialStore {
    service: String,
}
impl Default for KeyringCredentialStore {
    fn default() -> Self {
        Self {
            service: KEYRING_SERVICE.to_string(),
        }
    }
}
impl KeyringCredentialStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }
    fn entry(&self, provider: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, provider)
            .map_err(|e| format!("keyring unavailable: {e}"))
    }
}
impl CredentialStore for KeyringCredentialStore {
    fn get(&self, provider: &str) -> Result<Option<String>, String> {
        let entry = self.entry(provider)?;
        match entry.get_password() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("keyring read failed: {e}")),
        }
    }
    fn set(&self, provider: &str, secret: &str) -> Result<(), String> {
        self.entry(provider)?
            .set_password(secret)
            .map_err(|e| format!("keyring write failed: {e}"))
    }
    fn delete(&self, provider: &str) -> Result<bool, String> {
        match self.entry(provider)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(e) => Err(format!("keyring delete failed: {e}")),
        }
    }
    fn describe(&self) -> &str {
        "keyring"
    }
}

pub fn store_from_env() -> Option<std::sync::Arc<dyn CredentialStore>> {
    match std::env::var("ZCODE_CREDENTIAL_STORE")
        .unwrap_or_default()
        .as_str()
    {
        "memory" => Some(std::sync::Arc::new(MemoryCredentialStore::default())),
        "none" => Some(std::sync::Arc::new(NoopCredentialStore)),
        _ => Some(std::sync::Arc::new(KeyringCredentialStore::default())),
    }
}

pub fn provider_user(kind: zcode_core::ProviderKind) -> Option<&'static str> {
    match kind {
        zcode_core::ProviderKind::OpenAi => Some("openai"),
        zcode_core::ProviderKind::Anthropic => Some("anthropic"),
        zcode_core::ProviderKind::Mock => None,
    }
}

/// Env first (operator override), then the credential store. Never logs.
pub fn resolve_api_key(
    cfg: &zcode_core::AppConfig,
    store: Option<&dyn CredentialStore>,
) -> Option<String> {
    if let Some(k) = cfg.api_key() {
        return Some(k);
    }
    let user = provider_user(cfg.provider)?;
    store.and_then(|s| s.get(user).ok()).flatten()
}

pub fn credential_present(
    cfg: &zcode_core::AppConfig,
    store: Option<&dyn CredentialStore>,
) -> bool {
    resolve_api_key(cfg, store).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_store_roundtrip() {
        let s = MemoryCredentialStore::default();
        assert!(s.get("openai").unwrap().is_none());
        s.set("openai", "sk-test-value").unwrap();
        assert_eq!(s.get("openai").unwrap().as_deref(), Some("sk-test-value"));
        assert!(s.delete("openai").unwrap());
        assert!(!s.delete("openai").unwrap());
    }
    #[test]
    fn resolve_env_wins_over_store() {
        let mem = MemoryCredentialStore::default();
        mem.set("openai", "from-keyring").unwrap();
        let dir = std::env::temp_dir();
        let mut cfg = zcode_core::AppConfig::new(dir);
        cfg.provider = zcode_core::ProviderKind::OpenAi;
        cfg.api_key_env = "ZCODE_TEST_KEY_DOES_NOT_EXIST_XYZ".into();
        // env absent -> store value used
        assert_eq!(
            resolve_api_key(&cfg, Some(&mem)).as_deref(),
            Some("from-keyring")
        );
        // env present -> env wins
        std::env::set_var("ZCODE_TEST_KEY_DOES_NOT_EXIST_XYZ", "from-env");
        let got = resolve_api_key(&cfg, Some(&mem));
        std::env::remove_var("ZCODE_TEST_KEY_DOES_NOT_EXIST_XYZ");
        assert_eq!(got.as_deref(), Some("from-env"));
        // mock provider never resolves a key
        cfg.provider = zcode_core::ProviderKind::Mock;
        assert!(resolve_api_key(&cfg, Some(&mem)).is_none());
    }
    #[test]
    fn keyring_roundtrip_when_enabled() {
        if std::env::var("ZCODE_TEST_KEYRING").is_err() {
            eprintln!("skipping keyring test (set ZCODE_TEST_KEYRING=1 to enable)");
            return;
        }
        let s = KeyringCredentialStore::new("zcode-rust-test");
        let _ = s.delete("openai");
        s.set("openai", "sk-keyring-test").expect("keyring set");
        assert_eq!(s.get("openai").unwrap().as_deref(), Some("sk-keyring-test"));
        assert!(s.delete("openai").unwrap());
    }
}
