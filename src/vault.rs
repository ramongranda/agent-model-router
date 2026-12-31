use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::IsTerminal;
use zeroize::Zeroizing;

pub type Secret = Zeroizing<String>;

const KEYRING_SERVICE: &str = "agent-memory-kit";
const KEYRING_PROFILE: &str = "agent-model-router";

/// Deterministic credential handle compatible with `amk-vault`'s length-prefixed
/// SHA-256 key derivation (`profile`, `service`, `endpoint`, `account`).
#[derive(Debug, Clone)]
pub struct VaultEntry {
    id: String,
}

// The Linux Secret Service adapter runs its own Tokio runtime. Keep synchronous
// keyring operations outside any caller runtime, including current-thread tests.
fn keyring_call<T: Send>(op: impl FnOnce() -> Result<T, String> + Send) -> Result<T, String> {
    if cfg!(target_os = "linux") && tokio::runtime::Handle::try_current().is_ok() {
        return std::thread::scope(|scope| {
            scope
                .spawn(op)
                .join()
                .map_err(|_| "keyring worker failed".to_string())?
        });
    }
    op()
}

impl VaultEntry {
    pub fn new(provider: &str, endpoint: &str, account: &str) -> Self {
        let mut hash = Sha256::new();
        for field in [KEYRING_PROFILE, provider, endpoint, account] {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        Self {
            id: format!("vault-v1:{:x}", hash.finalize()),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn prompt(label: &str) -> Result<Secret, String> {
        if !std::io::stdin().is_terminal() {
            return Err("private interactive terminal required to enter credentials".to_string());
        }
        let secret = Zeroizing::new(
            rpassword::prompt_password(format!("{label} (hidden): "))
                .map_err(|e| format!("terminal unavailable: {e}"))?,
        );
        validate_secret(&secret)?;
        Ok(secret)
    }

    pub fn load(&self) -> Result<Option<Secret>, String> {
        keyring_call(|| {
            let entry = keyring::Entry::new(KEYRING_SERVICE, &self.id)
                .map_err(|e| format!("keyring unavailable: {e}"))?;
            match entry.get_password() {
                Ok(pw) => Ok(Some(Zeroizing::new(pw))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(format!("keyring read failed: {e}")),
            }
        })
    }

    pub fn save(&self, value: &str) -> Result<(), String> {
        validate_secret(value)?;
        keyring_call(|| {
            let entry = keyring::Entry::new(KEYRING_SERVICE, &self.id)
                .map_err(|e| format!("keyring unavailable: {e}"))?;
            entry
                .set_password(value)
                .map_err(|e| format!("keyring write failed: {e}"))
        })
    }

    pub fn remove(&self) -> Result<bool, String> {
        keyring_call(|| {
            let entry = keyring::Entry::new(KEYRING_SERVICE, &self.id)
                .map_err(|e| format!("keyring unavailable: {e}"))?;
            match entry.delete_credential() {
                Ok(()) => Ok(true),
                Err(keyring::Error::NoEntry) => Ok(false),
                Err(e) => Err(format!("keyring delete failed: {e}")),
            }
        })
    }

    pub fn probe_keyring() -> Result<(), String> {
        let probe = Self::new("doctor", "https://probe.invalid", "default");
        let _ = probe.load()?;
        Ok(())
    }
}

pub fn validate_secret(value: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        Err("credential cannot be empty or contain control characters".to_string())
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMode {
    Keyring,
    Env,
    Local,
    None,
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn secret_service_runs_outside_tokio() {
        assert!(
            super::keyring_call(|| Ok(tokio::runtime::Handle::try_current().is_err())).unwrap()
        );
    }

    use super::*;

    #[test]
    fn entry_id_is_deterministic_and_scoped() {
        let a = VaultEntry::new("openai", "https://api.openai.com/v1", "default");
        let b = VaultEntry::new("openai", "https://api.openai.com/v1", "default");
        let c = VaultEntry::new("gemini", "https://api.openai.com/v1", "default");
        assert_eq!(a.id(), b.id());
        assert_ne!(a.id(), c.id());
        assert!(a.id().starts_with("vault-v1:"));
    }

    #[test]
    fn rejects_empty_or_control_secrets() {
        assert!(validate_secret("").is_err());
        assert!(validate_secret("   ").is_err());
        assert!(validate_secret("sk-abc\n123").is_err());
        assert!(validate_secret("sk-valid-token-123").is_ok());
    }
}
