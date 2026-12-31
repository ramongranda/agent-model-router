# Working on Agent Model Router

Read [PLAN.md](PLAN.md) and [contracts/router-v1.md](contracts/router-v1.md) before changing routing behavior or ecosystem contracts.

1. **Recall.** When bound to [Agent Memory Kit (AMK)](https://github.com/ramongranda/agent-memory-kit), use `amk --repo "$PWD" brief` before making architectural changes. Never fall back to another repository's private notes.
2. **Zero-config & always-on hybrid ECC.** Do not introduce mandatory YAML, TOML, or JSON routing configuration files. Provider authentication belongs in the OS keyring (`vault.rs` / `amk-vault`) or explicit environment variables; the hybrid ECC workflow mapping + deterministic Rust benchmark/outcome evaluator must remain active **by default** on every `serve`, `evaluate`, and `route` call without requiring the user to request it. When **military-grade** mode (`military` / `"grado militar"` / `auto:military` / `x-amr-mode: military`) is requested, prioritize quality strictly over cost and latency and emit the expanded ECC verification workflows.
3. **Security & privacy.** Never log, print, or persist API keys, OAuth tokens, authorization headers, or prompt bodies into `router.json`, `doctor --json`, Git, or test fixtures. Keep `unsafe_code = "forbid"`.
4. **Verify.** Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --locked` before reporting results. Separate mock upstream tests from live provider observations.
5. **Language.** Write code, commits, public documentation, and error identifiers in English.
