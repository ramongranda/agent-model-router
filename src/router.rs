use crate::benchmark::{OptimizationMode, detect_prompt_mode, ecc_workflows_for_task_and_mode};
use crate::discovery::{Catalog, DiscoveredModel, Lane};
use crate::outcomes::OutcomeLedger;
use crate::tasks::{TaskKind, classify_task, rank_models_for_task_hybrid};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteRequest {
    pub prompt: String,
    pub requested_model: Option<String>,
    pub session_id: Option<String>,
    pub is_tool_continuation: bool,
    pub has_images: bool,
    pub prior_turn_failed: bool,
    pub estimated_context_tokens: u32,
    #[serde(default)]
    pub mode_override: Option<OptimizationMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteDecision {
    pub task: TaskKind,
    pub lane: Lane,
    pub mode: OptimizationMode,
    pub model: DiscoveredModel,
    pub score: i32,
    pub fallbacks: Vec<DiscoveredModel>,
    pub cache_pinned: bool,
    pub escalated: bool,
    pub ecc_workflows: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoutingStats {
    pub requests: u64,
    pub cache_pinned: u64,
    pub escalations: u64,
    pub failovers: u64,
    pub estimated_tokens_saved: u64,
}

pub struct RouterState {
    session_pins: Mutex<HashMap<String, (TaskKind, DiscoveredModel, Instant)>>,
    cooldowns: Mutex<HashMap<String, Instant>>,
    stats: Mutex<RoutingStats>,
    ledger: OutcomeLedger,
    mode: OptimizationMode,
}

impl Default for RouterState {
    fn default() -> Self {
        Self::with_ledger_and_mode(OutcomeLedger::in_memory(), OptimizationMode::Balanced)
    }
}

impl RouterState {
    pub fn with_ledger(ledger: OutcomeLedger) -> Self {
        Self::with_ledger_and_mode(ledger, OptimizationMode::Balanced)
    }

    pub fn with_ledger_and_mode(ledger: OutcomeLedger, mode: OptimizationMode) -> Self {
        Self {
            session_pins: Mutex::new(HashMap::new()),
            cooldowns: Mutex::new(HashMap::new()),
            stats: Mutex::new(RoutingStats::default()),
            ledger,
            mode,
        }
    }

    pub fn ledger(&self) -> &OutcomeLedger {
        &self.ledger
    }

    pub fn mode(&self) -> OptimizationMode {
        self.mode
    }

    pub fn decide(&self, catalog: &Catalog, req: &RouteRequest) -> Result<RouteDecision, String> {
        let mut stats = self.stats.lock().unwrap();
        stats.requests += 1;
        drop(stats);

        let is_military_alias = req
            .requested_model
            .as_deref()
            .is_some_and(is_military_model_alias);
        let (effective_mode, military_reason, effective_requested_model) = if is_military_alias {
            (
                OptimizationMode::Military,
                Some("military-grade requested via model alias"),
                None,
            )
        } else if let Some(m) = req.mode_override {
            (m, None, req.requested_model.as_deref())
        } else if let Some(m) = detect_prompt_mode(&req.prompt) {
            (
                m,
                Some("grado militar detected in prompt"),
                req.requested_model.as_deref(),
            )
        } else {
            (self.mode, None, req.requested_model.as_deref())
        };

        // 1. Honor explicit virtual task overrides (e.g. "auto:atlassian", "auto:testing"),
        //    virtual lane overrides ("auto:reasoning"), or exact model IDs.
        if let Some(requested) = effective_requested_model
            && !requested.eq_ignore_ascii_case("auto")
            && !requested.trim().is_empty()
        {
            if let Some(lane) = parse_virtual_lane(requested) {
                let task = default_task_for_lane(lane);
                let reason = prepend_reason(
                    military_reason,
                    format!("explicit virtual lane '{requested}'"),
                );
                return self.select_from_lane(
                    catalog,
                    task,
                    lane,
                    effective_mode,
                    req,
                    false,
                    reason,
                );
            }
            if let Some(task) = TaskKind::from_slug(requested) {
                let reason = prepend_reason(
                    military_reason,
                    format!("explicit virtual task '{requested}'"),
                );
                return self.select_for_task(
                    catalog,
                    task,
                    effective_mode,
                    req,
                    false,
                    reason,
                    None,
                );
            }
            if let Some(exact) = find_exact_model(catalog, requested) {
                let lane = exact.lanes.first().copied().unwrap_or(Lane::Balanced);
                let task = default_task_for_lane(lane);
                return Ok(RouteDecision {
                    task,
                    lane,
                    mode: effective_mode,
                    model: exact,
                    score: 1000,
                    fallbacks: Vec::new(),
                    cache_pinned: false,
                    escalated: false,
                    ecc_workflows: ecc_list(task, effective_mode),
                    reason: prepend_reason(
                        military_reason,
                        format!("explicit model '{requested}'"),
                    ),
                });
            }
        }

        // 2. Cache-friendly turn-boundary pinning: keep the same model during tool continuations
        //    so provider prompt caches are preserved (never stay pinned on cheap models in military mode).
        if req.is_tool_continuation
            && let Some(sid) = &req.session_id
            && let Some((pinned_task, pinned_model)) = self.get_pinned(sid)
            && !self.is_cooled_down(&pinned_model)
            && !(effective_mode == OptimizationMode::Military && pinned_model.cost_tier <= 1)
        {
            let mut st = self.stats.lock().unwrap();
            st.cache_pinned += 1;
            // Preserving the provider prompt cache avoids re-tokenizing ~75% of the active context.
            st.estimated_tokens_saved += u64::from(req.estimated_context_tokens) * 3 / 4;
            drop(st);
            let lane = pinned_task.spec().default_lane;
            let fallbacks =
                self.available_for_task(catalog, pinned_task, &pinned_model.id, effective_mode);
            return Ok(RouteDecision {
                task: pinned_task,
                lane,
                mode: effective_mode,
                model: pinned_model,
                score: 0,
                fallbacks,
                cache_pinned: true,
                escalated: false,
                ecc_workflows: ecc_list(pinned_task, effective_mode),
                reason: "tool continuation pinned to active turn model for prompt cache"
                    .to_string(),
            });
        }

        // 3. Deterministic <1ms bilingual task classification + full cross-provider evaluation.
        let (mut task, mut reason) =
            classify_task(&req.prompt, req.has_images, req.estimated_context_tokens);
        let mut escalated = false;

        if req.prior_turn_failed {
            escalated = true;
            self.stats.lock().unwrap().escalations += 1;
            if !matches!(
                task,
                TaskKind::Debugging
                    | TaskKind::Architecture
                    | TaskKind::Security
                    | TaskKind::DeviceControl
            ) {
                task = TaskKind::Debugging;
            }
            reason = format!(
                "escalated to {} after prior turn failure or correction",
                task.spec().slug
            );
        }

        self.select_for_task(
            catalog,
            task,
            effective_mode,
            req,
            escalated,
            reason,
            military_reason,
        )
    }

    pub fn mark_cooldown(&self, model: &DiscoveredModel, duration: Duration) {
        let key = model_key(model);
        self.cooldowns
            .lock()
            .unwrap()
            .insert(key, Instant::now() + duration);
        self.stats.lock().unwrap().failovers += 1;
    }

    pub fn stats(&self) -> RoutingStats {
        self.stats.lock().unwrap().clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn select_for_task(
        &self,
        catalog: &Catalog,
        task: TaskKind,
        mode: OptimizationMode,
        req: &RouteRequest,
        escalated: bool,
        reason: String,
        military_reason: Option<&str>,
    ) -> Result<RouteDecision, String> {
        let mut ranked = rank_models_for_task_hybrid(catalog, task, Some(&self.ledger), mode);
        if ranked.is_empty() {
            return Err(
                "no models discovered; authenticate a provider with `amr auth key <provider>` or start Ollama"
                    .to_string(),
            );
        }

        // Filter to models with sufficient context window when any match.
        let ctx_ok: Vec<_> = ranked
            .iter()
            .filter(|(m, _, _)| m.context_window >= req.estimated_context_tokens)
            .cloned()
            .collect();
        if !ctx_ok.is_empty() {
            ranked = ctx_ok;
        }

        // Prefer non-cooled-down models first, preserving evaluated rank order.
        let (healthy, cooling): (Vec<_>, Vec<_>) = ranked
            .into_iter()
            .partition(|(m, _, _)| !self.is_cooled_down(m));
        let mut ordered = healthy;
        ordered.extend(cooling);

        let (chosen, score, eval_note) = ordered.remove(0);
        if mode != OptimizationMode::Military && chosen.cost_tier <= 1 {
            // Routing routine/fast tasks to an economical or local model saves ~60% frontier token cost.
            self.stats.lock().unwrap().estimated_tokens_saved +=
                u64::from(req.estimated_context_tokens).max(256) * 3 / 5;
        }
        let fallbacks = ordered.into_iter().map(|(m, _, _)| m).collect();

        if let Some(sid) = &req.session_id {
            self.session_pins
                .lock()
                .unwrap()
                .insert(sid.clone(), (task, chosen.clone(), Instant::now()));
        }

        let lane = if mode == OptimizationMode::Military && task.spec().default_lane != Lane::Vision
        {
            Lane::Reasoning
        } else {
            task.spec().default_lane
        };
        let full_reason = prepend_reason(
            military_reason,
            format!("{reason}; score={score} ({eval_note})"),
        );

        Ok(RouteDecision {
            task,
            lane,
            mode,
            model: chosen,
            score,
            fallbacks,
            cache_pinned: false,
            escalated,
            ecc_workflows: ecc_list(task, mode),
            reason: full_reason,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn select_from_lane(
        &self,
        catalog: &Catalog,
        task: TaskKind,
        lane: Lane,
        mode: OptimizationMode,
        req: &RouteRequest,
        escalated: bool,
        reason: String,
    ) -> Result<RouteDecision, String> {
        let mut candidates: Vec<_> = catalog
            .candidates(lane)
            .into_iter()
            .filter(|m| m.context_window >= req.estimated_context_tokens)
            .collect();

        if candidates.is_empty() {
            candidates = catalog.candidates(lane);
        }
        if candidates.is_empty() {
            return Err(
                "no models discovered; authenticate a provider with `amr auth key <provider>` or start Ollama"
                    .to_string(),
            );
        }

        let (healthy, cooling): (Vec<_>, Vec<_>) = candidates
            .into_iter()
            .partition(|m| !self.is_cooled_down(m));
        let mut ordered = healthy;
        ordered.extend(cooling);

        let chosen = ordered.remove(0);
        for extra in catalog.candidates(Lane::Balanced) {
            if extra.id != chosen.id && !ordered.iter().any(|m| m.id == extra.id) {
                ordered.push(extra);
            }
        }
        if let Some(sid) = &req.session_id {
            self.session_pins
                .lock()
                .unwrap()
                .insert(sid.clone(), (task, chosen.clone(), Instant::now()));
        }

        Ok(RouteDecision {
            task,
            lane,
            mode,
            model: chosen,
            score: 0,
            fallbacks: ordered,
            cache_pinned: false,
            escalated,
            ecc_workflows: ecc_list(task, mode),
            reason,
        })
    }

    fn get_pinned(&self, sid: &str) -> Option<(TaskKind, DiscoveredModel)> {
        let mut pins = self.session_pins.lock().unwrap();
        let (task, model, at) = pins.get(sid)?;
        if at.elapsed() > Duration::from_secs(1800) {
            pins.remove(sid);
            return None;
        }
        Some((*task, model.clone()))
    }

    fn is_cooled_down(&self, model: &DiscoveredModel) -> bool {
        let key = model_key(model);
        let mut map = self.cooldowns.lock().unwrap();
        match map.get(&key) {
            Some(until) if *until > Instant::now() => true,
            Some(_) => {
                map.remove(&key);
                false
            }
            None => false,
        }
    }

    fn available_for_task(
        &self,
        catalog: &Catalog,
        task: TaskKind,
        exclude_id: &str,
        mode: OptimizationMode,
    ) -> Vec<DiscoveredModel> {
        rank_models_for_task_hybrid(catalog, task, Some(&self.ledger), mode)
            .into_iter()
            .map(|(m, _, _)| m)
            .filter(|m| m.id != exclude_id && !self.is_cooled_down(m))
            .collect()
    }
}

fn is_military_model_alias(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "auto:military" | "military" | "auto:grado-militar" | "grado-militar" | "auto:militar"
    )
}

fn prepend_reason(prefix: Option<&str>, base: String) -> String {
    match prefix {
        Some(p) => format!("{p}; {base}"),
        None => base,
    }
}

fn ecc_list(task: TaskKind, mode: OptimizationMode) -> Vec<String> {
    ecc_workflows_for_task_and_mode(task, mode)
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

fn default_task_for_lane(lane: Lane) -> TaskKind {
    match lane {
        Lane::Fast => TaskKind::Quick,
        Lane::Balanced => TaskKind::Coding,
        Lane::Reasoning => TaskKind::Architecture,
        Lane::Vision => TaskKind::VisionUi,
    }
}

fn parse_virtual_lane(raw: &str) -> Option<Lane> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto:fast" => Some(Lane::Fast),
        "auto:balanced" => Some(Lane::Balanced),
        "auto:reasoning" => Some(Lane::Reasoning),
        "auto:vision" => Some(Lane::Vision),
        _ => None,
    }
}

fn find_exact_model(catalog: &Catalog, requested: &str) -> Option<DiscoveredModel> {
    catalog
        .models
        .iter()
        .find(|m| {
            m.id.eq_ignore_ascii_case(requested)
                || format!("{}/{}", m.provider.spec().slug, m.id).eq_ignore_ascii_case(requested)
        })
        .cloned()
}

fn model_key(m: &DiscoveredModel) -> String {
    format!("{}/{}", m.provider.spec().slug, m.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::infer_model;
    use crate::providers::ProviderId;

    fn sample_catalog() -> Catalog {
        Catalog {
            providers: vec![],
            models: vec![
                infer_model(ProviderId::OpenAi, "gpt-5-mini").unwrap(),
                infer_model(ProviderId::Anthropic, "claude-sonnet-4-5").unwrap(),
                infer_model(ProviderId::OpenAi, "o3").unwrap(),
                infer_model(ProviderId::Gemini, "gemini-2.5-pro").unwrap(),
            ],
        }
    }

    #[test]
    fn routes_tasks_pins_tool_continuations_and_handles_failover() {
        let router = RouterState::default();
        let catalog = sample_catalog();

        let fast = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "Summarize this commit message".into(),
                    requested_model: Some("auto".into()),
                    session_id: Some("s1".into()),
                    is_tool_continuation: false,
                    has_images: false,
                    prior_turn_failed: false,
                    estimated_context_tokens: 500,
                    mode_override: None,
                },
            )
            .unwrap();
        assert_eq!(fast.task, TaskKind::Quick);
        assert_eq!(fast.lane, Lane::Fast);
        assert_eq!(fast.model.id, "gpt-5-mini");

        // Tool continuation stays pinned to preserve prompt cache.
        let pinned = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "tool_result: architecture deadlock trace".into(),
                    requested_model: Some("auto".into()),
                    session_id: Some("s1".into()),
                    is_tool_continuation: true,
                    has_images: false,
                    prior_turn_failed: false,
                    estimated_context_tokens: 1500,
                    mode_override: None,
                },
            )
            .unwrap();
        assert!(pinned.cache_pinned);
        assert_eq!(pinned.model.id, "gpt-5-mini");

        // Explicit virtual task alias works directly.
        let atlassian = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "Draft release notes".into(),
                    requested_model: Some("auto:atlassian".into()),
                    session_id: None,
                    is_tool_continuation: false,
                    has_images: false,
                    prior_turn_failed: false,
                    estimated_context_tokens: 500,
                    mode_override: None,
                },
            )
            .unwrap();
        assert_eq!(atlassian.task, TaskKind::Atlassian);

        // New turn with prior failure escalates automatically.
        let escalated = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "Try again".into(),
                    requested_model: Some("auto".into()),
                    session_id: Some("s1".into()),
                    is_tool_continuation: false,
                    has_images: false,
                    prior_turn_failed: true,
                    estimated_context_tokens: 2000,
                    mode_override: None,
                },
            )
            .unwrap();
        assert_eq!(escalated.task, TaskKind::Debugging);
        assert_eq!(escalated.lane, Lane::Reasoning);
        assert!(escalated.escalated);

        // Cooldown triggers automatic failover to next candidate.
        router.mark_cooldown(&escalated.model, Duration::from_secs(60));
        let failover = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "Redesign the concurrency architecture".into(),
                    requested_model: Some("auto".into()),
                    session_id: Some("s2".into()),
                    is_tool_continuation: false,
                    has_images: false,
                    prior_turn_failed: false,
                    estimated_context_tokens: 2000,
                    mode_override: None,
                },
            )
            .unwrap();
        assert_ne!(failover.model.id, escalated.model.id);
    }

    #[test]
    fn military_grade_prioritizes_quality_over_efficiency_and_breaks_cheap_pin() {
        let router = RouterState::default();
        let catalog = sample_catalog();

        // 1. Prompt cue "grado militar" upgrades mode, picks frontier model, lane Reasoning, and full ECC.
        let prompted = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "Resume este cambio en grado militar".into(),
                    requested_model: Some("auto".into()),
                    session_id: Some("m1".into()),
                    is_tool_continuation: false,
                    has_images: false,
                    prior_turn_failed: false,
                    estimated_context_tokens: 500,
                    mode_override: None,
                },
            )
            .unwrap();
        assert_eq!(prompted.mode, OptimizationMode::Military);
        assert_eq!(prompted.lane, Lane::Reasoning);
        assert!(
            matches!(prompted.model.id.as_str(), "o3" | "gemini-2.5-pro"),
            "expected frontier model, got {}",
            prompted.model.id
        );
        assert!(
            prompted
                .ecc_workflows
                .contains(&"security-review".to_string())
        );
        assert!(prompted.ecc_workflows.contains(&"eval-harness".to_string()));

        // 2. Virtual alias auto:military preserves task classification (e.g. Atlassian).
        let aliased = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "Crea un ticket en Jira para el despliegue".into(),
                    requested_model: Some("auto:military".into()),
                    session_id: None,
                    is_tool_continuation: false,
                    has_images: false,
                    prior_turn_failed: false,
                    estimated_context_tokens: 500,
                    mode_override: None,
                },
            )
            .unwrap();
        assert_eq!(aliased.mode, OptimizationMode::Military);
        assert_eq!(aliased.task, TaskKind::Atlassian);

        // 3. Cheap pin on gpt-5-mini is broken when military grade is active.
        let cheap = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "Format date".into(),
                    requested_model: Some("auto".into()),
                    session_id: Some("pin-sess".into()),
                    is_tool_continuation: false,
                    has_images: false,
                    prior_turn_failed: false,
                    estimated_context_tokens: 300,
                    mode_override: None,
                },
            )
            .unwrap();
        assert_eq!(cheap.model.id, "gpt-5-mini");

        let broken = router
            .decide(
                &catalog,
                &RouteRequest {
                    prompt: "tool_result: continue".into(),
                    requested_model: Some("auto".into()),
                    session_id: Some("pin-sess".into()),
                    is_tool_continuation: true,
                    has_images: false,
                    prior_turn_failed: false,
                    estimated_context_tokens: 800,
                    mode_override: Some(OptimizationMode::Military),
                },
            )
            .unwrap();
        assert!(!broken.cache_pinned);
        assert_eq!(broken.mode, OptimizationMode::Military);
        assert_ne!(broken.model.id, "gpt-5-mini");
    }
}
