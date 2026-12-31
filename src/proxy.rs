use crate::benchmark::OptimizationMode;
use crate::discovery::{Catalog, Lane};
use crate::providers::{ProviderId, ResolvedProvider, WireProtocol};
use crate::router::{RouteRequest, RouterState};
use crate::tasks::{ALL_TASKS, TaskKind};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::RwLock;

#[derive(Clone)]
pub struct ProxyState {
    pub client: Client,
    pub providers: Arc<HashMap<ProviderId, ResolvedProvider>>,
    pub catalog: Arc<RwLock<Catalog>>,
    pub router: Arc<RouterState>,
}

impl ProxyState {
    pub fn new(providers: Vec<ResolvedProvider>, catalog: Catalog) -> Self {
        Self::with_router(providers, catalog, RouterState::default())
    }

    pub fn with_router(
        providers: Vec<ResolvedProvider>,
        catalog: Catalog,
        router: RouterState,
    ) -> Self {
        let map = providers
            .into_iter()
            .map(|p| (p.spec.id, p))
            .collect::<HashMap<_, _>>();
        let client = Client::builder()
            .user_agent("agent-model-router/0.1")
            .timeout(Duration::from_secs(120))
            .build()
            .expect("reqwest client builds");
        Self {
            client,
            providers: Arc::new(map),
            catalog: Arc::new(RwLock::new(catalog)),
            router: Arc::new(router),
        }
    }
}

pub fn build_app(state: ProxyState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/v1/models", get(list_models))
        .route("/v1/chat/completions", post(chat_completions))
        .route("/v1/responses", post(responses_api))
        .route("/v1/messages", post(anthropic_messages))
        .route("/v1beta/models/{model_action}", post(gemini_generate))
        .with_state(state)
}

pub async fn serve(
    port: u16,
    state: ProxyState,
) -> Result<(String, tokio::task::JoinHandle<std::io::Result<()>>), std::io::Error> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    let app = build_app(state);
    let url = format!("http://{addr}");
    let handle = tokio::spawn(async move { axum::serve(listener, app).await });
    Ok((url, handle))
}

async fn healthz(State(state): State<ProxyState>) -> Json<Value> {
    let catalog = state.catalog.read().await;
    Json(json!({
        "status": "ok",
        "models": catalog.models.len(),
        "lanes": catalog.lane_summary(),
        "stats": state.router.stats()
    }))
}

async fn list_models(State(state): State<ProxyState>) -> Json<Value> {
    let catalog = state.catalog.read().await;
    let mut data = vec![
        json!({"id": "auto", "object": "model", "owned_by": "agent-model-router"}),
        json!({"id": "auto:fast", "object": "model", "owned_by": "agent-model-router"}),
        json!({"id": "auto:balanced", "object": "model", "owned_by": "agent-model-router"}),
        json!({"id": "auto:reasoning", "object": "model", "owned_by": "agent-model-router"}),
        json!({"id": "auto:vision", "object": "model", "owned_by": "agent-model-router"}),
        json!({
            "id": "auto:military",
            "object": "model",
            "owned_by": "agent-model-router",
            "description": "Military-grade mode: prioritizes maximum quality and full ECC verification over cost or latency"
        }),
    ];
    for t in ALL_TASKS {
        data.push(json!({
            "id": format!("auto:{}", t.slug),
            "object": "model",
            "owned_by": "agent-model-router",
            "description": t.description
        }));
    }
    for m in &catalog.models {
        data.push(json!({
            "id": format!("{}/{}", m.provider.spec().slug, m.id),
            "object": "model",
            "owned_by": m.provider.spec().slug,
            "context_window": m.context_window,
            "lanes": m.lanes
        }));
    }
    Json(json!({"object": "list", "data": data}))
}

async fn chat_completions(
    State(state): State<ProxyState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    let req = extract_openai_chat_request(&payload, &headers);
    dispatch_with_failover(&state, req, payload, UpstreamFormat::OpenAiChat).await
}

