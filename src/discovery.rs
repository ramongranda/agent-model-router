use crate::providers::{ProviderId, ResolvedProvider, WireProtocol};
use crate::vault::AuthMode;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Fast,
    Balanced,
    Reasoning,
    Vision,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredModel {
    pub provider: ProviderId,
    pub id: String,
    pub display_name: String,
    pub context_window: u32,
    pub supports_tools: bool,
    pub supports_vision: bool,
    pub supports_reasoning: bool,
    pub cost_tier: u8,     // 0 = free/local, 1 = cheap, 2 = standard, 3 = frontier
    pub quality_score: u8, // 0..=100 heuristic prior
    pub lanes: Vec<Lane>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDiscovery {
    pub provider: ProviderId,
    pub slug: String,
    pub auth_mode: AuthMode,
    pub healthy: bool,
    pub latency_ms: Option<u64>,
    pub detail: String,
    pub models: Vec<DiscoveredModel>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub providers: Vec<ProviderDiscovery>,
    pub models: Vec<DiscoveredModel>,
}

impl Catalog {
    /// Returns ranked candidate models for a given lane (best first).
    pub fn candidates(&self, lane: Lane) -> Vec<DiscoveredModel> {
        let mut list: Vec<_> = self
            .models
            .iter()
            .filter(|m| m.lanes.contains(&lane))
            .cloned()
            .collect();

        if list.is_empty() {
            list = self.models.clone();
        }

        list.sort_by_key(|a| std::cmp::Reverse(score_for_lane(a, lane)));
        list
    }

    pub fn primary_for_lane(&self, lane: Lane) -> Option<String> {
        self.candidates(lane)
            .first()
            .map(|m| format!("{}/{}", m.provider.spec().slug, m.id))
    }

    pub fn lane_summary(&self) -> HashMap<Lane, Option<String>> {
        [Lane::Fast, Lane::Balanced, Lane::Reasoning, Lane::Vision]
            .into_iter()
            .map(|lane| (lane, self.primary_for_lane(lane)))
            .collect()
    }
}

fn score_for_lane(m: &DiscoveredModel, lane: Lane) -> i32 {
    let q = i32::from(m.quality_score);
    let c = i32::from(m.cost_tier);
    match lane {
        Lane::Fast => q - c * 22 + if m.cost_tier <= 1 { 25 } else { 0 },
        Lane::Balanced => q + if m.supports_tools { 10 } else { -15 } - c * 6,
        Lane::Reasoning => {
            q + if m.supports_reasoning { 35 } else { 0 } + if m.supports_tools { 5 } else { 0 }
        }
        Lane::Vision => q + if m.supports_vision { 40 } else { -40 },
    }
}

/// Pure, zero-config capability & lane inference from a discovered model ID.
pub fn infer_model(provider: ProviderId, raw_id: &str) -> Option<DiscoveredModel> {
    let id = raw_id.strip_prefix("models/").unwrap_or(raw_id).trim();
    if id.is_empty() {
        return None;
    }
    let lower = id.to_ascii_lowercase();

    // Filter out non-chat / non-coding utility models automatically.
    const EXCLUDE: &[&str] = &[
        "embedding",
        "embed-",
        "text-embedding",
        "whisper",
        "tts-",
        "dall-e",
        "imagen",
        "moderation",
        "audio-",
        "realtime",
        "transcribe",
        "rerank",
        "babbage",
        "davinci",
    ];
    if EXCLUDE.iter().any(|bad| lower.contains(bad)) {
        return None;
    }

    let is_local = provider.spec().is_local;
    let tokens: Vec<&str> = lower
        .split(['-', '_', '.', '/', ':', ' '])
        .filter(|t| !t.is_empty())
        .collect();
    let is_fast_name = tokens.iter().any(|t| {
        matches!(
            *t,
            "mini"
                | "nano"
                | "flash"
                | "haiku"
                | "lite"
                | "small"
                | "fast"
                | "instant"
                | "luna"
                | "7b"
                | "8b"
                | "9b"
                | "3b"
                | "4b"
        )
    });

    let supports_reasoning = [
        "o1",
        "o3",
        "o4",
        "reasoner",
        "thinking",
        "r1",
        "opus",
        "pro",
        "astra",
        "codex",
        "gpt-5",
        "gpt-6",
        "sonnet-4",
        "claude-4",
        "gemini-2.5-pro",
        "gemini-3",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let supports_vision = [
        "gpt-4o", "gpt-5", "gpt-6", "claude-3", "claude-4", "sonnet", "opus", "haiku", "gemini",
        "vision", "vl", "pixtral", "llava",
    ]
    .iter()
    .any(|k| lower.contains(k));

    let cost_tier = if is_local {
        0
    } else if is_fast_name {
        1
    } else if ["opus", "o1", "o3", "astra", "ultra"]
        .iter()
        .any(|k| lower.contains(k))
    {
        3
    } else {
        2
    };

    let quality_score = if ["opus", "gpt-6", "astra", "o3", "gemini-3", "gemini-2.5-pro"]
        .iter()
        .any(|k| lower.contains(k))
    {
        95
    } else if [
        "sonnet",
        "gpt-5",
        "gpt-4.1",
        "codex",
        "sol",
        "deepseek-r1",
        "deepseek-v3",
        "qwen3-coder",
        "qwen-2.5-coder",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        86
    } else if is_fast_name {
        74
    } else if is_local {
        68
    } else {
        78
    };

    let context_window = if lower.contains("gemini") {
        1_000_000
    } else if lower.contains("claude") || lower.contains("sonnet") || lower.contains("opus") {
        200_000
    } else if lower.contains("gpt-5") || lower.contains("gpt-6") || lower.contains("gpt-4.1") {
        400_000
    } else if is_local {
        32_768
    } else {
        128_000
    };

    let mut lanes = Vec::new();
    if is_fast_name || is_local {
        lanes.push(Lane::Fast);
    }
    if !is_fast_name || quality_score >= 74 {
        lanes.push(Lane::Balanced);
    }
    if supports_reasoning {
        lanes.push(Lane::Reasoning);
    }
    if supports_vision {
        lanes.push(Lane::Vision);
    }
    if lanes.is_empty() {
        lanes.push(Lane::Balanced);
    }

    Some(DiscoveredModel {
        provider,
        id: id.to_string(),
        display_name: format!("{}: {id}", provider.spec().display_name),
        context_window,
        supports_tools: true,
        supports_vision,
        supports_reasoning,
        cost_tier,
        quality_score,
        lanes,
    })
}

pub async fn discover_all(providers: &[ResolvedProvider]) -> Catalog {
    let client = Client::builder()
        .user_agent("agent-model-router/0.1")
        .timeout(Duration::from_secs(6))
        .build()
        .expect("reqwest client builds");

    let mut handles = Vec::with_capacity(providers.len());
    for p in providers {
        let p = p.clone();
        let c = client.clone();
        handles.push(tokio::spawn(async move { discover_one(&c, &p).await }));
    }

    let mut catalog = Catalog::default();
    for handle in handles {
        if let Ok(result) = handle.await {
            catalog.models.extend(result.models.clone());
            catalog.providers.push(result);
        }
    }
    catalog
}

async fn discover_one(client: &Client, p: &ResolvedProvider) -> ProviderDiscovery {
    if !p.spec.is_local && p.secret.is_none() {
        return ProviderDiscovery {
            provider: p.spec.id,
            slug: p.spec.slug.to_string(),
            auth_mode: p.auth_mode,
            healthy: false,
            latency_ms: None,
            detail: "not authenticated".to_string(),
            models: Vec::new(),
        };
    }

    let start = Instant::now();
    let res = match p.spec.protocol {
        WireProtocol::OpenAiCompat => fetch_openai_models(client, p).await,
        WireProtocol::Anthropic => fetch_anthropic_models(client, p).await,
        WireProtocol::Gemini => fetch_gemini_models(client, p).await,
        WireProtocol::Ollama => fetch_ollama_models(client, p).await,
    };
    let elapsed = start.elapsed().as_millis() as u64;

    match res {
        Ok(ids) => {
            let models: Vec<_> = ids
                .into_iter()
                .filter_map(|id| infer_model(p.spec.id, &id))
                .collect();
            let count = models.len();
            ProviderDiscovery {
                provider: p.spec.id,
                slug: p.spec.slug.to_string(),
                auth_mode: p.auth_mode,
                healthy: count > 0,
                latency_ms: Some(elapsed),
                detail: format!("{count} models discovered in {elapsed} ms"),
                models,
            }
        }
        Err(detail) => ProviderDiscovery {
            provider: p.spec.id,
            slug: p.spec.slug.to_string(),
            auth_mode: p.auth_mode,
            healthy: false,
            latency_ms: Some(elapsed),
            detail,
            models: Vec::new(),
        },
    }
}

async fn fetch_openai_models(client: &Client, p: &ResolvedProvider) -> Result<Vec<String>, String> {
    let url = format!("{}/models", p.base_url);
    let mut req = client.get(&url);
    if let Some(secret) = &p.secret {
        req = req.bearer_auth(secret.as_str());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("unreachable ({})", sanitize_err(&e)))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|_| "invalid JSON catalog".to_string())?;
    let list = body["data"]
        .as_array()
        .or_else(|| body.as_array())
        .ok_or_else(|| "missing data array".to_string())?;
    Ok(list
        .iter()
        .filter_map(|item| item["id"].as_str().or_else(|| item["name"].as_str()))
        .map(str::to_string)
        .collect())
}

async fn fetch_anthropic_models(
    client: &Client,
    p: &ResolvedProvider,
) -> Result<Vec<String>, String> {
    let url = format!("{}/models", p.base_url);
    let mut req = client.get(&url).header("anthropic-version", "2023-06-01");
    if let Some(secret) = &p.secret {
        req = req.header("x-api-key", secret.as_str());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("unreachable ({})", sanitize_err(&e)))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|_| "invalid JSON catalog".to_string())?;
    Ok(body["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["id"].as_str())
        .map(str::to_string)
        .collect())
}

async fn fetch_gemini_models(client: &Client, p: &ResolvedProvider) -> Result<Vec<String>, String> {
    let url = format!("{}/models", p.base_url);
    let mut req = client.get(&url);
    if let Some(secret) = &p.secret {
        req = req.header("x-goog-api-key", secret.as_str());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("unreachable ({})", sanitize_err(&e)))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|_| "invalid JSON catalog".to_string())?;
    Ok(body["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| {
            m["supportedGenerationMethods"]
                .as_array()
                .is_none_or(|methods| {
                    methods
                        .iter()
                        .any(|v| v.as_str() == Some("generateContent"))
                })
        })
        .filter_map(|item| item["name"].as_str())
        .map(str::to_string)
        .collect())
}

