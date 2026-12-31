---
name: amr-guide
description: "Authenticate providers, auto-discover models, diagnose routes, or connect Codex, Copilot, Gemini CLI, and OpenCode to Agent Model Router."
---

# Agent Model Router (`amr`)

Use this skill when setting up zero-config model routing across coding agents or checking router health in the Agent ecosystem.

1. Never ask the user to paste API keys or OAuth tokens into chat. Direct them to run `amr auth key <provider>` or `amr auth login <provider>` in a private terminal.
2. Run `amr doctor --json` to inspect keyring availability, detected providers, discovered lane assignments, and Studio telemetry status.
3. Run `amr discover` to refresh live model catalogs across connected providers and local runtimes (`Ollama`, `LM Studio`), and `amr evaluate` to see the best evaluated model across all providers for every task category (coding, testing, documentation, translation, device control, Atlassian, project management, DevOps, security, etc.).
4. Run `amr route "<prompt>"` to preview the deterministic task classification, evaluated score, and model choice without calling a remote model (or request `auto:<task>` directly).
5. Run `amr connect <client> --url http://127.0.0.1:8787` (`codex`, `opencode`, `gemini`, `copilot`) to inspect the minimal connection settings for each coding client.
6. Keep memory in Agent Memory Kit, desktop testing in SkyVektor, DevOps APIs in Agent DevOps Kit, and monitoring in Agent Memory Studio.
