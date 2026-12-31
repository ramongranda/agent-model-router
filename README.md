# Agent Model Router (`amr`)

**Zero-config local model router in Rust for coding agents.** Auto-discovers available models from your connected API keys, web/OAuth logins, and local runtimes, classifies them automatically by capability and cost tier, and routes every turn to the best model for the task—without writing YAML or TOML model routing files.

Designed to work with **Codex**, **GitHub Copilot**, **Gemini CLI**, and **OpenCode**, and integrated directly into the **Agent** ecosystem.

## Agent ecosystem

Agent is a family of local-first Rust tools for coding agents. Choose the components that fit your workflow.

| Project | Role |
| --- | --- |
| [Agent Memory Kit](https://github.com/ramongranda/agent-memory-kit) | Share scoped Markdown memory across coding agents and manage local credentials (`amk-vault`). |
| [Agent Memory Studio](https://github.com/ramongranda/agent-memory-studio) | Monitor Agent activity on the web, Windows, Linux and macOS. Pair Android or iOS for live reports and individual reviews. |
| [SkyVektor](https://github.com/ramongranda/skyvektor) | Test desktop workflows in a simulator and compare scripted runs. |
| [Agent DevOps Kit](https://github.com/ramongranda/agent-devops-kit) | Local MCP stdio bridge for Jenkins, Jira, Confluence, GitHub Actions and SonarQube. |
| [Agent Model Router](https://github.com/ramongranda/agent-model-router) **(this repository)** | Zero-config local model router with auto-discovery, API/web auth, and cache-friendly routing across coding agents. |

## Design principles

1. **Zero routing config files.** The only setup is authenticating the providers you already have—via hidden terminal API key (`amr auth key`), browser/device web login (`amr auth login`), standard environment variables (`OPENAI_API_KEY`, `GEMINI_API_KEY`, `ANTHROPIC_API_KEY`, `GITHUB_TOKEN`), or local loopback runtimes (`Ollama`, `LM Studio`).
2. **Secrets stay in the OS keyring.** Credentials use the `agent-memory-kit` keyring namespace (`vault-v1` conventions) and are zeroized in memory. No plaintext secret files are written to disk.
3. **Live auto-discovery.** Queries each connected provider's live model catalog (`/v1/models`, Gemini `/v1beta/models`, GitHub Models, Ollama `/api/tags`) and assigns models dynamically into four lanes: `fast`, `balanced`, `reasoning`, and `vision`.
4. **Cache-friendly turn-boundary routing.** Runs a `< 1 ms` deterministic classifier in Rust on each new user turn (complexity, code/diff/stacktrace cues, context size, image presence, and prior-turn failure/correction escalation) and pins the selected model across tool-call continuations so prompt caching stays intact.
5. **Protocol translation + failover.** One loopback HTTP server (`127.0.0.1`) serving OpenAI Chat Completions (`/v1/chat/completions`), OpenAI Responses (`/v1/responses`), Anthropic Messages (`/v1/messages`), and Gemini (`/v1beta/models/{model}:generateContent`) with automatic `429`/`5xx` failover and cooldowns.

## Quick start

```bash
cargo build --locked --release

# 1. Authenticate at least one provider (stored in OS keyring — no config file)
amr auth key openai          # or: anthropic | gemini | github | openrouter
amr auth login github        # GitHub Device Flow (browser login for Copilot / GitHub Models)

# 2. Auto-discover models across all connected providers and local runtimes
amr discover

# 3. Evaluate ALL discovered models across ALL connected providers for every task type
amr evaluate
amr evaluate --task atlassian
amr tasks

# 4. Preview how a prompt will be classified and routed across all discovered models
amr route "Fix this Rust borrow-checker error across 4 modules and redesign the trait boundary"
amr route "Crea un ticket en Jira con el diagnóstico y actualiza Confluence"

# 5. Start the local zero-config router on loopback
amr serve --port 8787

# 6. Inspect client connection snippets (Codex, OpenCode, Gemini CLI, Copilot)
amr connect codex --url http://127.0.0.1:8787
amr connect opencode --url http://127.0.0.1:8787
amr connect gemini --url http://127.0.0.1:8787
amr connect copilot --url http://127.0.0.1:8787

# 7. Check health and publish Studio telemetry (~/.agent-memory-studio/router.json)
amr doctor --json --publish
```

## Evaluated task categories (`amr tasks` / `auto:<task>`)

`amr` evaluates **every discovered model across every connected provider** using an 8-dimensional capability profile (`coding`, `reasoning`, `writing`, `translation`, `tools`, `vision`, `context`, `speed`) plus live provider probe latency, selecting the strongest fit for each task:

| Virtual model | Domain | Examples |
| --- | --- | --- |
| `auto:architecture` | Architecture & System Design | RFCs, module boundaries, migrations, concurrency models |
| `auto:coding` | Software Development | Feature implementation, refactoring, APIs |
| `auto:debugging` | Debugging & Root Cause | Stack traces, deadlocks, race conditions, compiler errors |
| `auto:code_review` | Code Review & PR Analysis | Diff reviews, regressions, maintainability |
| `auto:security` | Security & Audits | Threat models, vulnerabilities, permissions, secret hygiene |
| `auto:database_sql` | Databases & SQL | Schemas, migrations, query tuning, indexing |
| `auto:devops_ci` | DevOps, CI/CD & Observability | Jenkins, GitHub Actions, SonarQube, Docker, Kubernetes |
| `auto:testing` | Testing & QA Automation | Unit/integration/E2E tests, mocks, fixtures, JUnit/Playwright |
| `auto:device_control` | Device & Desktop Control | UI automation, AT-SPI/UIA, SkyVektor desktop/mobile control |
| `auto:documentation` | Technical Documentation | READMEs, ADRs, API docs, runbooks, Mermaid diagrams |
| `auto:translation` | Translation & Localization | Technical EN/ES/multilingual translation, i18n |
| `auto:atlassian` | Atlassian Suite | Jira tickets/JQL/incidents, Confluence CQL/pages/runbooks |
| `auto:project_management` | Project Management & Planning | Roadmaps, milestones, sprints, prioritization, reports |
| `auto:research` | Research & Long-Context | Codebase surveys, library comparisons, large docs |
| `auto:vision_ui` | Vision, UI & Diagrams | Screenshots, mockups, visual diffs, OCR |
| `auto:quick` | Quick & Routine | Short Q&A, commit messages, formatting, one-liners |
| `auto:military` | Military-Grade (`military` / `"grado militar"`) | Overrides cost/latency optimization to pick the strongest frontier model, break cheap-model pins, allow extra failovers, and attach expanded ECC verification workflows (also triggered via `x-amr-mode: military`, `--mode military`, or prompt text such as `"grado militar"` / `"military grade"`) |

## Client compatibility notes

| Client | Connection mode | Notes |
| --- | --- | --- |
| **Codex** | Direct local proxy (`OPENAI_BASE_URL` / provider base URL) | Supports `/v1/responses` and `/v1/chat/completions`. |
| **OpenCode** | Direct local proxy (OpenAI-compatible provider URL) | Uses `/v1/models` for picker auto-population and `/v1/chat/completions`. |
| **Gemini CLI** | Direct local proxy (`GEMINI_API_BASE` or OpenAI-compat) | Supports `/v1beta/models/{model}:generateContent` and `/v1/chat/completions`. |
| **GitHub Copilot** | Upstream provider via `amr auth login github` + BYOK OpenAI endpoint where supported | Copilot's native subscription endpoint cannot always be redirected; `amr` both consumes GitHub Models/Copilot as an upstream provider and exposes a BYOK endpoint + CLI route advisor. |

## Ecosystem integration

- **Agent Memory Studio**: `amr serve`, `amr doctor --json --publish` and `amr evaluate --publish --no-benchmark` publish a sanitized `agent.router.v1` snapshot to `~/.agent-memory-studio/router.json` (see [contracts/router-v1.md](contracts/router-v1.md)), using the same `checks[].status` (`ok`/`error`/`skip`) format as `agent-devops-kit doctor --json`.
- **Agent Memory Kit** — Run `amr sync-memory --repo /path/to/bound/repo` to append a scoped decision under `amr.routing.matrix`. AMR checks the source and current checksum before revising it. Detection of the `amk` executable alone does not verify a repository binding. AMR still uses its own keyring adapter. See [amr-guide](skills/amr-guide/SKILL.md).
- **ECC** — `amr route --json` returns recommended workflow names in `ecc_workflows`. The client must load and run those skills. Selecting a mode does not execute a review.
- **SkyVektor & Agent DevOps Kit**: Any coding agent using `amr` gets automatic fast/reasoning lane routing when running SkyVektor mock suites or DevOps Kit diagnostics, without touching MCP permissions or credential boundaries.

## Development & verification

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
```

On Linux, build the debug binaries for AMR and the adjacent `agent-memory-studio` checkout first. With `amk`, `basic-memory`, Git and Python 3 on PATH, run `python3 tests/ecosystem.py`. The test creates a disposable repository and vault under `target/`, serves a loopback model catalog, and checks scoped revisions and all four Studio modes without provider credentials.

See [PLAN.md](PLAN.md) for the milestone roadmap and [AGENTS.md](AGENTS.md) for repository workflow rules.
