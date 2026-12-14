//! End-to-end coding-agent workflow scenarios against temporary repos,
//! using a scripted mock provider (deterministic, offline).
use serde_json::json;
use std::sync::Arc;
use tokio::sync::mpsc;
use zcode_agent::{AgentRuntime, SubagentRequest};
use zcode_core::{AgentEvent, AppConfig, PermissionMode, Session, ToolCall};
use zcode_persistence::Store;
use zcode_provider::{MockProvider, ScriptedResponse};
use zcode_tools::{default_registry, ApprovalDecision, ApprovalManager, CancelToken, ToolContext};

fn temp_repo(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("zcode-e2e-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn git(dir: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
fn runtime(
    dir: &std::path::Path,
    mode: PermissionMode,
    script: Vec<ScriptedResponse>,
    store: Option<Store>,
) -> AgentRuntime {
    let mut cfg = AppConfig::new(dir.to_path_buf());
    cfg.permission_mode = mode;
    AgentRuntime::new(cfg, Arc::new(MockProvider::with_script(script)), store)
}
async fn run(rt: &AgentRuntime, sess: &mut Session, prompt: &str) {
    let (tx, mut rx) = mpsc::channel::<AgentEvent>(256);
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    rt.run_turn(sess, prompt, CancelToken::new(), tx)
        .await
        .unwrap();
    drain.abort();
}
fn tool_output(sess: &Session, needle: &str) -> bool {
    sess.messages
        .iter()
        .any(|m| m.role == zcode_core::Role::Tool && m.content.contains(needle))
}

#[tokio::test]
async fn scenario_code_understanding() {
    let dir = temp_repo("understand");
    std::fs::write(
        dir.join("ARCH.md"),
        "# PaymentService\nHandles billing via StripeClient.",
    )
    .unwrap();
    std::fs::write(dir.join("pay.py"), "class PaymentService:\n    pass\n").unwrap();
    let rt = runtime(
        &dir,
        PermissionMode::ReadOnly,
        vec![
            ScriptedResponse::tool(ToolCall::new("grep", json!({"query": "PaymentService"}))),
            ScriptedResponse::tool(ToolCall::new("read_file", json!({"path": "ARCH.md"}))),
            ScriptedResponse::text(
                "PaymentService handles billing via StripeClient (see ARCH.md, pay.py).",
            ),
        ],
        None,
    );
    let mut sess = Session::new(dir.to_string_lossy(), "mock-1");
    run(&rt, &mut sess, "explain the payment architecture").await;
    assert!(tool_output(&sess, "PaymentService"));
    assert!(tool_output(&sess, "StripeClient"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn scenario_feature_implementation() {
    let dir = temp_repo("feature");
    let py = if cfg!(windows) { "python" } else { "python3" };
    let rt = runtime(
        &dir,
        PermissionMode::WorkspaceWrite,
        vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path": "greet.py", "content": "def greet(name):\n    return f'hello {name}'\n\nprint(greet('world'))\n"}),
            )),
            ScriptedResponse::tool(ToolCall::new(
                "bash",
                json!({"command": format!("{py} greet.py")}),
            )),
            ScriptedResponse::text("Added greet.py and verified it prints hello world."),
        ],
        None,
    );
    let mut sess = Session::new(dir.to_string_lossy(), "mock-1");
    run(&rt, &mut sess, "add a greet helper and run it").await;
    assert!(dir.join("greet.py").exists());
    assert!(
        tool_output(&sess, "hello world"),
        "bash output should contain greeting: {:?}",
        sess.messages
            .iter()
            .map(|m| m.content.clone())
            .collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn scenario_bug_fix() {
    let dir = temp_repo("bugfix");
    std::fs::write(dir.join("math.py"), "def add(a, b):\n    return a - b\n").unwrap();
    let rt = runtime(
        &dir,
        PermissionMode::WorkspaceWrite,
        vec![
            ScriptedResponse::tool(ToolCall::new("read_file", json!({"path": "math.py"}))),
            ScriptedResponse::tool(ToolCall::new(
                "edit_file",
                json!({"path": "math.py", "old": "return a - b", "new": "return a + b"}),
            )),
            ScriptedResponse::text("Fixed add() to return a + b."),
        ],
        None,
    );
    let mut sess = Session::new(dir.to_string_lossy(), "mock-1");
    run(&rt, &mut sess, "add() is subtracting, fix it").await;
    let fixed = std::fs::read_to_string(dir.join("math.py")).unwrap();
    assert!(fixed.contains("return a + b"), "fixed content: {fixed}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn scenario_approval_allow_and_deny() {
    // Allow path
    let dir = temp_repo("approve");
    let mgr = Arc::new(ApprovalManager::with_timeout(10));
    let mut cfg = AppConfig::new(dir.clone());
    cfg.permission_mode = PermissionMode::Ask;
    let rt = AgentRuntime::new(
        cfg,
        Arc::new(MockProvider::with_script(vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path": "a.txt", "content": "approved"}),
            )),
            ScriptedResponse::text("done"),
        ])),
        None,
    )
    .with_approver(mgr.clone());
    let mut sess = Session::new(dir.to_string_lossy(), "mock-1");
    let (tx, mut rx) = mpsc::channel::<AgentEvent>(64);
    let mgr2 = mgr.clone();
    let decider = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if let AgentEvent::ApprovalRequested { id, .. } = &ev {
                mgr2.decide(id, ApprovalDecision::AllowOnce);
            }
            if matches!(ev, AgentEvent::Done { .. }) {
                break;
            }
        }
    });
    rt.run_turn(&mut sess, "write a.txt", CancelToken::new(), tx)
        .await
        .unwrap();
    let _ = decider.await;
    assert!(dir.join("a.txt").exists());
    // Deny path
    let dir2 = temp_repo("deny");
    let mgr = Arc::new(ApprovalManager::with_timeout(10));
    let mut cfg = AppConfig::new(dir2.clone());
    cfg.permission_mode = PermissionMode::Ask;
    let rt = AgentRuntime::new(
        cfg,
        Arc::new(MockProvider::with_script(vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path": "b.txt", "content": "nope"}),
            )),
            ScriptedResponse::text("understood, skipping"),
        ])),
        None,
    )
    .with_approver(mgr.clone());
    let mut sess = Session::new(dir2.to_string_lossy(), "mock-1");
    let (tx, mut rx) = mpsc::channel::<AgentEvent>(64);
    let mgr2 = mgr.clone();
    let decider = tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if let AgentEvent::ApprovalRequested { id, .. } = &ev {
                mgr2.decide(id, ApprovalDecision::Deny);
            }
            if matches!(ev, AgentEvent::Done { .. }) {
                break;
            }
        }
    });
    rt.run_turn(&mut sess, "write b.txt", CancelToken::new(), tx)
        .await
        .unwrap();
    let _ = decider.await;
    assert!(!dir2.join("b.txt").exists());
    assert!(tool_output(&sess, "denied"));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[tokio::test]
