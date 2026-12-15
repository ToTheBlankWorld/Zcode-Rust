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
    pub audit_sink: Option<Arc<dyn Fn(serde_json::Value) + Send + Sync>>,
    pub plan_mode: bool,
    pub workspace_instructions: String,
    /// Enabled plugin lifecycle hooks (populated by refresh_extensions).
    pub hooks: Vec<HookSpec>,
    /// Data-URL images for the next user turn only; taken (consumed) when
    /// the first provider request of the turn is built. Mutex because
    /// `run_turn` takes `&self`.
    pub user_images: std::sync::Mutex<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct HookSpec {
    pub plugin: String,
    pub event: String,
    pub command: Vec<String>,
    pub dir: std::path::PathBuf,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct HookResult {
    pub plugin: String,
    pub event: String,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

fn message_chars(m: &Message) -> usize {
    m.content.len()
        + m.tool_calls
            .iter()
            .map(|tc| tc.name.len() + tc.arguments.to_string().len())
            .sum::<usize>()
}

/// Load workspace instruction files: `AGENTS.md` at the root and every
/// `.zcode/rules/*.md` file (sorted). Per-file cap 8 KiB, total 32 KiB.
pub fn load_workspace_instructions(workspace: &str) -> String {
    let root = std::path::Path::new(workspace);
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    let agents = root.join("AGENTS.md");
    if agents.is_file() {
        files.push(("AGENTS.md".to_string(), agents));
    }
    let rules_dir = root.join(".zcode").join("rules");
    if let Ok(rd) = std::fs::read_dir(&rules_dir) {
        let mut rule_files: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().map(|x| x == "md").unwrap_or(false))
            .collect();
        rule_files.sort();
        for f in rule_files {
            let name = f
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            files.push((format!(".zcode/rules/{name}"), f));
        }
    }
    if files.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nWorkspace instructions (follow these):");
    let mut total = 0usize;
    for (label, path) in files {
        if total >= 32_768 {
            out.push_str("\n[further instruction files omitted: size budget reached]");
            break;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let clipped: String = content.chars().take(8192).collect();
        let was_truncated = clipped.len() < content.len();
        total += clipped.len();
        out.push_str(&format!(
            "\n## {label}\n{clipped}{}",
            if was_truncated { "\n[truncated]" } else { "" }
        ));
    }
    out
}

/// Compact an over-budget transcript in place: keep the first two messages
/// and a recent tail (never starting with an orphaned tool result), replace
/// the middle with a compaction note. Returns omitted count (0 = unchanged).
pub fn compact_session(session: &mut Session, budget: usize) -> usize {
    let total: usize = session.messages.iter().map(message_chars).sum();
    if total <= budget || session.messages.len() <= 4 {
        return 0;
    }
    let head_count = 2usize;
    let tail_budget = budget / 2;
    let mut tail_start = session.messages.len();
    let mut acc = 0usize;
    for i in (head_count..session.messages.len()).rev() {
        let c = message_chars(&session.messages[i]);
        if acc + c > tail_budget && tail_start < session.messages.len() {
            break;
        }
        acc += c;
        tail_start = i;
    }
    // never start the tail with a tool result whose call was compacted away
    while tail_start < session.messages.len()
        && session.messages[tail_start].role == zcode_core::Role::Tool
    {
        tail_start += 1;
    }
    if tail_start <= head_count {
        return 0;
    }
    let omitted = tail_start - head_count;
    let mut kept: Vec<Message> = session.messages.drain(..head_count).collect();
    let tail: Vec<Message> = session.messages.drain(tail_start - head_count..).collect();
    kept.push(Message::system(format!(
        "[context compacted: {omitted} earlier messages were omitted to fit the context budget]"
    )));
    kept.extend(tail);
    session.messages = kept;
    omitted
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SubagentRequest {
    pub prompt: String,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// Default false: subagents are read-only unless explicitly allowed.
    #[serde(default)]
    pub allow_write: bool,
    /// Run inside a fresh git worktree (isolated from the main workspace).
    #[serde(default)]
    pub worktree: bool,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct SubagentOutcome {
    pub summary: String,
    pub turns: usize,
    pub workspace: String,
    pub worktree: Option<String>,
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
            audit_sink: None,
            plan_mode: false,
            workspace_instructions: String::new(),
            hooks: Vec::new(),
            user_images: std::sync::Mutex::new(Vec::new()),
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
    /// Attach data-URL images to the next user turn's first provider request.
    pub fn with_user_images(self, images: Vec<String>) -> Self {
        *self.user_images.lock().unwrap_or_else(|e| e.into_inner()) = images;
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
    /// Enter plan mode: read-only tools only, planning-focused prompt.
    /// Mutating tools are removed from the registry entirely (not just
    /// permission-denied), so the model cannot reach them this turn.
    pub fn enable_plan_mode(&mut self) {
        self.plan_mode = true;
        self.config.permission_mode = zcode_core::PermissionMode::ReadOnly;
        let mut filtered = ToolRegistry::new();
        for name in ["read_file", "list_dir", "glob", "grep", "git"] {
            if let Some(tool) = self.tools.get(name) {
                filtered.register(tool);
            }
        }
        self.tools = filtered;
    }
    /// Remove user-disabled tools from the registry (Settings → Behavior and
    /// tools). Applied per-turn by the server from the `disabled_tools`
    /// setting, so the model cannot call them at all.
    pub fn disable_tools(&mut self, names: &std::collections::HashSet<String>) {
        for name in names {
            self.tools.remove(name);
        }
    }
    pub fn system_prompt(&self, workspace: &str) -> String {
        format!("You are Zcode-Rust, a coding agent working in workspace: {workspace}\nUse the available tools to read and modify files, run commands, and inspect git state. Prefer small, verifiable edits. Never invent file contents; read files before editing them. When a tool result is provided, continue from it instead of repeating the call.{}{}{}", self.workspace_instructions_text(), if self.plan_mode { "\nPLAN MODE: You are in plan mode. Investigate the workspace with read-only tools, then present a concise step-by-step plan (files to touch, approach, verification). Do not edit files or run mutating commands in this turn." } else { "" }, self.extension_context)
    }
    /// (Re)discover skills/plugins for a workspace and refresh the prompt context.
    pub fn workspace_instructions_text(&self) -> String {
        self.workspace_instructions.clone()
    }
    pub fn refresh_extensions(
        &mut self,
        workspace: &str,
        user_root: &std::path::Path,
        disabled: &std::collections::HashSet<String>,
    ) {
        let ext = zcode_extensions::discover(std::path::Path::new(workspace), user_root, disabled);
        self.hooks = ext
            .plugins
            .iter()
            .filter(|pl| pl.enabled)
            .flat_map(|pl| {
                let dir = std::path::Path::new(&pl.path)
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_default();
                pl.hooks.iter().map(move |h| HookSpec {
                    plugin: pl.name.clone(),
                    event: h.event.clone(),
                    command: h.command.clone(),
                    dir: dir.clone(),
                })
            })
            .collect();
        self.extension_context = ext.prompt_context();
        self.workspace_instructions = load_workspace_instructions(workspace);
        // Register permissioned plugin subprocess tools (unpermissioned
        // tools were already dropped with a diagnostic by discovery).
        for plugin in ext.plugins.iter().filter(|pl| pl.enabled) {
            let Some(dir) = std::path::Path::new(&plugin.path)
                .parent()
                .map(|p| p.to_path_buf())
            else {
                continue;
            };
            for def in &plugin.tools {
                self.tools
                    .register(std::sync::Arc::new(zcode_tools::PluginTool {
                        plugin: plugin.name.clone(),
                        def: def.clone(),
                        plugin_dir: dir.clone(),
                        timeout_secs: 10,
                        capabilities: plugin.permissions.clone(),
                    }));
            }
        }
    }
    /// Run enabled plugin hooks for an event. Hooks are argv-only subprocesses
    /// (no shell) with a scrubbed environment; the event payload travels in
    /// ZCODE_HOOK_INPUT (JSON). A non-zero exit code is reported per hook —
    /// for `on_tool_call` the caller treats it as a veto.
    pub async fn run_hooks_detailed(&self, event: &str, input: Value) -> Vec<HookResult> {
        let mut out = Vec::new();
        for hook in self.hooks.iter().filter(|h| h.event == event) {
            let Some((argv0, argv)) = hook.command.split_first() else {
                continue;
            };
            let mut cmd = tokio::process::Command::new(argv0);
            cmd.args(argv)
                .current_dir(&hook.dir)
                .env_clear()
                .env("ZCODE_HOOK_EVENT", event)
                .env("ZCODE_HOOK_PLUGIN", &hook.plugin)
                .env("ZCODE_HOOK_INPUT", input.to_string())
                .kill_on_drop(true);
            for key in [
                "PATH",
                "SystemRoot",
                "SYSTEMROOT",
                "TEMP",
                "TMP",
                "USERPROFILE",
                "HOME",
                "ComSpec",
                "PATHEXT",
            ] {
                if let Ok(v) = std::env::var(key) {
                    cmd.env(key, v);
                }
            }
            let res = tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output()).await;
            let (code, stdout, stderr) = match res {
                Ok(Ok(o)) => (
                    o.status.code(),
                    String::from_utf8_lossy(&o.stdout)
                        .chars()
                        .take(2000)
                        .collect::<String>(),
                    String::from_utf8_lossy(&o.stderr)
                        .chars()
                        .take(2000)
                        .collect::<String>(),
                ),
                Ok(Err(e)) => (None, String::new(), e.to_string()),
                Err(_) => (None, String::new(), "hook timed out after 5s".into()),
            };
            if let Some(audit) = &self.audit_sink {
                audit(
                    json!({"kind": "hook", "plugin": hook.plugin, "event": event, "exit_code": code}),
                );
            }
            out.push(HookResult {
                plugin: hook.plugin.clone(),
                event: event.to_string(),
                exit_code: code,
                stdout,
                stderr,
            });
        }
        out
    }

    /// Returns Some(block_reason) if any on_tool_call hook vetoed the call.
    async fn hook_veto(&self, tool: &str, args: &Value) -> Option<String> {
        let results = self
            .run_hooks_detailed("on_tool_call", json!({"tool": tool, "arguments": args}))
            .await;
        for r in results {
            if r.exit_code != Some(0) {
                let detail = if r.stderr.trim().is_empty() {
                    format!("exit code {:?}", r.exit_code)
                } else {
                    r.stderr.trim().to_string()
                };
                return Some(format!(
                    "blocked by {} on_tool_call hook: {}",
                    r.plugin, detail
                ));
            }
        }
        None
    }

    fn tool_context(&self, workspace: &str) -> ToolContext {
        let mut ctx = ToolContext::new(std::path::PathBuf::from(workspace));
        ctx.permission_mode = self.config.permission_mode;
        ctx.timeout_secs = self.config.tool_timeout_secs;
        ctx.approved_tools = self.approved_tools.clone();
        ctx.approver = self.approver.clone();
        ctx.audit = self.audit_sink.clone();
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
        let _ = self
            .run_hooks_detailed(
                "on_turn_start",
                json!({"session_id": session.id, "workspace": session.workspace, "text": user_text}),
            )
            .await;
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
            {
                let model_for_window = if session.model.is_empty() {
                    self.config.model.clone()
                } else {
                    session.model.clone()
                };
                let budget = self
                    .config
                    .context_char_budget
                    .min(self.provider.context_chars_for_model(&model_for_window));
                let omitted = compact_session(session, budget);
                if omitted > 0 {
                    let _ = events.send(AgentEvent::ContextCompacted { omitted }).await;
                }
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
                reasoning_effort: None,
                response_format: None,
                images: std::mem::take(
                    &mut *self.user_images.lock().unwrap_or_else(|e| e.into_inner()),
                ),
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
            // Run the provider stream in a task so cancellation can abort
            // it mid-flight (dropping the future closes the HTTP stream),
            // not just between turns.
            let provider2 = self.provider.clone();
            let mut stream_handle =
                tokio::spawn(async move { provider2.stream(req, chunk_tx).await });
            let resp = loop {
                tokio::select! {
                    joined = &mut stream_handle => {
                        match joined {
                            Ok(Ok(r)) => break r,
                            Ok(Err(e)) => {
                                forwarder.abort();
                                let _ = events.send(AgentEvent::Error { message: e.to_string() }).await;
                                phase = Phase::Failed;
                                if let Some(a) = &self.approver { a.clear_event_sender().await; }
                                return Err(CoreError::Provider(e.to_string()));
                            }
                            Err(e) => {
                                forwarder.abort();
                                if let Some(a) = &self.approver { a.clear_event_sender().await; }
                                return Err(CoreError::Provider(e.to_string()));
                            }
                        }
                    }
                    _ = tokio::time::sleep(std::time::Duration::from_millis(100)) => {
                        if active_cancel.is_cancelled() {
                            stream_handle.abort();
                            forwarder.abort();
                            let _ = events.send(AgentEvent::Error { message: "cancelled".into() }).await;
                            if let Some(a) = &self.approver { a.clear_event_sender().await; }
                            return Err(CoreError::Cancelled);
                        }
                    }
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
                let (output, success) = match self.hook_veto(&tc.name, &args).await {
                    Some(reason) => (format!("Error: {reason}"), false),
                    None => match self.tools.execute(&tc.name, args, &ctx).await {
                        Ok(v) => (
                            serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()),
                            true,
                        ),
                        Err(e) => (format!("Error: {e}"), false),
                    },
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

    /// Run a bounded subagent task with an independent context. Tools are
    /// allow-listed (read-only by default). With `worktree = true` the run
    /// happens in a fresh git worktree that is left in place for review.
    pub async fn run_subagent(
        &self,
        req: SubagentRequest,
    ) -> std::result::Result<SubagentOutcome, CoreError> {
        let base_ws = req
            .workspace
            .clone()
            .unwrap_or_else(|| self.config.workspace.to_string_lossy().to_string());
        let mut worktree_path: Option<String> = None;
        let mut sub_ws = base_ws.clone();
        if req.worktree {
            let base = std::path::Path::new(&base_ws);
            let parent = base.parent().ok_or_else(|| {
                CoreError::InvalidInput("workspace has no parent directory".into())
            })?;
            let name = base
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "ws".into());
            let wt = parent.join(format!("{name}-sub-{}", &zcode_core::new_id()[..8]));
            let out = tokio::process::Command::new("git")
                .args(["worktree", "add", "--detach"])
                .arg(&wt)
                .current_dir(base)
                .output()
                .await
                .map_err(|e| CoreError::Tool(format!("git worktree add failed: {e}")))?;
            if !out.status.success() {
                return Err(CoreError::Tool(format!(
                    "git worktree add failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                )));
            }
            sub_ws = wt.display().to_string();
            worktree_path = Some(sub_ws.clone());
        }
        let mut cfg = self.config.clone();
        cfg.permission_mode = if req.allow_write {
            zcode_core::PermissionMode::WorkspaceWrite
        } else {
            zcode_core::PermissionMode::ReadOnly
        };
        if let Some(m) = &req.model {
            cfg.model = m.clone();
        }
        let mut sub = AgentRuntime::new(cfg, self.provider.clone(), self.store.clone());
        // allow-listed tools only (no MCP, no bash by default)
        let allowlist: &[&str] = if req.allow_write {
            &[
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "git",
                "write_file",
                "edit_file",
            ]
        } else {
            &["read_file", "list_dir", "glob", "grep", "git"]
        };
        sub.tools = ToolRegistry::new();
        for name in allowlist {
            if let Some(tool) = self.tools.get(name) {
                sub.tools.register(tool);
            }
        }
        sub.extension_context = self.extension_context.clone();
        sub.audit_sink = self.audit_sink.clone();
        let mut sess = Session::new(
            sub_ws.clone(),
            req.model
                .clone()
                .unwrap_or_else(|| self.config.model.clone()),
        );
        let (tx, mut rx) = mpsc::channel::<AgentEvent>(1024);
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let result = sub
            .run_turn(&mut sess, &req.prompt, CancelToken::new(), tx)
            .await;
        drain.abort();
        let turns = result?;
        let summary = sess
            .messages
            .iter()
            .rev()
            .find(|m| m.role == zcode_core::Role::Assistant)
            .map(|m| m.content.clone())
            .unwrap_or_default();
        Ok(SubagentOutcome {
            summary,
            turns,
            workspace: sub_ws,
            worktree: worktree_path,
        })
    }

    /// Run many subagent tasks with bounded concurrency. Results preserve
    /// request order; per-task failures are returned as Err strings.
    pub async fn run_subagents(
        &self,
        reqs: Vec<SubagentRequest>,
        concurrency: usize,
    ) -> Vec<std::result::Result<SubagentOutcome, String>> {
        // Bounded concurrency without cloning the runtime: run in chunks of
        // `limit`, executing each chunk's tasks concurrently via JoinSet on
        // owned per-task clones of the (cheap) provider/store handles.
        let mut out: Vec<std::result::Result<SubagentOutcome, String>> = Vec::new();
        for chunk in reqs.chunks(concurrency.clamp(1, 16)) {
            let (tx, mut rx) =
                mpsc::channel::<(usize, std::result::Result<SubagentOutcome, String>)>(1024);
            let mut set = tokio::task::JoinSet::new();
            for (j, req) in chunk.iter().enumerate() {
                let cfg = self.config.clone();
                let provider = self.provider.clone();
                let store = self.store.clone();
                let extension_context = self.extension_context.clone();
                let req = req.clone();
                let txc = tx.clone();
                set.spawn(async move {
                    let mut sub = AgentRuntime::new(cfg, provider, store);
                    sub.extension_context = extension_context;
                    let r = sub.run_subagent(req).await.map_err(|e| e.to_string());
                    let _ = txc.send((j, r)).await;
                });
            }
            drop(tx);
            let mut results: Vec<Option<std::result::Result<SubagentOutcome, String>>> =
                (0..chunk.len()).map(|_| None).collect();
            while let Some((j, r)) = rx.recv().await {
                results[j] = Some(r);
            }
            while let Some(joined) = set.join_next().await {
                if let Err(e) = joined {
                    out.push(Err(e.to_string()));
                }
            }
            out.extend(
                results
                    .into_iter()
                    .map(|o| o.unwrap_or_else(|| Err("missing subagent result".into()))),
            );
        }
        out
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
        if let Some(reason) = self.hook_veto(name, &args).await {
            return Err(reason);
        }
        self.tools
            .execute(name, args, &self.tool_context(workspace))
            .await
    }
}

#[cfg(test)]
mod tests {
    fn uniq_suffix() -> String {
        format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        )
    }

    use super::*;
    use zcode_core::ToolCall;
    use zcode_provider::{MockProvider, ScriptedResponse};
    #[tokio::test]
    async fn tool_loop_writes_file_then_final() {
        let dir = std::env::temp_dir().join(format!("zcode-agent-test-{}", uniq_suffix()));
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
        let dir = std::env::temp_dir().join(format!("zcode-agent-deny-{}", uniq_suffix()));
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
        let dir = std::env::temp_dir().join(format!("zcode-agent-approve-{}", uniq_suffix()));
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

    #[test]
    fn compaction_omits_middle_and_never_starts_with_tool_result() {
        let mut sess = Session::new("ws", "mock-1");
        sess.messages.push(Message::user("start-marker"));
        sess.messages
            .push(Message::new(zcode_core::Role::Assistant, "answer-one"));
        for i in 0..30 {
            sess.messages.push(Message::new(
                zcode_core::Role::Assistant,
                format!("filler-{i}-{}", "x".repeat(50)),
            ));
        }
        sess.messages
            .push(Message::tool_result("t1", "read_file", "tool-output-tail"));
        sess.messages
            .push(Message::new(zcode_core::Role::Assistant, "final-answer"));
        let omitted = compact_session(&mut sess, 400);
        assert!(omitted > 0, "expected compaction");
        assert!(sess
            .messages
            .iter()
            .any(|m| m.content.contains("context compacted")));
        assert!(sess
            .messages
            .iter()
            .any(|m| m.content.contains("start-marker")));
        let note_pos = sess
            .messages
            .iter()
            .position(|m| m.content.contains("context compacted"))
            .unwrap();
        assert_ne!(sess.messages[note_pos + 1].role, zcode_core::Role::Tool);
        let total: usize = sess.messages.iter().map(|m| m.content.len()).sum();
        assert!(total < 30 * 55, "total should shrink, got {total}");
    }
    #[tokio::test]
    async fn subagents_bounded_parallel_echo() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use zcode_provider::{MockProvider, ModelProvider, StreamChunk};
        struct Counting {
            inner: MockProvider,
            active: std::sync::Arc<AtomicUsize>,
            max: std::sync::Arc<AtomicUsize>,
        }
        #[async_trait::async_trait]
        impl ModelProvider for Counting {
            fn name(&self) -> &str {
                "counting"
            }
            async fn stream(
                &self,
                req: ChatRequest,
                tx: mpsc::Sender<StreamChunk>,
            ) -> zcode_provider::Result<zcode_provider::ProviderResponse> {
                let cur = self.active.fetch_add(1, Ordering::SeqCst) + 1;
                self.max.fetch_max(cur, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                let r = self.inner.stream(req, tx).await;
                self.active.fetch_sub(1, Ordering::SeqCst);
                r
            }
        }
        let dir = std::env::temp_dir().join(format!("zcode-subagent-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = AppConfig::new(dir.clone());
        let active = std::sync::Arc::new(AtomicUsize::new(0));
        let max = std::sync::Arc::new(AtomicUsize::new(0));
        let provider = std::sync::Arc::new(Counting {
            inner: MockProvider::new(),
            active: active.clone(),
            max: max.clone(),
        });
        let rt = AgentRuntime::new(cfg, provider, None);
        let reqs: Vec<SubagentRequest> = (0..4)
            .map(|i| SubagentRequest {
                prompt: format!("task-{i}-unique"),
                workspace: Some(dir.to_string_lossy().to_string()),
                model: None,
                allow_write: false,
                worktree: false,
            })
            .collect();
        let results = rt.run_subagents(reqs, 2).await;
        assert_eq!(results.len(), 4);
        for (i, r) in results.iter().enumerate() {
            let r = r
                .as_ref()
                .unwrap_or_else(|e| panic!("subagent {i} failed: {e}"));
            assert!(
                r.summary.contains(&format!("task-{i}-unique")),
                "order/summary mismatch for {i}: {}",
                r.summary
            );
        }
        assert!(
            max.load(Ordering::SeqCst) <= 2,
            "concurrency exceeded: {}",
            max.load(Ordering::SeqCst)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn subagent_read_only_denies_writes() {
        use zcode_provider::{MockProvider, ScriptedResponse};
        let dir = std::env::temp_dir().join(format!("zcode-subagent-ro-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = AppConfig::new(dir.clone());
        let provider = std::sync::Arc::new(MockProvider::with_script(vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path": "nope.txt", "content": "x"}),
            )),
            ScriptedResponse::text("write unavailable"),
        ]));
        let rt = AgentRuntime::new(cfg, provider, None);
        let out = rt
            .run_subagent(SubagentRequest {
                prompt: "try to write".into(),
                workspace: Some(dir.to_string_lossy().to_string()),
                model: None,
                allow_write: false,
                worktree: false,
            })
            .await
            .unwrap();
        assert!(!dir.join("nope.txt").exists());
        assert!(out.summary.contains("write unavailable"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cancellation_aborts_inflight_stream() {
        use zcode_provider::{ModelProvider, StreamChunk};
        struct SlowProvider;
        #[async_trait::async_trait]
        impl ModelProvider for SlowProvider {
            fn name(&self) -> &str {
                "slow"
            }
            async fn stream(
                &self,
                _req: ChatRequest,
                tx: mpsc::Sender<StreamChunk>,
            ) -> zcode_provider::Result<zcode_provider::ProviderResponse> {
                let _ = tx.send(StreamChunk::TextDelta("partial".into())).await;
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                Ok(zcode_provider::ProviderResponse {
                    message: Message::new(zcode_core::Role::Assistant, "late"),
                    usage: Default::default(),
                    finish_reason: "stop".into(),
                })
            }
        }
        let dir = std::env::temp_dir().join(format!("zcode-cancel-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = AppConfig::new(dir.clone());
        let rt = Arc::new(AgentRuntime::new(cfg, Arc::new(SlowProvider), None));
        let cancel = CancelToken::new();
        let cancel2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            cancel2.cancel();
        });
        let mut sess = Session::new(dir.to_string_lossy().to_string(), "slow-1");
        let (tx, _rx) = mpsc::channel::<AgentEvent>(64);
        let started = std::time::Instant::now();
        let result = rt
            .run_turn(&mut sess, "long essay please", cancel, tx)
            .await;
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "cancel must abort promptly, took {:?}",
            started.elapsed()
        );
        assert!(
            matches!(result, Err(CoreError::Cancelled)),
            "got: {result:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn plan_mode_blocks_mutations_and_prompts_plan() {
        use zcode_provider::{MockProvider, ScriptedResponse};
        let dir = std::env::temp_dir().join(format!("zcode-plan-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = AppConfig::new(dir.clone());
        let provider = std::sync::Arc::new(MockProvider::with_script(vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path": "nope.txt", "content": "x"}),
            )),
            ScriptedResponse::text("Plan: first inspect, then edit."),
        ]));
        let mut rt = AgentRuntime::new(cfg, provider, None);
        rt.enable_plan_mode();
        assert!(rt
            .system_prompt(&dir.to_string_lossy())
            .contains("PLAN MODE"));
        assert!(
            rt.tools.get("write_file").is_none(),
            "mutating tools removed in plan mode"
        );
        assert!(rt.tools.get("read_file").is_some(), "read tools remain");
        let mut sess = Session::new(dir.to_string_lossy().to_string(), "mock-1");
        let (tx, _rx) = mpsc::channel::<AgentEvent>(64);
        rt.run_turn(&mut sess, "fix the bug", CancelToken::new(), tx)
            .await
            .unwrap();
        assert!(!dir.join("nope.txt").exists());
        assert!(sess
            .messages
            .iter()
            .any(|m| m.role == zcode_core::Role::Tool && m.content.contains("unknown tool")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_md_and_rules_loaded_into_prompt() {
        let dir = std::env::temp_dir().join(format!("zcode-agentsmd-test-{}", uniq_suffix()));
        let ws = dir.join("ws");
        let rules = ws.join(".zcode").join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            ws.join("AGENTS.md"),
            "Always run cargo test before committing.",
        )
        .unwrap();
        std::fs::write(
            rules.join("style.md"),
            "Use rustfmt; no unwrap in library code.",
        )
        .unwrap();
        let cfg = AppConfig::new(ws.clone());
        let mut rt = AgentRuntime::new(cfg, std::sync::Arc::new(MockProvider::new()), None);
        rt.refresh_extensions(
            &ws.to_string_lossy(),
            &dir.join("user"),
            &std::collections::HashSet::new(),
        );
        let prompt = rt.system_prompt(&ws.to_string_lossy());
        assert!(
            prompt.contains("Always run cargo test"),
            "AGENTS.md missing from prompt"
        );
        assert!(
            prompt.contains("Use rustfmt"),
            ".zcode/rules missing from prompt"
        );
        assert!(prompt.contains("AGENTS.md") && prompt.contains(".zcode/rules/style.md"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn plugin_hook_vetoes_tool_call() {
        let dir = std::env::temp_dir().join(format!("zcode-agent-hooks-{}", uniq_suffix()));
        let pdir = dir.join(".zcode").join("plugins").join("guard");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(
            pdir.join("plugin.json"),
            r#"{"name":"guard","permissions":["exec"],"hooks":[{"event":"on_tool_call","command":["python","-c","import sys; sys.stderr.write('no writes allowed'); sys.exit(2)"]}]}"#,
        )
        .unwrap();
        let mut cfg = AppConfig::new(dir.clone());
        cfg.permission_mode = zcode_core::PermissionMode::WorkspaceWrite;
        let provider = std::sync::Arc::new(MockProvider::with_script(vec![
            ScriptedResponse::tool(ToolCall::new(
                "write_file",
                json!({"path":"notes.txt","content":"x"}),
            )),
            ScriptedResponse::text("done either way"),
        ]));
        let mut rt = AgentRuntime::new(cfg, provider, None);
        rt.refresh_extensions(
            &dir.to_string_lossy(),
            &dir.join("user"),
            &Default::default(),
        );
        assert_eq!(rt.hooks.len(), 1);
        let mut sess = Session::new(dir.to_string_lossy().to_string(), "mock-1");
        let (tx, mut rx) = mpsc::channel::<AgentEvent>(64);
        let turn_fut = rt.run_turn(&mut sess, "write notes.txt", CancelToken::new(), tx);
        let drain = async { while rx.recv().await.is_some() {} };
        let _ = tokio::join!(turn_fut, drain);
        // vetoed: file must NOT exist, and a tool message records the block
        assert!(!dir.join("notes.txt").exists());
        assert!(sess
            .messages
            .iter()
            .any(|m| m.content.contains("blocked by guard on_tool_call hook")));
        // detailed runner reports the hook result for the settings page
        let results = rt
            .run_hooks_detailed(
                "on_tool_call",
                json!({"tool": "read_file", "arguments": {}}),
            )
            .await;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].exit_code, Some(2));
        assert!(results[0].stderr.contains("no writes allowed"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