async fn responses_api(
    State(state): State<ProxyState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    let prompt = payload["input"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| payload["input"].to_string());
    let req = RouteRequest {
        prompt,
        requested_model: payload["model"].as_str().map(str::to_string),
        session_id: header_str(&headers, "x-amr-session"),
        is_tool_continuation: payload["previous_response_id"].is_string(),
        has_images: payload.to_string().contains("input_image"),
        prior_turn_failed: header_bool(&headers, "x-amr-prior-failed"),
        estimated_context_tokens: estimate_tokens(&payload),
        mode_override: header_str(&headers, "x-amr-mode")
            .and_then(|v| OptimizationMode::from_str_opt(&v)),
    };
    dispatch_with_failover(&state, req, payload, UpstreamFormat::OpenAiResponses).await
}

async fn anthropic_messages(
    State(state): State<ProxyState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    let req = extract_openai_chat_request(&payload, &headers);
    dispatch_with_failover(&state, req, payload, UpstreamFormat::AnthropicMessages).await
}

async fn gemini_generate(
    State(state): State<ProxyState>,
    Path(model_action): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Response {
    let (model, _action) = model_action
        .split_once(':')
        .unwrap_or((model_action.as_str(), "generateContent"));
    let prompt = payload["contents"].to_string();
    let req = RouteRequest {
        prompt,
        requested_model: Some(model.to_string()),
        session_id: header_str(&headers, "x-amr-session"),
        is_tool_continuation: false,
        has_images: payload.to_string().contains("inlineData"),
        prior_turn_failed: header_bool(&headers, "x-amr-prior-failed"),
        estimated_context_tokens: estimate_tokens(&payload),
        mode_override: header_str(&headers, "x-amr-mode")
            .and_then(|v| OptimizationMode::from_str_opt(&v)),
    };
    dispatch_with_failover(&state, req, payload, UpstreamFormat::GeminiGenerate).await
}

#[derive(Clone, Copy)]
enum UpstreamFormat {
    OpenAiChat,
    OpenAiResponses,
    AnthropicMessages,
    GeminiGenerate,
}

async fn dispatch_with_failover(
    state: &ProxyState,
    route_req: RouteRequest,
    original_payload: Value,
    format: UpstreamFormat,
) -> Response {
    let decision = {
        let catalog = state.catalog.read().await;
        match state.router.decide(&catalog, &route_req) {
            Ok(d) => d,
            Err(msg) => {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({"error": {"message": msg, "type": "router_unavailable"}})),
                )
                    .into_response();
            }
        }
    };

    let wants_stream = original_payload["stream"].as_bool().unwrap_or(false);
    let extra_fallbacks = if decision.mode == OptimizationMode::Military {
        3
    } else {
        2
    };
    let mut attempts = vec![decision.model.clone()];
    attempts.extend(decision.fallbacks.into_iter().take(extra_fallbacks));

    let mut last_error = "all upstream candidates failed".to_string();
    for candidate in attempts {
        let Some(provider) = state.providers.get(&candidate.provider) else {
            continue;
        };
        let started = std::time::Instant::now();
        match forward_to_provider(
            &state.client,
            provider,
            &candidate.id,
            &original_payload,
            format,
            wants_stream,
        )
        .await
        {
            Ok(resp) if resp.status().is_success() => {
                let elapsed = started.elapsed().as_millis() as u64;
                state.router.ledger().record_success(
                    candidate.provider.spec().slug,
                    &candidate.id,
                    decision.task,
                    elapsed,
                );
                let status = resp.status();
                let is_sse = wants_stream
                    || resp
                        .headers()
                        .get(reqwest::header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok())
                        .is_some_and(|ct| ct.contains("text/event-stream"));
                if is_sse {
                    let body = axum::body::Body::from_stream(resp.bytes_stream());
                    let mut out = Response::new(body);
                    *out.status_mut() = status;
                    insert_header(
                        out.headers_mut(),
                        "content-type",
                        "text/event-stream; charset=utf-8",
                    );
                    attach_routing_headers(
                        out.headers_mut(),
                        candidate.provider.spec().slug,
                        &candidate.id,
                        decision.task,
                        decision.lane,
                        decision.mode,
                        decision.cache_pinned,
                    );
                    return out;
                }
                let json_body: Value = resp.json().await.unwrap_or_else(
                    |_| json!({"error": {"message": "non-JSON upstream response"}}),
                );
                return build_routed_response(
                    status,
                    json_body,
                    candidate.provider.spec().slug,
                    &candidate.id,
                    decision.task,
                    decision.lane,
                    decision.mode,
                    decision.cache_pinned,
                );
            }
            Ok(resp)
                if resp.status() == StatusCode::TOO_MANY_REQUESTS
                    || resp.status().is_server_error() =>
            {
                let status = resp.status();
                state.router.ledger().record_failure(
                    candidate.provider.spec().slug,
                    &candidate.id,
                    decision.task,
                    true,
                );
                state
                    .router
                    .mark_cooldown(&candidate, Duration::from_secs(30));
                last_error = format!("{} returned HTTP {status}", candidate.provider.spec().slug);
                continue;
            }
            Ok(resp) => {
                let status = resp.status();
                state.router.ledger().record_failure(
                    candidate.provider.spec().slug,
                    &candidate.id,
                    decision.task,
                    false,
                );
                let json_body: Value = resp.json().await.unwrap_or_else(
                    |_| json!({"error": {"message": "non-JSON upstream response"}}),
                );
                return build_routed_response(
                    status,
                    json_body,
                    candidate.provider.spec().slug,
                    &candidate.id,
                    decision.task,
                    decision.lane,
                    decision.mode,
                    decision.cache_pinned,
                );
            }
            Err(err) => {
                state.router.ledger().record_failure(
                    candidate.provider.spec().slug,
                    &candidate.id,
                    decision.task,
                    true,
                );
                state
                    .router
                    .mark_cooldown(&candidate, Duration::from_secs(30));
                last_error = err;
            }
        }
    }

    (
        StatusCode::BAD_GATEWAY,
        Json(json!({"error": {"message": last_error, "type": "upstream_failover_exhausted"}})),
    )
        .into_response()
}