async fn scenario_git_checkpoint_restore_and_commit() {
    let dir = temp_repo("gitflow");
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "t@example.com"]);
    git(&dir, &["config", "user.name", "Tester"]);
    std::fs::write(dir.join("f.txt"), "v1").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "initial"]);
    let reg = default_registry();
    let mut ctx = ToolContext::new(dir.clone());
    ctx.permission_mode = PermissionMode::WorkspaceWrite;
    std::fs::write(dir.join("f.txt"), "v2").unwrap();
    let cp = reg
        .execute("git", json!({"op": "checkpoint"}), &ctx)
        .await
        .unwrap();
    let refname = cp["ref"].as_str().unwrap().to_string();
    std::fs::write(dir.join("f.txt"), "v3-dirty").unwrap();
    let mut full = ToolContext::new(dir.clone());
    full.permission_mode = PermissionMode::Full;
    reg.execute(
        "git",
        json!({"op": "restore_checkpoint", "ref": refname}),
        &full,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "v2");
    // commit v2 state
    let committed = reg
        .execute(
            "git",
            json!({"op": "commit", "message": "checkpoint v2"}),
            &ctx,
        )
        .await
        .unwrap();
    assert_eq!(committed["exit_code"], 0, "{committed}");
    let log = reg
        .execute("git", json!({"op": "log"}), &ctx)
        .await
        .unwrap();
    assert!(log["stdout"].as_str().unwrap().contains("checkpoint v2"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn scenario_session_recovery_after_restart() {
    let dir = temp_repo("recover");
    let db = dir.join("state.db");
    let store = Store::open(&db).unwrap();
    let rt = runtime(
        &dir,
        PermissionMode::ReadOnly,
        vec![ScriptedResponse::text("first answer")],
        Some(store),
    );
    let mut sess = Session::new(dir.to_string_lossy(), "mock-1");
    run(&rt, &mut sess, "hello recovery").await;
    let sid = sess.id.clone();
    drop(rt);
    // "restart": reopen the same database
    let reopened = Store::open(&db).unwrap();
    let loaded = reopened
        .load_session(&sid)
        .unwrap()
        .expect("session persisted");
    assert!(loaded
        .messages
        .iter()
        .any(|m| m.content.contains("hello recovery")));
    assert!(loaded
        .messages
        .iter()
        .any(|m| m.content.contains("first answer")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn scenario_subagent_delegation() {
    let dir = temp_repo("delegate");
    std::fs::write(dir.join("note.txt"), "subagent-visible").unwrap();
    let rt = runtime(&dir, PermissionMode::ReadOnly, vec![], None);
    let out = rt
        .run_subagent(SubagentRequest {
            prompt: "read note.txt and summarize".into(),
            workspace: Some(dir.to_string_lossy().to_string()),
            model: None,
            allow_write: false,
            worktree: false,
        })
        .await
        .unwrap();
    assert!(!out.summary.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
