# Agent Model Router — Development Plan

**Revision 2 · 31 December 2026 · Implementation plan**

## Goal and boundaries

Provide a single zero-config Rust binary (`amr`) that coding agents (**Codex**, **GitHub Copilot**, **Gemini CLI**, **OpenCode**) and the rest of the **Agent** ecosystem can use to automatically discover available models across all connected providers and route every turn to the best quality/cost model for the task—requiring **no manual routing config files**, only provider authentication (API key or web/OAuth login).

```mermaid
flowchart LR
  Agents["Codex / OpenCode / Gemini CLI / Copilot"] -->|HTTP loopback 127.0.0.1| AMR["agent-model-router (Rust / Axum)"]
  AMR -->|Secrets only| Vault["OS Keyring (amk-vault on AMK main)"]
  AMR -->|Live catalog + SSE inference| Providers["OpenAI / GitHub Models / Gemini / Anthropic / Ollama"]
  AMR -->|agent.router.v1 JSON| Studio["Agent Memory Studio (Agentes + Reevaluar + Mobile)"]
  AMR <-->|Empirical outcomes + sync-memory| AMK["Agent Memory Kit (Global Memory)"]
```

### Design & ecosystem boundary
- **Zero routing config files** for normal operation; secrets stay exclusively in the OS keyring (`amk-vault`) or standard environment variables.
- **Zero prompts, outputs, or secrets** in `router.json`, `outcomes.json`, `doctor --json`, or AMK memory summaries.
- **ECC vs. Rust harness boundary:** keep [affaan-m/ECC](https://github.com/affaan-m/ECC) as the upstream source for engineering workflow skills (`eval-harness`, `rust-testing`, `verification-loop`); implement only the **executable, deterministic Rust model benchmark harness** inside `agent-model-router` so evaluations run natively with zero Node/Python runtime dependencies and zero LLM-judge cost.

---

## Milestones

| Milestone | Scope | Status | Exit criteria |
| --- | --- | --- | --- |
| **M0 · Baseline & Contracts** | Rust 2024 crate, `unsafe_code = "forbid"`, MIT license, `contracts/router-v1.*`, `skills/amr-guide`, CI (`fmt`, `clippy`, `test`) on Linux, Windows and macOS. | **Done** | Clean builds and tests pass on Linux, Windows and macOS; `amr-guide` validated by `amk-skills`. |
| **M1 · Zero-Config Auth & Keyring** | OS keyring storage (`amr auth key\|login\|status\|remove`), GitHub Device Flow web auth, passive env-var & local Ollama/LM Studio detection. | **Done** | Zero secret files written; `Zeroizing` buffers everywhere; compatible with `amk-vault` merged on `agent-memory-kit/main`. |
| **M2 · Live Discovery & 16-Task Matrix** | Parallel live catalog discovery across OpenAI, Anthropic, Gemini, GitHub Models, OpenRouter, Ollama, LM Studio; 8-dimensional capability scoring across **16 task categories** (`architecture`, `coding`, `debugging`, `code_review`, `security`, `database_sql`, `devops_ci`, `testing`, `device_control`, `documentation`, `translation`, `atlassian`, `project_management`, `research`, `vision_ui`, `quick`). | **Done** | `amr evaluate` and `amr tasks` rank all discovered models deterministically across all connected providers. |
| **M3 · Cache-Friendly Router, SSE & Empirical Ledger** | `<1 ms` bilingual (ES/EN) turn classifier, session turn-pinning (preserves prompt cache), escalation on failure, cooldown failover, true **SSE streaming passthrough** across OpenAI/Responses/Anthropic/Gemini, persistent metadata-only `OutcomeLedger` (`outcomes.json`), and token-savings tracking. | **Done** | Mock upstream E2E tests pass for discovery, routing, `auto:<task>`, SSE streaming, `429` failover, and `estimated_tokens_saved > 0`. |
| **M4 · Quality/Cost Modes, Military Grade, Deterministic Rust Benchmark & Studio Re-evaluation** | Add zero-config optimization presets (`--mode economy\|balanced\|quality\|military`, `auto:military`, `x-amr-mode: military`, and prompt detection for `"grado militar"` / `"military grade"`), an opt-in **deterministic Rust benchmark harness** (`amr evaluate --benchmark`, `<500` tokens/model, 0 LLM-judge cost: strict JSON/tool schema, minimal code patch, EN↔ES technical translation preserving identifiers, TTFT & tokens/s), escalated ECC verification workflows in `military` mode, and direct invocation from **Agent Memory Studio's "Reevaluar modelos" button** (`POST /api/v1/router/reevaluate`) + AMK `sync-memory` / `amk brief` feedback loop. | **Planned** | Studio button re-evaluates all configured providers on demand (0-token fast mode + opt-in real benchmark), updates all 16 tasks live across all four modes (`economy`/`balanced`/`quality`/`military`), persists verified scores to `outcomes.json` + AMK, and demonstrates measurable cost/token reduction at equal pass rate (or maximum frontier quality in `military` mode). |
| **M5 · Release Packaging & Client Matrix** | Signed/checksummed releases for Linux, Windows, and macOS (`x86_64` + `arm64`), direct `amk-vault` adoption from `agent-memory-kit/main`, and real-client verification matrix (`Codex`, `OpenCode`, `Gemini CLI`, `Copilot`). | **Planned** | Second operator reproduces zero-config setup and verifies token/cost savings on real coding, Atlassian, and SkyVektor `device_control` workflows. |
