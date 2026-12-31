use crate::discovery::{Catalog, DiscoveredModel};
use crate::outcomes::OutcomeLedger;
use crate::providers::{ProviderId, ResolvedProvider, WireProtocol};
use crate::tasks::TaskKind;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Quality-vs-cost optimization mode applied automatically by the hybrid evaluator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptimizationMode {
    Economy,
    #[default]
    Balanced,
    Quality,
    Military,
}

impl OptimizationMode {
    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "economy" | "ahorro" | "cost" | "cheap" => Some(Self::Economy),
            "balanced" | "equilibrado" | "default" => Some(Self::Balanced),
            "quality" | "calidad" | "best" => Some(Self::Quality),
            "military" | "grado-militar" | "grado_militar" | "grado militar" | "militar"
            | "military-grade" | "military_grade" | "military grade" => Some(Self::Military),
            _ => None,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Economy => "economy",
            Self::Balanced => "balanced",
            Self::Quality => "quality",
            Self::Military => "military",
        }
    }
}

/// Detects explicit military-grade quality requests inside prompt text.
pub fn detect_prompt_mode(prompt: &str) -> Option<OptimizationMode> {
    let lower = prompt.to_ascii_lowercase();
    const MILITARY_CUES: &[&str] = &[
        "grado militar",
        "modo militar",
        "nivel militar",
        "military grade",
        "military-grade",
        "military mode",
        "máxima calidad sin importar coste",
        "maxima calidad sin importar coste",
    ];
    if MILITARY_CUES.iter().any(|c| lower.contains(*c)) {
        Some(OptimizationMode::Military)
    } else {
        None
    }
}

/// Maps each of the 16 task categories to the canonical ECC engineering workflow
/// skills (`affaan-m/ECC`) so coding agents receive the right workflow automatically.
pub fn ecc_workflows_for_task(task: TaskKind) -> &'static [&'static str] {
    match task {
        TaskKind::Architecture => &["eval-harness", "verification-loop"],
        TaskKind::Coding => &["rust-patterns", "rust-testing", "verification-loop"],
        TaskKind::Debugging => &["ai-regression-testing", "rust-testing", "verification-loop"],
        TaskKind::CodeReview => &["security-review", "verification-loop"],
        TaskKind::Security => &["security-review", "verification-loop"],
        TaskKind::DatabaseSql => &["eval-harness", "verification-loop"],
        TaskKind::DevopsCi => &["security-review", "verification-loop"],
        TaskKind::Testing => &["eval-harness", "rust-testing", "verification-loop"],
        TaskKind::DeviceControl => &["eval-harness", "security-review", "verification-loop"],
        TaskKind::Documentation => &["verification-loop"],
        TaskKind::Translation => &["verification-loop"],
        TaskKind::Atlassian => &["security-review", "verification-loop"],
        TaskKind::ProjectManagement => &["eval-harness"],
        TaskKind::Research => &["eval-harness", "verification-loop"],
        TaskKind::VisionUi => &["eval-harness", "verification-loop"],
        TaskKind::Quick => &["verification-loop"],
    }
}

