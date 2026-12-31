use agent_model_router::auth;
use agent_model_router::benchmark::{OptimizationMode, benchmark_unscored_models_with_limit};
use agent_model_router::connect;
use agent_model_router::discovery::discover_all;
use agent_model_router::ecosystem::{build_report_hybrid, write_studio_report};
use agent_model_router::outcomes::{OutcomeLedger, sync_matrix_to_amk};
use agent_model_router::providers::resolve_all;
use agent_model_router::proxy::{ProxyState, serve};
use agent_model_router::router::{RouteRequest, RouterState, RoutingStats};
use agent_model_router::tasks::{ALL_TASKS, TaskKind, evaluate_catalog_hybrid};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "amr",
    version,
    about = "Zero-config local Rust model router with automatic hybrid ECC + deterministic evaluation"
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
    /// Evaluate every discovered model across all connected providers using the automatic hybrid ECC + Rust model
    Evaluate {
        /// Optional single task slug (e.g. coding, testing, documentation, translation, device_control, atlassian, project_management)
        #[arg(long)]
        task: Option<String>,
        /// Quality-vs-cost preset: economy, balanced (default), quality, or military (grado-militar)
        #[arg(long, default_value = "balanced")]
        mode: String,
        /// Force fresh deterministic micro-benchmark even for models already in outcomes.json
        #[arg(long)]
        benchmark: bool,
        /// Skip automatic micro-benchmarking of newly discovered unscored models
        #[arg(long)]
        no_benchmark: bool,
        /// Publish the refreshed agent.router.v1 report to Agent Memory Studio (~/.agent-memory-studio/router.json)
        #[arg(long)]
        publish: bool,
        #[arg(long)]
        json: bool,
    },
    /// List all supported task categories and their virtual `auto:<task>` aliases
    Tasks {
        #[arg(long)]
        json: bool,
    },
    /// Preview the deterministic routing decision and ECC workflow for a prompt
    Route {
        /// Prompt text to classify and route
        prompt: String,
        #[arg(long)]
        model: Option<String>,
        /// Quality-vs-cost preset: economy, balanced (default), quality, or military (grado-militar)
        #[arg(long, default_value = "balanced")]
        mode: String,
        #[arg(long)]
        images: bool,
        #[arg(long)]
        prior_failed: bool,
        #[arg(long)]
        json: bool,
    },
    /// Start the local loopback HTTP router (OpenAI, Responses, Anthropic, Gemini) with automatic hybrid ECC routing
    Serve {
        #[arg(long, default_value_t = 8787)]
        port: u16,
        /// Quality-vs-cost preset: economy, balanced (default), quality, or military (grado-militar)
        #[arg(long, default_value = "balanced")]
        mode: String,
        /// Skip automatic micro-benchmarking of newly discovered unscored models on startup
        #[arg(long)]
        no_benchmark: bool,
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
        /// Quality-vs-cost preset: economy, balanced (default), quality, or military (grado-militar)
        #[arg(long, default_value = "balanced")]
        mode: String,
    },
    /// Run health checks and publish sanitized telemetry for Agent Memory Studio
    Doctor {
        /// Quality-vs-cost preset: economy, balanced (default), quality, or military (grado-militar)
        #[arg(long, default_value = "balanced")]
        mode: String,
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

fn parse_mode(raw: &str) -> Result<OptimizationMode, String> {
    OptimizationMode::from_str_opt(raw).ok_or_else(|| {
        format!(
            "unknown mode '{raw}'; choose economy, balanced, quality, or military (grado-militar)"
        )
    })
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
        Command::Evaluate {
            task,
            mode,
            benchmark,
            no_benchmark,
            publish,
            json,
        } => run_evaluate(task, &mode, benchmark, no_benchmark, publish, json).await,
        Command::Tasks { json } => run_tasks(json),
        Command::Route {
            prompt,
            model,
            mode,
            images,
            prior_failed,
            json,
        } => run_route(prompt, model, &mode, images, prior_failed, json).await,
        Command::Serve {
            port,
            mode,
            no_benchmark,
        } => run_serve(port, &mode, no_benchmark).await,
        Command::Connect { client, url } => match connect::snippet(&client, &url) {
            Ok(text) => {
                print!("{text}");
                Ok(())
            }
            Err(e) => Err(e),
        },
        Command::SyncMemory { repo, mode } => run_sync_memory(repo, &mode).await,
        Command::Doctor {
            mode,
            json,
            publish,
        } => run_doctor(&mode, json, publish).await,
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

async fn run_evaluate(
    task_filter: Option<String>,
    mode_raw: &str,
    force_benchmark: bool,
    no_benchmark: bool,
    publish: bool,
    as_json: bool,
) -> Result<(), String> {
    let mode = parse_mode(mode_raw)?;
    let filter = match task_filter {
        Some(raw) => Some(TaskKind::from_slug(&raw).ok_or_else(|| {
            format!("unknown task '{raw}'; run `amr tasks` to list supported task slugs")
        })?),
        None => None,
    };
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let ledger = OutcomeLedger::load_default();

    // Hybrid model is ALWAYS ON by default: automatically micro-benchmarks newly discovered
    // unscored models (or all when --benchmark is explicitly set), cached in outcomes.json.
    if !no_benchmark && !catalog.models.is_empty() {
        let probe_limit = if mode == OptimizationMode::Military {
            12
        } else {
            6
        };
        let _ = benchmark_unscored_models_with_limit(
            &providers,
            &catalog,
            &ledger,
            force_benchmark,
            probe_limit,
        )
        .await;
    }

    let matrix = evaluate_catalog_hybrid(&catalog, filter, Some(&ledger), mode);
    if publish {
        let report = build_report_hybrid(
            &catalog,
            RoutingStats::default(),
            None,
            true,
            Some(&ledger),
            mode,
        );
        let _ = write_studio_report(&report);
    }

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&matrix).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!(
        "Hybrid ECC evaluation (mode={}) · {} discovered model(s) across {}/{} healthy provider(s):\n",
        mode.slug(),
        matrix.total_models,
        matrix.healthy_providers,
        matrix.total_providers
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
    mode_raw: &str,
    images: bool,
    prior_failed: bool,
    as_json: bool,
) -> Result<(), String> {
    let mode = parse_mode(mode_raw)?;
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let router = RouterState::with_ledger_and_mode(OutcomeLedger::load_default(), mode);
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
            mode_override: None,
        },
    )?;

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&decision).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "task={} lane={:?} mode={} provider={} model={} score={} ecc={} escalated={} reason={}",
            decision.task.spec().slug,
            decision.lane,
            decision.mode.slug(),
            decision.model.provider.spec().slug,
            decision.model.id,
            decision.score,
            decision.ecc_workflows.join(","),
            decision.escalated,
            decision.reason
        );
    }
    Ok(())
}