async fn forward_to_provider(
    client: &Client,
    provider: &ResolvedProvider,
    model_id: &str,
    payload: &Value,
    incoming: UpstreamFormat,
    wants_stream: bool,
) -> Result<reqwest::Response, String> {
    let mut forwarded = payload.clone();
    if let Some(obj) = forwarded.as_object_mut() {
        obj.insert("model".to_string(), Value::String(model_id.to_string()));
    }

    let (url, req_builder) = match (provider.spec.protocol, incoming) {
        (WireProtocol::OpenAiCompat, UpstreamFormat::OpenAiResponses) => {
            let url = format!("{}/responses", provider.base_url);
            let mut b = client.post(&url).json(&forwarded);
            if let Some(s) = &provider.secret {
                b = b.bearer_auth(s.as_str());
            }
            (url, b)
        }
        (WireProtocol::OpenAiCompat, _) => {
            let url = format!("{}/chat/completions", provider.base_url);
            let mut b = client.post(&url).json(&forwarded);
            if let Some(s) = &provider.secret {
                b = b.bearer_auth(s.as_str());
            }
            (url, b)
        }
        (WireProtocol::Ollama, _) => {
            let url = format!("{}/v1/chat/completions", provider.base_url);
            let b = client.post(&url).json(&forwarded);
            (url, b)
        }
        (WireProtocol::Anthropic, _) => {
            let url = format!("{}/messages", provider.base_url);
            let body = if matches!(incoming, UpstreamFormat::AnthropicMessages) {
                forwarded
            } else {
                openai_to_anthropic_payload(&forwarded, model_id)
            };
            let mut b = client
                .post(&url)
                .header("anthropic-version", "2023-06-01")
                .json(&body);
            if let Some(s) = &provider.secret {
                b = b.header("x-api-key", s.as_str());
            }
            (url, b)
        }
        (WireProtocol::Gemini, _) => {
            let action = if wants_stream {
                "streamGenerateContent?alt=sse"
            } else {
                "generateContent"
            };
            let url = format!("{}/models/{model_id}:{action}", provider.base_url);
            let body = if matches!(incoming, UpstreamFormat::GeminiGenerate) {
                forwarded
            } else {
                openai_to_gemini_payload(&forwarded)
            };
            let mut b = client.post(&url).json(&body);
            if let Some(s) = &provider.secret {
                b = b.header("x-goog-api-key", s.as_str());
            }
            (url, b)
        }
    };

    req_builder
        .send()
        .await
        .map_err(|_| format!("failed to reach upstream {url}"))
}

