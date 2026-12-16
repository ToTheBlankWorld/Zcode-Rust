mod tui;

use clap::{Parser, Subcommand};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use tokio::sync::mpsc;
use zcode_agent::AgentRuntime;
use zcode_core::{AgentEvent, AppConfig, PermissionMode, ProviderKind, Session};
use zcode_persistence::Store;
use zcode_provider::build_provider;
use zcode_tools::CancelToken;

#[derive(Parser, Debug)]
#[command(
    name = "zcode-rust",
    version,
    about = "Zcode-Rust coding agent (Rust-native)"
)]
struct Cli {
    /// Workspace directory
    #[arg(long, default_value = ".")]
    workspace: PathBuf,
    /// Provider: mock | openai | anthropic
    #[arg(long)]
    provider: Option<String>,
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    base_url: Option<String>,
    #[arg(long, default_value = "ask")]
    permission_mode: String,
    #[command(subcommand)]
    command: Option<Cmd>,
    /// One-shot prompt (non-interactive)
    #[arg(long)]
    prompt: Option<String>,
    /// Machine-readable JSON output (doctor / provider doctor)
    #[arg(long)]
    json: bool,
}
#[derive(Subcommand, Debug)]
enum Cmd {
    /// Provider diagnostics
    Provider {
        #[command(subcommand)]
        action: ProviderAction,
    },
    /// MCP server diagnostics
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
    /// Full-screen terminal UI (ratatui)
    Tui {
        #[arg(long)]
        session: Option<String>,
    },
    /// Interactive chat REPL
    Chat {
        #[arg(long)]
        session: Option<String>,
    },
    /// Start HTTP/WebSocket server
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 3030)]
        port: u16,
        #[arg(long)]
        frontend: Option<PathBuf>,
    },
    /// List persisted sessions, or export one as JSON
    Sessions {
        #[command(subcommand)]
        action: Option<SessionsAction>,
    },
    /// List available tools
    Tools,
    /// Show environment/config diagnostics
    Doctor,
    /// Write current config.json
    Init,
}

#[derive(Subcommand, Debug)]
enum ProviderAction {
    /// Report provider configuration, credential presence (never values),
    /// endpoint connectivity, model availability and capabilities.
    Doctor,
}

#[derive(Subcommand, Debug)]
enum McpAction {
    /// Report per-server connectivity plus tool/prompt/resource counts.
    /// Never prints env values, args, or headers (they may hold secrets).
    Doctor,
}

