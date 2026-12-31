use crate::vault::{AuthMode, Secret, VaultEntry};
use serde::{Deserialize, Serialize};
use std::env;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    OpenAi,
    Anthropic,
    Gemini,
    GitHub,
    OpenRouter,
    Ollama,
    LmStudio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireProtocol {
    OpenAiCompat,
    Anthropic,
    Gemini,
    Ollama,
}

#[derive(Debug, Clone)]
pub struct ProviderSpec {
    pub id: ProviderId,
    pub slug: &'static str,
    pub display_name: &'static str,
    pub default_base_url: &'static str,
    pub base_url_env: &'static str,
    pub api_key_envs: &'static [&'static str],
    pub protocol: WireProtocol,
    pub is_local: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedProvider {
    pub spec: ProviderSpec,
    pub base_url: String,
    pub auth_mode: AuthMode,
    pub secret: Option<Secret>,
}

pub const ALL_PROVIDERS: &[ProviderSpec] = &[
    ProviderSpec {
        id: ProviderId::OpenAi,
        slug: "openai",
        display_name: "OpenAI",
        default_base_url: "https://api.openai.com/v1",
        base_url_env: "AMR_OPENAI_BASE_URL",
        api_key_envs: &["OPENAI_API_KEY"],
        protocol: WireProtocol::OpenAiCompat,
        is_local: false,
    },
    ProviderSpec {
        id: ProviderId::Anthropic,
        slug: "anthropic",
        display_name: "Anthropic",
        default_base_url: "https://api.anthropic.com/v1",
        base_url_env: "AMR_ANTHROPIC_BASE_URL",
        api_key_envs: &["ANTHROPIC_API_KEY"],
        protocol: WireProtocol::Anthropic,
        is_local: false,
    },
    ProviderSpec {
        id: ProviderId::Gemini,
        slug: "gemini",
        display_name: "Google Gemini",
        default_base_url: "https://generativelanguage.googleapis.com/v1beta",
        base_url_env: "AMR_GEMINI_BASE_URL",
        api_key_envs: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        protocol: WireProtocol::Gemini,
        is_local: false,
    },
    ProviderSpec {
        id: ProviderId::GitHub,
        slug: "github",
        display_name: "GitHub Models / Copilot",
        default_base_url: "https://models.inference.ai.azure.com",
        base_url_env: "AMR_GITHUB_BASE_URL",
        api_key_envs: &["GITHUB_MODELS_TOKEN", "GITHUB_TOKEN", "GH_TOKEN"],
        protocol: WireProtocol::OpenAiCompat,
        is_local: false,
    },
    ProviderSpec {
        id: ProviderId::OpenRouter,
        slug: "openrouter",
        display_name: "OpenRouter",
        default_base_url: "https://openrouter.ai/api/v1",
        base_url_env: "AMR_OPENROUTER_BASE_URL",
        api_key_envs: &["OPENROUTER_API_KEY"],
        protocol: WireProtocol::OpenAiCompat,
        is_local: false,
    },
    ProviderSpec {
        id: ProviderId::Ollama,
        slug: "ollama",
        display_name: "Ollama (local)",
        default_base_url: "http://127.0.0.1:11434",
        base_url_env: "OLLAMA_HOST",
        api_key_envs: &[],
        protocol: WireProtocol::Ollama,
        is_local: true,
    },
    ProviderSpec {
        id: ProviderId::LmStudio,
        slug: "lmstudio",
        display_name: "LM Studio (local)",
        default_base_url: "http://127.0.0.1:1234/v1",
        base_url_env: "AMR_LMSTUDIO_BASE_URL",
        api_key_envs: &[],
        protocol: WireProtocol::OpenAiCompat,
        is_local: true,
    },
];

impl ProviderId {
    pub fn from_slug(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "openai" | "codex" => Some(Self::OpenAi),
            "anthropic" | "claude" => Some(Self::Anthropic),
            "gemini" | "google" => Some(Self::Gemini),
            "github" | "copilot" | "github-models" => Some(Self::GitHub),
            "openrouter" => Some(Self::OpenRouter),
            "ollama" => Some(Self::Ollama),
            "lmstudio" | "lm-studio" => Some(Self::LmStudio),
            _ => None,
        }
    }

    pub fn spec(self) -> &'static ProviderSpec {
        ALL_PROVIDERS
            .iter()
            .find(|p| p.id == self)
            .expect("every ProviderId is registered")
    }
}

impl ProviderSpec {
    pub fn resolved_base_url(&self) -> String {
        env::var(self.base_url_env)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(|v| v.trim_end_matches('/').to_string())
            .unwrap_or_else(|| self.default_base_url.to_string())
    }

    pub fn vault_entry(&self) -> VaultEntry {
        VaultEntry::new(self.slug, &self.resolved_base_url(), "default")
    }
}

/// Zero-config credential resolution order:
/// 1. OS keyring (`agent-memory-kit` namespace)
/// 2. Standard provider environment variable
/// 3. Local loopback runtime (no secret required)
pub fn resolve_all(use_keyring: bool) -> Vec<ResolvedProvider> {
    ALL_PROVIDERS
        .iter()
        .map(|spec| resolve_one(spec, use_keyring))
        .collect()
}

pub fn resolve_one(spec: &ProviderSpec, use_keyring: bool) -> ResolvedProvider {
    let base_url = spec.resolved_base_url();
    if spec.is_local {
        return ResolvedProvider {
            spec: spec.clone(),
            base_url,
            auth_mode: AuthMode::Local,
            secret: None,
        };
    }

    if use_keyring && let Ok(Some(secret)) = spec.vault_entry().load() {
        return ResolvedProvider {
            spec: spec.clone(),
            base_url,
            auth_mode: AuthMode::Keyring,
            secret: Some(secret),
        };
    }

    for key in spec.api_key_envs {
        if let Ok(val) = env::var(key)
            && !val.trim().is_empty()
        {
            return ResolvedProvider {
                spec: spec.clone(),
                base_url,
                auth_mode: AuthMode::Env,
                secret: Some(Zeroizing::new(val)),
            };
        }
    }

    ResolvedProvider {
        spec: spec.clone(),
        base_url,
        auth_mode: AuthMode::None,
        secret: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_aliases_cleanly() {
        assert_eq!(ProviderId::from_slug("codex"), Some(ProviderId::OpenAi));
        assert_eq!(ProviderId::from_slug("copilot"), Some(ProviderId::GitHub));
        assert_eq!(ProviderId::from_slug("google"), Some(ProviderId::Gemini));
        assert_eq!(ProviderId::from_slug("unknown"), None);
    }
}
