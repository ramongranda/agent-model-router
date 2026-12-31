# Agent Model Router Telemetry Contract (`agent.router.v1`)

This contract defines the sanitized, metadata-only JSON written by `agent-model-router` to `~/.agent-memory-studio/router.json` (or `$STUDIO_ROUTER_REPORT` / `$STUDIO_STATE/router.json`) so [Agent Memory Studio](https://github.com/ramongranda/agent-memory-studio) can display router health, discovered models, and routing decisions alongside AMK, SkyVektor, and Agent DevOps Kit.

## Privacy boundary

- **Never** include API keys, OAuth tokens, prompt text, model outputs, or file contents.
- Only aggregate counters, provider names, model IDs, lane names (`fast`, `balanced`, `reasoning`, `vision`), latency metrics, and `checks[]` with status in `{"ok", "error", "skip"}`.

## Fields

| Field | Type | Description |
| --- | --- | --- |
| `schema` | `"agent.router.v1"` | Fixed contract version identifier. |
| `updated_at` | integer (Unix seconds) | UTC timestamp when the snapshot was written. |
| `listen_url` | string or null | Loopback URL when `amr serve` is running, else `null`. |
| `ok` | boolean | `true` when at least one provider is healthy and no check has status `"error"`. |
| `mode` | `"economy" \| "balanced" \| "quality" \| "military"` (optional) | Active optimization mode used to evaluate task assignments. `military` prioritizes maximum quality and full ECC verification over cost or latency. |
| `hybrid_ecc` | boolean (optional) | `true` when the always-on hybrid ECC workflow + deterministic Rust benchmark evaluator is enabled. |
| `amk_memory_connected` | boolean (optional) | `true` when Agent Memory Kit (`amk`) is detected for empirical memory sync. |
| `checks` | array of `{name, status, detail}` | Compatible with Studio's `devops.json` aggregation (`status` in `ok`, `error`, `skip`). |
| `providers` | array of `{id, auth_mode, healthy, model_count}` | Connected providers and discovered model counts. |
| `lanes` | object `{fast, balanced, reasoning, vision}` | Currently selected primary model ID per lane (or `null`). |
| `tasks` | object `{<task_slug>: "provider/model" \| null}` | Best evaluated model across all connected providers for each of the 16 task categories (`coding`, `testing`, `documentation`, `translation`, `device_control`, `atlassian`, `project_management`, etc.). |
| `stats` | object `{requests, cache_pinned, escalations, failovers, estimated_tokens_saved}` | Session aggregate routing counters including estimated tokens saved by routing away from reasoning models on routine turns. |