/// Escalates ECC verification workflows when military-grade mode is active.
pub fn ecc_workflows_for_task_and_mode(
    task: TaskKind,
    mode: OptimizationMode,
) -> &'static [&'static str] {
    if mode == OptimizationMode::Military {
        match task {
            TaskKind::Coding | TaskKind::Debugging | TaskKind::Testing => &[
                "eval-harness",
                "rust-patterns",
                "rust-testing",
                "security-review",
                "ai-regression-testing",
                "verification-loop",
            ],
            _ => &[
                "eval-harness",
                "security-review",
                "ai-regression-testing",
                "verification-loop",
            ],
        }
    } else {
        ecc_workflows_for_task(task)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkResult {
    pub provider: String,
    pub model_id: String,
    pub passed: bool,
    pub latency_ms: u64,
    pub checks_passed: u8,
    pub checks_total: u8,
}

/// Runs a single, ultra-low-token (<120 tokens), deterministic Rust verification check
/// (strict JSON + identifier preservation) against newly discovered models that do not
/// yet have empirical entries in `OutcomeLedger`. Zero LLM-judge cost.
pub async fn benchmark_unscored_models(
    providers: &[ResolvedProvider],
    catalog: &Catalog,
    ledger: &OutcomeLedger,
    force: bool,
) -> Vec<BenchmarkResult> {
    benchmark_unscored_models_with_limit(providers, catalog, ledger, force, 6).await
}

/// Same deterministic micro-benchmark with an explicit per-run model probe cap.
pub async fn benchmark_unscored_models_with_limit(
    providers: &[ResolvedProvider],
    catalog: &Catalog,
    ledger: &OutcomeLedger,
    force: bool,
    max_probes: usize,
) -> Vec<BenchmarkResult> {
    let provider_map: HashMap<ProviderId, &ResolvedProvider> =
        providers.iter().map(|p| (p.spec.id, p)).collect();
    let client = Client::builder()
        .user_agent("agent-model-router/0.1")
        .timeout(Duration::from_secs(12))
        .build()
        .expect("reqwest client builds");

    // Cap per-run probes to avoid latency spikes on huge catalogs (e.g. OpenRouter).
    let mut results = Vec::new();
    let mut probed = 0usize;
    for model in &catalog.models {
        if probed >= max_probes {
            break;
        }
        let slug = model.provider.spec().slug;
        if !force && ledger.has_entry(slug, &model.id, TaskKind::Coding) {
            continue;
        }
        let Some(provider) = provider_map.get(&model.provider) else {
            continue;
        };
        if !provider.spec.is_local && provider.secret.is_none() {
            continue;
        }
        probed += 1;
        let res = probe_model(&client, provider, model).await;
        if res.passed {
            // Seed empirical reliability across core deterministic tasks from one tiny probe.
            for task in [
                TaskKind::Coding,
                TaskKind::Atlassian,
                TaskKind::Translation,
                TaskKind::Testing,
            ] {
                ledger.record_success(slug, &model.id, task, res.latency_ms);
            }
        } else {
            ledger.record_failure(slug, &model.id, TaskKind::Coding, false);
        }
        results.push(res);
    }
    results
}

async fn probe_model(
    client: &Client,
    provider: &ResolvedProvider,
    model: &DiscoveredModel,
) -> BenchmarkResult {
    let slug = provider.spec.slug.to_string();
    let prompt = "Reply ONLY with valid JSON: {\"ok\":true,\"id\":\"amr_v1\",\"es\":\"hola\"}";
    let started = Instant::now();

    let text = match send_micro_probe(client, provider, &model.id, prompt).await {
        Ok(t) => t,
        Err(_) => {
            return BenchmarkResult {
                provider: slug,
                model_id: model.id.clone(),
                passed: false,
                latency_ms: started.elapsed().as_millis() as u64,
                checks_passed: 0,
                checks_total: 2,
            };
        }
    };
    let latency_ms = started.elapsed().as_millis() as u64;
    let (passed_checks, total_checks) = score_micro_probe_response(&text);

    BenchmarkResult {
        provider: slug,
        model_id: model.id.clone(),
        passed: passed_checks == total_checks,
        latency_ms,
        checks_passed: passed_checks,
        checks_total: total_checks,
    }
}

/// Pure deterministic verifier (0 LLM judge): checks strict JSON parse + preserved identifier.
pub fn score_micro_probe_response(raw: &str) -> (u8, u8) {
    let trimmed = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return (0, 2);
    };
    let mut passed = 1u8;
    if val["ok"] == json!(true) && val["id"].as_str() == Some("amr_v1") {
        passed += 1;
    }
    (passed, 2)
}

async fn send_micro_probe(
    client: &Client,
    provider: &ResolvedProvider,
    model_id: &str,
    prompt: &str,
) -> Result<String, String> {
    match provider.spec.protocol {
        WireProtocol::OpenAiCompat | WireProtocol::Ollama => {
            let url = if provider.spec.protocol == WireProtocol::Ollama {
                format!("{}/v1/chat/completions", provider.base_url)
            } else {
                format!("{}/chat/completions", provider.base_url)
            };
            let mut req = client.post(&url).json(&json!({
                "model": model_id,
                "max_tokens": 48,
                "temperature": 0,
                "messages": [{"role": "user", "content": prompt}]
            }));
            if let Some(s) = &provider.secret {
                req = req.bearer_auth(s.as_str());
            }
            let resp = req.send().await.map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("HTTP {}", resp.status()));
            }
            let body: Value = resp.json().await.map_err(|e| e.to_string())?;
            body["choices"][0]["message"]["content"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "missing content".to_string())
        }
        WireProtocol::Anthropic => {
            let url = format!("{}/messages", provider.base_url);
            let mut req = client
                .post(&url)
                .header("anthropic-version", "2023-06-01")
                .json(&json!({
                    "model": model_id,
                    "max_tokens": 48,
                    "messages": [{"role": "user", "content": prompt}]
                }));
            if let Some(s) = &provider.secret {
                req = req.header("x-api-key", s.as_str());
            }
            let resp = req.send().await.map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("HTTP {}", resp.status()));
            }
            let body: Value = resp.json().await.map_err(|e| e.to_string())?;
            body["content"][0]["text"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "missing content".to_string())
        }
        WireProtocol::Gemini => {
            let url = format!("{}/models/{model_id}:generateContent", provider.base_url);
            let mut req = client.post(&url).json(&json!({
                "contents": [{"role": "user", "parts": [{"text": prompt}]}],
                "generationConfig": {"maxOutputTokens": 48, "temperature": 0}
            }));
            if let Some(s) = &provider.secret {
                req = req.header("x-goog-api-key", s.as_str());
            }
            let resp = req.send().await.map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("HTTP {}", resp.status()));
            }
            let body: Value = resp.json().await.map_err(|e| e.to_string())?;
            body["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "missing content".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_verifier_checks_strict_json_and_identifier() {
        assert_eq!(
            score_micro_probe_response(r#"{"ok":true,"id":"amr_v1","es":"hola"}"#),
            (2, 2)
        );
        assert_eq!(
            score_micro_probe_response("```json\n{\"ok\":true,\"id\":\"amr_v1\"}\n```"),
            (2, 2)
        );
        assert_eq!(score_micro_probe_response(r#"{"ok":false}"#), (1, 2));
        assert_eq!(score_micro_probe_response("not json at all"), (0, 2));
    }

    #[test]
    fn every_task_maps_to_non_empty_ecc_workflow() {
        for spec in crate::tasks::ALL_TASKS {
            let wf = ecc_workflows_for_task(spec.kind);
            assert!(
                !wf.is_empty(),
                "task {} must have an automatic ECC workflow",
                spec.slug
            );
        }
    }

    #[test]
    fn military_mode_parsing_prompt_detection_and_ecc_workflows() {
        assert_eq!(
            OptimizationMode::from_str_opt("grado-militar"),
            Some(OptimizationMode::Military)
        );
        assert_eq!(
            OptimizationMode::from_str_opt("military-grade"),
            Some(OptimizationMode::Military)
        );
        assert_eq!(OptimizationMode::Military.slug(), "military");
        assert_eq!(
            detect_prompt_mode("Haz esto en grado militar"),
            Some(OptimizationMode::Military)
        );
        assert_eq!(detect_prompt_mode("Format this date"), None);

        let wf = ecc_workflows_for_task_and_mode(TaskKind::Quick, OptimizationMode::Military);
        for required in [
            "eval-harness",
            "security-review",
            "ai-regression-testing",
            "verification-loop",
        ] {
            assert!(
                wf.contains(&required),
                "military ECC workflow missing {required}"
            );
        }
    }
}
