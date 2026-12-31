use crate::discovery::{Catalog, DiscoveredModel, Lane};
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteDecision {
    pub lane: Lane,
    pub model: DiscoveredModel,
    pub fallbacks: Vec<DiscoveredModel>,
    pub cache_pinned: bool,
    pub escalated: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoutingStats {
    pub requests: u64,
    pub cache_pinned: u64,
    pub escalations: u64,
    pub failovers: u64,
}

pub struct RouterState {
    session_pins: Mutex<HashMap<String, (DiscoveredModel, Instant)>>,
    cooldowns: Mutex<HashMap<String, Instant>>,
    stats: Mutex<RoutingStats>,
}

impl Default for RouterState {
    fn default() -> Self {
        Self {
            session_pins: Mutex::new(HashMap::new()),
            cooldowns: Mutex::new(HashMap::new()),
            stats: Mutex::new(RoutingStats::default()),
        }
    }
}

impl RouterState {
    pub fn decide(&self, catalog: &Catalog, req: &RouteRequest) -> Result<RouteDecision, String> {
        let mut stats = self.stats.lock().unwrap();
        stats.requests += 1;
        drop(stats);

        // 1. Honor explicit virtual lane overrides (e.g. "auto:reasoning") or explicit model IDs.
        if let Some(requested) = req.requested_model.as_deref()
            && !requested.eq_ignore_ascii_case("auto")
            && !requested.trim().is_empty()
        {
            if let Some(lane) = parse_virtual_lane(requested) {
                return self.select_from_lane(
                    catalog,
                    lane,
                    req,
                    false,
                    format!("explicit virtual lane '{requested}'"),
                );
            }
            if let Some(exact) = find_exact_model(catalog, requested) {
                return Ok(RouteDecision {
                    lane: exact.lanes.first().copied().unwrap_or(Lane::Balanced),
                    model: exact,
                    fallbacks: Vec::new(),
                    cache_pinned: false,
                    escalated: false,
                    reason: format!("explicit model '{requested}'"),
                });
            }
        }

        // 2. Cache-friendly turn-boundary pinning: keep the same model during tool continuations
        //    so provider prompt caches are preserved.
        if req.is_tool_continuation
            && let Some(sid) = &req.session_id
            && let Some(pinned) = self.get_pinned(sid)
            && !self.is_cooled_down(&pinned)
        {
            self.stats.lock().unwrap().cache_pinned += 1;
            let lane = pinned.lanes.first().copied().unwrap_or(Lane::Balanced);
            let fallbacks = self.available_candidates(catalog, lane, &pinned.id);
            return Ok(RouteDecision {
                lane,
                model: pinned,
                fallbacks,
                cache_pinned: true,
                escalated: false,
                reason: "tool continuation pinned to active turn model for prompt cache"
                    .to_string(),
            });
        }

        // 3. Deterministic <1ms turn classifier (no extra LLM call needed).
        let (lane, escalated, reason) = classify_turn(req);
        if escalated {
            self.stats.lock().unwrap().escalations += 1;
        }
        self.select_from_lane(catalog, lane, req, escalated, reason)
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

    fn select_from_lane(
        &self,
        catalog: &Catalog,
        lane: Lane,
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

        // Prefer non-cooled-down models first, preserving rank order.
        let (healthy, cooling): (Vec<_>, Vec<_>) = candidates
            .into_iter()
            .partition(|m| !self.is_cooled_down(m));
        let mut ordered = healthy;
        ordered.extend(cooling);

        let chosen = ordered.remove(0);
        // Append remaining catalog models as last-resort failover if every model in this lane is throttled.
        for extra in catalog.candidates(Lane::Balanced) {
            if extra.id != chosen.id && !ordered.iter().any(|m| m.id == extra.id) {
                ordered.push(extra);
            }
        }
        if let Some(sid) = &req.session_id {
            self.session_pins
                .lock()
                .unwrap()
                .insert(sid.clone(), (chosen.clone(), Instant::now()));
        }

        Ok(RouteDecision {
            lane,
            model: chosen,
            fallbacks: ordered,
            cache_pinned: false,
            escalated,
            reason,
        })
    }

    fn get_pinned(&self, sid: &str) -> Option<DiscoveredModel> {
        let mut pins = self.session_pins.lock().unwrap();
        let (model, at) = pins.get(sid)?;
        if at.elapsed() > Duration::from_secs(1800) {
            pins.remove(sid);
            return None;
        }
        Some(model.clone())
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

    fn available_candidates(
        &self,
        catalog: &Catalog,
        lane: Lane,
        exclude_id: &str,
    ) -> Vec<DiscoveredModel> {
        catalog
            .candidates(lane)
            .into_iter()
            .filter(|m| m.id != exclude_id && !self.is_cooled_down(m))
            .collect()
    }
}

pub fn classify_turn(req: &RouteRequest) -> (Lane, bool, String) {
    if req.has_images {
        return (
            Lane::Vision,
            false,
            "request includes image input".to_string(),
        );
    }

    if req.prior_turn_failed {
        return (
            Lane::Reasoning,
            true,
            "escalated to reasoning lane after prior turn failure or correction".to_string(),
        );
    }

    let lower = req.prompt.to_ascii_lowercase();
    let chars = req.prompt.chars().count();

    let reasoning_cues = [
        "architect",
        "architecture",
        "redesign",
        "race condition",
        "deadlock",
        "borrow checker",
        "borrow-checker",
        "security audit",
        "vulnerability",
        "proof",
        "prove",
        "migrate",
        "refactor across",
        "root cause",
        "stack trace",
        "panicked at",
        "concurrency",
        "diseña",
        "arquitectura",
        "audita",
        "depura",
        "concurrencia",
    ];

    let coding_cues = [
        "implement",
        "fix ",
        "bug",
        "test",
        "function",
        "module",
        "diff",
        "patch",
        "compile",
        "cargo",
        "typescript",
        "python",
        "rust",
        "sql",
        "endpoint",
        "implementa",
        "corrige",
        "prueba",
        "```",
    ];

    let reasoning_hits = reasoning_cues
        .iter()
        .filter(|c| lower.contains(**c))
        .count();
    let coding_hits = coding_cues.iter().filter(|c| lower.contains(**c)).count();

    if reasoning_hits >= 1 || chars > 1800 || req.estimated_context_tokens > 80_000 {
        return (
            Lane::Reasoning,
            false,
            format!("complex reasoning/architecture signal (cues={reasoning_hits}, chars={chars})"),
        );
    }

    if coding_hits >= 1 || chars > 260 {
        return (
            Lane::Balanced,
            false,
            format!("standard coding task (cues={coding_hits}, chars={chars})"),
        );
    }

    (
        Lane::Fast,
        false,
        format!("short routine prompt (chars={chars})"),
    )
}

fn parse_virtual_lane(raw: &str) -> Option<Lane> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto:fast" | "fast" => Some(Lane::Fast),
        "auto:balanced" | "balanced" => Some(Lane::Balanced),
        "auto:reasoning" | "reasoning" => Some(Lane::Reasoning),
        "auto:vision" | "vision" => Some(Lane::Vision),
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
    fn routes_simple_complex_vision_and_pins_tool_continuations() {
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
                },
            )
            .unwrap();
        assert_eq!(fast.lane, Lane::Fast);
        assert_eq!(fast.model.id, "gpt-5-mini");

        // Tool continuation stays pinned to preserve prompt cache even if text looks complex.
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
                },
            )
            .unwrap();
        assert!(pinned.cache_pinned);
        assert_eq!(pinned.model.id, "gpt-5-mini");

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
                },
            )
            .unwrap();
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
                },
            )
            .unwrap();
        assert_ne!(failover.model.id, escalated.model.id);
    }
}
