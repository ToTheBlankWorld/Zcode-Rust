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
fn runtime(cfg: &AppConfig) -> AgentRuntime {
    let store = Store::open(&cfg.db_path()).ok();
    AgentRuntime::new(
        cfg.clone(),
        build_provider(cfg.provider, &cfg.base_url, cfg.api_key(), 120),
        store,
    )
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
            let rt = std::sync::Arc::new(runtime(&cfg));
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
            tui::run_tui(rt.clone(), sess, move |rt2, s2| async move {
                chat_loop(&rt2, s2).await
            })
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
