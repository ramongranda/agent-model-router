# Agent Model Router — Development Plan

**Revision 1 · 31 December 2026 · Implementation plan**

## Goal and boundaries

Provide a single zero-config Rust binary (`amr`) that coding agents (**Codex**, **GitHub Copilot**, **Gemini CLI**, **OpenCode**) and the rest of the **Agent** ecosystem can use to automatically discover available models and route every turn to the best model for the task—requiring **no manual routing config files**, only provider authentication (API key or web/OAuth login).

```mermaid
flowchart LR
  Agents["Codex / OpenCode / Gemini CLI / Copilot"] -->|HTTP loopback 127.0.0.1| AMR["agent-model-router (Rust / Axum)"]
  AMR -->|Secrets only| Vault["OS Keyring (amk-vault namespace)"]
  AMR -->|Live catalog + inference| Providers["OpenAI / GitHub Models / Gemini / Anthropic / Ollama"]
  AMR -->|agent.router.v1 JSON| Studio["Agent Memory Studio (~/.agent-memory-studio/router.json)"]
  AMR -.->|Optional outcome memory| AMK["Agent Memory Kit (amk CLI)"]
```

### Non-goals
- No plaintext YAML/TOML routing files required for normal operation.
- No storing API keys or OAuth tokens in Git, Markdown vaults, logs, or telemetry JSON.
- No bypassing client permissions, MCP boundaries, or provider terms of service.

---

## Milestones

| Milestone | Scope | Exit criteria |
| --- | --- | --- |
| **M0 · Baseline & Contracts** | Rust 2024 crate, `unsafe_code = "forbid"`, MIT license, `contracts/router-v1.*`, `skills/amr-guide`, CI (`fmt`, `clippy`, `test`) on Linux, Windows and macOS. | Clean builds and unit tests pass on all three OSes; `agent.router.v1` schema validated. |
| **M1 · Zero-Config Auth & Keyring** | OS keyring storage (`amr auth key|login|status|remove`), GitHub Device Flow web auth, passive env-var & local Ollama/LM Studio detection. Align directly with `amk-vault` once merged to `agent-memory-kit/main`. | Zero secret files written; failed keyring fails closed without writing plaintext; `Zeroizing` buffers everywhere. |
| **M2 · Live Model Auto-Discovery** | Parallel live catalog discovery across OpenAI, Anthropic, Gemini, GitHub Models, OpenRouter, Ollama, LM Studio; capability inference (`fast`, `balanced`, `reasoning`, `vision`, context window, tool support) and optional latency probes. | `amr discover` ranks real and mock provider catalogs deterministically with zero config files. |
| **M3 · Cache-Friendly Router & Proxy** | `<1 ms` deterministic turn classifier, session turn-pinning (preserves prompt cache across tool calls), automatic escalation on failure/correction, cooldown-based failover, and loopback Axum proxy supporting OpenAI Chat Completions, OpenAI Responses, Anthropic Messages, and Gemini `generateContent` (with SSE streaming). | Mock upstream E2E tests pass for routing, turn-pinning, escalation, failover, and protocol translation. |
| **M4 · Ecosystem & Client Integration** | `amr connect codex|opencode|gemini|copilot` (safe, reversible setup), Studio `router.json` integration (`agent-memory-studio/crates/server/src/live.rs`), `amk-skills` catalog integration, and optional AMK routing-outcome recording. | `amr doctor --json` consumed by Studio; `amr-guide` passes `amk-skills` validation; at least 2 real coding clients verified end-to-end. |
| **M5 · Release Packaging** | Signed/checksummed releases for Linux, Windows, and macOS (`x86_64` + `arm64`), rollback instructions, and latency/cost benchmark report. | Second operator reproduces zero-config setup and verifies token/cost savings on synthetic coding benchmarks. |

---

## Ecosystem integration contracts

1. **Agent Memory Kit (`agent-memory-kit`)**
   - Uses the same `agent-memory-kit` / `vault-v1` credential hashing and OS keyring conventions so that once `crates/amk-vault` is merged from `feature/portable-vault` to `agent-memory-kit/main`, `agent-model-router` can adopt `amk-vault` directly with zero credential migration.
   - Ships `skills/amr-guide/SKILL.md` + `skills/amr-guide/agents/openai.yaml` matching `amk-setup`'s `amk-skills` contract.
2. **Agent Memory Studio (`agent-memory-studio`)**
   - Writes sanitized telemetry to `~/.agent-memory-studio/router.json` (or `STUDIO_ROUTER_REPORT`) conforming to `contracts/router-v1.schema.json`.
   - `amr doctor --json` emits `checks[].status` strictly in `{"ok", "error", "skip"}`, matching `agent-devops-kit doctor --json`.
3. **SkyVektor & Agent DevOps Kit**
   - Work transparently behind any coding agent connected to `amr serve`, without sharing secrets or interfering with MCP stdio traffic.
