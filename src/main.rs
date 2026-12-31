use agent_model_router::auth;
use agent_model_router::connect;
use agent_model_router::discovery::discover_all;
use agent_model_router::ecosystem::{build_report, write_studio_report};
use agent_model_router::outcomes::{OutcomeLedger, sync_matrix_to_amk};
use agent_model_router::providers::resolve_all;
use agent_model_router::proxy::{ProxyState, serve};
use agent_model_router::router::{RouteRequest, RouterState, RoutingStats};
use agent_model_router::tasks::{ALL_TASKS, TaskKind, evaluate_catalog};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "amr",
    version,
    about = "Zero-config local Rust model router for Codex, Copilot, Gemini, OpenCode and the Agent ecosystem"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Manage provider credentials in the OS keyring (zero config files)
    Auth {
        #[command(subcommand)]
        action: AuthCommand,
    },
    /// Auto-discover models from all authenticated providers and local runtimes
    Discover {
        #[arg(long)]
        json: bool,
    },
    /// Evaluate every discovered model across all connected providers for each task type
    Evaluate {
        /// Optional single task slug (e.g. coding, testing, documentation, translation, device_control, atlassian, project_management)
        #[arg(long)]
        task: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// List all supported task categories and their virtual `auto:<task>` aliases
    Tasks {
        #[arg(long)]
        json: bool,
    },
    /// Preview the deterministic routing decision for a prompt
    Route {
        /// Prompt text to classify and route
        prompt: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        images: bool,
        #[arg(long)]
        prior_failed: bool,
        #[arg(long)]
        json: bool,
    },
    /// Start the local loopback HTTP router (OpenAI, Responses, Anthropic, Gemini)
    Serve {
        #[arg(long, default_value_t = 8787)]
        port: u16,
    },
    /// Print minimal connection settings for a coding agent client
    Connect {
        /// Client name: codex, opencode, gemini, copilot
        client: String,
        #[arg(long, default_value = "http://127.0.0.1:8787")]
        url: String,
    },
    /// Persist sanitized routing evaluation summary into Agent Memory Kit (AMK) global memory
    SyncMemory {
        /// Bound repository path passed to `amk --repo`
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Run health checks and publish sanitized telemetry for Agent Memory Studio
    Doctor {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        publish: bool,
    },
}

#[derive(Subcommand)]
enum AuthCommand {
    /// Store an API key securely in the OS keyring
    Key { provider: String },
    /// Authenticate via browser/device flow (GitHub) or guided key setup
    Login { provider: String },
    /// Show detected credential sources without revealing secrets
    Status,
    /// Remove a stored credential from the OS keyring
    Remove { provider: String },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Auth { action } => match action {
            AuthCommand::Key { provider } => auth::store_api_key(&provider),
            AuthCommand::Login { provider } => auth::web_login(&provider).await,
            AuthCommand::Status => {
                auth::print_status();
                Ok(())
            }
            AuthCommand::Remove { provider } => auth::remove_credential(&provider),
        },
        Command::Discover { json } => run_discover(json).await,
        Command::Evaluate { task, json } => run_evaluate(task, json).await,
        Command::Tasks { json } => run_tasks(json),
        Command::Route {
            prompt,
            model,
            images,
            prior_failed,
            json,
        } => run_route(prompt, model, images, prior_failed, json).await,
        Command::Serve { port } => run_serve(port).await,
        Command::Connect { client, url } => match connect::snippet(&client, &url) {
            Ok(text) => {
                print!("{text}");
                Ok(())
            }
            Err(e) => Err(e),
        },
        Command::SyncMemory { repo } => run_sync_memory(repo).await,
        Command::Doctor { json, publish } => run_doctor(json, publish).await,
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_tasks(as_json: bool) -> Result<(), String> {
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(ALL_TASKS).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!("{:<20} {:<12} DESCRIPTION", "VIRTUAL MODEL", "LANE");
    for t in ALL_TASKS {
        println!(
            "{:<20} {:<12} {}",
            format!("auto:{}", t.slug),
            format!("{:?}", t.default_lane).to_lowercase(),
            t.description
        );
    }
    Ok(())
}

async fn run_evaluate(task_filter: Option<String>, as_json: bool) -> Result<(), String> {
    let filter = match task_filter {
        Some(raw) => Some(TaskKind::from_slug(&raw).ok_or_else(|| {
            format!("unknown task '{raw}'; run `amr tasks` to list supported task slugs")
        })?),
        None => None,
    };
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let matrix = evaluate_catalog(&catalog, filter);

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&matrix).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!(
        "Evaluated {} discovered model(s) across {}/{} healthy provider(s):\n",
        matrix.total_models, matrix.healthy_providers, matrix.total_providers
    );
    println!(
        "{:<20} {:<30} {:<7} RUNNER-UP",
        "TASK", "BEST MODEL", "SCORE"
    );
    for eval in &matrix.tasks {
        let (best_name, score) = match &eval.best {
            Some(b) => (b.full_id.as_str(), b.score.to_string()),
            None => ("(none)", "-".to_string()),
        };
        let runner = eval
            .runners_up
            .first()
            .map(|r| format!("{} ({})", r.full_id, r.score))
            .unwrap_or_else(|| "-".to_string());
        println!(
            "{:<20} {:<30} {:<7} {}",
            eval.slug, best_name, score, runner
        );
    }
    Ok(())
}

async fn run_discover(as_json: bool) -> Result<(), String> {
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&catalog).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!("Providers:");
    for p in &catalog.providers {
        println!(
            "  {:<11} {:<8} {}",
            p.slug,
            if p.healthy { "ok" } else { "skip" },
            p.detail
        );
    }
    println!("\nAuto-selected lanes:");
    let summary = catalog.lane_summary();
    for (lane, chosen) in summary {
        println!(
            "  {:<10} {}",
            format!("{lane:?}").to_lowercase(),
            chosen.as_deref().unwrap_or("(none)")
        );
    }
    Ok(())
}

