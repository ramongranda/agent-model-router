use crate::providers::{ProviderId, resolve_all};
use crate::vault::VaultEntry;
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;

const GITHUB_DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const GITHUB_ACCESS_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
/// Default OAuth App client ID can be overridden via `AMR_GITHUB_CLIENT_ID`.
const DEFAULT_GITHUB_CLIENT_ID: &str = "01ab8ac9400c4e429b23";

pub fn store_api_key(provider_slug: &str) -> Result<(), String> {
    let provider = ProviderId::from_slug(provider_slug).ok_or_else(|| {
        format!(
            "unsupported provider '{provider_slug}'; choose openai, anthropic, gemini, github, or openrouter"
        )
    })?;
    let spec = provider.spec();
    if spec.is_local {
        return Err(format!(
            "{} runs locally on {} and does not require an API key",
            spec.display_name,
            spec.resolved_base_url()
        ));
    }
    let secret = VaultEntry::prompt(&format!("{} API key", spec.display_name))?;
    spec.vault_entry().save(&secret)?;
    println!(
        "Saved {} credential in OS keyring (endpoint: {}).",
        spec.display_name,
        spec.resolved_base_url()
    );
    Ok(())
}

pub fn remove_credential(provider_slug: &str) -> Result<(), String> {
    let provider = ProviderId::from_slug(provider_slug)
        .ok_or_else(|| format!("unsupported provider '{provider_slug}'"))?;
    let spec = provider.spec();
    let removed = spec.vault_entry().remove()?;
    if removed {
        println!("Removed {} credential from OS keyring.", spec.display_name);
    } else {
        println!(
            "No keyring credential found for {} (endpoint: {}).",
            spec.display_name,
            spec.resolved_base_url()
        );
    }
    Ok(())
}

pub fn print_status() {
    for p in resolve_all(true) {
        println!(
            "{:<11} {:<8} {}",
            p.spec.slug,
            format!("{:?}", p.auth_mode).to_lowercase(),
            p.base_url
        );
    }
}

#[derive(Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct TokenPollResponse {
    access_token: Option<String>,
    error: Option<String>,
}

/// Interactive browser/device login without configuration files.
/// Stores the obtained token in the OS keyring (`agent-memory-kit` namespace).
pub async fn web_login(provider_slug: &str) -> Result<(), String> {
    let provider = ProviderId::from_slug(provider_slug)
        .ok_or_else(|| format!("unsupported provider '{provider_slug}'"))?;

    match provider {
        ProviderId::GitHub => github_device_login().await,
        ProviderId::OpenAi
        | ProviderId::Gemini
        | ProviderId::Anthropic
        | ProviderId::OpenRouter => {
            let spec = provider.spec();
            let portal = match provider {
                ProviderId::OpenAi => "https://platform.openai.com/api-keys",
                ProviderId::Gemini => "https://aistudio.google.com/apikey",
                ProviderId::Anthropic => "https://console.anthropic.com/settings/keys",
                ProviderId::OpenRouter => "https://openrouter.ai/keys",
                _ => unreachable!(),
            };
            println!(
                "{} uses API keys for third-party local proxies. Create or copy a key at:\n  {portal}\n",
                spec.display_name
            );
            store_api_key(spec.slug)
        }
        ProviderId::Ollama | ProviderId::LmStudio => {
            println!(
                "Local runtimes do not require web login; start them on loopback and run `amr discover`."
            );
            Ok(())
        }
    }
}

async fn github_device_login() -> Result<(), String> {
    let client_id = std::env::var("AMR_GITHUB_CLIENT_ID")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_GITHUB_CLIENT_ID.to_string());

    let client = Client::builder()
        .user_agent("agent-model-router/0.1")
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("http client error: {e}"))?;

    let resp = client
        .post(GITHUB_DEVICE_CODE_URL)
        .header("Accept", "application/json")
        .form(&[("client_id", client_id.as_str()), ("scope", "read:user")])
        .send()
        .await
        .map_err(|e| format!("failed to initiate GitHub device flow: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "GitHub device flow rejected with HTTP {}",
            resp.status()
        ));
    }

    let code: DeviceCodeResponse = resp
        .json()
        .await
        .map_err(|e| format!("invalid GitHub device response: {e}"))?;

    println!("Open this URL in your browser: {}", code.verification_uri);
    println!("Enter code: {}", code.user_code);

    let mut interval = Duration::from_secs(code.interval.unwrap_or(5).max(5));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(code.expires_in.min(600));

    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(interval).await;
        let poll = client
            .post(GITHUB_ACCESS_TOKEN_URL)
            .header("Accept", "application/json")
            .form(&[
                ("client_id", client_id.as_str()),
                ("device_code", code.device_code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ])
            .send()
            .await
            .map_err(|e| format!("device poll failed: {e}"))?;

        let body: TokenPollResponse = poll
            .json()
            .await
            .map_err(|e| format!("invalid poll payload: {e}"))?;

        if let Some(token) = body.access_token {
            let spec = ProviderId::GitHub.spec();
            spec.vault_entry().save(&token)?;
            println!("GitHub login complete. Token saved securely in OS keyring.");
            return Ok(());
        }

        match body.error.as_deref() {
            Some("authorization_pending") => continue,
            Some("slow_down") => interval += Duration::from_secs(5),
            Some("expired_token") => return Err("device authorization code expired".to_string()),
            Some("access_denied") => return Err("authorization denied by user".to_string()),
            Some(other) => return Err(format!("GitHub OAuth error: {other}")),
            None => continue,
        }
    }

    Err("timed out waiting for browser authorization".to_string())
}