async fn run_serve(port: u16, mode_raw: &str, no_benchmark: bool) -> Result<(), String> {
    let mode = parse_mode(mode_raw)?;
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let ledger = OutcomeLedger::load_default();
    if !no_benchmark && !catalog.models.is_empty() {
        let probe_limit = if mode == OptimizationMode::Military {
            12
        } else {
            6
        };
        let _ =
            benchmark_unscored_models_with_limit(&providers, &catalog, &ledger, false, probe_limit)
                .await;
    }
    let state = ProxyState::with_router(
        providers,
        catalog.clone(),
        RouterState::with_ledger_and_mode(ledger, mode),
    );
    let (url, mut handle) = serve(port, state.clone())
        .await
        .map_err(|e| format!("failed to bind loopback server: {e}"))?;

    let report = build_report_hybrid(
        &catalog,
        state.router.stats(),
        Some(url.clone()),
        false,
        Some(state.router.ledger()),
        mode,
    );
    let _ = write_studio_report(&report);

    println!(
        "Agent Model Router (hybrid ECC · mode={}) listening on {url}",
        mode.slug()
    );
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

async fn run_sync_memory(repo: PathBuf, mode_raw: &str) -> Result<(), String> {
    let mode = parse_mode(mode_raw)?;
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let ledger = OutcomeLedger::load_default();
    let matrix = evaluate_catalog_hybrid(&catalog, None, Some(&ledger), mode);
    let out = sync_matrix_to_amk(&repo, &matrix).await?;
    if !out.is_empty() {
        println!("{out}");
    }
    Ok(())
}

async fn run_doctor(mode_raw: &str, as_json: bool, publish: bool) -> Result<(), String> {
    let mode = parse_mode(mode_raw)?;
    let providers = resolve_all(true);
    let catalog = discover_all(&providers).await;
    let ledger = OutcomeLedger::load_default();
    let report = build_report_hybrid(
        &catalog,
        RoutingStats::default(),
        None,
        true,
        Some(&ledger),
        mode,
    );
    if publish {
        let _ = write_studio_report(&report);
    }
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Agent Model Router doctor (ok={} · mode={} · hybrid_ecc={})",
            report.ok, report.mode, report.hybrid_ecc
        );
        for c in &report.checks {
            println!("  [{:<5}] {:<24} {}", c.status, c.name, c.detail);
        }
    }
    Ok(())
}