async fn run_route(
    prompt: String,
    model: Option<String>,
    images: bool,
    prior_failed: bool,
    as_json: bool,
) -> Result<(), String> {
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let router = RouterState::with_ledger(OutcomeLedger::load_default());
    let decision = router.decide(
        &catalog,
        &RouteRequest {
            prompt,
            requested_model: model,
            session_id: None,
            is_tool_continuation: false,
            has_images: images,
            prior_turn_failed: prior_failed,
            estimated_context_tokens: 1024,
        },
    )?;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&decision).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "task={} lane={:?} provider={} model={} score={} escalated={} reason={}",
            decision.task.spec().slug,
            decision.lane,
            decision.model.provider.spec().slug,
            decision.model.id,
            decision.score,
            decision.escalated,
            decision.reason
        );
    }
    Ok(())
}

async fn run_serve(port: u16) -> Result<(), String> {
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let state = ProxyState::with_router(
        providers,
        catalog.clone(),
        RouterState::with_ledger(OutcomeLedger::load_default()),
    );
    let (url, mut handle) = serve(port, state.clone())
        .await
        .map_err(|e| format!("failed to bind loopback server: {e}"))?;

    let report = build_report(&catalog, state.router.stats(), Some(url.clone()), false);
    let _ = write_studio_report(&report);

    println!("Agent Model Router listening on {url}");
    println!("  OpenAI Chat:      {url}/v1/chat/completions");
    println!("  OpenAI Responses: {url}/v1/responses");
    println!("  Anthropic:        {url}/v1/messages");
    println!("  Gemini:           {url}/v1beta/models/auto:generateContent");
    println!("  Models catalog:   {url}/v1/models");
    println!("Press Ctrl+C to stop.");

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            handle.abort();
            Ok(())
        }
        res = &mut handle => {
            res.map_err(|e| format!("server task error: {e}"))?
                .map_err(|e| format!("server error: {e}"))
        }
    }
}

async fn run_sync_memory(repo: PathBuf) -> Result<(), String> {
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let matrix = evaluate_catalog(&catalog, None);
    let out = sync_matrix_to_amk(&repo, &matrix).await?;
    if !out.is_empty() {
        println!("{out}");
    }
    Ok(())
}

async fn run_doctor(as_json: bool, publish: bool) -> Result<(), String> {
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let report = build_report(&catalog, RoutingStats::default(), None, true);
    if publish {
        let _ = write_studio_report(&report);
    }
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!("Agent Model Router doctor (ok={})", report.ok);
        for c in &report.checks {
            println!("  [{:<5}] {:<24} {}", c.status, c.name, c.detail);
        }
    }
    Ok(())
}
