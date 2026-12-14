use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::info;
use zcode_core::{AgentEvent, AppConfig, CoreError, Message, Session, Usage};
use zcode_persistence::Store;
use zcode_provider::{ChatRequest, ModelProvider, StreamChunk};
use zcode_tools::{default_registry, Approver, CancelToken, ToolContext, ToolRegistry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    BuildingContext,
    AwaitingModel,
    ExecutingTools,
    Persisting,
    Done,
    Failed,
    Cancelled,
}

pub struct AgentRuntime {
    pub config: AppConfig,
    pub provider: Arc<dyn ModelProvider>,
    pub tools: ToolRegistry,
    pub store: Option<Store>,
    pub approved_tools: std::collections::HashSet<String>,
    pub approver: Option<Arc<dyn Approver>>,
    pub mcp: Option<Arc<zcode_mcp::McpManager>>,
    pub extension_context: String,
}
impl AgentRuntime {
    pub fn new(config: AppConfig, provider: Arc<dyn ModelProvider>, store: Option<Store>) -> Self {
        Self {
            config,
            provider,
            tools: default_registry(),
            store,
            approved_tools: Default::default(),
            approver: None,
            mcp: None,
            extension_context: String::new(),
        }
    }
    pub fn with_approver(mut self, approver: Arc<dyn Approver>) -> Self {
        self.approver = Some(approver);
        self
    }
    pub fn with_mcp(mut self, mcp: Arc<zcode_mcp::McpManager>) -> Self {
        self.mcp = Some(mcp);
        self
    }
    /// Discover tools from all enabled MCP servers and register them.
    /// Returns (registered_count, diagnostics).
    pub async fn refresh_mcp_tools(&mut self) -> (usize, Vec<String>) {
        let Some(mgr) = self.mcp.clone() else {
            return (0, vec![]);
        };
        let (defs, errors) = mgr.discover_all().await;
        let mut count = 0;
        for def in defs {
            let Ok(client) = mgr.client(&def.server).await else {
                continue;
            };
            self.tools
                .register(std::sync::Arc::new(zcode_tools::McpBridgeTool {
                    server: def.server.clone(),
                    tool_name: def.name.clone(),
                    description: def.description.clone(),
                    input_schema: def.input_schema.clone(),
                    client,
                }));
            count += 1;
        }
        (count, errors)
    }
    pub fn system_prompt(&self, workspace: &str) -> String {
        format!("You are Zcode-Rust, a coding agent working in workspace: {workspace}\nUse the available tools to read and modify files, run commands, and inspect git state. Prefer small, verifiable edits. Never invent file contents; read files before editing them. When a tool result is provided, continue from it instead of repeating the call.{}", self.extension_context)
    }
    /// (Re)discover skills/plugins for a workspace and refresh the prompt context.
    pub fn refresh_extensions(
        &mut self,
        workspace: &str,
        user_root: &std::path::Path,
        disabled: &std::collections::HashSet<String>,
    ) {
        let ext = zcode_extensions::discover(std::path::Path::new(workspace), user_root, disabled);
        self.extension_context = ext.prompt_context();
    }
    fn tool_context(&self, workspace: &str) -> ToolContext {
        let mut ctx = ToolContext::new(std::path::PathBuf::from(workspace));
        ctx.permission_mode = self.config.permission_mode;
        ctx.timeout_secs = self.config.tool_timeout_secs;
        ctx.approved_tools = self.approved_tools.clone();
        ctx.approver = self.approver.clone();
        ctx
    }
    #[allow(unused_assignments)]
    pub async fn run_turn(
        &self,
        session: &mut Session,
        user_text: &str,
        cancel: CancelToken,
        events: mpsc::Sender<AgentEvent>,
    ) -> Result<usize, CoreError> {
        if let Some(a) = &self.approver {
            a.set_event_sender(events.clone()).await;
        }
        let _ = events.try_send(AgentEvent::TextDelta {
            text: String::new(),
        }); // keep channel established semantics simple (no-op filtered by UIs)
        let mut phase = Phase::BuildingContext;
        session.messages.push(Message::user(user_text));
        if session.title == "New session" {
            session.title = user_text.chars().take(48).collect();
        }
        let active_cancel = cancel.clone();
        // per-run cancel token shared with tool ctx (replace via approved wrapper below)
        let mut turns = 0usize;
        loop {
            if active_cancel.is_cancelled() {
                phase = Phase::Cancelled;
                break;
            }
            if turns >= self.config.max_turns {
                let _ = events
                    .send(AgentEvent::Error {
                        message: format!("max turns ({}) reached", self.config.max_turns),
                    })
                    .await;
                phase = Phase::Failed;
                break;
            }
            phase = Phase::AwaitingModel;
            let mut messages = vec![Message::system(self.system_prompt(&session.workspace))];
            messages.extend(session.messages.clone());
            let req = ChatRequest {
                model: if session.model.is_empty() {
                    self.config.model.clone()
                } else {
                    session.model.clone()
                },
                messages,
                tools: if self.provider.supports_tools() {
                    self.tools.specs()
                } else {
                    vec![]
                },
                temperature: self.config.temperature,
                max_tokens: self.config.max_tokens,
            };
            let (chunk_tx, mut chunk_rx) = mpsc::channel::<StreamChunk>(64);
            // forward chunks concurrently while streaming
            let ev = events.clone();
            let forwarder = tokio::spawn(async move {
                while let Some(c) = chunk_rx.recv().await {
                    match c {
                        StreamChunk::TextDelta(t) => {
                            let _ = ev.send(AgentEvent::TextDelta { text: t }).await;
                        }
                        StreamChunk::ToolCallDelta { .. } => {}
                    }
                }
            });
            let resp = match self.provider.stream(req, chunk_tx).await {
                Ok(r) => r,
                Err(e) => {
                    forwarder.abort();
                    let _ = events
                        .send(AgentEvent::Error {
                            message: e.to_string(),
                        })
                        .await;
                    phase = Phase::Failed;
                    if let Some(a) = &self.approver {
                        a.clear_event_sender().await;
                    }
                    return Err(CoreError::Provider(e.to_string()));
                }
            };
            let _ = forwarder.await;
            let usage: Usage = resp.usage.clone();
            session.total_usage.prompt_tokens += usage.prompt_tokens;
            session.total_usage.completion_tokens += usage.completion_tokens;
            session.total_usage.total_tokens += usage.total_tokens;
            let _ = events.send(AgentEvent::Usage { usage }).await;
            turns += 1;
            let assistant_msg = resp.message.clone();
            let tool_calls = assistant_msg.tool_calls.clone();
            session.messages.push(assistant_msg);
            if tool_calls.is_empty() {
                phase = Phase::Persisting;
                session.touch();
                if let Some(s) = &self.store {
                    let _ = s.save_session(session);
                }
                phase = Phase::Done;
                let _ = events.send(AgentEvent::Done { turns }).await;
                break;
            }
            // validate + execute tools
            phase = Phase::ExecutingTools;
            for tc in &tool_calls {
                if active_cancel.is_cancelled() {
                    phase = Phase::Cancelled;
                    break;
                }
                let _ = events
                    .send(AgentEvent::ToolCallStart {
                        id: tc.id.clone(),
                        name: tc.name.clone(),
                        arguments: tc.arguments.clone(),
                    })
                    .await;
                let mut ctx = self.tool_context(&session.workspace);
                ctx.cancel = active_cancel.clone();
                let args: Value = tc.arguments.clone();
                let (output, success) = match self.tools.execute(&tc.name, args, &ctx).await {
                    Ok(v) => (
                        serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()),
                        true,
                    ),
                    Err(e) => (format!("Error: {e}"), false),
                };
                let _ = events
                    .send(AgentEvent::ToolResult {
                        id: tc.id.clone(),
                        name: tc.name.clone(),
                        output: output.clone(),
                        success,
                    })
                    .await;
                session
                    .messages
                    .push(Message::tool_result(tc.id.clone(), tc.name.clone(), output));
            }
            session.touch();
            if let Some(s) = &self.store {
                let _ = s.save_session(session);
            }
            if phase == Phase::Cancelled {
                break;
            }
            info!(turns, "agent loop continuing after tool results");
        }
        if let Some(a) = &self.approver {
            a.clear_event_sender().await;
        }
        if phase == Phase::Cancelled {
            let _ = events
                .send(AgentEvent::Error {
                    message: "cancelled".into(),
                })
                .await;
            return Err(CoreError::Cancelled);
        }
        if phase == Phase::Failed {
            return Err(CoreError::Other("agent run failed".into()));
        }
        Ok(turns)
    }
    pub fn tool_list_json(&self) -> Value {
        json!(self.tools.specs())
    }
    pub async fn execute_tool(
        &self,
        name: &str,
        args: Value,
        workspace: &str,
    ) -> std::result::Result<Value, String> {
        self.tools
            .execute(name, args, &self.tool_context(workspace))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zcode_core::ToolCall;
    use zcode_provider::{MockProvider, ScriptedResponse};
    #[tokio::test]
    async fn tool_loop_writes_file_then_final() {
        let dir = std::env::temp_dir().join(format!("zcode-agent-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = AppConfig::new(dir.clone());
        cfg.permission_mode = zcode_core::PermissionMode::WorkspaceWrite;
        let provider = std::sync::Arc::new(MockProvider::with_script(vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path":"notes.txt","content":"remembered"}),
            )),
            ScriptedResponse::text("All done."),
        ]));
        let rt = AgentRuntime::new(cfg, provider, None);
        let mut sess = Session::new(dir.to_string_lossy().to_string(), "mock-1");
        let (tx, mut rx) = mpsc::channel::<AgentEvent>(64);
        let turns = rt
            .run_turn(
                &mut sess,
                "write notes.txt saying remembered",
                CancelToken::new(),
                tx,
            )
            .await
            .unwrap();
        assert_eq!(turns, 2);
        let content = std::fs::read_to_string(dir.join("notes.txt")).unwrap();
        assert_eq!(content, "remembered");
        let mut got_done = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, AgentEvent::Done { .. }) {
                got_done = true;
            }
        }
        assert!(got_done);
        assert!(sess
            .messages
            .iter()
            .any(|m| m.role == zcode_core::Role::Tool));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn denied_tool_becomes_tool_result_not_crash() {
        let dir = std::env::temp_dir().join(format!("zcode-agent-deny-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = AppConfig::new(dir.clone()); // Ask mode
        let provider = std::sync::Arc::new(MockProvider::with_script(vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path":"x.txt","content":"y"}),
            )),
            ScriptedResponse::text("I could not write."),
        ]));
        let rt = AgentRuntime::new(cfg.clone(), provider, None);
        cfg.permission_mode = zcode_core::PermissionMode::Ask;
        let _ = cfg;
        let mut sess = Session::new(dir.to_string_lossy().to_string(), "mock-1");
        let (tx, _rx) = mpsc::channel::<AgentEvent>(64);
        rt.run_turn(&mut sess, "write x", CancelToken::new(), tx)
            .await
            .unwrap();
        assert!(!dir.join("x.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn approval_event_allows_write_in_ask_mode() {
        use zcode_tools::{ApprovalDecision, ApprovalManager};
        let dir = std::env::temp_dir().join(format!("zcode-agent-approve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = AppConfig::new(dir.clone()); // Ask mode
        let provider = std::sync::Arc::new(MockProvider::with_script(vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path":"approved.txt","content":"via approval"}),
            )),
            ScriptedResponse::text("Done after approval."),
        ]));
        let mgr = std::sync::Arc::new(ApprovalManager::with_timeout(10));
        let rt = AgentRuntime::new(cfg, provider, None).with_approver(mgr.clone());
        let mut sess = Session::new(dir.to_string_lossy().to_string(), "mock-1");
        let (tx, mut rx) = mpsc::channel::<AgentEvent>(64);
        let mgr2 = mgr.clone();
        let decider = tokio::spawn(async move {
            let mut saw_approval = false;
            while let Some(ev) = rx.recv().await {
                if let AgentEvent::ApprovalRequested { id, tool, .. } = &ev {
                    assert_eq!(tool, "write_file");
                    saw_approval = true;
                    assert!(mgr2.decide(id, ApprovalDecision::AllowOnce));
                }
                if matches!(ev, AgentEvent::Done { .. }) {
                    break;
                }
            }
            saw_approval
        });
        rt.run_turn(&mut sess, "write approved.txt", CancelToken::new(), tx)
            .await
            .unwrap();
        assert!(
            decider.await.unwrap(),
            "approval event should have been emitted"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("approved.txt")).unwrap(),
            "via approval"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
