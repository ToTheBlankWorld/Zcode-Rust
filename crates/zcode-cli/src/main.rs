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
}
#[derive(Subcommand, Debug)]
enum Cmd {
    /// Provider diagnostics
    Provider {
        #[command(subcommand)]
        action: ProviderAction,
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
    /// List persisted sessions
    Sessions,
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

async fn provider_doctor(cfg: &AppConfig) {
    use zcode_provider::credentials::{provider_user, CredentialStore, KeyringCredentialStore};
    println!("provider doctor");
    println!(
        "  active provider : {:?} (model {}, base_url {})",
        cfg.provider,
        cfg.model,
        if cfg.base_url.is_empty() {
            cfg.provider.default_base_url()
        } else {
            &cfg.base_url
        }
    );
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
        println!(
            "  {kind:?}: env[{env_name}]={} os-keyring={}",
            if env_present { "present" } else { "absent" },
            if in_keyring { "present" } else { "absent" }
        );
    }
    println!(
        "  capabilities    : streaming=yes tools={} tool_choice=auto",
        cfg.provider != ProviderKind::Mock
    );
    let provider = zcode_provider::build_provider(
        cfg.provider,
        &cfg.base_url,
        zcode_provider::credentials::resolve_api_key(cfg, Some(&KeyringCredentialStore::default())),
        15,
    );
    println!("  connectivity    : probing {} ...", provider.name());
    match tokio::time::timeout(std::time::Duration::from_secs(20), provider.health()).await {
        Ok(Ok(h)) => {
            let auth = if h.detail.contains("401") || h.detail.contains("403") {
                "rejected (check credentials)"
            } else if h.ok {
                "ok"
            } else {
                "endpoint error (see detail)"
            };
            println!("  health          : ok={} auth={}", h.ok, auth);
            println!(
                "  detail          : {}",
                h.detail.chars().take(200).collect::<String>()
            );
            if !h.models.is_empty() {
                let shown: Vec<String> = h.models.iter().take(5).cloned().collect();
                println!(
                    "  models ({})     : {}{}",
                    h.models.len(),
                    shown.join(", "),
                    if h.models.len() > 5 { " …" } else { "" }
                );
            }
        }
        Ok(Err(e)) => println!(
            "  health          : error={}",
            e.to_string().chars().take(200).collect::<String>()
        ),
        Err(_) => println!("  health          : timeout after 20s (endpoint unreachable?)"),
    }
    println!("  note            : secrets are never printed; env vars override the OS keyring");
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
            provider_doctor(&cfg).await;
        }
        Some(Cmd::Serve {
            host,
            port,
            frontend,
        }) => {
            zcode_server::serve(cfg, host.clone(), *port, frontend.clone()).await?;
        }
        Some(Cmd::Sessions) => {
            let store = Store::open(&cfg.db_path())?;
            for s in store.list_sessions(100)? {
                println!(
                    "{}  {}  {} messages  {}",
                    s.id,
                    s.title,
                    s.messages.len(),
                    s.model
                );
            }
        }
        Some(Cmd::Tools) => {
            let rt = runtime(&cfg);
            for s in rt.tools.specs() {
                println!("{} — {}", s.name, s.description);
            }
        }
        Some(Cmd::Doctor) => {
            println!("workspace: {}", cfg.workspace.display());
            println!("data_dir:  {}", cfg.data_dir.display());
            println!("db:        {}", cfg.db_path().display());
            println!(
                "provider:  {:?} model={} base_url={}",
                cfg.provider,
                cfg.model,
                if cfg.base_url.is_empty() {
                    cfg.provider.default_base_url()
                } else {
                    &cfg.base_url
                }
            );
            println!(
                "api_key:   environment var {} {}",
                cfg.api_key_env,
                if cfg.api_key().is_some() {
                    "present"
                } else {
                    "not set"
                }
            );
            {
                use zcode_provider::credentials::{
                    provider_user, CredentialStore, KeyringCredentialStore,
                };
                let in_keyring = provider_user(cfg.provider)
                    .map(|u| {
                        KeyringCredentialStore::default()
                            .get(u)
                            .ok()
                            .flatten()
                            .is_some()
                    })
                    .unwrap_or(false);
                println!("credentials: env={} os-keyring={} (env overrides keyring; keys never stored in config/SQLite)", cfg.api_key().is_some(), in_keyring);
            }
            println!("mode:      {:?}", cfg.permission_mode);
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
}