#[derive(Subcommand, Debug)]
enum SessionsAction {
    /// Export one session (id from the `sessions` list) as JSON to stdout,
    /// or to a file with --out.
    Export {
        id: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

/// Overlay the desktop's active provider profile (stored in the SQLite
/// settings) onto a file/env-derived config, mirroring the server's
/// effective_config resolution. Returns the profile name when applied.
fn effective_cfg_with_profile(cfg: &AppConfig) -> (AppConfig, Option<String>) {
    let mut out = cfg.clone();
    let Ok(store) = Store::open(&cfg.db_path()) else {
        return (out, None);
    };
    let Ok(Some(active)) = store.get_setting("active_profile") else {
        return (out, None);
    };
    let Some(id) = active.as_str() else {
        return (out, None);
    };
    let Ok(Some(profiles)) = store.get_setting("provider_profiles") else {
        return (out, None);
    };
    let Some(p) = profiles.as_array().and_then(|arr| {
        arr.iter()
            .find(|p| p.get("id").and_then(|v| v.as_str()) == Some(id))
    }) else {
        return (out, None);
    };
    if let Some(kind) = p.get("kind").and_then(|v| v.as_str()) {
        out.provider = ProviderKind::parse_kind(kind);
        out.api_key_env = match out.provider {
            ProviderKind::Anthropic => "ANTHROPIC_API_KEY".into(),
            _ => "OPENAI_API_KEY".into(),
        };
    }
    if let Some(model) = p.get("model").and_then(|v| v.as_str()) {
        out.model = model.to_string();
    }
    if let Some(base) = p.get("base_url").and_then(|v| v.as_str()) {
        out.base_url = base.to_string();
    }
    (
        out,
        p.get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
    )
}

async fn provider_doctor(cfg: &AppConfig, json_out: bool) {
    use zcode_provider::credentials::{provider_user, CredentialStore, KeyringCredentialStore};
    let (cfg_owned, profile_name) = effective_cfg_with_profile(cfg);
    let cfg = &cfg_owned;
    let mut kind_facts: Vec<(String, String, bool, bool)> = Vec::new();
    for kind in [
        ProviderKind::OpenAi,
        ProviderKind::Anthropic,
        ProviderKind::Mock,
    ] {
        let env_name = match kind {
            ProviderKind::OpenAi => "OPENAI_API_KEY",
            ProviderKind::Anthropic => "ANTHROPIC_API_KEY",
            ProviderKind::Mock => "(none)",
        };
        let env_present = std::env::var(env_name)
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        let in_keyring = provider_user(kind)
            .map(|u| {
                KeyringCredentialStore::default()
                    .get(u)
                    .ok()
                    .flatten()
                    .is_some()
            })
            .unwrap_or(false);
        kind_facts.push((
            format!("{kind:?}"),
            env_name.to_string(),
            env_present,
            in_keyring,
        ));
    }
    let provider = zcode_provider::build_provider(
        cfg.provider,
        &cfg.base_url,
        zcode_provider::credentials::resolve_api_key(cfg, Some(&KeyringCredentialStore::default())),
        15,
    );
    let (health_ok, health_detail, health_models, health_error): (
        Option<bool>,
        String,
        Vec<String>,
        Option<String>,
    ) = match tokio::time::timeout(std::time::Duration::from_secs(20), provider.health()).await {
        Ok(Ok(h)) => (
            Some(h.ok),
            h.detail.chars().take(200).collect(),
            h.models,
            None,
        ),
        Ok(Err(e)) => (
            None,
            String::new(),
            vec![],
            Some(e.to_string().chars().take(200).collect()),
        ),
        Err(_) => (
            None,
            String::new(),
            vec![],
            Some("timeout after 20s (endpoint unreachable?)".to_string()),
        ),
    };
    let base_url_shown = if cfg.base_url.is_empty() {
        cfg.provider.default_base_url().to_string()
    } else {
        cfg.base_url.clone()
    };
    if json_out {
        let kinds: Vec<serde_json::Value> = kind_facts
            .iter()
            .map(|(k, env_name, env_present, in_keyring)| {
                serde_json::json!({"kind": k, "env_var": env_name, "env_present": env_present, "keyring_present": in_keyring})
            })
            .collect();
        println!(
            "{}",
            serde_json::json!({
                "provider": format!("{:?}", cfg.provider),
                "provider_name": provider.name(),
                "model": cfg.model,
                "base_url": base_url_shown,
                "profile": profile_name,
                "kinds": kinds,
                "capabilities": {"streaming": true, "tools": cfg.provider != ProviderKind::Mock, "tool_choice": "auto"},
                "health_ok": health_ok,
                "health_detail": health_detail,
                "health_error": health_error,
                "models_count": health_models.len(),
                "models_sample": health_models.iter().take(5).cloned().collect::<Vec<_>>(),
            })
        );
        return;
    }
    println!("provider doctor");
    println!(
        "  active provider : {:?} (model {}, base_url {}){}",
        cfg.provider,
        cfg.model,
        base_url_shown,
        match &profile_name {
            Some(n) => format!(" [via active desktop profile \"{n}\"]"),
            None => String::new(),
        }
    );
    for (kind, env_name, env_present, in_keyring) in &kind_facts {
        println!(
            "  {kind}: env[{env_name}]={} os-keyring={}",
            if *env_present { "present" } else { "absent" },
            if *in_keyring { "present" } else { "absent" }
        );
    }
    println!(
        "  capabilities    : streaming=yes tools={} tool_choice=auto",
        cfg.provider != ProviderKind::Mock
    );
    println!("  connectivity    : probing {} ...", provider.name());
    if let Some(err) = &health_error {
        if health_ok.is_none() && err.starts_with("timeout") {
            println!("  health          : timeout after 20s (endpoint unreachable?)");
        } else {
            println!("  health          : error={err}");
        }
    } else if let Some(ok) = health_ok {
        let auth = if health_detail.contains("401") || health_detail.contains("403") {
            "rejected (check credentials)"
        } else if ok {
            "ok"
        } else {
            "endpoint error (see detail)"
        };
        println!("  health          : ok={} auth={}", ok, auth);
        println!("  detail          : {health_detail}");
        if !health_models.is_empty() {
            let shown: Vec<String> = health_models.iter().take(5).cloned().collect();
            println!(
                "  models ({})     : {}{}",
                health_models.len(),
                shown.join(", "),
                if health_models.len() > 5 { " …" } else { "" }
            );
        }
    }
    println!("  note            : secrets are never printed; env vars override the OS keyring");
}

async fn mcp_doctor(cfg: &AppConfig, json_out: bool) {
    use std::time::Duration;
    use zcode_mcp::{McpManager, McpServerConfig};

    let mut configs: Vec<McpServerConfig> = Vec::new();
    let mut store_error: Option<String> = None;
    match Store::open(&cfg.db_path()) {
        Ok(store) => match store.get_setting("mcp_servers") {
            Ok(Some(v)) => match serde_json::from_value::<Vec<McpServerConfig>>(v) {
                Ok(list) => configs = list,
                Err(e) => {
                    store_error = Some(format!("stored mcp_servers setting is unparsable: {e}"))
                }
            },
            Ok(None) => {}
            Err(e) => store_error = Some(format!("could not read mcp_servers setting: {e}")),
        },
        Err(e) => store_error = Some(format!("could not open settings database: {e}")),
    }
    configs.sort_by(|a, b| a.name.cmp(&b.name));

    let manager = McpManager::new(15);
    let mut rows: Vec<serde_json::Value> = Vec::new();
    for c in &configs {
        let mut row = serde_json::json!({
            "name": c.name,
            "transport": c.transport,
            "enabled": c.enabled,
        });
        if let Err(e) = manager.upsert_config(c.clone()).await {
            row["status"] = "invalid".into();
            row["error"] = e.into();
            rows.push(row);
            continue;
        }
        if !c.enabled {
            row["status"] = "disabled".into();
            rows.push(row);
            continue;
        }
        let client =
            match tokio::time::timeout(Duration::from_secs(20), manager.client(&c.name)).await {
                Ok(Ok(client)) => Some(client),
                Ok(Err(e)) => {
                    row["status"] = "error".into();
                    row["error"] = e.to_string().into();
                    None
                }
                Err(_) => {
                    row["status"] = "error".into();
                    row["error"] = "connect timed out after 20s".into();
                    None
                }
            };
        if let Some(client) = client {
            match tokio::time::timeout(Duration::from_secs(20), client.list_tools()).await {
                Ok(Ok(tools)) => {
                    row["status"] = "ok".into();
                    row["tools"] = tools.len().into();
                }
                Ok(Err(e)) => {
                    row["status"] = "error".into();
                    row["error"] = format!("tools/list failed: {e}").into();
                }
                Err(_) => {
                    row["status"] = "error".into();
                    row["error"] = "tools/list timed out after 20s".into();
                }
            }
            // Prompts/resources are optional capabilities: record failures as
            // notes instead of failing an otherwise healthy server.
            match tokio::time::timeout(Duration::from_secs(20), client.list_prompts()).await {
                Ok(Ok(prompts)) => row["prompts"] = prompts.len().into(),
                Ok(Err(e)) => row["prompts_error"] = e.to_string().into(),
                Err(_) => row["prompts_error"] = "timed out after 20s".into(),
            }
            match tokio::time::timeout(Duration::from_secs(20), client.list_resources()).await {
                Ok(Ok(resources)) => row["resources"] = resources.len().into(),
                Ok(Err(e)) => row["resources_error"] = e.to_string().into(),
                Err(_) => row["resources_error"] = "timed out after 20s".into(),
            }
        }
        rows.push(row);
        manager.disconnect(&c.name).await;
    }
    manager.shutdown_all().await;

    if json_out {
        println!(
            "{}",
            serde_json::json!({"servers": rows, "store_error": store_error})
        );
        return;
    }
    println!("mcp doctor");
    if let Some(e) = &store_error {
        println!("  store error     : {e}");
    }
    if rows.is_empty() {
        println!("  (no MCP servers configured in local settings)");
        println!("  note            : secrets (env/args/headers) are never printed");
        return;
    }
    let (mut ok, mut bad) = (0usize, 0usize);
    for row in &rows {
        let name = row["name"].as_str().unwrap_or("?");
        let transport = row["transport"].as_str().unwrap_or("?");
        let status = row["status"].as_str().unwrap_or("?");
        match status {
            "ok" => ok += 1,
            "error" | "invalid" => bad += 1,
            _ => {}
        }
        let fmt_count = |key: &str| -> String {
            match row.get(key).and_then(|v| v.as_u64()) {
                Some(n) => n.to_string(),
                None => {
                    if row.get(format!("{key}_error")).is_some() {
                        "unsupported/failed".to_string()
                    } else {
                        "n/a".to_string()
                    }
                }
            }
        };
        println!(
            "  {name} ({transport}): status={status} tools={} prompts={} resources={}",
            fmt_count("tools"),
            fmt_count("prompts"),
            fmt_count("resources")
        );
        if let Some(e) = row.get("error").and_then(|v| v.as_str()) {
            println!("    error: {e}");
        }
        if let Some(e) = row.get("prompts_error").and_then(|v| v.as_str()) {
            println!("    prompts: {e}");
        }
        if let Some(e) = row.get("resources_error").and_then(|v| v.as_str()) {
            println!("    resources: {e}");
        }
    }
    println!(
        "  summary         : {ok} ok, {bad} failed/invalid, {} total",
        rows.len()
    );
    println!("  note            : secrets (env/args/headers) are never printed");
}

fn make_config(cli: &Cli) -> AppConfig {
    let mut cfg = AppConfig::load_or_default(
        std::fs::canonicalize(&cli.workspace).unwrap_or_else(|_| cli.workspace.clone()),
    );
    if let Some(p) = &cli.provider {
        cfg.provider = ProviderKind::parse_kind(p);
        if cfg.model.is_empty() || cfg.model == "mock-1" {
            cfg.model = cfg.provider.default_model().into();
        }
    }
    if let Some(m) = &cli.model {
        cfg.model = m.clone();
    }
    if let Some(b) = &cli.base_url {
        cfg.base_url = b.clone();
    }
    cfg.permission_mode = match cli.permission_mode.as_str() {
        "read_only" => PermissionMode::ReadOnly,
        "workspace_write" => PermissionMode::WorkspaceWrite,
        "full" => PermissionMode::Full,
        _ => PermissionMode::Ask,
    };
    cfg
}
/// Parse a REPL approval answer. Anything unrecognized denies (fail-closed).
pub fn parse_decision_input(input: &str) -> zcode_tools::ApprovalDecision {
    use zcode_tools::ApprovalDecision;
    match input.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" | "once" | "allow" | "o" => ApprovalDecision::AllowOnce,
        "a" | "session" | "allow-session" | "always" => ApprovalDecision::AllowSession,
        _ => ApprovalDecision::Deny,
    }
}

/// Interactive stdin approver for the REPL/one-shot CLI. When stdin is not
/// a terminal it denies immediately (non-interactive must fail closed).
pub struct StdinApprover;
#[async_trait::async_trait]
impl zcode_tools::Approver for StdinApprover {
    async fn request(&self, req: zcode_tools::ApprovalRequest) -> zcode_tools::ApprovalDecision {
        use std::io::IsTerminal;
        if !std::io::stdin().is_terminal() {
            return zcode_tools::ApprovalDecision::Deny;
        }
        println!(
            "\n[approval] tool={} risk={} reason={} expires={}",
            req.tool,
            req.risk.as_str(),
            req.reason,
            req.expires_at
        );
        println!(
            "[approval] arguments: {}",
            serde_json::to_string_pretty(&req.arguments).unwrap_or_default()
        );
        print!("[approval] allow once (y) / allow for session (a) / deny (n, default): ");
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) => zcode_tools::ApprovalDecision::Deny, // EOF
            Ok(_) => parse_decision_input(&line),
            Err(_) => zcode_tools::ApprovalDecision::Deny,
        }
    }
}