fn openai_to_anthropic_payload(payload: &Value, model_id: &str) -> Value {
    let messages = payload["messages"].as_array().cloned().unwrap_or_default();
    let mut system_parts = Vec::new();
    let mut out_msgs = Vec::new();
    for msg in messages {
        match msg["role"].as_str() {
            Some("system") => {
                if let Some(s) = msg["content"].as_str() {
                    system_parts.push(s.to_string());
                }
            }
            Some(role @ ("user" | "assistant")) => {
                out_msgs.push(json!({"role": role, "content": msg["content"]}));
            }
            _ => {}
        }
    }
    let mut body = json!({
        "model": model_id,
        "max_tokens": payload["max_tokens"].as_u64().unwrap_or(4096),
        "messages": out_msgs,
    });
    if !system_parts.is_empty() {
        body["system"] = Value::String(system_parts.join("\n"));
    }
    body
}

fn openai_to_gemini_payload(payload: &Value) -> Value {
    let contents: Vec<Value> = payload["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let text = m["content"].as_str()?;
            let role = if m["role"].as_str() == Some("assistant") {
                "model"
            } else {
                "user"
            };
            Some(json!({"role": role, "parts": [{"text": text}]}))
        })
        .collect();
    json!({"contents": contents})
}

#[allow(clippy::too_many_arguments)]
fn attach_routing_headers(
    headers: &mut HeaderMap,
    provider: &str,
    model: &str,
    task: TaskKind,
    lane: Lane,
    mode: OptimizationMode,
    cache_pinned: bool,
) {
    insert_header(headers, "x-amr-provider", provider);
    insert_header(headers, "x-amr-model", model);
    insert_header(headers, "x-amr-task", task.spec().slug);
    insert_header(headers, "x-amr-lane", &format!("{lane:?}").to_lowercase());
    insert_header(headers, "x-amr-mode", mode.slug());
    insert_header(
        headers,
        "x-amr-ecc-workflow",
        &crate::benchmark::ecc_workflows_for_task_and_mode(task, mode).join(","),
    );
    insert_header(
        headers,
        "x-amr-cache-pinned",
        if cache_pinned { "true" } else { "false" },
    );
}

#[allow(clippy::too_many_arguments)]
fn build_routed_response(
    status: StatusCode,
    body: Value,
    provider: &str,
    model: &str,
    task: TaskKind,
    lane: Lane,
    mode: OptimizationMode,
    cache_pinned: bool,
) -> Response {
    let mut resp = (status, Json(body)).into_response();
    attach_routing_headers(
        resp.headers_mut(),
        provider,
        model,
        task,
        lane,
        mode,
        cache_pinned,
    );
    resp
}

fn insert_header(headers: &mut HeaderMap, name: &'static str, value: &str) {
    if let Ok(val) = HeaderValue::from_str(value) {
        headers.insert(HeaderName::from_static(name), val);
    }
}

fn extract_openai_chat_request(payload: &Value, headers: &HeaderMap) -> RouteRequest {
    let messages = payload["messages"].as_array();
    let last_msg = messages.and_then(|m| m.last());
    let is_tool_continuation = last_msg
        .and_then(|m| m["role"].as_str())
        .is_some_and(|r| r == "tool" || r == "function");

    let prompt = messages
        .into_iter()
        .flatten()
        .rev()
        .find(|m| m["role"].as_str() == Some("user"))
        .map(|m| match &m["content"] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default();

    let raw = payload.to_string();
    RouteRequest {
        prompt,
        requested_model: payload["model"].as_str().map(str::to_string),
        session_id: header_str(headers, "x-amr-session"),
        is_tool_continuation,
        has_images: raw.contains("image_url") || raw.contains("image/"),
        prior_turn_failed: header_bool(headers, "x-amr-prior-failed"),
        estimated_context_tokens: estimate_tokens(payload),
        mode_override: header_str(headers, "x-amr-mode")
            .and_then(|v| OptimizationMode::from_str_opt(&v)),
    }
}

fn header_str(headers: &HeaderMap, key: &str) -> Option<String> {
    headers
        .get(key)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn header_bool(headers: &HeaderMap, key: &str) -> bool {
    header_str(headers, key).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn estimate_tokens(payload: &Value) -> u32 {
    (payload.to_string().len() / 4)
        .try_into()
        .unwrap_or(u32::MAX)
}
