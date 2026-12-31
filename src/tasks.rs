use crate::discovery::{Catalog, DiscoveredModel, Lane};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Full taxonomy of software engineering, documentation, translation,
/// device-control, testing, management, and Atlassian tasks evaluated by `amr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Architecture,
    Coding,
    Debugging,
    CodeReview,
    Security,
    DatabaseSql,
    DevopsCi,
    Testing,
    DeviceControl,
    Documentation,
    Translation,
    Atlassian,
    ProjectManagement,
    Research,
    VisionUi,
    Quick,
}

#[derive(Debug, Clone, Copy)]
pub struct TaskWeights {
    pub coding: i32,
    pub reasoning: i32,
    pub writing: i32,
    pub translation: i32,
    pub tools: i32,
    pub vision: i32,
    pub context: i32,
    pub speed: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    pub kind: TaskKind,
    pub slug: &'static str,
    pub label: &'static str,
    pub default_lane: Lane,
    pub description: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluatedCandidate {
    pub provider: String,
    pub model_id: String,
    pub full_id: String,
    pub score: i32,
    pub latency_ms: Option<u64>,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEvaluation {
    pub task: TaskKind,
    pub slug: String,
    pub label: String,
    pub default_lane: Lane,
    pub best: Option<EvaluatedCandidate>,
    pub runners_up: Vec<EvaluatedCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationMatrix {
    pub total_providers: usize,
    pub healthy_providers: usize,
    pub total_models: usize,
    pub tasks: Vec<TaskEvaluation>,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelProfile {
    pub coding: i32,      // 0..=100
    pub reasoning: i32,   // 0..=100
    pub writing: i32,     // 0..=100
    pub translation: i32, // 0..=100
    pub tools: i32,       // 0..=100
    pub vision: i32,      // 0..=100
    pub context: i32,     // 0..=100
    pub speed: i32,       // 0..=100 (higher = faster & cheaper)
}

pub const ALL_TASKS: &[TaskSpec] = &[
    TaskSpec {
        kind: TaskKind::Architecture,
        slug: "architecture",
        label: "Architecture & System Design",
        default_lane: Lane::Reasoning,
        description: "RFCs, system design, module boundaries, migrations, and complex trade-offs",
    },
    TaskSpec {
        kind: TaskKind::Coding,
        slug: "coding",
        label: "Software Development",
        default_lane: Lane::Balanced,
        description: "Feature implementation, refactoring, API design, and code generation",
    },
    TaskSpec {
        kind: TaskKind::Debugging,
        slug: "debugging",
        label: "Debugging & Root Cause",
        default_lane: Lane::Reasoning,
        description: "Stack traces, race conditions, deadlocks, compiler/borrow-checker errors",
    },
    TaskSpec {
        kind: TaskKind::CodeReview,
        slug: "code_review",
        label: "Code Review & PR Analysis",
        default_lane: Lane::Balanced,
        description: "Diff reviews, regression spotting, style and maintainability checks",
    },
    TaskSpec {
        kind: TaskKind::Security,
        slug: "security",
        label: "Security & Audits",
        default_lane: Lane::Reasoning,
        description: "Threat modeling, vulnerability reviews, permissions, and secret hygiene",
    },
    TaskSpec {
        kind: TaskKind::DatabaseSql,
        slug: "database_sql",
        label: "Databases & SQL",
        default_lane: Lane::Balanced,
        description: "Schemas, migrations, SQL queries, indexing, and query optimization",
    },
    TaskSpec {
        kind: TaskKind::DevopsCi,
        slug: "devops_ci",
        label: "DevOps, CI/CD & Observability",
        default_lane: Lane::Balanced,
        description: "Jenkins, GitHub Actions, SonarQube, Docker, Kubernetes, and release pipelines",
    },
    TaskSpec {
        kind: TaskKind::Testing,
        slug: "testing",
        label: "Testing & QA Automation",
        default_lane: Lane::Balanced,
        description: "Unit/integration/E2E tests, mocks, fixtures, acceptance and regression suites",
    },
    TaskSpec {
        kind: TaskKind::DeviceControl,
        slug: "device_control",
        label: "Device & Desktop Control",
        default_lane: Lane::Vision,
        description: "UI automation, accessibility trees, SkyVektor desktop/mobile control, visual grounding",
    },
    TaskSpec {
        kind: TaskKind::Documentation,
        slug: "documentation",
        label: "Technical Documentation",
        default_lane: Lane::Balanced,
        description: "READMEs, ADRs, API docs, runbooks, changelogs, and Mermaid diagrams",
    },
    TaskSpec {
        kind: TaskKind::Translation,
        slug: "translation",
        label: "Translation & Localization",
        default_lane: Lane::Fast,
        description: "Multilingual technical translation, i18n strings, preserving code identifiers",
    },
    TaskSpec {
        kind: TaskKind::Atlassian,
        slug: "atlassian",
        label: "Atlassian Suite (Jira & Confluence)",
        default_lane: Lane::Balanced,
        description: "Jira issues, JQL, incident drafts, Confluence CQL/pages, runbooks and transitions",
    },
    TaskSpec {
        kind: TaskKind::ProjectManagement,
        slug: "project_management",
        label: "Project Management & Planning",
        default_lane: Lane::Balanced,
        description: "Roadmaps, milestones, sprint breakdown, triage, prioritization, and status reports",
    },
    TaskSpec {
        kind: TaskKind::Research,
        slug: "research",
        label: "Research & Long-Context Synthesis",
        default_lane: Lane::Reasoning,
        description: "Codebase surveys, library comparisons, and large-context document synthesis",
    },
    TaskSpec {
        kind: TaskKind::VisionUi,
        slug: "vision_ui",
        label: "Vision, UI & Diagrams",
        default_lane: Lane::Vision,
        description: "Screenshots, UI mockups, visual diffs, layout audits, and diagram inspection",
    },
    TaskSpec {
        kind: TaskKind::Quick,
        slug: "quick",
        label: "Quick & Routine Tasks",
        default_lane: Lane::Fast,
        description: "Short Q&A, commit messages, formatting, quick lookups, and shell one-liners",
    },
];

impl TaskKind {
    pub fn spec(self) -> &'static TaskSpec {
        ALL_TASKS
            .iter()
            .find(|t| t.kind == self)
            .expect("every TaskKind is registered")
    }

    pub fn from_slug(raw: &str) -> Option<Self> {
        let norm = raw
            .trim()
            .to_ascii_lowercase()
            .strip_prefix("auto:")
            .unwrap_or(raw.trim())
            .to_ascii_lowercase();
        match norm.as_str() {
            "architecture" | "arch" | "arquitectura" => Some(Self::Architecture),
            "coding" | "code" | "dev" | "desarrollo" => Some(Self::Coding),
            "debugging" | "debug" | "depuracion" => Some(Self::Debugging),
            "code_review" | "review" | "pr" => Some(Self::CodeReview),
            "security" | "sec" | "seguridad" => Some(Self::Security),
            "database_sql" | "database" | "db" | "sql" => Some(Self::DatabaseSql),
            "devops_ci" | "devops" | "ci" | "cd" => Some(Self::DevopsCi),
            "testing" | "test" | "qa" | "pruebas" => Some(Self::Testing),
            "device_control" | "device" | "desktop" | "skyvektor" | "dispositivos" => {
                Some(Self::DeviceControl)
            }
            "documentation" | "docs" | "doc" | "documentacion" => Some(Self::Documentation),
            "translation" | "translate" | "i18n" | "traduccion" => Some(Self::Translation),
            "atlassian" | "jira" | "confluence" => Some(Self::Atlassian),
            "project_management" | "management" | "pm" | "gestion" => Some(Self::ProjectManagement),
            "research" | "investigacion" | "analysis" => Some(Self::Research),
            "vision_ui" | "vision" | "ui" | "multimodal" => Some(Self::VisionUi),
            "quick" | "routine" | "fast" | "rapido" => Some(Self::Quick),
            _ => None,
        }
    }

    pub fn weights(self) -> TaskWeights {
        match self {
            Self::Architecture => TaskWeights {
                coding: 20,
                reasoning: 40,
                writing: 10,
                translation: 0,
                tools: 5,
                vision: 0,
                context: 20,
                speed: 5,
            },
            Self::Coding => TaskWeights {
                coding: 45,
                reasoning: 20,
                writing: 5,
                translation: 0,
                tools: 15,
                vision: 0,
                context: 10,
                speed: 5,
            },
            Self::Debugging => TaskWeights {
                coding: 35,
                reasoning: 40,
                writing: 0,
                translation: 0,
                tools: 15,
                vision: 0,
                context: 10,
                speed: 0,
            },
            Self::CodeReview => TaskWeights {
                coding: 35,
                reasoning: 25,
                writing: 15,
                translation: 0,
                tools: 5,
                vision: 0,
                context: 15,
                speed: 5,
            },
            Self::Security => TaskWeights {
                coding: 25,
                reasoning: 45,
                writing: 10,
                translation: 0,
                tools: 5,
                vision: 0,
                context: 15,
                speed: 0,
            },
            Self::DatabaseSql => TaskWeights {
                coding: 40,
                reasoning: 30,
                writing: 5,
                translation: 0,
                tools: 10,
                vision: 0,
                context: 10,
                speed: 5,
            },
            Self::DevopsCi => TaskWeights {
                coding: 30,
                reasoning: 20,
                writing: 10,
                translation: 0,
                tools: 25,
                vision: 0,
                context: 10,
                speed: 5,
            },
            Self::Testing => TaskWeights {
                coding: 40,
                reasoning: 20,
                writing: 5,
                translation: 0,
                tools: 20,
                vision: 0,
                context: 10,
                speed: 5,
            },
            Self::DeviceControl => TaskWeights {
                coding: 10,
                reasoning: 20,
                writing: 0,
                translation: 0,
                tools: 30,
                vision: 30,
                context: 5,
                speed: 5,
            },
            Self::Documentation => TaskWeights {
                coding: 15,
                reasoning: 10,
                writing: 45,
                translation: 5,
                tools: 5,
                vision: 0,
                context: 15,
                speed: 5,
            },
            Self::Translation => TaskWeights {
                coding: 5,
                reasoning: 5,
                writing: 25,
                translation: 45,
                tools: 0,
                vision: 0,
                context: 5,
                speed: 15,
            },
            Self::Atlassian => TaskWeights {
                coding: 10,
                reasoning: 10,
                writing: 35,
                translation: 5,
                tools: 25,
                vision: 0,
                context: 10,
                speed: 5,
            },
            Self::ProjectManagement => TaskWeights {
                coding: 5,
                reasoning: 20,
                writing: 40,
                translation: 5,
                tools: 10,
                vision: 0,
                context: 15,
                speed: 5,
            },
            Self::Research => TaskWeights {
                coding: 10,
                reasoning: 30,
                writing: 20,
                translation: 5,
                tools: 5,
                vision: 0,
                context: 30,
                speed: 0,
            },
            Self::VisionUi => TaskWeights {
                coding: 15,
                reasoning: 15,
                writing: 5,
                translation: 0,
                tools: 5,
                vision: 50,
                context: 5,
                speed: 5,
            },
            Self::Quick => TaskWeights {
                coding: 15,
                reasoning: 5,
                writing: 15,
                translation: 5,
                tools: 10,
                vision: 0,
                context: 0,
                speed: 50,
            },
        }
    }
}

/// Derives multi-dimensional capability scores for any auto-discovered model.
pub fn profile_model(m: &DiscoveredModel) -> ModelProfile {
    let lower = m.id.to_ascii_lowercase();
    let q = i32::from(m.quality_score);

    let coding = if [
        "codex",
        "sonnet",
        "opus",
        "gpt-5",
        "gpt-6",
        "qwen3-coder",
        "qwen-2.5-coder",
        "deepseek-v3",
        "deepseek-r1",
        "sol",
        "astra",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        (q + 6).min(100)
    } else if lower.contains("gemini") {
        (q + 2).min(96)
    } else {
        q
    };

    let reasoning = if m.supports_reasoning {
        (q + 8).min(100)
    } else {
        (q - 12).max(30)
    };

    let writing = if [
        "claude", "sonnet", "opus", "gpt-5", "gpt-6", "gpt-4", "gemini",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        (q + 5).min(98)
    } else {
        (q - 4).max(40)
    };

    let translation = if ["gemini", "gpt-4", "gpt-5", "gpt-6", "claude", "qwen"]
        .iter()
        .any(|k| lower.contains(k))
    {
        (q + 6).min(98)
    } else {
        (q - 6).max(40)
    };

    let tools = if m.supports_tools {
        if ["gpt-", "claude", "sonnet", "opus", "gemini", "codex"]
            .iter()
            .any(|k| lower.contains(k))
        {
            94
        } else if m.provider.spec().is_local {
            72
        } else {
            84
        }
    } else {
        25
    };

    let vision = if m.supports_vision {
        if [
            "gemini", "gpt-4o", "gpt-5", "gpt-6", "claude", "sonnet", "opus",
        ]
        .iter()
        .any(|k| lower.contains(k))
        {
            94
        } else {
            80
        }
    } else {
        5
    };

    let context = if m.context_window >= 1_000_000 {
        100
    } else if m.context_window >= 400_000 {
        92
    } else if m.context_window >= 200_000 {
        86
    } else if m.context_window >= 128_000 {
        76
    } else {
        50
    };

    let speed = match m.cost_tier {
        0 => 95, // local / zero API cost
        1 => 92, // mini / flash / haiku / nano
        2 => 70, // balanced standard
        _ => 42, // heavy frontier reasoning
    };

    ModelProfile {
        coding,
        reasoning,
        writing,
        translation,
        tools,
        vision,
        context,
        speed,
    }
}

/// Scores a single discovered model for a specific task, factoring in live
/// provider latency when available.
pub fn score_model_for_task(
    m: &DiscoveredModel,
    task: TaskKind,
    provider_latency_ms: Option<u64>,
) -> (i32, String) {
    score_model_for_task_with_mode(
        m,
        task,
        provider_latency_ms,
        crate::benchmark::OptimizationMode::Balanced,
    )
}

/// Mode-aware task scoring. In `Military` mode, speed weight is redistributed into
/// quality dimensions (vision/writing/coding + reasoning) and probe latency is ignored.
pub fn score_model_for_task_with_mode(
    m: &DiscoveredModel,
    task: TaskKind,
    provider_latency_ms: Option<u64>,
    mode: crate::benchmark::OptimizationMode,
) -> (i32, String) {
    let p = profile_model(m);
    let mut w = task.weights();
    let is_military = mode == crate::benchmark::OptimizationMode::Military;
    if is_military {
        let redistributed = w.speed;
        w.speed = 0;
        let primary = redistributed * 6 / 10;
        let secondary = redistributed - primary;
        match task {
            TaskKind::VisionUi | TaskKind::DeviceControl => {
                w.vision += primary;
                w.reasoning += secondary;
            }
            TaskKind::Documentation
            | TaskKind::Translation
            | TaskKind::Atlassian
            | TaskKind::ProjectManagement => {
                w.writing += primary;
                w.reasoning += secondary;
            }
            _ => {
                w.reasoning += primary;
                w.coding += secondary;
            }
        }
    }

    let weighted_sum = p.coding * w.coding
        + p.reasoning * w.reasoning
        + p.writing * w.writing
        + p.translation * w.translation
        + p.tools * w.tools
        + p.vision * w.vision
        + p.context * w.context
        + p.speed * w.speed;

    // Normalize 0..=10000 -> 0..=1000
    let mut score = weighted_sum / 10;

    // Apply hard penalty if a vision/device task is scored against a non-vision model.
    if matches!(task, TaskKind::VisionUi | TaskKind::DeviceControl) && !m.supports_vision {
        score -= 180;
    }

    // Factor in live observed latency (up to +/- 20 pts) so responsive providers win ties.
    let latency_note = if is_military {
        "latency ignored (military)".to_string()
    } else {
        match provider_latency_ms {
            Some(ms) if ms <= 250 => {
                score += 20;
                format!("fast probe {ms}ms")
            }
            Some(ms) if ms <= 800 => {
                score += 10;
                format!("probe {ms}ms")
            }
            Some(ms) if ms > 2500 => {
                score -= 20;
                format!("slow probe {ms}ms")
            }
            Some(ms) => format!("probe {ms}ms"),
            None => "no latency sample".to_string(),
        }
    };

    let rationale = format!(
        "coding={} reason={} write={} trans={} tools={} vision={} ctx={} speed={} ({})",
        p.coding,
        p.reasoning,
        p.writing,
        p.translation,
        p.tools,
        p.vision,
        p.context,
        p.speed,
        latency_note
    );

    (score, rationale)
}

/// Evaluates EVERY discovered model across ALL connected providers for a given task.
pub fn rank_models_for_task(
    catalog: &Catalog,
    task: TaskKind,
) -> Vec<(DiscoveredModel, i32, String)> {
    rank_models_for_task_with_ledger(catalog, task, None)
}

/// Evaluates EVERY discovered model across ALL connected providers, adding empirical
/// reliability/latency adjustments and quality-vs-cost `OptimizationMode` automatically.
pub fn rank_models_for_task_with_ledger(
    catalog: &Catalog,
    task: TaskKind,
    ledger: Option<&crate::outcomes::OutcomeLedger>,
) -> Vec<(DiscoveredModel, i32, String)> {
    rank_models_for_task_hybrid(
        catalog,
        task,
        ledger,
        crate::benchmark::OptimizationMode::Balanced,
    )
}

pub fn rank_models_for_task_hybrid(
    catalog: &Catalog,
    task: TaskKind,
    ledger: Option<&crate::outcomes::OutcomeLedger>,
    mode: crate::benchmark::OptimizationMode,
) -> Vec<(DiscoveredModel, i32, String)> {
    let latency_by_provider: BTreeMap<_, _> = catalog
        .providers
        .iter()
        .map(|p| (p.provider, p.latency_ms))
        .collect();

    let mut ranked: Vec<_> = catalog
        .models
        .iter()
        .map(|m| {
            let lat = latency_by_provider.get(&m.provider).copied().flatten();
            let (base_score, mut rationale) = score_model_for_task_with_mode(m, task, lat, mode);
            let adj = ledger
                .map(|l| l.adjustment_for_mode(m.provider.spec().slug, &m.id, task, mode))
                .unwrap_or(0);
            let mode_adj = match mode {
                crate::benchmark::OptimizationMode::Economy => (2 - i32::from(m.cost_tier)) * 55,
                crate::benchmark::OptimizationMode::Balanced => 0,
                crate::benchmark::OptimizationMode::Quality => {
                    (i32::from(m.quality_score) - 75) * 3
                }
                crate::benchmark::OptimizationMode::Military => {
                    (i32::from(m.quality_score) - 70) * 6
                        + if m.supports_reasoning { 90 } else { 0 }
                        + if m.supports_tools { 30 } else { 0 }
                        + if m.cost_tier <= 1 { -120 } else { 0 }
                }
            };
            if adj != 0 {
                rationale.push_str(&format!(" empirical={adj:+}"));
            }
            if mode_adj != 0 {
                rationale.push_str(&format!(" mode={}({mode_adj:+})", mode.slug()));
            }
            (m.clone(), base_score + adj + mode_adj, rationale)
        })
        .collect();

    ranked.sort_by_key(|(m, score, _)| (std::cmp::Reverse(*score), m.id.clone()));
    ranked
}

/// Evaluates all connected providers and all discovered models across all 16 tasks.
pub fn evaluate_catalog(catalog: &Catalog, filter: Option<TaskKind>) -> EvaluationMatrix {
    evaluate_catalog_hybrid(
        catalog,
        filter,
        None,
        crate::benchmark::OptimizationMode::Balanced,
    )
}

pub fn evaluate_catalog_hybrid(
    catalog: &Catalog,
    filter: Option<TaskKind>,
    ledger: Option<&crate::outcomes::OutcomeLedger>,
    mode: crate::benchmark::OptimizationMode,
) -> EvaluationMatrix {
    let latency_by_provider: BTreeMap<_, _> = catalog
        .providers
        .iter()
        .map(|p| (p.provider, p.latency_ms))
        .collect();

    let task_specs: Vec<_> = match filter {
        Some(kind) => vec![kind.spec()],
        None => ALL_TASKS.iter().collect(),
    };

    let tasks = task_specs
        .into_iter()
        .map(|spec| {
            let ranked = rank_models_for_task_hybrid(catalog, spec.kind, ledger, mode);
            let mut candidates = ranked.into_iter().map(|(m, score, rationale)| {
                let slug = m.provider.spec().slug.to_string();
                let latency_ms = latency_by_provider.get(&m.provider).copied().flatten();
                EvaluatedCandidate {
                    full_id: format!("{slug}/{}", m.id),
                    provider: slug,
                    model_id: m.id,
                    score,
                    latency_ms,
                    rationale,
                }
            });
            let best = candidates.next();
            let runners_up = candidates.take(2).collect();
            TaskEvaluation {
                task: spec.kind,
                slug: spec.slug.to_string(),
                label: spec.label.to_string(),
                default_lane: spec.default_lane,
                best,
                runners_up,
            }
        })
        .collect();

    let healthy_providers = catalog.providers.iter().filter(|p| p.healthy).count();
    EvaluationMatrix {
        total_providers: catalog.providers.len(),
        healthy_providers,
        total_models: catalog.models.len(),
        tasks,
    }
}

/// Deterministic bilingual (EN/ES) classifier mapping a prompt to the best `TaskKind`.
pub fn classify_task(
    prompt: &str,
    has_images: bool,
    estimated_context_tokens: u32,
) -> (TaskKind, String) {
    let lower = prompt.to_ascii_lowercase();
    let chars = prompt.chars().count();

    // 1. Device / desktop control & UI automation (SkyVektor, AT-SPI, UIA, accessibility, mobile/desktop control)
    const DEVICE_CUES: &[&str] = &[
        "skyvektor",
        "at-spi",
        "ui automation",
        "uia ",
        "accessibility tree",
        "click button",
        "control de dispositivos",
        "dispositivo",
        "escritorio",
        "desktop automation",
        "desktop control",
        "pyautogui",
        "appium",
        "adb ",
        "simulador",
        "simulator",
        "screen control",
        "window focus",
        "gtk fixture",
        "win32",
    ];
    if contains_any(&lower, DEVICE_CUES) {
        return (
            TaskKind::DeviceControl,
            "device/desktop UI control cues detected".to_string(),
        );
    }

    // 2. Multimodal / Vision UI
    const VISION_CUES: &[&str] = &[
        "screenshot",
        "captura de pantalla",
        "mockup",
        "wireframe",
        "visual diff",
        "imagen",
        "ocr",
        "diagram image",
    ];
    if has_images || contains_any(&lower, VISION_CUES) {
        return (
            TaskKind::VisionUi,
            "visual/multimodal input detected".to_string(),
        );
    }

    // 3. Atlassian Suite (Jira, Confluence, JQL, CQL, Bitbucket, Trello)
    const ATLASSIAN_CUES: &[&str] = &[
        "jira",
        "confluence",
        "atlassian",
        "jql",
        "cql",
        "createmeta",
        "bitbucket",
        "incidencia en jira",
        "ticket de jira",
        "página de confluence",
        "pagina de confluence",
        "storage format",
    ];
    if contains_any(&lower, ATLASSIAN_CUES) {
        return (
            TaskKind::Atlassian,
            "Atlassian suite (Jira/Confluence) cues detected".to_string(),
        );
    }

    // 4. Translation & Localization
    const TRANSLATION_CUES: &[&str] = &[
        "translate",
        "translation",
        "traduce",
        "traducción",
        "traduccion",
        "localize",
        "localization",
        "i18n",
        "l10n",
        "al español",
        "al ingles",
        "al inglés",
        "to spanish",
        "to english",
        "to french",
        "to german",
    ];
    if contains_any(&lower, TRANSLATION_CUES) {
        return (
            TaskKind::Translation,
            "translation/localization cues detected".to_string(),
        );
    }

    // 5. Security & Audits
    const SECURITY_CUES: &[&str] = &[
        "security",
        "vulnerability",
        "vulnerabilidad",
        "cve",
        "threat model",
        "xss",
        "csrf",
        "ssrf",
        "sql injection",
        "secret leak",
        "keyring",
        "oauth",
        "tls",
        "audit permissions",
        "auditoría de seguridad",
        "auditoria de seguridad",
    ];
    if contains_any(&lower, SECURITY_CUES) {
        return (
            TaskKind::Security,
            "security/audit cues detected".to_string(),
        );
    }

    // 6. Testing & QA
    const TESTING_CUES: &[&str] = &[
        "unit test",
        "integration test",
        "e2e",
        "end-to-end",
        "playwright",
        "junit",
        "fixture",
        "mock server",
        "regression test",
        "cargo test",
        "pytest",
        "jest",
        "vitest",
        "testing",
        "pruebas unitarias",
        "pruebas de integración",
        "pruebas de integracion",
        "suite de pruebas",
        "casos de prueba",
    ];
    if contains_any(&lower, TESTING_CUES) {
        return (
            TaskKind::Testing,
            "testing/QA automation cues detected".to_string(),
        );
    }

    // 7. DevOps & CI/CD
    const DEVOPS_CUES: &[&str] = &[
        "jenkins",
        "github actions",
        "sonarqube",
        "dockerfile",
        "docker",
        "kubernetes",
        "k8s",
        "helm",
        "terraform",
        "ci/cd",
        "workflow.yml",
        "pipeline",
        "deploy",
        "despliegue",
        "release packaging",
        "systemd",
    ];
    if contains_any(&lower, DEVOPS_CUES) {
        return (
            TaskKind::DevopsCi,
            "DevOps/CI-CD pipeline cues detected".to_string(),
        );
    }

    // 8. Database & SQL
    const DB_CUES: &[&str] = &[
        "postgres",
        "postgresql",
        "sqlite",
        "mysql",
        "sql query",
        "consulta sql",
        "migration",
        "migración",
        "migracion",
        "schema",
        "explain analyze",
        "database index",
        "base de datos",
    ];
    if contains_any(&lower, DB_CUES) {
        return (
            TaskKind::DatabaseSql,
            "database/SQL cues detected".to_string(),
        );
    }

    // 9. Debugging & Root Cause
    const DEBUG_CUES: &[&str] = &[
        "stack trace",
        "stacktrace",
        "panicked at",
        "deadlock",
        "race condition",
        "borrow checker",
        "borrow-checker",
        "root cause",
        "segfault",
        "null pointer",
        "error[e",
        "depura",
        "depurar",
        "bug ",
        "fix ",
        "corrige",
        "falla al",
        "doesn't compile",
        "no compila",
    ];
    if contains_any(&lower, DEBUG_CUES) {
        return (
            TaskKind::Debugging,
            "debugging/root-cause cues detected".to_string(),
        );
    }

    // 10. Code Review
    const REVIEW_CUES: &[&str] = &[
        "code review",
        "review this pr",
        "revisa este pr",
        "revisa el diff",
        "review diff",
        "pull request",
        "revisión de código",
        "revision de codigo",
    ];
    if contains_any(&lower, REVIEW_CUES) {
        return (
            TaskKind::CodeReview,
            "code review/PR cues detected".to_string(),
        );
    }

    // 11. Architecture & System Design
    const ARCH_CUES: &[&str] = &[
        "architecture",
        "arquitectura",
        "redesign",
        "rediseña",
        "system design",
        "rfc",
        "adr",
        "diseño de sistema",
        "refactor across",
        "microservicios",
        "concurrency model",
    ];
    if contains_any(&lower, ARCH_CUES) {
        return (
            TaskKind::Architecture,
            "architecture/system-design cues detected".to_string(),
        );
    }

    // 12. Project Management & Planning
    const PM_CUES: &[&str] = &[
        "roadmap",
        "milestone",
        "hito",
        "sprint",
        "backlog",
        "estimación",
        "estimacion",
        "plan de desarrollo",
        "project plan",
        "prioriza",
        "prioritize",
        "gestión",
        "gestion",
        "stakeholder",
        "okr",
        "kpi",
    ];
    if contains_any(&lower, PM_CUES) {
        return (
            TaskKind::ProjectManagement,
            "project management/planning cues detected".to_string(),
        );
    }

    // 13. Documentation
    const DOC_CUES: &[&str] = &[
        "readme",
        "documentation",
        "documentación",
        "documentacion",
        "documenta",
        "changelog",
        "runbook",
        "mermaid",
        "docstring",
        "guía de uso",
        "guia de uso",
        "release notes",
        "notas de versión",
    ];
    if contains_any(&lower, DOC_CUES) {
        return (
            TaskKind::Documentation,
            "technical documentation cues detected".to_string(),
        );
    }

    // 14. Research & Long-Context Synthesis
    const RESEARCH_CUES: &[&str] = &[
        "compare ",
        "compara ",
        "benchmark",
        "investiga",
        "research",
        "survey",
        "analiza los proyectos",
        "alternatives",
        "alternativas",
        "trade-offs",
    ];
    if contains_any(&lower, RESEARCH_CUES) || estimated_context_tokens > 80_000 {
        return (
            TaskKind::Research,
            "research/comparison or large-context synthesis detected".to_string(),
        );
    }

    // 15. General Coding / Implementation
    const CODING_CUES: &[&str] = &[
        "implement",
        "implementa",
        "refactor",
        "function",
        "función",
        "funcion",
        "module",
        "módulo",
        "modulo",
        "endpoint",
        "rust",
        "typescript",
        "python",
        "react",
        "cargo",
        "```",
    ];
    if contains_any(&lower, CODING_CUES) || chars > 260 {
        return (
            TaskKind::Coding,
            "general software development cues detected".to_string(),
        );
    }

    // 16. Quick / Routine
    (
        TaskKind::Quick,
        format!("short routine prompt (chars={chars})"),
    )
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(*n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::{ProviderDiscovery, infer_model};
    use crate::providers::ProviderId;
    use crate::vault::AuthMode;

    fn multi_provider_catalog() -> Catalog {
        let models = vec![
            infer_model(ProviderId::OpenAi, "gpt-5-mini").unwrap(),
            infer_model(ProviderId::OpenAi, "o3").unwrap(),
            infer_model(ProviderId::Anthropic, "claude-sonnet-4-5").unwrap(),
            infer_model(ProviderId::Gemini, "gemini-2.5-pro").unwrap(),
            infer_model(ProviderId::Gemini, "gemini-2.5-flash").unwrap(),
            infer_model(ProviderId::Ollama, "qwen3-coder:32b").unwrap(),
        ];
        Catalog {
            providers: vec![
                ProviderDiscovery {
                    provider: ProviderId::OpenAi,
                    slug: "openai".into(),
                    auth_mode: AuthMode::Env,
                    healthy: true,
                    latency_ms: Some(180),
                    detail: "2 models".into(),
                    models: vec![],
                },
                ProviderDiscovery {
                    provider: ProviderId::Gemini,
                    slug: "gemini".into(),
                    auth_mode: AuthMode::Env,
                    healthy: true,
                    latency_ms: Some(140),
                    detail: "2 models".into(),
                    models: vec![],
                },
                ProviderDiscovery {
                    provider: ProviderId::Anthropic,
                    slug: "anthropic".into(),
                    auth_mode: AuthMode::Env,
                    healthy: true,
                    latency_ms: Some(220),
                    detail: "1 model".into(),
                    models: vec![],
                },
            ],
            models,
        }
    }

    #[test]
    fn classifies_all_key_bilingual_domains() {
        assert_eq!(
            classify_task(
                "Crea una incidencia en Jira y actualiza la página de Confluence",
                false,
                500
            )
            .0,
            TaskKind::Atlassian
        );
        assert_eq!(
            classify_task(
                "Traduce este README al inglés manteniendo los identificadores",
                false,
                500
            )
            .0,
            TaskKind::Translation
        );
        assert_eq!(
            classify_task(
                "Control de dispositivos: pulsa el botón Add to cart en SkyVektor",
                false,
                500
            )
            .0,
            TaskKind::DeviceControl
        );
        assert_eq!(
            classify_task(
                "Write integration tests with a mock server and JUnit output",
                false,
                500
            )
            .0,
            TaskKind::Testing
        );
        assert_eq!(
            classify_task(
                "Redacta la documentación y el diagrama Mermaid del módulo",
                false,
                500
            )
            .0,
            TaskKind::Documentation
        );
        assert_eq!(
            classify_task(
                "Define el roadmap, hitos y estimación del próximo sprint",
                false,
                500
            )
            .0,
            TaskKind::ProjectManagement
        );
        assert_eq!(
            classify_task(
                "Fix the borrow-checker error and race condition",
                false,
                500
            )
            .0,
            TaskKind::Debugging
        );
        assert_eq!(
            classify_task("Format this date", false, 200).0,
            TaskKind::Quick
        );
    }

    #[test]
    fn evaluates_all_16_tasks_across_all_connected_providers() {
        let catalog = multi_provider_catalog();
        let matrix = evaluate_catalog(&catalog, None);
        assert_eq!(matrix.tasks.len(), 16);
        assert_eq!(matrix.total_models, 6);

        for eval in &matrix.tasks {
            assert!(
                eval.best.is_some(),
                "task {} should select a best model",
                eval.slug
            );
            assert!(
                !eval.runners_up.is_empty(),
                "task {} should include runner-up models",
                eval.slug
            );
        }

        // Vision / DeviceControl must pick a vision-capable model, never text-only local/o3.
        let device = matrix
            .tasks
            .iter()
            .find(|t| t.task == TaskKind::DeviceControl)
            .unwrap();
        let winner = device.best.as_ref().unwrap();
        assert!(
            matches!(winner.provider.as_str(), "gemini" | "anthropic" | "openai"),
            "unexpected device_control winner: {}",
            winner.full_id
        );
    }

    #[test]
    fn military_mode_picks_frontier_model_even_on_quick_tasks() {
        let catalog = multi_provider_catalog();
        let balanced = rank_models_for_task_hybrid(
            &catalog,
            TaskKind::Quick,
            None,
            crate::benchmark::OptimizationMode::Balanced,
        );
        let military = rank_models_for_task_hybrid(
            &catalog,
            TaskKind::Quick,
            None,
            crate::benchmark::OptimizationMode::Military,
        );
        assert_eq!(balanced[0].0.id, "gpt-5-mini");
        assert!(
            matches!(military[0].0.id.as_str(), "o3" | "gemini-2.5-pro"),
            "expected frontier reasoning model in military mode, got {}",
            military[0].0.id
        );
    }
}