async fn fetch_ollama_models(client: &Client, p: &ResolvedProvider) -> Result<Vec<String>, String> {
    let url = format!("{}/api/tags", p.base_url);
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|_| "not running on loopback".to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|_| "invalid JSON catalog".to_string())?;
    Ok(body["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["name"].as_str())
        .map(str::to_string)
        .collect())
}

fn sanitize_err(err: &reqwest::Error) -> &'static str {
    if err.is_timeout() {
        "timeout"
    } else if err.is_connect() {
        "connection refused"
    } else {
        "network error"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_non_chat_models_and_ranks_lanes() {
        assert!(infer_model(ProviderId::OpenAi, "text-embedding-3-large").is_none());
        assert!(infer_model(ProviderId::OpenAi, "whisper-1").is_none());

        let mini = infer_model(ProviderId::OpenAi, "gpt-5-mini").unwrap();
        let o3 = infer_model(ProviderId::OpenAi, "o3").unwrap();
        let gemini = infer_model(ProviderId::Gemini, "models/gemini-2.5-pro").unwrap();

        let catalog = Catalog {
            providers: vec![],
            models: vec![mini, o3, gemini],
        };

        assert_eq!(catalog.candidates(Lane::Fast)[0].id, "gpt-5-mini");
        assert!(matches!(
            catalog.candidates(Lane::Reasoning)[0].id.as_str(),
            "o3" | "gemini-2.5-pro"
        ));
        assert_eq!(catalog.candidates(Lane::Vision)[0].id, "gemini-2.5-pro");
    }
}
