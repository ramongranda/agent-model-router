use crate::tasks::{EvaluationMatrix, TaskKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelOutcome {
    pub successes: u64,
    pub failures: u64,
    pub failovers: u64,
    pub avg_latency_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedLedger {
    schema: String,
    entries: BTreeMap<String, ModelOutcome>,
}

/// Metadata-only empirical outcome store persisted across sessions (`0600` on Unix).
/// Never stores prompts, outputs, or credentials.
pub struct OutcomeLedger {
    path: Option<PathBuf>,
    entries: Mutex<BTreeMap<String, ModelOutcome>>,
}

impl Default for OutcomeLedger {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl OutcomeLedger {
    pub fn in_memory() -> Self {
        Self {
            path: None,
            entries: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn load_default() -> Self {
        let path = default_ledger_path();
        let entries = path.as_deref().and_then(read_entries).unwrap_or_default();
        Self {
            path,
            entries: Mutex::new(entries),
        }
    }

    pub fn load_from(path: PathBuf) -> Self {
        let entries = read_entries(&path).unwrap_or_default();
        Self {
            path: Some(path),
            entries: Mutex::new(entries),
        }
    }

    pub fn record_success(&self, provider: &str, model_id: &str, task: TaskKind, latency_ms: u64) {
        let key = outcome_key(provider, model_id, task);
        {
            let mut map = self.entries.lock().unwrap();
            let entry = map.entry(key).or_default();
            entry.successes += 1;
            entry.avg_latency_ms = if entry.avg_latency_ms == 0 {
                latency_ms
            } else {
                (entry.avg_latency_ms * 3 + latency_ms) / 4
            };
        }
        self.flush();
    }

    pub fn record_failure(
        &self,
        provider: &str,
        model_id: &str,
        task: TaskKind,
        is_failover: bool,
    ) {
        let key = outcome_key(provider, model_id, task);
        {
            let mut map = self.entries.lock().unwrap();
            let entry = map.entry(key).or_default();
            entry.failures += 1;
            if is_failover {
                entry.failovers += 1;
            }
        }
        self.flush();
    }

    /// Returns a bounded empirical score adjustment (`-120..=+60`) based on
    /// observed reliability and latency for `(provider, model_id, task)`.
    pub fn adjustment(&self, provider: &str, model_id: &str, task: TaskKind) -> i32 {
        self.adjustment_for_mode(
            provider,
            model_id,
            task,
            crate::benchmark::OptimizationMode::Balanced,
        )
    }

    /// Mode-aware empirical score adjustment. In `Military` mode latency is never
    /// penalized and failover penalties are stricter to favor reliable frontier models.
    pub fn adjustment_for_mode(
        &self,
        provider: &str,
        model_id: &str,
        task: TaskKind,
        mode: crate::benchmark::OptimizationMode,
    ) -> i32 {
        let key = outcome_key(provider, model_id, task);
        let map = self.entries.lock().unwrap();
        let Some(entry) = map.get(&key) else {
            return 0;
        };
        let total = entry.successes + entry.failures;
        if total == 0 {
            return 0;
        }
        let success_rate = (entry.successes as f64) / (total as f64);
        let reliability_bonus = ((success_rate - 0.7) * 180.0).round() as i32;
        let is_military = mode == crate::benchmark::OptimizationMode::Military;
        let failover_penalty = if is_military {
            (entry.failovers.min(4) * 20) as i32
        } else {
            (entry.failovers.min(4) * 15) as i32
        };
        let speed_bonus = if is_military {
            0
        } else {
            match entry.avg_latency_ms {
                0 => 0,
                1..=400 => 15,
                401..=1200 => 5,
                1201..=3000 => 0,
                _ => -15,
            }
        };
        (reliability_bonus - failover_penalty + speed_bonus).clamp(-120, 60)
    }

    pub fn has_entry(&self, provider: &str, model_id: &str, task: TaskKind) -> bool {
        let key = outcome_key(provider, model_id, task);
        self.entries.lock().unwrap().contains_key(&key)
    }

    pub fn snapshot(&self) -> BTreeMap<String, ModelOutcome> {
        self.entries.lock().unwrap().clone()
    }

    fn flush(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let entries = self.entries.lock().unwrap().clone();
        let payload = PersistedLedger {
            schema: "agent.router.outcomes.v1".to_string(),
            entries,
        };
        let Ok(bytes) = serde_json::to_vec_pretty(&payload) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        if let Ok(mut f) = opts.open(&tmp)
            && f.write_all(&bytes).is_ok()
        {
            drop(f);
            let _ = fs::rename(&tmp, path);
        }
    }
}

fn outcome_key(provider: &str, model_id: &str, task: TaskKind) -> String {
    format!("{provider}/{model_id}::{}", task.spec().slug)
}

fn default_ledger_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("AMR_STATE_DIR")
        && !explicit.trim().is_empty()
    {
        return Some(PathBuf::from(explicit).join("outcomes.json"));
    }
    dirs::state_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/state")))
        .map(|base| base.join("agent-model-router").join("outcomes.json"))
}

fn read_entries(path: &Path) -> Option<BTreeMap<String, ModelOutcome>> {
    let raw = fs::read_to_string(path).ok()?;
    let parsed: PersistedLedger = serde_json::from_str(&raw).ok()?;
    if parsed.schema != "agent.router.outcomes.v1" {
        return None;
    }
    Some(parsed.entries)
}

/// Persists a sanitized, metadata-only routing summary into Agent Memory Kit (AMK)
/// so coding agents and future router sessions share verified model preferences.
pub async fn sync_matrix_to_amk(repo: &Path, matrix: &EvaluationMatrix) -> Result<String, String> {
    let mut pairs: Vec<String> = matrix
        .tasks
        .iter()
        .filter_map(|t| t.best.as_ref().map(|b| format!("{}={}", t.slug, b.full_id)))
        .collect();
    pairs.sort();
    let summary = if pairs.is_empty() {
        "No healthy models discovered across configured providers.".to_string()
    } else {
        format!(
            "Auto-evaluated {} model(s) across {}/{} provider(s): {}",
            matrix.total_models,
            matrix.healthy_providers,
            matrix.total_providers,
            pairs.join(", ")
        )
    };

    const KEY: &str = "amr.routing.matrix";
    const SOURCE: &str = "amr:agent.router.v1";
    if summary.chars().count() > 2048 || summary.chars().any(char::is_control) {
        return Err("routing summary exceeds AMK input limits".into());
    }
    let review = amk_call(repo, "review", serde_json::json!({"key":KEY})).await?;
    let base = match review["status"].as_str() {
        Some("empty") => None,
        Some("ok") => {
            let rows = review["revisions"]
                .as_array()
                .ok_or("missing AMK revisions")?;
            if rows.is_empty() || rows.iter().any(|row| row["source"] != SOURCE) {
                return Err("refusing to revise a non-router decision".into());
            }
            Some(review["checksum"].as_str().ok_or("missing AMK checksum")?)
        }
        _ => return Err("unexpected AMK review status".into()),
    };
    let payload = serde_json::json!({
        "key": KEY, "base": base, "kind": "decision",
        "text": summary, "reason": "Record evaluated task assignments for the bound repository.",
        "source": SOURCE, "op": uuid::Uuid::new_v4().to_string()
    });
    let result = amk_call(repo, "record", payload).await?;
    match result["status"].as_str() {
        Some("created" | "updated" | "unchanged") => Ok(result.to_string()),
        Some("conflict" | "stale") => Err("AMK decision changed; review before retrying".into()),
        _ => Err("unexpected AMK record status".into()),
    }
}

async fn amk_call(
    repo: &Path,
    action: &str,
    payload: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut child = tokio::process::Command::new("amk")
        .arg("--repo")
        .arg(repo)
        .arg(action)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "amk CLI not found on PATH; install Agent Memory Kit first".to_string())?;

    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        stdin
            .write_all(payload.to_string().as_bytes())
            .await
            .map_err(|e| format!("failed to write to amk stdin: {e}"))?;
    }

    let out = tokio::time::timeout(std::time::Duration::from_secs(15), child.wait_with_output())
        .await
        .map_err(|_| format!("amk {action} timed out after 15s"))?
        .map_err(|e| format!("amk {action} failed: {e}"))?;

    if !out.status.success() {
        return Err(format!(
            "amk {action} exited with {} (check repository binding)",
            out.status
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|_| format!("invalid amk {action} response"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empirical_outcomes_reward_fast_success_and_penalize_failovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("outcomes.json");
        let ledger = OutcomeLedger::load_from(path.clone());

        ledger.record_success("gemini", "gemini-2.5-flash", TaskKind::Translation, 180);
        ledger.record_success("gemini", "gemini-2.5-flash", TaskKind::Translation, 210);
        ledger.record_failure("openai", "o3", TaskKind::Translation, true);
        ledger.record_failure("openai", "o3", TaskKind::Translation, true);

        let good = ledger.adjustment("gemini", "gemini-2.5-flash", TaskKind::Translation);
        let bad = ledger.adjustment("openai", "o3", TaskKind::Translation);
        assert!(good > 0, "expected positive adjustment, got {good}");
        assert!(bad < 0, "expected negative adjustment, got {bad}");

        // Reloading from disk preserves empirical scores across restarts.
        let reloaded = OutcomeLedger::load_from(path);
        assert_eq!(
            reloaded.adjustment("gemini", "gemini-2.5-flash", TaskKind::Translation),
            good
        );
        assert_eq!(
            reloaded.adjustment("openai", "o3", TaskKind::Translation),
            bad
        );
    }

    #[test]
    fn military_mode_ignores_latency_penalty() {
        let ledger = OutcomeLedger::in_memory();
        ledger.record_success("openai", "o3", TaskKind::Architecture, 4000);
        ledger.record_success("openai", "o3", TaskKind::Architecture, 4000);

        let balanced = ledger.adjustment_for_mode(
            "openai",
            "o3",
            TaskKind::Architecture,
            crate::benchmark::OptimizationMode::Balanced,
        );
        let military = ledger.adjustment_for_mode(
            "openai",
            "o3",
            TaskKind::Architecture,
            crate::benchmark::OptimizationMode::Military,
        );
        assert!(
            military > balanced,
            "expected military ({military}) > balanced ({balanced}) for slow reliable model"
        );
    }
}
