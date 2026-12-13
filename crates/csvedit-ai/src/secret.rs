//! API keys: only in the OS keychain (or memory in tests). Never in files, logs, errors or Debug output.
use crate::error::{AiError, Result};
use crate::ProviderKind;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: &str) -> Self {
        Secret(s.trim().to_string())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
    /// What the UI may show: `************a4f2` (last 4 chars only; fully hidden when the key is short).
    pub fn hint(&self) -> String {
        let n = self.0.chars().count();
        if n < 12 {
            return "*".repeat(n);
        }
        format!("{}{}", "*".repeat(12), self.0.chars().skip(n - 4).collect::<String>())
    }
}
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

pub trait KeyStore: Send + Sync {
    fn get(&self, p: ProviderKind) -> Result<Option<Secret>>;
    fn set(&self, p: ProviderKind, key: Secret) -> Result<()>;
    fn delete(&self, p: ProviderKind) -> Result<()>;
}

/// In-memory store (tests, and sessions where the user declines the keychain).
#[derive(Default)]
pub struct MemoryKeyStore(Mutex<HashMap<ProviderKind, String>>);

impl MemoryKeyStore {
    pub fn put(&self, p: ProviderKind, key: &str) {
        self.0.lock().unwrap().insert(p, key.to_string());
    }
}
impl std::fmt::Debug for MemoryKeyStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MemoryKeyStore(***)")
    }
}
impl KeyStore for MemoryKeyStore {
    fn get(&self, p: ProviderKind) -> Result<Option<Secret>> {
        Ok(self.0.lock().unwrap().get(&p).map(|k| Secret::new(k)))
    }
    fn set(&self, p: ProviderKind, key: Secret) -> Result<()> {
        self.0.lock().unwrap().insert(p, key.expose().to_string());
        Ok(())
    }
    fn delete(&self, p: ProviderKind) -> Result<()> {
        self.0.lock().unwrap().remove(&p);
        Ok(())
    }
}

/// The OS keychain (macOS Keychain, Windows Credential Manager, Secret Service).
#[derive(Debug, Default)]
pub struct KeychainStore;

impl KeychainStore {
    const SERVICE: &'static str = "csvedit-ai";
    fn entry(p: ProviderKind) -> Result<keyring::Entry> {
        keyring::Entry::new(Self::SERVICE, p.as_str()).map_err(|e| AiError::KeyStore(e.to_string()))
    }
}
impl KeyStore for KeychainStore {
    fn get(&self, p: ProviderKind) -> Result<Option<Secret>> {
        match Self::entry(p)?.get_password() {
            Ok(k) => Ok(Some(Secret::new(&k))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AiError::KeyStore(e.to_string())),
        }
    }
    fn set(&self, p: ProviderKind, key: Secret) -> Result<()> {
        Self::entry(p)?.set_password(key.expose()).map_err(|e| AiError::KeyStore(e.to_string()))
    }
    fn delete(&self, p: ProviderKind) -> Result<()> {
        match Self::entry(p)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AiError::KeyStore(e.to_string())),
        }
    }
}

/// Remove the key and anything shaped like a key from a message shown to the user or logged.
pub fn scrub(msg: &str, key: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static KEYLIKE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:sk|key|pk|rk)-[A-Za-z0-9_\-]{8,}").unwrap());
    let mut s = msg.to_string();
    if !key.is_empty() {
        s = s.replace(key, "***");
    }
    KEYLIKE.replace_all(&s, "***").into_owned()
}
