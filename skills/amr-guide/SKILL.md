---
name: amr-guide
description: "Authenticate providers, auto-discover models, diagnose routes, or connect Codex, Copilot, Gemini CLI, and OpenCode to Agent Model Router."
---

# Agent Model Router (`amr`)

Use this skill when setting up zero-config model routing across coding agents or checking router health in the Agent ecosystem.

1. Never ask the user to paste API keys or OAuth tokens into chat. Direct them to run `amr auth key <provider>` or `amr auth login <provider>` in a private terminal.
2. Run `amr doctor --json` to inspect keyring availability, detected providers, discovered lane assignments, and Studio telemetry status.
3. The hybrid ECC + deterministic Rust evaluator is **always active by default** (no flags required). Run `amr evaluate --publish` (with optional `--mode economy|balanced|quality|military`) to refresh live catalogs, auto-benchmark any newly discovered models, and publish the updated 16-task matrix to Agent Memory Studio.
4. Run `amr route "<prompt>"` (or `--mode military` / `auto:military` / `x-amr-mode: military`, or say `"grado militar"` / `"military grade"` in the prompt) to preview the task classification, evaluated score, model choice, active mode (`x-amr-mode`), and recommended ECC workflow (`x-amr-ecc-workflow`), and follow the returned ECC workflow automatically.
5. Run `amr connect <client> --url http://127.0.0.1:8787` (`codex`, `opencode`, `gemini`, `copilot`) to inspect the minimal connection settings for each coding client.
6. Keep memory in Agent Memory Kit, desktop testing in SkyVektor, DevOps APIs in Agent DevOps Kit, and monitoring in Agent Memory Studio.
