use agent_model_router::discovery::{Catalog, Lane, discover_all};
use agent_model_router::ecosystem::build_report;
use agent_model_router::providers::{ProviderId, ResolvedProvider};
use agent_model_router::proxy::{ProxyState, serve};
use agent_model_router::vault::AuthMode;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use reqwest::Client;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::net::TcpListener;
use zeroize::Zeroizing;

#[derive(Clone)]
struct MockUpstream {
    fail_first_model: Option<String>,
    hits: Arc<AtomicUsize>,
}

async fn start_mock_openai(fail_first_model: Option<&str>) -> String {
    let state = MockUpstream {
        fail_first_model: fail_first_model.map(str::to_string),
        hits: Arc::new(AtomicUsize::new(0)),
    };
    let app = Router::new()
        .route(
            "/models",
            get(|| async {
                Json(json!({
                    "object": "list",
                    "data": [
                        {"id": "gpt-5-mini"},
                        {"id": "o3"},
                        {"id": "text-embedding-3-small"}
                    ]
                }))
            }),
        )
        .route(
            "/chat/completions",
            post(
                |State(st): State<MockUpstream>, Json(body): Json<Value>| async move {
                    use axum::response::IntoResponse;
                    st.hits.fetch_add(1, Ordering::SeqCst);
                    let model = body["model"].as_str().unwrap_or_default().to_string();
                    if st.fail_first_model.as_deref() == Some(model.as_str()) {
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            Json(json!({"error": {"message": "rate limited"}})),
                        )
                            .into_response();
                    }
                    if body["stream"].as_bool() == Some(true) {
                        return (
                            StatusCode::OK,
                            [("content-type", "text/event-stream")],
                            format!("data: {{\"model\":\"{model}\",\"delta\":\"hi\"}}\n\ndata: [DONE]\n\n"),
                        )
                            .into_response();
                    }
                    (
                        StatusCode::OK,
                        Json(json!({
                            "id": "chatcmpl-test",
                            "model": model,
                            "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}}]
                        })),
                    )
                        .into_response()
                },
            ),
        )
        .with_state(state);

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn end_to_end_discovery_routing_failover_and_studio_report() {
    let upstream_url = start_mock_openai(Some("o3")).await;
    let provider = ResolvedProvider {
        spec: ProviderId::OpenAi.spec().clone(),
        base_url: upstream_url,
        auth_mode: AuthMode::Env,
        secret: Some(Zeroizing::new("sk-test-token".to_string())),
    };

    // 1. Live auto-discovery against mock upstream filters out embeddings.
    let catalog: Catalog = discover_all(std::slice::from_ref(&provider)).await;
    assert_eq!(catalog.models.len(), 2);
    assert_eq!(
        catalog.primary_for_lane(Lane::Fast).as_deref(),
        Some("openai/gpt-5-mini")
    );
    assert_eq!(
        catalog.primary_for_lane(Lane::Reasoning).as_deref(),
        Some("openai/o3")
    );

    // 2. Start loopback proxy.
    let proxy_state = ProxyState::new(vec![provider], catalog.clone());
    let (proxy_url, handle) = serve(0, proxy_state.clone()).await.unwrap();
    let client = Client::new();

    // 3. Routine prompt routes to fast lane.
    let fast_resp = client
        .post(format!("{proxy_url}/v1/chat/completions"))
        .header("x-amr-session", "sess-1")
        .json(&json!({
            "model": "auto",
            "messages": [{"role": "user", "content": "Format this date"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(fast_resp.status(), StatusCode::OK);
    assert_eq!(fast_resp.headers()["x-amr-task"], "quick");
    assert_eq!(fast_resp.headers()["x-amr-lane"], "fast");
    assert_eq!(fast_resp.headers()["x-amr-model"], "gpt-5-mini");

    // 4. Complex architecture prompt selects architecture/reasoning (o3), hits 429, and fails over cleanly.
    let complex_resp = client
        .post(format!("{proxy_url}/v1/chat/completions"))
        .header("x-amr-session", "sess-2")
        .json(&json!({
            "model": "auto",
            "messages": [{"role": "user", "content": "Redesign the concurrency architecture to eliminate the deadlock"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(complex_resp.status(), StatusCode::OK);
    assert_eq!(complex_resp.headers()["x-amr-lane"], "reasoning");
    // o3 returned 429, so failover must succeed via gpt-5-mini (the remaining discovered model).
    assert_eq!(complex_resp.headers()["x-amr-model"], "gpt-5-mini");

    // 5. Explicit virtual task alias (e.g., Atlassian / Jira / Confluence) with true SSE streaming.
    let atlassian_resp = client
        .post(format!("{proxy_url}/v1/chat/completions"))
        .json(&json!({
            "model": "auto:atlassian",
            "stream": true,
            "messages": [{"role": "user", "content": "Prepara un borrador de incidencia"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(atlassian_resp.status(), StatusCode::OK);
    assert_eq!(atlassian_resp.headers()["x-amr-task"], "atlassian");
    assert_eq!(
        atlassian_resp.headers()["x-amr-ecc-workflow"],
        "security-review,verification-loop"
    );
    assert!(
        atlassian_resp.headers()["content-type"]
            .to_str()
            .unwrap()
            .contains("text/event-stream")
    );
    let sse_text = atlassian_resp.text().await.unwrap();
    assert!(sse_text.contains("data: [DONE]"));

    // 6. Empirical ledger recorded successes and failovers automatically.
    assert!(!proxy_state.router.ledger().snapshot().is_empty());

    // 7. Sanitized Studio report conforms to agent.router.v1, covers all 16 tasks, tracks token savings, and never leaks secrets.
    let report = build_report(
        &catalog,
        proxy_state.router.stats(),
        Some(proxy_url.clone()),
        false,
    );
    let serialized = serde_json::to_string(&report).unwrap();
    assert!(!serialized.contains("sk-test-token"));
    assert_eq!(report.schema, "agent.router.v1");
    assert!(report.ok);
    assert_eq!(report.tasks.len(), 16);
    assert!(report.tasks.contains_key("atlassian"));
    assert!(report.tasks.contains_key("device_control"));
    assert!(report.tasks.contains_key("translation"));
    assert_eq!(report.stats.requests, 3);
    assert!(report.stats.failovers >= 1);
    assert!(report.stats.estimated_tokens_saved > 0);

    handle.abort();
}

#[tokio::test]
async fn military_grade_selects_frontier_model_and_full_ecc_over_fast_model() {
    let upstream_url = start_mock_openai(None).await;
    let provider = ResolvedProvider {
        spec: ProviderId::OpenAi.spec().clone(),
        base_url: upstream_url,
        auth_mode: AuthMode::Env,
        secret: Some(Zeroizing::new("sk-test-token".to_string())),
    };

    let catalog: Catalog = discover_all(std::slice::from_ref(&provider)).await;
    let proxy_state = ProxyState::new(vec![provider], catalog);
    let (proxy_url, handle) = serve(0, proxy_state).await.unwrap();
    let client = Client::new();

    // 1. Prompt cue ("en grado militar") with model: "auto" escalates a routine prompt to o3.
    let prompt_resp = client
        .post(format!("{proxy_url}/v1/chat/completions"))
        .json(&json!({
            "model": "auto",
            "messages": [{"role": "user", "content": "Format this date en grado militar"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(prompt_resp.status(), StatusCode::OK);
    assert_eq!(prompt_resp.headers()["x-amr-mode"], "military");
    assert_eq!(prompt_resp.headers()["x-amr-model"], "o3");
    assert_eq!(prompt_resp.headers()["x-amr-lane"], "reasoning");
    let ecc = prompt_resp.headers()["x-amr-ecc-workflow"]
        .to_str()
        .unwrap();
    assert!(ecc.contains("security-review"));
    assert!(ecc.contains("eval-harness"));

    // 2. Virtual alias auto:military forces military mode on a routine prompt.
    let alias_resp = client
        .post(format!("{proxy_url}/v1/chat/completions"))
        .json(&json!({
            "model": "auto:military",
            "messages": [{"role": "user", "content": "Format this date"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(alias_resp.status(), StatusCode::OK);
    assert_eq!(alias_resp.headers()["x-amr-mode"], "military");
    assert_eq!(alias_resp.headers()["x-amr-model"], "o3");

    // 3. Explicit x-amr-mode: military header forces military mode on a routine prompt.
    let header_resp = client
        .post(format!("{proxy_url}/v1/chat/completions"))
        .header("x-amr-mode", "military")
        .json(&json!({
            "model": "auto",
            "messages": [{"role": "user", "content": "Format this date"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(header_resp.status(), StatusCode::OK);
    assert_eq!(header_resp.headers()["x-amr-mode"], "military");
    assert_eq!(header_resp.headers()["x-amr-model"], "o3");

    handle.abort();
}
