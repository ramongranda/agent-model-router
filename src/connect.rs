/// Generates minimal, zero-config connection snippets for Codex, OpenCode,
/// Gemini CLI, and GitHub Copilot without silently overwriting user settings.
pub fn snippet(client: &str, url: &str) -> Result<String, String> {
    let base = url.trim_end_matches('/');
    match client.trim().to_ascii_lowercase().as_str() {
        "codex" => Ok(format!(
            "# Connect Codex CLI to Agent Model Router (auto-routing via Responses / Chat Completions)\n\
             export OPENAI_BASE_URL=\"{base}/v1\"\n\
             export OPENAI_API_KEY=\"amr-local\"\n\
             codex -m auto\n"
        )),
        "opencode" => Ok(format!(
            "# Connect OpenCode to Agent Model Router (auto-populates /v1/models)\n\
             export OPENAI_BASE_URL=\"{base}/v1\"\n\
             export OPENAI_API_KEY=\"amr-local\"\n\
             # Select model `auto` (or `auto:fast`, `auto:balanced`, `auto:reasoning`, `auto:vision`).\n"
        )),
        "gemini" => Ok(format!(
            "# Connect Gemini CLI to Agent Model Router\n\
             export GEMINI_API_BASE=\"{base}\"\n\
             export GEMINI_API_KEY=\"amr-local\"\n\
             # Or use OpenAI-compatible mode at {base}/v1 with model `auto`.\n"
        )),
        "copilot" => Ok(format!(
            "# Connect GitHub Copilot / GitHub Models with Agent Model Router\n\
             # 1. Authenticate GitHub as an upstream provider (browser Device Flow, stored in OS keyring):\n\
             amr auth login github\n\
             # 2. Where Copilot BYOK / OpenAI-compatible custom endpoint is supported, point it to:\n\
             #    Base URL: {base}/v1\n\
             #    Model:    auto\n\
             # 3. For native Copilot CLI turns that cannot override their endpoint, use `amr route \"<prompt>\"` as an advisor.\n"
        )),
        other => Err(format!(
            "unknown client '{other}'; choose codex, opencode, gemini, or copilot"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_snippets_for_all_four_clients() {
        for client in ["codex", "opencode", "gemini", "copilot"] {
            let text = snippet(client, "http://127.0.0.1:8787/").unwrap();
            assert!(text.contains("http://127.0.0.1:8787"));
        }
        assert!(snippet("unknown", "http://127.0.0.1:8787").is_err());
    }
}