fn runtime(cfg: &AppConfig) -> AgentRuntime {
    let store = Store::open(&cfg.db_path()).ok();
    let keyring = zcode_provider::credentials::KeyringCredentialStore::default();
    let api_key = zcode_provider::credentials::resolve_api_key(cfg, Some(&keyring));
    let mut rt = AgentRuntime::new(
        cfg.clone(),
        build_provider(cfg.provider, &cfg.base_url, api_key, 120),
        store,
    )
    .with_approver(std::sync::Arc::new(StdinApprover));
    rt.refresh_extensions(
        &cfg.workspace.to_string_lossy(),
        &cfg.data_dir,
        &std::collections::HashSet::new(),
    );
    rt
}
async fn run_prompt(rt: &AgentRuntime, session: &mut Session, text: &str) -> anyhow::Result<()> {
    let (etx, mut erx) = mpsc::channel::<AgentEvent>(128);
    let printer = tokio::spawn(async move {
        while let Some(ev) = erx.recv().await {
            match ev {
                AgentEvent::TextDelta { text } => {
                    print!("{text}");
                    let _ = std::io::stdout().flush();
                }
                AgentEvent::ToolCallStart { name, .. } => println!("\n[tool] {name} …"),
                AgentEvent::ToolResult { name, success, .. } => {
                    println!("[tool] {name} {}", if success { "ok" } else { "failed" })
                }
                AgentEvent::Usage { usage } => println!(
                    "\n[usage] prompt={} completion={} total={}",
                    usage.prompt_tokens, usage.completion_tokens, usage.total_tokens
                ),
                AgentEvent::Done { .. } => println!(),
                AgentEvent::Error { message } => println!("\n[error] {message}"),
                AgentEvent::ContextCompacted { omitted } => println!("\n[context] compacted {omitted} earlier messages"),
                AgentEvent::ApprovalRequested { tool, risk, .. } => println!("\n[approval] {tool} ({risk}) — auto-denied in CLI; use the web/desktop UI or --permission-mode workspace_write"),
            }
        }
    });
    let res = rt.run_turn(session, text, CancelToken::new(), etx).await;
    let _ = printer.await;
    match res {
        Ok(_) => Ok(()),
        Err(e) => Err(anyhow::anyhow!(e.to_string())),
    }
}
async fn chat_loop(rt: &AgentRuntime, mut session: Session) -> anyhow::Result<()> {
    println!(
        "Zcode-Rust chat — workspace {} — model {} (type /exit to quit, /tools to list tools)",
        session.workspace, session.model
    );
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t == "/exit" || t == "/quit" {
            break;
        }
        if t == "/tools" {
            for s in rt.tools.specs() {
                println!("{} — {}", s.name, s.description);
            }
            continue;
        }
        run_prompt(rt, &mut session, t).await?;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .init();
    let cli = Cli::parse();
    let cfg = make_config(&cli);
    match &cli.command {
        Some(Cmd::Provider {
            action: ProviderAction::Doctor,
        }) => {
            let cfg = make_config(&cli);
            provider_doctor(&cfg, cli.json).await;
        }
        Some(Cmd::Mcp {
            action: McpAction::Doctor,
        }) => {
            let cfg = make_config(&cli);
            mcp_doctor(&cfg, cli.json).await;
        }
        Some(Cmd::Serve {
            host,
            port,
            frontend,
        }) => {
            zcode_server::serve(cfg, host.clone(), *port, frontend.clone()).await?;
        }
        Some(Cmd::Sessions { action }) => {
            let store = Store::open(&cfg.db_path())?;
            match action {
                Some(SessionsAction::Export { id, out }) => {
                    let session = store
                        .load_session(id)?
                        .ok_or_else(|| anyhow::anyhow!("no session with id {id}"))?;
                    let text = serde_json::to_string_pretty(&session)?;
                    match out {
                        Some(path) => {
                            std::fs::write(path, &text)?;
                            println!(
                                "exported session {id} ({} messages) -> {}",
                                session.messages.len(),
                                path.display()
                            );
                        }
                        None => println!("{text}"),
                    }
                }
                None => {
                    let sessions = store.list_sessions(100)?;
                    if cli.json {
                        let rows: Vec<_> = sessions
                            .iter()
                            .map(|s| {
                                serde_json::json!({
                                    "id": s.id,
                                    "title": s.title,
                                    "model": s.model,
                                    "workspace": s.workspace,
                                    "messages": s.messages.len(),
                                    "updated_at": s.updated_at,
                                })
                            })
                            .collect();
                        println!("{}", serde_json::json!({"sessions": rows}));
                    } else {
                        for s in &sessions {
                            println!(
                                "{}  {}  {} messages  {}",
                                s.id,
                                s.title,
                                s.messages.len(),
                                s.model
                            );
                        }
                    }
                }
            }
        }
        Some(Cmd::Tools) => {
            let rt = runtime(&cfg);
            for s in rt.tools.specs() {
                println!("{} — {}", s.name, s.description);
            }
        }
        Some(Cmd::Doctor) => {
            let (eff, profile_name) = effective_cfg_with_profile(&cfg);
            if cli.json {
                let sessions = Store::open(&cfg.db_path())
                    .ok()
                    .and_then(|s| s.count_sessions().ok());
                println!(
                    "{}",
                    serde_json::json!({
                        "workspace": cfg.workspace.display().to_string(),
                        "data_dir": cfg.data_dir.display().to_string(),
                        "db": cfg.db_path().display().to_string(),
                        "provider": format!("{:?}", eff.provider),
                        "model": eff.model,
                        "base_url": if eff.base_url.is_empty() {
                            eff.provider.default_base_url()
                        } else {
                            &eff.base_url
                        },
                        "profile": profile_name,
                        "api_key_env": eff.api_key_env,
                        "api_key_present": eff.api_key().is_some(),
                        "mode": format!("{:?}", cfg.permission_mode),
                        "sessions": sessions,
                    })
                );
                return Ok(());
            }
            println!("workspace: {}", cfg.workspace.display());
            println!("data_dir:  {}", cfg.data_dir.display());
            println!("db:        {}", cfg.db_path().display());
            println!(
                "provider:  {:?} model={} base_url={}{}",
                eff.provider,
                eff.model,
                if eff.base_url.is_empty() {
                    eff.provider.default_base_url()
                } else {
                    &eff.base_url
                },
                match &profile_name {
                    Some(n) => format!(" (from active desktop profile \"{n}\")"),
                    None => String::new(),
                }
            );
            println!(
                "api_key:   environment var {} {}",
                eff.api_key_env,
                if eff.api_key().is_some() {
                    "present"
                } else {
                    "not set"
                }
            );
            {
                use zcode_provider::credentials::{
                    provider_user, CredentialStore, KeyringCredentialStore,
                };
                let in_keyring = provider_user(eff.provider)
                    .map(|u| {
                        KeyringCredentialStore::default()
                            .get(u)
                            .ok()
                            .flatten()
                            .is_some()
                    })
                    .unwrap_or(false);
                println!("credentials: env={} os-keyring={} (env overrides keyring; keys never stored in config/SQLite)", eff.api_key().is_some(), in_keyring);
            }
            println!("mode:      {:?}", cfg.permission_mode);
            match Store::open(&cfg.db_path()) {
                Ok(store) => match store.count_sessions() {
                    Ok(n) => println!("sessions:  {n} stored conversations"),
                    Err(e) => println!("sessions:  unavailable ({e})"),
                },
                Err(e) => println!("sessions:  unavailable ({e})"),
            }
        }
        Some(Cmd::Init) => {
            cfg.save()?;
            println!("wrote {}", cfg.data_dir.join("config.json").display());
        }
        Some(Cmd::Tui { session }) => {
            let (approval_tx, approval_rx) = tokio::sync::mpsc::channel(16);
            let mut rt_mut = runtime(&cfg);
            rt_mut.approver = Some(std::sync::Arc::new(tui::ChannelApprover {
                tx: approval_tx,
            }));
            let rt = std::sync::Arc::new(rt_mut);
            let sess = if let Some(id) = session {
                rt.store
                    .as_ref()
                    .and_then(|s| s.load_session(id).ok().flatten())
                    .unwrap_or_else(|| {
                        Session::new(
                            cfg.workspace.to_string_lossy().to_string(),
                            cfg.model.clone(),
                        )
                    })
            } else {
                Session::new(
                    cfg.workspace.to_string_lossy().to_string(),
                    cfg.model.clone(),
                )
            };
            tui::run_tui(
                rt.clone(),
                sess,
                move |rt2, s2| async move { chat_loop(&rt2, s2).await },
                approval_rx,
            )
            .await?;
        }
        Some(Cmd::Chat { session }) => {
            let rt = runtime(&cfg);
            let sess = if let Some(id) = session {
                rt.store
                    .as_ref()
                    .and_then(|s| s.load_session(id).ok().flatten())
                    .unwrap_or_else(|| {
                        Session::new(
                            cfg.workspace.to_string_lossy().to_string(),
                            cfg.model.clone(),
                        )
                    })
            } else {
                Session::new(
                    cfg.workspace.to_string_lossy().to_string(),
                    cfg.model.clone(),
                )
            };
            chat_loop(&rt, sess).await?;
        }
        None => {
            let rt = runtime(&cfg);
            let mut sess = Session::new(
                cfg.workspace.to_string_lossy().to_string(),
                cfg.model.clone(),
            );
            if let Some(p) = &cli.prompt {
                run_prompt(&rt, &mut sess, p).await?;
            } else {
                chat_loop(&rt, sess).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod approval_parse_tests {
    use super::parse_decision_input;
    use zcode_tools::ApprovalDecision;
    #[test]
    fn parse_variants_fail_closed() {
        assert_eq!(parse_decision_input("y"), ApprovalDecision::AllowOnce);
        assert_eq!(parse_decision_input(" YES "), ApprovalDecision::AllowOnce);
        assert_eq!(parse_decision_input("a"), ApprovalDecision::AllowSession);
        assert_eq!(
            parse_decision_input("session"),
            ApprovalDecision::AllowSession
        );
        assert_eq!(parse_decision_input("n"), ApprovalDecision::Deny);
        assert_eq!(parse_decision_input(""), ApprovalDecision::Deny);
        assert_eq!(parse_decision_input("garbage"), ApprovalDecision::Deny);
    }
    #[test]
    fn sessions_subcommand_parses() {
        use clap::Parser;
        let plain = super::Cli::parse_from(["zcode-rust", "sessions"]);
        assert!(matches!(
            plain.command,
            Some(super::Cmd::Sessions { action: None })
        ));
        let export = super::Cli::parse_from([
            "zcode-rust",
            "sessions",
            "export",
            "abc-123",
            "--out",
            "x.json",
        ]);
        match export.command {
            Some(super::Cmd::Sessions {
                action: Some(super::SessionsAction::Export { id, out }),
            }) => {
                assert_eq!(id, "abc-123");
                assert_eq!(out, Some(std::path::PathBuf::from("x.json")));
            }
            other => panic!("unexpected parse: {other:?}"),
        }
    }
}
