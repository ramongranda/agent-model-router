use crate::discovery::{Catalog, Lane};
use crate::router::RoutingStats;
use crate::vault::{AuthMode, VaultEntry};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub status: String, // "ok" | "error" | "skip"
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSummary {
    pub id: String,
    pub auth_mode: AuthMode,
    pub healthy: bool,
    pub model_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaneSummary {
    pub fast: Option<String>,
    pub balanced: Option<String>,
    pub reasoning: Option<String>,
    pub vision: Option<String>,
}

/// Sanitized `agent.router.v1` snapshot consumed by Agent Memory Studio.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterReport {
    pub schema: String,
    pub updated_at: i64,
    pub listen_url: Option<String>,
    pub ok: bool,
    pub mode: String,
    pub hybrid_ecc: bool,
    pub amk_memory_connected: bool,
    pub checks: Vec<Check>,
    pub providers: Vec<ProviderSummary>,
    pub lanes: LaneSummary,
    pub tasks: BTreeMap<String, Option<String>>,
    pub stats: RoutingStats,
}

pub fn detect_local_clients() -> Vec<String> {
    let candidates = [
        "amk", "codex", "copilot", "gemini", "opencode", "claude", "ollama",
    ];
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<_> = std::env::split_paths(&path_var).collect();
    let mut found = Vec::new();
    for bin in candidates {
        let present = dirs.iter().any(|dir| {
            let base = dir.join(bin).is_file();
            #[cfg(windows)]
            {
                base || dir.join(format!("{bin}.exe")).is_file()
                    || dir.join(format!("{bin}.cmd")).is_file()
            }
            #[cfg(not(windows))]
            {
                base
            }
        });
        if present {
            found.push(bin.to_string());
        }
    }
    found
}

pub fn build_report(
    catalog: &Catalog,
    stats: RoutingStats,
    listen_url: Option<String>,
    check_keyring: bool,
) -> RouterReport {
    build_report_hybrid(
        catalog,
        stats,
        listen_url,
        check_keyring,
        None,
        crate::benchmark::OptimizationMode::Balanced,
    )
}

pub fn build_report_hybrid(
    catalog: &Catalog,
    stats: RoutingStats,
    listen_url: Option<String>,
    check_keyring: bool,
    ledger: Option<&crate::outcomes::OutcomeLedger>,
    mode: crate::benchmark::OptimizationMode,
) -> RouterReport {
    let mut checks = Vec::new();
    if check_keyring {
        match VaultEntry::probe_keyring() {
            Ok(()) => checks.push(Check {
                name: "Keyring".to_string(),
                status: "ok".to_string(),
                detail: "OS keyring accessible (agent-memory-kit namespace)".to_string(),
            }),
            Err(detail) => checks.push(Check {
                name: "Keyring".to_string(),
                status: "skip".to_string(),
                detail,
            }),
        }
        let detected = detect_local_clients();
        checks.push(Check {
            name: "Clients".to_string(),
            status: if detected.is_empty() { "skip" } else { "ok" }.to_string(),
            detail: if detected.is_empty() {
                "no local agent CLIs detected on PATH".to_string()
            } else {
                format!("detected on PATH: {}", detected.join(", "))
            },
        });
    }

    let mut healthy_providers = 0usize;
    let mut providers = Vec::new();
    for p in &catalog.providers {
        if p.healthy {
            healthy_providers += 1;
        }
        let status = if p.healthy {
            "ok"
        } else if p.auth_mode == AuthMode::None || p.provider.spec().is_local {
            "skip"
        } else {
            "error"
        };
        checks.push(Check {
            name: p.provider.spec().display_name.to_string(),
            status: status.to_string(),
            detail: p.detail.clone(),
        });
        providers.push(ProviderSummary {
            id: p.slug.clone(),
            auth_mode: p.auth_mode,
            healthy: p.healthy,
            model_count: p.models.len(),
        });
    }

    let matrix = crate::tasks::evaluate_catalog_hybrid(catalog, None, ledger, mode);
    let tasks: BTreeMap<String, Option<String>> = matrix
        .tasks
        .into_iter()
        .map(|t| (t.slug, t.best.map(|b| b.full_id)))
        .collect();

    let detected_clients = detect_local_clients();
    let amk_memory_connected = detected_clients.iter().any(|c| c == "amk");
    let has_error = checks.iter().any(|c| c.status == "error");
    RouterReport {
        schema: "agent.router.v1".to_string(),
        updated_at: Utc::now().timestamp(),
        listen_url,
        ok: healthy_providers > 0 && !has_error,
        mode: mode.slug().to_string(),
        hybrid_ecc: true,
        amk_memory_connected,
        checks,
        providers,
        lanes: LaneSummary {
            fast: catalog.primary_for_lane(Lane::Fast),
            balanced: catalog.primary_for_lane(Lane::Balanced),
            reasoning: catalog.primary_for_lane(Lane::Reasoning),
            vision: catalog.primary_for_lane(Lane::Vision),
        },
        tasks,
        stats,
    }
}

pub fn studio_report_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("STUDIO_ROUTER_REPORT")
        && !explicit.trim().is_empty()
    {
        return Some(PathBuf::from(explicit));
    }
    let state_dir = std::env::var_os("STUDIO_STATE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".agent-memory-studio")))?;
    Some(state_dir.join("router.json"))
}

pub fn write_studio_report(report: &RouterReport) -> Result<PathBuf, String> {
    let path =
        studio_report_path().ok_or_else(|| "unable to resolve home directory".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create state dir: {e}"))?;
    }
    let tmp = path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(report).map_err(|e| format!("serialize error: {e}"))?;

    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&tmp)
        .map_err(|e| format!("failed to write temp report: {e}"))?;
    file.write_all(&bytes)
        .map_err(|e| format!("failed to flush report: {e}"))?;
    drop(file);

    fs::rename(&tmp, &path).map_err(|e| format!("failed to publish studio report: {e}"))?;
    Ok(path)
}
