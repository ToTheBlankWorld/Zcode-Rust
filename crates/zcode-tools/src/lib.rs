use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zcode_core::{now_ms, AgentEvent, CoreError, PermissionMode, Result, ToolSpec};

#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);
impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(CoreError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}
impl RiskLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

/// Classify a tool call's risk. The trusted application layer owns this —
/// model output never influences the classification except through the
/// (inspectable) arguments themselves.
pub fn classify_risk(tool: &str, args: &Value) -> (RiskLevel, String) {
    if tool == "bash" {
        let cmd = args
            .get("command")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        const CRITICAL: &[&str] = &[
            "rm -rf",
            "rmdir /s",
            "del /",
            "format ",
            "mkfs",
            "drop table",
            "truncate table",
            "dd if=",
            "> /dev/",
            "cipher /w",
        ];
        for pat in CRITICAL {
            if cmd.contains(pat) {
                return (
                    RiskLevel::Critical,
                    format!("potentially destructive command pattern '{pat}'"),
                );
            }
        }
        const HIGH: &[&str] = &[
            "git push",
            "npm publish",
            "cargo publish",
            "curl ",
            "wget ",
            "invoke-expression",
            "iex ",
            "| sh",
            "|sh",
            "sudo ",
            "runas ",
        ];
        for pat in HIGH {
            if cmd.contains(pat) {
                return (
                    RiskLevel::High,
                    format!("high-impact command pattern '{pat}'"),
                );
            }
        }
        return (RiskLevel::High, "shell command execution".into());
    }
    if tool.starts_with("mcp__") {
        return (RiskLevel::High, "external MCP tool execution".into());
    }
    if tool.starts_with("plugin__") {
        return (RiskLevel::High, "plugin subprocess execution".into());
    }
    if tool == "browser_fetch" {
        return (RiskLevel::High, "network fetch (SSRF-guarded)".into());
    }
    if tool == "computer_use" {
        return (
            RiskLevel::High,
            "desktop input injection (moves the real pointer / types into the focused window)"
                .into(),
        );
    }
    match tool {
        "write_file" | "edit_file" => (RiskLevel::Medium, "modifies workspace files".into()),
        "git" => match args.get("op").and_then(|v| v.as_str()).unwrap_or("") {
            "restore_checkpoint" | "checkout" => (
                RiskLevel::High,
                "destructive git operation (overwrites worktree files)".into(),
            ),
            "checkpoint" | "commit" | "worktree_create" => {
                (RiskLevel::Medium, "modifies repository state".into())
            }
            _ => (RiskLevel::Low, "read-only git inspection".into()),
        },
        _ => (RiskLevel::Low, "read-only workspace operation".into()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalDecision {
    AllowOnce,
    AllowSession,
    Deny,
}
impl ApprovalDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AllowOnce => "allow_once",
            Self::AllowSession => "allow_session",
            Self::Deny => "deny",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "allow_once" => Some(Self::AllowOnce),
            "allow_session" => Some(Self::AllowSession),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    pub id: String,
    pub tool: String,
    pub arguments: Value,
    pub risk: RiskLevel,
    pub reason: String,
    pub workspace: String,
    pub expires_at: i64,
}
#[derive(Debug, Clone)]
pub struct ApprovalRecord {
    pub id: String,
    pub tool: String,
    pub risk: String,
    pub decision: String,
    pub created_at: i64,
}

#[async_trait::async_trait]
pub trait Approver: Send + Sync {
    async fn request(&self, req: ApprovalRequest) -> ApprovalDecision;
    async fn set_event_sender(&self, _tx: tokio::sync::mpsc::Sender<AgentEvent>) {}
    async fn clear_event_sender(&self) {}
}

/// Expire-aware approval broker. Pending requests block the agent loop until
/// a trusted UI/API decides or the timeout elapses (fail-closed: timeout =
/// deny). "Allow session" remembers the tool name for this process only.
#[derive(Clone)]
pub struct ApprovalManager {
    pending: Arc<std::sync::Mutex<HashMap<String, tokio::sync::oneshot::Sender<ApprovalDecision>>>>,
    pending_info: Arc<std::sync::Mutex<HashMap<String, ApprovalRequest>>>,
    session_allowed: Arc<std::sync::Mutex<HashSet<String>>>,
    history: Arc<std::sync::Mutex<Vec<ApprovalRecord>>>,
    event_tx: Arc<std::sync::Mutex<Option<tokio::sync::mpsc::Sender<AgentEvent>>>>,
    timeout_secs: u64,
}
impl Default for ApprovalManager {
    fn default() -> Self {
        Self::with_timeout(120)
    }
}
impl ApprovalManager {
    pub fn with_timeout(timeout_secs: u64) -> Self {
        Self {
            pending: Default::default(),
            pending_info: Default::default(),
            session_allowed: Default::default(),
            history: Default::default(),
            event_tx: Default::default(),
            timeout_secs,
        }
    }
    pub fn timeout_secs(&self) -> u64 {
        self.timeout_secs
    }
    pub fn pending_list(&self) -> Vec<ApprovalRequest> {
        let mut v: Vec<ApprovalRequest> = self
            .pending_info
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect();
        v.sort_by_key(|a| a.expires_at);
        v
    }
    pub fn history(&self) -> Vec<ApprovalRecord> {
        self.history.lock().unwrap().clone()
    }
    pub fn is_session_allowed(&self, tool: &str) -> bool {
        self.session_allowed.lock().unwrap().contains(tool)
    }
    /// Resolve a pending request. Returns false if unknown/expired (stale
    /// approvals can never execute later state changes).
    pub fn decide(&self, id: &str, decision: ApprovalDecision) -> bool {
        let sender = { self.pending.lock().unwrap().remove(id) };
        let info = { self.pending_info.lock().unwrap().remove(id) };
        match (sender, info) {
            (Some(tx), Some(info)) => {
                if matches!(decision, ApprovalDecision::AllowSession) {
                    self.session_allowed
                        .lock()
                        .unwrap()
                        .insert(info.tool.clone());
                }
                self.history.lock().unwrap().push(ApprovalRecord {
                    id: info.id.clone(),
                    tool: info.tool.clone(),
                    risk: info.risk.as_str().into(),
                    decision: decision.as_str().into(),
                    created_at: now_ms(),
                });
                tx.send(decision).is_ok()
            }
            _ => false,
        }
    }
    fn record(&self, req: &ApprovalRequest, decision: ApprovalDecision) {
        self.history.lock().unwrap().push(ApprovalRecord {
            id: req.id.clone(),
            tool: req.tool.clone(),
            risk: req.risk.as_str().into(),
            decision: decision.as_str().into(),
            created_at: now_ms(),
        });
    }
}
#[async_trait::async_trait]
impl Approver for ApprovalManager {
    async fn set_event_sender(&self, tx: tokio::sync::mpsc::Sender<AgentEvent>) {
        *self.event_tx.lock().unwrap() = Some(tx);
    }
    async fn clear_event_sender(&self) {
        // Release the run's event sender so SSE/WS channels can close when
        // the run ends; holding it would hang streaming responses forever.
        *self.event_tx.lock().unwrap() = None;
    }
    async fn request(&self, req: ApprovalRequest) -> ApprovalDecision {
        if self.is_session_allowed(&req.tool) {
            self.record(&req, ApprovalDecision::AllowOnce);
            return ApprovalDecision::AllowOnce;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.pending.lock().unwrap().insert(req.id.clone(), tx);
        self.pending_info
            .lock()
            .unwrap()
            .insert(req.id.clone(), req.clone());
        let ev = AgentEvent::ApprovalRequested {
            id: req.id.clone(),
            tool: req.tool.clone(),
            arguments: req.arguments.clone(),
            risk: req.risk.as_str().into(),
            reason: req.reason.clone(),
            expires_at: req.expires_at,
        };
        let sender = { self.event_tx.lock().unwrap().clone() };
        if let Some(sender) = sender {
            let _ = sender.send(ev).await;
        }
        let decision =
            match tokio::time::timeout(std::time::Duration::from_secs(self.timeout_secs), rx).await
            {
                Ok(Ok(d)) => d,
                _ => {
                    // timeout or dropped sender: purge + fail closed
                    self.pending.lock().unwrap().remove(&req.id);
                    self.pending_info.lock().unwrap().remove(&req.id);
                    self.record(&req, ApprovalDecision::Deny);
                    return ApprovalDecision::Deny;
                }
            };
        decision
    }
}

#[derive(Clone)]
pub struct ToolContext {
    pub workspace: PathBuf,
    pub permission_mode: PermissionMode,
    pub approved_tools: HashSet<String>,
    pub timeout_secs: u64,
    pub cancel: CancelToken,
    pub approver: Option<Arc<dyn Approver>>,
    /// Optional audit sink receiving structured JSON events (plugin/browser).
    pub audit: Option<Arc<dyn Fn(Value) + Send + Sync>>,
    /// Allow browser_fetch / network tools to reach private addresses
    /// (default false; SSRF guard blocks private/loopback/link-local).
    pub allow_private_network: bool,
}
impl ToolContext {
    pub fn new(workspace: PathBuf) -> Self {
        Self {
            workspace,
            permission_mode: PermissionMode::Ask,
            approved_tools: HashSet::new(),
            timeout_secs: 120,
            cancel: CancelToken::new(),
            approver: None,
            audit: None,
            allow_private_network: std::env::var("ZCODE_BROWSER_ALLOW_PRIVATE")
                .map(|v| v == "1")
                .unwrap_or(false),
        }
    }
    async fn gate(
        &self,
        tool: &str,
        risk: RiskLevel,
        reason: String,
        args_preview: Value,
    ) -> Result<()> {
        if self.approved_tools.contains(tool) {
            return Ok(());
        }
        let approver = match &self.approver {
            Some(a) => a.clone(),
            None => return Err(CoreError::PermissionDenied(format!("tool '{tool}' requires approval (mode={:?}); approve it in the UI or set workspace_write", self.permission_mode))),
        };
        let req = ApprovalRequest {
            id: zcode_core::new_id(),
            tool: tool.to_string(),
            arguments: args_preview,
            risk,
            reason,
            workspace: self.workspace.display().to_string(),
            expires_at: now_ms() + 120_000,
        };
        match approver.request(req).await {
            ApprovalDecision::AllowOnce | ApprovalDecision::AllowSession => Ok(()),
            ApprovalDecision::Deny => Err(CoreError::PermissionDenied(format!(
                "tool '{tool}' was denied by the user"
            ))),
        }
    }
    pub async fn require_write(&self, tool: &str) -> Result<()> {
        self.require_write_args(tool, &json!({})).await
    }
    pub async fn require_write_args(&self, tool: &str, args: &Value) -> Result<()> {
        if self.approved_tools.contains(tool) {
            return Ok(());
        }
        if self.permission_mode.allows_write() {
            return Ok(());
        }
        if self.permission_mode == PermissionMode::ReadOnly {
            return Err(CoreError::PermissionDenied(format!(
                "tool '{tool}' denied by read_only permission mode"
            )));
        }
        let (risk, reason) = classify_risk(tool, args);
        self.gate(tool, risk, reason, args.clone()).await
    }
    pub async fn require_bash(&self, tool: &str) -> Result<()> {
        self.require_bash_args(tool, &json!({})).await
    }
    pub async fn require_bash_args(&self, tool: &str, args: &Value) -> Result<()> {
        if self.approved_tools.contains(tool) {
            return Ok(());
        }
        if self.permission_mode == PermissionMode::Full {
            return Ok(());
        }
        if self.permission_mode == PermissionMode::WorkspaceWrite {
            return Ok(());
        }
        if self.permission_mode == PermissionMode::ReadOnly {
            return Err(CoreError::PermissionDenied(
                "bash denied by read_only permission mode".into(),
            ));
        }
        let (risk, reason) = classify_risk(tool, args);
        self.gate(tool, risk, reason, args.clone()).await
    }
    /// Destructive operations (checkpoint restore, branch checkout) require
    /// Full mode or an explicit approval — even in workspace_write mode.
    pub async fn require_full_or_approval(&self, tool: &str, args: &Value) -> Result<()> {
        if self.approved_tools.contains(tool) || self.permission_mode == PermissionMode::Full {
            return Ok(());
        }
        if self.permission_mode == PermissionMode::ReadOnly {
            return Err(CoreError::PermissionDenied(format!(
                "tool '{tool}' denied by read_only permission mode"
            )));
        }
        let (risk, reason) = classify_risk(tool, args);
        let risk = if risk == RiskLevel::Low {
            RiskLevel::High
        } else {
            risk
        };
        self.gate(tool, risk, reason, args.clone()).await
    }
    pub fn require_read(&self) -> Result<()> {
        Ok(())
    }
}

pub fn confine_path(workspace: &Path, rel: &str) -> Result<PathBuf> {
    let ws = std::fs::canonicalize(workspace).map_err(CoreError::Io)?;
    let candidate = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        ws.join(rel)
    };
    // canonicalize longest existing prefix to resolve symlinks / ..
    let mut existing = candidate.clone();
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(c) = std::fs::canonicalize(&existing) {
            let mut resolved = c;
            for part in suffix.iter().rev() {
                resolved.push(part);
            }
            if resolved.starts_with(&ws) {
                return Ok(resolved);
            }
            return Err(CoreError::PathEscape(format!(
                "{rel} resolves outside workspace"
            )));
        }
        match existing.parent() {
            Some(p) => {
                suffix.push(existing.file_name().unwrap_or_default().to_os_string());
                existing = p.to_path_buf();
            }
            None => return Err(CoreError::PathEscape(format!("{rel} escapes workspace"))),
        }
    }
}
pub fn confine_existing(workspace: &Path, rel: &str) -> Result<PathBuf> {
    let ws = std::fs::canonicalize(workspace)?;
    let candidate = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        ws.join(rel)
    };
    let c = std::fs::canonicalize(&candidate).map_err(|_| CoreError::NotFound(rel.to_string()))?;
    if !c.starts_with(&ws) {
        return Err(CoreError::PathEscape(rel.to_string()));
    }
    Ok(c)
}
fn arg_str(args: &Value, key: &str) -> Result<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| CoreError::InvalidInput(format!("missing string argument '{key}'")))
}
fn arg_opt(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

fn obj_schema(props: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":props,"required":required,"additionalProperties":false})
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn schema(&self) -> Value;
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().into(),
            description: self.description().into(),
            parameters: self.schema(),
        }
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value>;
}
macro_rules! simple_tool { ($struct_name:ident, $name:expr, $desc:expr, $schema:expr, $a:ident, $c:ident, $body:block) => {
    struct $struct_name;
    #[async_trait::async_trait]
    impl Tool for $struct_name {
        fn name(&self)->&str{$name} fn description(&self)->&str{$desc} fn schema(&self)->Value{$schema}
        async fn execute(&self, $a: Value, $c: &ToolContext) -> Result<Value> $body
    }
};}

simple_tool!(
    ReadFileTool,
    "read_file",
    "Read a UTF-8 text file inside the workspace (max 512 KiB).",
    obj_schema(json!({"path":{"type":"string"}}), &["path"]),
    args,
    ctx,
    {
        ctx.cancel.check()?;
        ctx.require_read()?;
        let path = confine_existing(&ctx.workspace, &arg_str(&args, "path")?)?;
        let meta = tokio::fs::metadata(&path).await?;
        if meta.len() > 512 * 1024 {
            return Err(CoreError::InvalidInput(format!(
                "file too large: {} bytes (limit 512KiB)",
                meta.len()
            )));
        }
        let content = tokio::fs::read_to_string(&path)
            .await
            .map_err(|e| CoreError::Tool(e.to_string()))?;
        // line numbers help models cite locations
        let numbered: Vec<String> = content
            .lines()
            .enumerate()
            .map(|(i, l)| format!("{:>6} | {}", i + 1, l))
            .collect();
        Ok(
            json!({"path": path.display().to_string(), "content": numbered.join("\n"), "bytes": meta.len()}),
        )
    }
);

simple_tool!(
    WriteFileTool,
    "write_file",
    "Create or overwrite a file inside the workspace. Requires write permission.",
    obj_schema(
        json!({"path":{"type":"string"},"content":{"type":"string"}}),
        &["path", "content"]
    ),
    args,
    ctx,
    {
        ctx.cancel.check()?;
        ctx.require_write_args("write_file", &args).await?;
        let rel = arg_str(&args, "path")?;
        let content = arg_str(&args, "content")?;
        let path = confine_path(&ctx.workspace, &rel)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        // atomic write via temp file in same dir
        let tmp = path.with_extension(format!("tmp{}", uniq_suffix()));
        tokio::fs::write(&tmp, &content).await?;
        tokio::fs::rename(&tmp, &path)
            .await
            .map_err(|e| CoreError::Tool(e.to_string()))?;
        Ok(json!({"path": path.display().to_string(), "bytes_written": content.len()}))
    }
);

simple_tool!(
    EditFileTool,
    "edit_file",
    "Replace an exact unique string in a file. Requires write permission.",
    obj_schema(
        json!({"path":{"type":"string"},"old":{"type":"string"},"new":{"type":"string"}}),
        &["path", "old", "new"]
    ),
    args,
    ctx,
    {
        ctx.cancel.check()?;
        ctx.require_write_args("edit_file", &args).await?;
        let path = confine_existing(&ctx.workspace, &arg_str(&args, "path")?)?;
        let old = arg_str(&args, "old")?;
        let new = arg_str(&args, "new")?;
        let content = tokio::fs::read_to_string(&path).await?;
        let count = content.matches(&old).count();
        if count == 0 {
            return Err(CoreError::InvalidInput("old string not found".into()));
        }
        if count > 1 {
            return Err(CoreError::InvalidInput(format!(
                "old string occurs {count} times; must be unique"
            )));
        }
        let updated = content.replacen(&old, &new, 1);
        let tmp = path.with_extension(format!("tmp{}", uniq_suffix()));
        tokio::fs::write(&tmp, &updated).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(json!({"path": path.display().to_string(), "replacements": 1}))
    }
);

simple_tool!(
    ListDirTool,
    "list_dir",
    "List directory entries inside the workspace.",
    obj_schema(json!({"path":{"type":"string"}}), &[]),
    args,
    ctx,
    {
        ctx.cancel.check()?;
        ctx.require_read()?;
        let rel = arg_opt(&args, "path").unwrap_or_else(|| ".".into());
        let path = confine_existing(&ctx.workspace, &rel)?;
        let mut rd = tokio::fs::read_dir(&path).await?;
        let mut entries = Vec::new();
        while let Some(e) = rd.next_entry().await? {
            let name = e.file_name().to_string_lossy().to_string();
            let is_dir = e.file_type().await.map(|t| t.is_dir()).unwrap_or(false);
            entries.push(if is_dir { format!("{name}/") } else { name });
        }
        entries.sort();
        Ok(json!({"path": path.display().to_string(), "entries": entries}))
    }
);

simple_tool!(
    GlobTool,
    "glob",
    "Find files matching a glob pattern relative to the workspace. Supports '**', '*', '?' and character classes (e.g. '**/*.rs', 'src/*.ts', '*.toml').",
    obj_schema(json!({"pattern":{"type":"string"}}), &["pattern"]),
    args,
    ctx,
    {
        ctx.cancel.check()?;
        ctx.require_read()?;
        let pattern = arg_str(&args, "pattern")?;
        if pattern.contains("..") {
            return Err(CoreError::PathEscape(pattern));
        }
        let ws = confine_existing(&ctx.workspace, ".")?;
        let mut out = Vec::new();
        walk(&ws, &ws, &pattern, &mut out, 0);
        out.sort();
        out.truncate(500);
        Ok(json!({"pattern": pattern, "matches": out}))
    }
);

simple_tool!(
    GrepTool,
    "grep",
    "Search workspace text files for a literal string. Returns file:line snippets.",
    obj_schema(
        json!({"query":{"type":"string"},"path":{"type":"string"}}),
        &["query"]
    ),
    args,
    ctx,
    {
        ctx.cancel.check()?;
        ctx.require_read()?;
        let query = arg_str(&args, "query")?;
        let base_rel = arg_opt(&args, "path").unwrap_or_else(|| ".".into());
        let base = confine_existing(&ctx.workspace, &base_rel)?;
        let ws = confine_existing(&ctx.workspace, ".")?;
        let mut hits = Vec::new();
        grep_walk(&base, &ws, &query, &mut hits);
        hits.truncate(200);
        Ok(json!({"query": query, "hits": hits}))
    }
);

simple_tool!(BashTool, "bash", "Run a shell command in the workspace with timeout. Requires write/full permission. On Windows uses cmd; elsewhere sh.",
    obj_schema(json!({"command":{"type":"string"},"timeout_secs":{"type":"integer"}}), &["command"]), args, ctx, {
        ctx.cancel.check()?; ctx.require_bash_args("bash", &args).await?;
        let command = arg_str(&args, "command")?;
        let timeout = args.get("timeout_secs").and_then(|v| v.as_u64()).unwrap_or(ctx.timeout_secs).min(600);
        let ws = std::fs::canonicalize(&ctx.workspace)?;
        let mut cmd = shell_command(&command, &ws);
        cmd.kill_on_drop(true);
        let out = tokio::time::timeout(std::time::Duration::from_secs(timeout), cmd.output()).await
            .map_err(|_| CoreError::Timeout(format!("command exceeded {timeout}s")))?
            .map_err(|e| CoreError::Tool(e.to_string()))?;
        Ok(json!({"command": command, "exit_code": out.status.code(), "success": out.status.success(),
            "stdout": truncate(&String::from_utf8_lossy(&out.stdout), 32_768),
            "stderr": truncate(&String::from_utf8_lossy(&out.stderr), 32_768)}))
    });

/// Strip the Windows verbatim prefix (`\\?\`) — git rejects it in
/// GIT_INDEX_FILE and worktree paths.
fn plain_path(p: &Path) -> PathBuf {
    let s = p.display().to_string();
    match s.strip_prefix(r"\\?\") {
        Some(stripped) => PathBuf::from(stripped),
        None => p.to_path_buf(),
    }
}

async fn git_run(ws: &Path, git_args: &[String], index_file: Option<&Path>) -> Result<Value> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.args(git_args).current_dir(ws);
    if let Some(idx) = index_file {
        cmd.env("GIT_INDEX_FILE", plain_path(idx));
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), cmd.output())
        .await
        .map_err(|_| CoreError::Timeout("git timed out".into()))?
        .map_err(|e| CoreError::Tool(format!("git not available: {e}")))?;
    Ok(json!({
        "exit_code": out.status.code(),
        "stdout": truncate(&String::from_utf8_lossy(&out.stdout), 32_768),
        "stderr": truncate(&String::from_utf8_lossy(&out.stderr), 8_192),
    }))
}
async fn git_ok(ws: &Path, git_args: &[String], index_file: Option<&Path>) -> Result<String> {
    let r = git_run(ws, git_args, index_file).await?;
    if r["exit_code"].as_i64() == Some(0) {
        Ok(r["stdout"].as_str().unwrap_or("").trim().to_string())
    } else {
        Err(CoreError::Tool(format!(
            "git {} failed: {}",
            git_args.join(" "),
            r["stderr"]
        )))
    }
}

simple_tool!(GitTool, "git", "Git operations selected by 'op': status, log, diff, branch, restore_preview (read-only; lists untracked files a restore would leave in place); checkpoint, commit, worktree_create, worktree_list; restore_checkpoint and checkout require full permission or approval.",
    obj_schema(json!({"op":{"type":"string","enum":["status","log","diff","branch","checkpoint","restore_checkpoint","restore_preview","commit","checkout","worktree_create","worktree_list"]},"args":{"type":"string"},"ref":{"type":"string"},"message":{"type":"string"},"path":{"type":"string"},"branch":{"type":"string"}}), &["op"]), args, ctx, {
        ctx.cancel.check()?;
        let op = arg_str(&args, "op")?;
        let extra = arg_opt(&args, "args").unwrap_or_default();
        let ws = std::fs::canonicalize(&ctx.workspace)?;
        let sargs = |k: &str| arg_opt(&args, k).filter(|s| !s.is_empty());
        match op.as_str() {
            "status" | "log" | "diff" | "branch" | "worktree_list" => {
                ctx.require_read()?;
                let git_args: Vec<String> = match op.as_str() {
                    "status" => vec!["status".into(), "--short".into(), "--branch".into()],
                    "log" => { let mut v = vec!["log".into(), "--oneline".into(), "-20".into()]; if !extra.is_empty() { v.push(extra); } v }
                    "diff" => { let mut v = vec!["diff".into(), "--stat".into()]; if !extra.is_empty() { v.push(extra); } v }
                    "worktree_list" => vec!["worktree".into(), "list".into(), "--porcelain".into()],
                    _ => vec!["branch".into(), "-a".into()],
                };
                let mut r = git_run(&ws, &git_args, None).await?;
                r["op"] = json!(op);
                Ok(r)
            }
            "checkpoint" => {
                ctx.require_write_args("git_checkpoint", &args).await?;
                let git_dir_s = git_ok(&ws, &["rev-parse".into(), "--git-dir".into()], None).await?;
                let git_dir = { let p = Path::new(&git_dir_s); plain_path(&if p.is_absolute() { p.to_path_buf() } else { ws.join(p) }) };
                let id = format!("{}-{}", zcode_core::now_ms(), uniq_suffix());
                let index_file = git_dir.join(format!("zcode-rust-index-{id}"));
                let result = async {
                    git_ok(&ws, &["add".into(), "-A".into()], Some(&index_file)).await?;
                    let tree = git_ok(&ws, &["write-tree".into()], Some(&index_file)).await?;
                    let head = git_ok(&ws, &["rev-parse".into(), "HEAD".into()], None).await.unwrap_or_default();
                    let msg = format!("zcode-rust checkpoint {id}");
                    let mut ct = vec!["commit-tree".into(), tree.clone(), "-m".into(), msg];
                    if !head.is_empty() { ct.insert(2, "-p".into()); ct.insert(3, head); }
                    let commit = git_ok(&ws, &ct, Some(&index_file)).await?;
                    let refname = format!("refs/zcode-rust/checkpoints/{id}");
                    git_ok(&ws, &["update-ref".into(), refname.clone(), commit.clone()], None).await?;
                    Ok::<Value, CoreError>(json!({"op": op, "checkpoint_id": id, "ref": refname, "commit": commit, "tree": tree}))
                }.await;
                let _ = std::fs::remove_file(&index_file);
                let _ = std::fs::remove_file(format!("{}-lock", index_file.display()));
                result
            }
            "restore_preview" => {
                ctx.require_read()?;
                let refname = sargs("ref").or_else(|| (!extra.is_empty()).then(|| extra.clone()))
                    .ok_or_else(|| CoreError::InvalidInput("restore_preview requires 'ref'".into()))?;
                let exists = git_run(&ws, &["rev-parse".into(), "--verify".into(), format!("{refname}^{{commit}}")], None).await?;
                if exists["exit_code"].as_i64() != Some(0) {
                    return Err(CoreError::InvalidInput(format!("unknown git ref '{refname}'")));
                }
                let untracked_out = git_ok(&ws, &["ls-files".into(), "--others".into(), "--exclude-standard".into()], None).await?;
                let mut untracked: Vec<String> = untracked_out.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect();
                let untracked_count = untracked.len();
                untracked.truncate(500);
                let status = git_run(&ws, &["status".into(), "--short".into()], None).await?;
                Ok(json!({"op": op, "ref": refname, "untracked": untracked, "untracked_count": untracked_count, "status_before": status["stdout"]}))
            }
            "restore_checkpoint" => {
                ctx.require_full_or_approval("git_restore_checkpoint", &args).await?;
                let refname = sargs("ref").or_else(|| (!extra.is_empty()).then(|| extra.clone()))
                    .ok_or_else(|| CoreError::InvalidInput("restore_checkpoint requires 'ref'".into()))?;
                // Validate the ref is one of our checkpoint refs or a commit-ish already known.
                let exists = git_run(&ws, &["rev-parse".into(), "--verify".into(), format!("{refname}^{{commit}}")], None).await?;
                if exists["exit_code"].as_i64() != Some(0) {
                    return Err(CoreError::InvalidInput(format!("unknown git ref '{refname}'")));
                }
                git_ok(&ws, &["restore".into(), "--source".into(), refname.clone(), "--staged".into(), "--worktree".into(), ".".into()], None).await?;
                let status = git_run(&ws, &["status".into(), "--short".into()], None).await?;
                let untracked_out = git_ok(&ws, &["ls-files".into(), "--others".into(), "--exclude-standard".into()], None).await.unwrap_or_default();
                let mut remaining: Vec<String> = untracked_out.lines().filter(|l| !l.is_empty()).map(|l| l.to_string()).collect();
                let remaining_count = remaining.len();
                remaining.truncate(500);
                Ok(json!({"op": op, "ref": refname, "restored": true, "status_after": status["stdout"], "untracked_remaining": remaining, "untracked_remaining_count": remaining_count}))
            }
            "commit" => {
                ctx.require_write_args("git_commit", &args).await?;
                let message = sargs("message").or_else(|| (!extra.is_empty()).then(|| extra.clone()))
                    .ok_or_else(|| CoreError::InvalidInput("commit requires 'message'".into()))?;
                git_ok(&ws, &["add".into(), "-A".into()], None).await?;
                let mut r = git_run(&ws, &["commit".into(), "-m".into(), message], None).await?;
                r["op"] = json!(op);
                Ok(r)
            }
            "checkout" => {
                ctx.require_full_or_approval("git_checkout", &args).await?;
                let branch = sargs("branch").or_else(|| (!extra.is_empty()).then(|| extra.clone()))
                    .ok_or_else(|| CoreError::InvalidInput("checkout requires 'branch'".into()))?;
                let mut r = git_run(&ws, &["checkout".into(), branch], None).await?;
                r["op"] = json!(op);
                Ok(r)
            }
            "worktree_create" => {
                ctx.require_write_args("git_worktree_create", &args).await?;
                let rel = sargs("path").or_else(|| (!extra.is_empty()).then(|| extra.clone()))
                    .ok_or_else(|| CoreError::InvalidInput("worktree_create requires 'path'".into()))?;
                let ws_plain = plain_path(&ws);
                let ws_parent = ws_plain.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| ws_plain.clone());
                // Resolve .. lexically: relative paths resolve against the
                // workspace; absolute paths against their own root. The
                // target must stay within the workspace's parent tree.
                let rel_path = Path::new(&rel);
                let mut norm = if rel_path.is_absolute() { PathBuf::new() } else { ws_plain.clone() };
                for part in rel_path.components() {
                    match part {
                        std::path::Component::ParentDir => { norm.pop(); }
                        std::path::Component::CurDir => {}
                        std::path::Component::RootDir => norm.push(std::path::MAIN_SEPARATOR.to_string()),
                        std::path::Component::Prefix(p) => norm.push(p.as_os_str()),
                        std::path::Component::Normal(c) => norm.push(c),
                    }
                }
                let norm = plain_path(&norm);
                if !norm.starts_with(&ws_parent) || norm == ws_plain {
                    return Err(CoreError::PathEscape(format!("worktree path '{rel}' must stay within {} and differ from the workspace itself", ws_parent.display())));
                }
                let mut wa = vec!["worktree".into(), "add".into(), plain_path(&norm).display().to_string()];
                if let Some(branch) = sargs("branch") { wa.push("-b".into()); wa.push(branch); }
                let mut r = git_run(&ws, &wa, None).await?;
                r["op"] = json!(op); r["path"] = json!(norm.display().to_string());
                Ok(r)
            }
            _ => Err(CoreError::InvalidInput(format!("unknown git op '{op}'"))),
        }
    });

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}…[truncated {} bytes]", &s[..max], s.len() - max)
    }
}
fn shell_command(command: &str, cwd: &Path) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/C").arg(command);
        c.current_dir(cwd);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c").arg(command);
        c.current_dir(cwd);
        c
    }
}
struct GlobClass {
    negated: bool,
    ranges: Vec<(char, char)>,
    next: usize,
}

fn parse_glob_class(p: &[char], start: usize) -> Option<GlobClass> {
    let mut i = start + 1;
    let mut negated = false;
    if i < p.len() && (p[i] == '!' || p[i] == '^') {
        negated = true;
        i += 1;
    }
    let mut ranges = Vec::new();
    let mut first = true;
    while i < p.len() {
        if p[i] == ']' && !first {
            return Some(GlobClass {
                negated,
                ranges,
                next: i + 1,
            });
        }
        first = false;
        let lo = p[i];
        i += 1;
        if i + 1 < p.len() && p[i] == '-' && p[i + 1] != ']' {
            let hi = p[i + 1];
            i += 2;
            ranges.push((lo.min(hi), lo.max(hi)));
        } else {
            ranges.push((lo, lo));
        }
    }
    None
}

fn glob_segment_inner(
    p: &[char],
    s: &[char],
    pi: usize,
    si: usize,
    memo: &mut std::collections::HashMap<(usize, usize), bool>,
) -> bool {
    if let Some(v) = memo.get(&(pi, si)) {
        return *v;
    }
    let result = if pi == p.len() {
        si == s.len()
    } else {
        match p[pi] {
            '*' => {
                let mut next = pi + 1;
                while next < p.len() && p[next] == '*' {
                    next += 1;
                }
                let mut ok = false;
                let mut k = si;
                loop {
                    if glob_segment_inner(p, s, next, k, memo) {
                        ok = true;
                        break;
                    }
                    if k >= s.len() || s[k] == '/' {
                        break;
                    }
                    k += 1;
                }
                ok
            }
            '?' => si < s.len() && s[si] != '/' && glob_segment_inner(p, s, pi + 1, si + 1, memo),
            '[' => match parse_glob_class(p, pi) {
                Some(class) => {
                    si < s.len()
                        && s[si] != '/'
                        && (class
                            .ranges
                            .iter()
                            .any(|(lo, hi)| *lo <= s[si] && s[si] <= *hi)
                            != class.negated)
                        && glob_segment_inner(p, s, class.next, si + 1, memo)
                }
                None => {
                    si < s.len() && s[si] == '[' && glob_segment_inner(p, s, pi + 1, si + 1, memo)
                }
            },
            c => si < s.len() && s[si] == c && glob_segment_inner(p, s, pi + 1, si + 1, memo),
        }
    };
    memo.insert((pi, si), result);
    result
}

fn glob_segment_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let s: Vec<char> = text.chars().collect();
    glob_segment_inner(&p, &s, 0, 0, &mut std::collections::HashMap::new())
}

fn glob_segments_inner(
    p: &[&str],
    s: &[&str],
    pi: usize,
    si: usize,
    memo: &mut std::collections::HashMap<(usize, usize), bool>,
) -> bool {
    if let Some(v) = memo.get(&(pi, si)) {
        return *v;
    }
    let result = if pi == p.len() {
        si == s.len()
    } else if p[pi] == "**" {
        // '**' as a complete segment matches zero or more path segments.
        let mut ok = glob_segments_inner(p, s, pi + 1, si, memo);
        let mut k = si;
        while !ok && k < s.len() {
            k += 1;
            ok = glob_segments_inner(p, s, pi, k, memo);
        }
        ok
    } else {
        si < s.len()
            && glob_segment_match(p[pi], s[si])
            && glob_segments_inner(p, s, pi + 1, si + 1, memo)
    };
    memo.insert((pi, si), result);
    result
}

fn glob_match(pattern: &str, path: &str) -> bool {
    let pattern = pattern.replace('\\', "/");
    let pattern = pattern.trim_start_matches("./");
    let path = path.replace('\\', "/");
    if !pattern.contains('/') {
        // Bare patterns (e.g. '*.rs') match the file name at any depth.
        let name = path.rsplit('/').next().unwrap_or(&path);
        return glob_segment_match(pattern, name);
    }
    let p_segs: Vec<&str> = pattern.split('/').filter(|seg| !seg.is_empty()).collect();
    let s_segs: Vec<&str> = path.split('/').filter(|seg| !seg.is_empty()).collect();
    glob_segments_inner(
        &p_segs,
        &s_segs,
        0,
        0,
        &mut std::collections::HashMap::new(),
    )
}
fn walk(ws: &Path, dir: &Path, pattern: &str, out: &mut Vec<String>, depth: usize) {
    if depth > 12 || out.len() > 500 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name == "node_modules" || name == ".git" || name == "target" {
            continue;
        }
        let path = e.path();
        if path.is_dir() {
            walk(ws, &path, pattern, out, depth + 1);
        } else if let Ok(rel) = path.strip_prefix(ws) {
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            if glob_match(pattern, &rel_s) || glob_match(pattern, &name) {
                out.push(rel_s);
            }
        }
    }
}
fn grep_walk(dir: &Path, ws: &Path, query: &str, hits: &mut Vec<Value>) {
    if hits.len() > 200 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name == "node_modules" || name == ".git" || name == "target" {
            continue;
        }
        let path = e.path();
        if path.is_dir() {
            grep_walk(&path, ws, query, hits);
        } else if path
            .extension()
            .map(|x| {
                x == "rs"
                    || x == "ts"
                    || x == "tsx"
                    || x == "js"
                    || x == "jsx"
                    || x == "py"
                    || x == "md"
                    || x == "toml"
                    || x == "json"
                    || x == "txt"
            })
            .unwrap_or(false)
        {
            if let Ok(content) = std::fs::read_to_string(&path) {
                for (i, line) in content.lines().enumerate() {
                    if line.contains(query) {
                        let rel = path
                            .strip_prefix(ws)
                            .unwrap_or(&path)
                            .to_string_lossy()
                            .to_string();
                        hits.push(
                            json!({"path": rel, "line": i + 1, "text": truncate(line.trim(), 300)}),
                        );
                        if hits.len() > 200 {
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// Bridge exposing one MCP tool as a local tool. Name is
/// `mcp__<server>__<tool>`. Execution requires bash-level permission
/// (approval in Ask mode) because the code runs outside this process.
pub struct McpBridgeTool {
    pub server: String,
    pub tool_name: String,
    pub description: String,
    pub input_schema: Value,
    pub client: Arc<dyn zcode_mcp::McpService>,
}
#[async_trait::async_trait]
impl Tool for McpBridgeTool {
    fn name(&self) -> &str {
        &self.tool_name
    }
    fn description(&self) -> &str {
        &self.description
    }
    fn schema(&self) -> Value {
        self.input_schema.clone()
    }
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: format!("mcp__{}__{}", self.server, self.tool_name),
            description: self.description.clone(),
            parameters: self.input_schema.clone(),
        }
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value> {
        ctx.cancel.check()?;
        ctx.require_bash_args(&format!("mcp__{}__{}", self.server, self.tool_name), &args)
            .await?;
        let routed =
            json!({"__mcp_server": self.server, "__mcp_tool": self.tool_name, "arguments": args});
        let (server, tool) = (
            routed["__mcp_server"].as_str().unwrap().to_string(),
            routed["__mcp_tool"].as_str().unwrap().to_string(),
        );
        let arguments = routed["arguments"].clone();
        match self.client.call_tool(&tool, arguments).await {
            Ok(result) => Ok(
                json!({"server": server, "tool": tool, "is_error": result.is_error, "output": result.text()}),
            ),
            Err(e) => Err(CoreError::Tool(format!("mcp call failed: {e}"))),
        }
    }
}

/// Restricted subprocess plugin tool. Isolation actually enforced here:
/// argv execution with NO shell, cwd confined to the plugin directory,
/// scrubbed environment (PATH + SystemRoot only), 10s default timeout with
/// kill-on-timeout, 64 KiB stdout cap, stdin JSON in / stdout JSON out.
/// Network access is NOT isolated (documented residual risk); execution
/// still passes the normal approval gate.
pub struct PluginTool {
    pub plugin: String,
    pub def: zcode_extensions::PluginToolDef,
    pub plugin_dir: PathBuf,
    pub timeout_secs: u64,
    /// Manifest-declared capabilities granted at registration (for audit).
    pub capabilities: Vec<String>,
}
#[async_trait::async_trait]
impl Tool for PluginTool {
    fn name(&self) -> &str {
        &self.def.name
    }
    fn description(&self) -> &str {
        &self.def.description
    }
    fn schema(&self) -> Value {
        self.def.input_schema.clone()
    }
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: format!("plugin__{}__{}", self.plugin, self.def.name),
            description: self.def.description.clone(),
            parameters: self.def.input_schema.clone(),
        }
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> Result<Value> {
        ctx.cancel.check()?;
        let full_name = format!("plugin__{}__{}", self.plugin, self.def.name);
        ctx.require_bash_args(&full_name, &args).await?;
        let cwd =
            std::fs::canonicalize(&self.plugin_dir).map_err(|e| CoreError::Tool(e.to_string()))?;
        let mut cmd = tokio::process::Command::new(&self.def.command[0]);
        cmd.args(&self.def.command[1..])
            .current_dir(&cwd)
            .env_clear()
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        if let Ok(path) = std::env::var("PATH") {
            cmd.env("PATH", path);
        }
        #[cfg(windows)]
        if let Ok(sr) = std::env::var("SystemRoot") {
            cmd.env("SystemRoot", sr);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| CoreError::Tool(format!("plugin spawn failed: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            let payload = args.to_string();
            let _ = stdin.write_all(payload.as_bytes()).await;
        }
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(self.timeout_secs.max(1)),
            child.wait_with_output(),
        )
        .await;
        let (ok, output, ms) = match out {
            Ok(Ok(o)) => {
                let stdout = truncate(&String::from_utf8_lossy(&o.stdout), 65_536);
                let parsed: Value =
                    serde_json::from_str(&stdout).unwrap_or_else(|_| json!({"text": stdout}));
                (
                    o.status.success(),
                    json!({"plugin": self.plugin, "tool": self.def.name, "exit_code": o.status.code(), "output": parsed, "stderr": truncate(&String::from_utf8_lossy(&o.stderr), 4096)}),
                    self.timeout_secs * 1000,
                )
            }
            Ok(Err(e)) => (
                false,
                json!({"plugin": self.plugin, "tool": self.def.name, "error": e.to_string()}),
                0,
            ),
            Err(_) => (
                false,
                json!({"plugin": self.plugin, "tool": self.def.name, "error": format!("plugin tool timed out after {}s (killed)", self.timeout_secs)}),
                self.timeout_secs * 1000,
            ),
        };
        if let Some(audit) = &ctx.audit {
            audit(
                json!({"kind": "plugin_execute", "plugin": self.plugin, "tool": self.def.name, "ok": ok, "duration_ms_approx": ms, "ts": zcode_core::now_ms()}),
            );
        }
        Ok(output)
    }
}

fn ip_is_blocked(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.octets()[0] == 100 && (v4.octets()[1] & 0xC0) == 0x40
        }
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}
async fn assert_url_allowed(url: &str, allow_private: bool) -> Result<reqwest::Url> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|e| CoreError::InvalidInput(format!("invalid url: {e}")))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(CoreError::InvalidInput(
            "url must be http:// or https://".into(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CoreError::InvalidInput(
            "urls with embedded credentials are rejected".into(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| CoreError::InvalidInput("url has no host".into()))?
        .to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);
    if !allow_private {
        // Resolve and reject if ANY address is non-public (SSRF guard).
        // Residual DNS-rebinding risk remains inherent to name resolution.
        match tokio::net::lookup_host((host.as_str(), port)).await {
            Ok(addrs) => {
                for addr in addrs {
                    if ip_is_blocked(addr.ip()) {
                        return Err(CoreError::PermissionDenied(format!(
                            "url host {host} resolves to a non-public address ({})",
                            addr.ip()
                        )));
                    }
                }
            }
            Err(e) => {
                return Err(CoreError::Tool(format!(
                    "dns resolution failed for {host}: {e}"
                )))
            }
        }
    }
    Ok(parsed)
}
fn extract_title(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    if let Some(start) = lower.find("<title") {
        if let Some(gt) = lower[start..].find('>') {
            let content_start = start + gt + 1;
            if let Some(end) = lower[content_start..].find("</title>") {
                return html[content_start..content_start + end]
                    .trim()
                    .chars()
                    .take(200)
                    .collect();
            }
        }
    }
    String::new()
}
fn html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut i = 0usize;
    while i < html.len() {
        if html.as_bytes()[i] == b'<' {
            let mut handled = false;
            for tag in ["<script", "<style"] {
                if lower[i..].starts_with(tag) {
                    let close = format!("</{}", &tag[1..]);
                    if let Some(end) = lower[i..].find(&close) {
                        i += end + close.len();
                        handled = true;
                    }
                }
            }
            if handled {
                continue;
            }
            match html[i..].find('>') {
                Some(gt) => {
                    i += gt + 1;
                    out.push(' ');
                }
                None => break,
            }
        } else {
            let next = html[i..].find('<').map(|o| i + o).unwrap_or(html.len());
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

simple_tool!(BrowserFetchTool, "browser_fetch", "Fetch a public http(s) URL and return its text content (scripts stripped). Network access requires approval; private/loopback addresses are blocked by default (SSRF guard).",
    obj_schema(json!({"url":{"type":"string"}}), &["url"]), args, ctx, {
        ctx.cancel.check()?;
        ctx.require_bash_args("browser_fetch", &args).await?;
        let url = assert_url_allowed(&arg_str(&args, "url")?, ctx.allow_private_network).await?;
        let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).redirect(reqwest::redirect::Policy::none()).danger_accept_invalid_certs(std::env::var("ZCODE_BROWSER_IGNORE_CERTS").map(|v| v == "1").unwrap_or(false)).build()
            .map_err(|e| CoreError::Tool(e.to_string()))?;
        // Manual redirect following with SSRF revalidation on EVERY hop
        // (a public URL must not bounce the fetch onto a private address).
        let mut current = url.clone();
        let mut resp = None;
        for _hop in 0..=5 {
            let r = client.get(current.clone()).header("user-agent", "zcode-rust/0.1 browser_fetch").send().await
                .map_err(|e| CoreError::Tool(format!("fetch failed: {e}")))?;
            if r.status().is_redirection() {
                let loc = r.headers().get("location").and_then(|v| v.to_str().ok()).map(|s| s.to_string());
                match loc {
                    Some(loc) => {
                        let next = current.join(&loc).map_err(|e| CoreError::Tool(format!("invalid redirect Location: {e}")))?;
                        current = assert_url_allowed(next.as_str(), ctx.allow_private_network).await?;
                        continue;
                    }
                    None => { resp = Some(r); break; }
                }
            }
            resp = Some(r);
            break;
        }
        let resp = resp.ok_or_else(|| CoreError::Tool("too many redirects".into()))?;
        let status = resp.status().as_u16();
        let final_url = current.to_string();
        let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let bytes = resp.bytes().await.map_err(|e| CoreError::Tool(e.to_string()))?;
        let truncated = bytes.len() > 1_000_000;
        let slice = &bytes[..bytes.len().min(1_000_000)];
        let raw = String::from_utf8_lossy(slice).to_string();
        let (title, text) = if ctype.contains("html") || raw.trim_start().starts_with('<') {
            (extract_title(&raw), html_to_text(&raw))
        } else {
            (String::new(), raw.clone())
        };
        if let Some(audit) = &ctx.audit {
            audit(json!({"kind": "browser_fetch", "url": final_url.clone(), "status": status, "ts": zcode_core::now_ms()}));
        }
        Ok(json!({"url": final_url, "status": status, "content_type": ctype, "title": title, "truncated": truncated, "text": truncate(&text, 16_384)}))
    });

/// Escape text for System.Windows.Forms.SendKeys (specials in braces).
fn sendkeys_escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\n' => out.push_str("{ENTER}"),
            '\t' => out.push_str("{TAB}"),
            '+' | '^' | '%' | '(' | ')' | '{' | '}' | '[' | ']' => {
                out.push('{');
                out.push(c);
                out.push('}');
            }
            _ => out.push(c),
        }
    }
    out
}

/// Map a friendly key name ("enter", "f5", "ctrl+l", "a") to a SendKeys token.
fn key_token(name: &str) -> Result<String> {
    let raw = name.trim();
    if raw.is_empty() {
        return Err(CoreError::InvalidInput("key must not be empty".into()));
    }
    if raw.contains('+') {
        // SendKeys combo syntax: ^ = Ctrl, % = Alt, + = Shift, # = Win,
        // applied as prefixes to the final key token (e.g. ctrl+l -> "^l").
        let parts: Vec<&str> = raw.split('+').collect();
        let (mods, last) = parts.split_at(parts.len() - 1);
        let mut prefix = String::new();
        for m in mods {
            match m.trim().to_lowercase().as_str() {
                "ctrl" | "control" => prefix.push('^'),
                "alt" => prefix.push('%'),
                "shift" => prefix.push('+'),
                "meta" | "win" | "cmd" | "command" => prefix.push('#'),
                other => {
                    return Err(CoreError::InvalidInput(format!(
                        "unknown modifier '{other}' in key combo '{name}' (use ctrl/alt/shift/meta + key)"
                    )))
                }
            }
        }
        return Ok(format!("{prefix}{}", key_token(last[0])?));
    }
    let lower = raw.to_lowercase();
    let named = match lower.as_str() {
        "enter" | "return" => Some("{ENTER}"),
        "tab" => Some("{TAB}"),
        "esc" | "escape" => Some("{ESC}"),
        "space" => Some(" "),
        "backspace" => Some("{BACKSPACE}"),
        "delete" | "del" => Some("{DELETE}"),
        "home" => Some("{HOME}"),
        "end" => Some("{END}"),
        "pageup" => Some("{PGUP}"),
        "pagedown" => Some("{PGDN}"),
        "up" => Some("{UP}"),
        "down" => Some("{DOWN}"),
        "left" => Some("{LEFT}"),
        "right" => Some("{RIGHT}"),
        _ => None,
    };
    if let Some(token) = named {
        return Ok(token.to_string());
    }
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=12).contains(&n) {
                return Ok(format!("{{F{n}}}"));
            }
        }
    }
    if raw.chars().count() == 1 {
        return Ok(sendkeys_escape(raw));
    }
    Err(CoreError::InvalidInput(format!(
        "unknown key '{name}' (use enter/tab/esc/space/backspace/delete/home/end/pageup/pagedown/up/down/left/right/f1-f12, a single character, or a combo like ctrl+l)"
    )))
}

#[cfg(windows)]
const ZCU_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
switch ($env:ZCU_OP) {
  'screenshot' {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap($b.Width, $b.Height)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.X, $b.Y, 0, 0, $bmp.Size)
    $bmp.Save($env:ZCU_OUT, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Output ("{0}x{1}" -f $b.Width, $b.Height)
  }
  'move' {
    [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point([int]$env:ZCU_X, [int]$env:ZCU_Y)
  }
  'click' {
    Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class ZcuMouse { [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e); }'
    [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point([int]$env:ZCU_X, [int]$env:ZCU_Y)
    $down = switch ($env:ZCU_BUTTON) { 'right' { 0x0008 } 'middle' { 0x0020 } default { 0x0002 } }
    $up = switch ($env:ZCU_BUTTON) { 'right' { 0x0010 } 'middle' { 0x0040 } default { 0x0004 } }
    [ZcuMouse]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 60
    [ZcuMouse]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
    if ($env:ZCU_DOUBLE -eq '1') {
      Start-Sleep -Milliseconds 90
      [ZcuMouse]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero)
      Start-Sleep -Milliseconds 60
      [ZcuMouse]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
    }
  }
  'type' { [System.Windows.Forms.SendKeys]::SendWait($env:ZCU_TEXT) }
  'key' { [System.Windows.Forms.SendKeys]::SendWait($env:ZCU_TEXT) }
  'scroll' {
    Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class ZcuWheel { [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e); }'
    [ZcuWheel]::mouse_event(0x0800, 0, 0, [uint32][int]$env:ZCU_DELTA, [UIntPtr]::Zero)
  }
}
"#;

#[cfg(windows)]
async fn zcu_run(envs: &[(&str, String)]) -> Result<String> {
    let mut cmd = tokio::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", ZCU_SCRIPT]);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.kill_on_drop(true);
    let out = tokio::time::timeout(std::time::Duration::from_secs(30), cmd.output())
        .await
        .map_err(|_| CoreError::Timeout("computer_use exceeded 30s".into()))?
        .map_err(|e| CoreError::Tool(format!("powershell failed to start: {e}")))?;
    if !out.status.success() {
        return Err(CoreError::Tool(format!(
            "computer_use host failed: {}",
            truncate(&String::from_utf8_lossy(&out.stderr), 500)
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

simple_tool!(ComputerUseTool, "computer_use", "Desktop control (Windows): op screenshot|move|click|type|key|scroll. Screenshot saves a PNG under .zcode/screenshots/ and returns path/size (observation only). move/click/type/key/scroll inject real pointer/keyboard input into the focused window and require Full permission or explicit approval; denied in read-only mode.",
    obj_schema(json!({"op":{"type":"string","enum":["screenshot","move","click","type","key","scroll"]},"x":{"type":"number"},"y":{"type":"number"},"text":{"type":"string"},"button":{"type":"string","enum":["left","right","middle"]},"double":{"type":"boolean"},"delta":{"type":"number"}}), &["op"]), args, ctx, {
        ctx.cancel.check()?;
        let op = arg_str(&args, "op")?;
        let coord = |name: &str| -> Result<i64> {
            let v = args
                .get(name)
                .and_then(|v| v.as_f64())
                .ok_or_else(|| CoreError::InvalidInput(format!("computer_use op '{op}' requires numeric '{name}'")))?;
            if !(0.0..=20_000.0).contains(&v) {
                return Err(CoreError::InvalidInput(format!("coordinate '{name}' out of range: {v}")));
            }
            Ok(v.round() as i64)
        };
        // Validate everything before any gating or host call.
        let plan: Value = match op.as_str() {
            "screenshot" => json!({"op": "screenshot"}),
            "move" => json!({"op": "move", "x": coord("x")?, "y": coord("y")?}),
            "click" => {
                let button = args.get("button").and_then(|v| v.as_str()).unwrap_or("left");
                if !matches!(button, "left" | "right" | "middle") {
                    return Err(CoreError::InvalidInput(format!(
                        "invalid button '{button}' (left|right|middle)"
                    )));
                }
                json!({"op": "click", "x": coord("x")?, "y": coord("y")?, "button": button, "double": args.get("double").and_then(|v| v.as_bool()).unwrap_or(false)})
            }
            "type" => {
                let text = arg_str(&args, "text")?;
                if text.is_empty() || text.chars().count() > 4000 {
                    return Err(CoreError::InvalidInput("type requires 1..4000 characters".into()));
                }
                json!({"op": "type", "text": text})
            }
            "key" => {
                let key = arg_str(&args, "text")?;
                json!({"op": "key", "token": key_token(&key)?})
            }
            "scroll" => json!({"op": "scroll", "delta": args.get("delta").and_then(|v| v.as_i64()).unwrap_or(-300)}),
            other => {
                return Err(CoreError::InvalidInput(format!(
                    "unknown computer_use op '{other}' (screenshot|move|click|type|key|scroll)"
                )))
            }
        };
        #[cfg(not(windows))]
        {
            let _ = &plan;
            return Err(CoreError::Tool(
                "computer_use is only supported on Windows in this build".into(),
            ));
        }
        #[cfg(windows)]
        {
            if op != "screenshot" {
                ctx.require_full_or_approval("computer_use", &args).await?;
            }
            let mut envs: Vec<(&str, String)> = vec![("ZCU_OP", op.clone())];
            let mut shot_path: Option<PathBuf> = None;
            let mut shot_rel = String::new();
            match plan["op"].as_str().unwrap_or("") {
                "screenshot" => {
                    ctx.require_read()?;
                    shot_rel = format!(".zcode/screenshots/screenshot-{}.png", now_ms());
                    let abs = confine_path(&ctx.workspace, &shot_rel)?;
                    if let Some(parent) = abs.parent() {
                        std::fs::create_dir_all(parent).map_err(CoreError::Io)?;
                    }
                    envs.push(("ZCU_OUT", plain_path(&abs).display().to_string()));
                    shot_path = Some(abs);
                }
                "move" | "click" => {
                    envs.push(("ZCU_X", plan["x"].to_string()));
                    envs.push(("ZCU_Y", plan["y"].to_string()));
                    if plan["op"] == "click" {
                        envs.push(("ZCU_BUTTON", plan["button"].as_str().unwrap_or("left").to_string()));
                        envs.push((
                            "ZCU_DOUBLE",
                            if plan["double"].as_bool().unwrap_or(false) { "1".into() } else { "0".into() },
                        ));
                    }
                }
                "type" => envs.push(("ZCU_TEXT", sendkeys_escape(plan["text"].as_str().unwrap_or("")))),
                "key" => envs.push(("ZCU_TEXT", plan["token"].as_str().unwrap_or("").to_string())),
                "scroll" => envs.push(("ZCU_DELTA", plan["delta"].to_string())),
                _ => unreachable!(),
            }
            let stdout = zcu_run(&envs).await?;
            if let Some(audit) = &ctx.audit {
                audit(json!({"kind": "computer_use", "op": op, "ts": zcode_core::now_ms()}));
            }
            return Ok(match plan["op"].as_str().unwrap_or("") {
                "screenshot" => {
                    let abs = shot_path.expect("screenshot path");
                    let bytes = std::fs::metadata(&abs).map(|m| m.len()).unwrap_or(0);
                    let (w, h) = stdout
                        .split_once('x')
                        .and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)))
                        .unwrap_or((0, 0));
                    json!({"op": "screenshot", "path": shot_rel, "width": w, "height": h, "bytes": bytes})
                }
                "move" => json!({"op": "move", "x": plan["x"], "y": plan["y"]}),
                "click" => json!({"op": "click", "x": plan["x"], "y": plan["y"], "button": plan["button"], "double": plan["double"]}),
                "type" => json!({"op": "type", "chars": plan["text"].as_str().map(|s| s.chars().count()).unwrap_or(0)}),
                "key" => json!({"op": "key", "token": plan["token"]}),
                "scroll" => json!({"op": "scroll", "delta": plan["delta"]}),
                _ => unreachable!(),
            });
        }
    });

#[derive(Default)]
pub struct ToolRegistry {
    tools: HashMap<String, Arc<dyn Tool>>,
}
impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register(&mut self, t: Arc<dyn Tool>) {
        self.tools.insert(t.spec().name, t);
    }
    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }
    /// Remove a tool from the registry; returns true if it was present.
    pub fn remove(&mut self, name: &str) -> bool {
        self.tools.remove(name).is_some()
    }
    pub fn specs(&self) -> Vec<ToolSpec> {
        let mut v: Vec<ToolSpec> = self.tools.values().map(|t| t.spec()).collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.tools.keys().cloned().collect();
        v.sort();
        v
    }
    pub async fn execute(
        &self,
        name: &str,
        args: Value,
        ctx: &ToolContext,
    ) -> std::result::Result<Value, String> {
        match self.get(name) {
            None => Err(format!("unknown tool '{name}'")),
            Some(t) => t.execute(args, ctx).await.map_err(|e| e.to_string()),
        }
    }
}
pub fn default_registry() -> ToolRegistry {
    let mut r = ToolRegistry::new();
    r.register(Arc::new(ReadFileTool));
    r.register(Arc::new(WriteFileTool));
    r.register(Arc::new(EditFileTool));
    r.register(Arc::new(ListDirTool));
    r.register(Arc::new(GlobTool));
    r.register(Arc::new(GrepTool));
    r.register(Arc::new(BashTool));
    r.register(Arc::new(GitTool));
    r.register(Arc::new(BrowserFetchTool));
    r.register(Arc::new(ComputerUseTool));
    r
}

pub(crate) fn uniq_suffix() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    )
}

#[cfg(test)]
mod tests {

    use super::*;
    #[tokio::test]
    async fn write_and_read_confined() {
        let dir = std::env::temp_dir().join(format!("zcode-tools-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ctx = ToolContext::new(dir.clone());
        ctx.permission_mode = PermissionMode::WorkspaceWrite;
        let reg = default_registry();
        let w = reg
            .execute(
                "write_file",
                json!({"path":"a.txt","content":"hello\nworld"}),
                &ctx,
            )
            .await
            .unwrap();
        assert!(w["bytes_written"].as_u64().unwrap() > 0);
        let r = reg
            .execute("read_file", json!({"path":"a.txt"}), &ctx)
            .await
            .unwrap();
        assert!(r["content"].as_str().unwrap().contains("hello"));
        // traversal blocked
        assert!(reg
            .execute("read_file", json!({"path":"../secret.txt"}), &ctx)
            .await
            .is_err());
        // ask mode blocks writes
        let ctx2 = ToolContext::new(dir.clone());
        assert!(reg
            .execute("write_file", json!({"path":"b.txt","content":"x"}), &ctx2)
            .await
            .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn edit_requires_unique() {
        let dir = std::env::temp_dir().join(format!("zcode-edit-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f.txt"), "one one").unwrap();
        let mut ctx = ToolContext::new(dir.clone());
        ctx.permission_mode = PermissionMode::WorkspaceWrite;
        let reg = default_registry();
        assert!(reg
            .execute(
                "edit_file",
                json!({"path":"f.txt","old":"one","new":"two"}),
                &ctx
            )
            .await
            .is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn glob_match_semantics() {
        // Bare patterns match the file name at any depth.
        assert!(glob_match("*.rs", "src/main.rs"));
        assert!(glob_match("file?.txt", "deep/file1.txt"));
        assert!(!glob_match("file?.txt", "deep/file12.txt"));
        // '**' as a complete segment matches zero or more directories.
        assert!(glob_match("**/*.rs", "main.rs"));
        assert!(glob_match("**/*.rs", "src/deep/main.rs"));
        assert!(glob_match("src/**/*.rs", "src/main.rs"));
        assert!(glob_match("src/**/*.rs", "src/deep/main.rs"));
        assert!(glob_match("src/**", "src/deep/main.rs"));
        assert!(glob_match("src/**", "src/main.rs"));
        // A single '*' stays within one path segment.
        assert!(glob_match("src/*.rs", "src/main.rs"));
        assert!(!glob_match("src/*.rs", "src/deep/main.rs"));
        assert!(!glob_match("src/*.rs", "other/main.rs"));
        // Character classes, negation, ranges, './' and backslash separators.
        assert!(glob_match("[a-c]fg.rs", "bfg.rs"));
        assert!(!glob_match("[!a-c]fg.rs", "bfg.rs"));
        assert!(glob_match("[!a-c]fg.rs", "zfg.rs"));
        assert!(glob_match("./src/*.rs", "src/main.rs"));
        assert!(glob_match("src\\*.rs", "src/main.rs"));
        assert!(!glob_match("*.rs", "src/main.toml"));
    }
    #[tokio::test]
    async fn approval_allow_once_and_deny() {
        use std::sync::Mutex as StdMutex;
        struct Fake {
            decision: ApprovalDecision,
            calls: Arc<StdMutex<usize>>,
        }
        #[async_trait::async_trait]
        impl Approver for Fake {
            async fn request(&self, _req: ApprovalRequest) -> ApprovalDecision {
                *self.calls.lock().unwrap() += 1;
                self.decision
            }
        }
        let dir = std::env::temp_dir().join(format!("zcode-approval-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let reg = default_registry();
        // AllowOnce -> write succeeds
        let calls = Arc::new(StdMutex::new(0));
        let mut ctx = ToolContext::new(dir.clone()); // Ask mode
        ctx.approver = Some(Arc::new(Fake {
            decision: ApprovalDecision::AllowOnce,
            calls: calls.clone(),
        }));
        reg.execute("write_file", json!({"path":"ok.txt","content":"yes"}), &ctx)
            .await
            .unwrap();
        assert_eq!(*calls.lock().unwrap(), 1);
        assert!(dir.join("ok.txt").exists());
        // Deny -> write fails, file absent
        let mut ctx2 = ToolContext::new(dir.clone());
        ctx2.approver = Some(Arc::new(Fake {
            decision: ApprovalDecision::Deny,
            calls: calls.clone(),
        }));
        assert!(reg
            .execute("write_file", json!({"path":"no.txt","content":"no"}), &ctx2)
            .await
            .is_err());
        assert!(!dir.join("no.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn approval_manager_decide_and_session_allow() {
        let mgr = Arc::new(ApprovalManager::with_timeout(5));
        let mgr2 = mgr.clone();
        let req = ApprovalRequest {
            id: "req-1".into(),
            tool: "write_file".into(),
            arguments: json!({"path": "a.txt"}),
            risk: RiskLevel::Medium,
            reason: "test".into(),
            workspace: ".".into(),
            expires_at: now_ms() + 5000,
        };
        let task = tokio::spawn(async move { mgr2.request(req).await });
        // wait until pending appears
        for _ in 0..50 {
            if !mgr.pending_list().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(mgr.pending_list().len(), 1);
        assert!(mgr.decide("req-1", ApprovalDecision::AllowSession));
        assert_eq!(task.await.unwrap(), ApprovalDecision::AllowSession);
        assert!(mgr.is_session_allowed("write_file"));
        // stale decide fails closed
        assert!(!mgr.decide("req-1", ApprovalDecision::AllowOnce));
        // session-allowed short-circuits
        let req2 = ApprovalRequest {
            id: "req-2".into(),
            ..mgr
                .pending_list()
                .first()
                .cloned()
                .unwrap_or(ApprovalRequest {
                    id: "x".into(),
                    tool: "write_file".into(),
                    arguments: json!({}),
                    risk: RiskLevel::Medium,
                    reason: "t".into(),
                    workspace: ".".into(),
                    expires_at: 0,
                })
        };
        assert_eq!(mgr.request(req2).await, ApprovalDecision::AllowOnce);
    }
    #[tokio::test]
    async fn approval_timeout_denies() {
        let mgr = ApprovalManager::with_timeout(0);
        let req = ApprovalRequest {
            id: "req-timeout".into(),
            tool: "bash".into(),
            arguments: json!({"command": "echo hi"}),
            risk: RiskLevel::High,
            reason: "test".into(),
            workspace: ".".into(),
            expires_at: now_ms(),
        };
        assert_eq!(mgr.request(req).await, ApprovalDecision::Deny);
        assert!(mgr.pending_list().is_empty());
    }
    #[tokio::test]
    async fn git_checkpoint_and_restore() {
        let dir = std::env::temp_dir().join(format!("zcode-git-test-{}", uniq_suffix()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap()
        };
        assert!(run(&["init", "-q"]).status.success());
        assert!(run(&["config", "user.email", "t@example.com"])
            .status
            .success());
        assert!(run(&["config", "user.name", "Tester"]).status.success());
        std::fs::write(dir.join("f.txt"), "v1").unwrap();
        assert!(run(&["add", "-A"]).status.success());
        assert!(run(&["commit", "-qm", "initial"]).status.success());
        let reg = default_registry();
        let mut ctx = ToolContext::new(dir.clone());
        ctx.permission_mode = PermissionMode::WorkspaceWrite;
        // modify then checkpoint
        std::fs::write(dir.join("f.txt"), "v2").unwrap();
        let cp = reg
            .execute("git", json!({"op": "checkpoint"}), &ctx)
            .await
            .unwrap();
        let refname = cp["ref"].as_str().unwrap().to_string();
        assert!(
            refname.starts_with("refs/zcode-rust/checkpoints/"),
            "cp: {cp}"
        );
        // restore_preview lists untracked files a restore would leave in place
        std::fs::write(dir.join("scratch.txt"), "keep me").unwrap();
        let preview = reg
            .execute(
                "git",
                json!({"op": "restore_preview", "ref": refname}),
                &ctx,
            )
            .await
            .unwrap();
        assert_eq!(preview["ref"], refname);
        assert!(
            preview["untracked"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("scratch.txt")),
            "preview: {preview}"
        );
        assert!(preview["untracked_count"].as_u64().unwrap() >= 1);
        // modify again, restore requires full (or approval) - use Full here
        std::fs::write(dir.join("f.txt"), "v3").unwrap();
        let mut ctx_full = ToolContext::new(dir.clone());
        ctx_full.permission_mode = PermissionMode::Full;
        let restored = reg
            .execute(
                "git",
                json!({"op": "restore_checkpoint", "ref": refname}),
                &ctx_full,
            )
            .await
            .unwrap();
        assert_eq!(restored["restored"], true);
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "v2");
        // untracked files survive restore and are reported as remaining
        assert_eq!(
            std::fs::read_to_string(dir.join("scratch.txt")).unwrap(),
            "keep me"
        );
        assert!(
            restored["untracked_remaining"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some("scratch.txt")),
            "restored: {restored}"
        );
        // worktree create + list (path beside the workspace)
        let wt = reg
            .execute(
                "git",
                json!({"op": "worktree_create", "path": "../zcode-git-wt-test"}),
                &ctx,
            )
            .await;
        match &wt {
            Ok(v) => assert_eq!(v["op"], "worktree_create"),
            Err(e) => panic!("worktree_create failed: {e}"),
        }
        let list = reg
            .execute("git", json!({"op": "worktree_list"}), &ctx)
            .await
            .unwrap();
        assert!(list["stdout"].as_str().unwrap().contains("worktree"));
        let _ = run(&["worktree", "remove", "--force", "../zcode-git-wt-test"]);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap().join("zcode-git-wt-test"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn risk_classification() {
        assert_eq!(
            classify_risk("bash", &json!({"command": "rm -rf /"})).0,
            RiskLevel::Critical
        );
        assert_eq!(
            classify_risk("bash", &json!({"command": "git push origin main"})).0,
            RiskLevel::High
        );
        assert_eq!(classify_risk("write_file", &json!({})).0, RiskLevel::Medium);
        assert_eq!(classify_risk("read_file", &json!({})).0, RiskLevel::Low);
    }

    #[tokio::test]
    async fn plugin_tool_executes_restricted_subprocess() {
        let dir = std::env::temp_dir().join(format!("zcode-plugin-tool-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("tool.py");
        std::fs::write(&script, "import sys,json\nargs=json.load(sys.stdin)\nprint(json.dumps({'echo': args.get('text','')}))\n").unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let tool = PluginTool {
            plugin: "demo".into(),
            def: zcode_extensions::PluginToolDef {
                name: "echo".into(),
                description: "echo tool".into(),
                input_schema: json!({"type": "object"}),
                command: vec![python.into(), script.to_string_lossy().to_string()],
                network: false,
            },
            plugin_dir: dir.clone(),
            timeout_secs: 10,
            capabilities: vec!["exec".into()],
        };
        assert_eq!(tool.spec().name, "plugin__demo__echo");
        let mut ctx = ToolContext::new(dir.clone());
        ctx.permission_mode = PermissionMode::WorkspaceWrite;
        let out = tool
            .execute(json!({"text": "plugin-hello"}), &ctx)
            .await
            .unwrap();
        assert_eq!(out["output"]["echo"], "plugin-hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn plugin_tool_timeout_kills() {
        let dir = std::env::temp_dir().join(format!("zcode-plugin-timeout-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("slow.py");
        std::fs::write(
            &script,
            "import time,sys,json\nsys.stdin.read()\ntime.sleep(30)\nprint('{}')\n",
        )
        .unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let tool = PluginTool {
            plugin: "demo".into(),
            def: zcode_extensions::PluginToolDef {
                name: "slow".into(),
                description: "slow".into(),
                input_schema: json!({"type": "object"}),
                command: vec![python.into(), script.to_string_lossy().to_string()],
                network: false,
            },
            plugin_dir: dir.clone(),
            timeout_secs: 1,
            capabilities: vec!["exec".into()],
        };
        let mut ctx = ToolContext::new(dir.clone());
        ctx.permission_mode = PermissionMode::WorkspaceWrite;
        let started = std::time::Instant::now();
        let out = tool.execute(json!({}), &ctx).await.unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        assert!(
            out["error"].as_str().unwrap_or("").contains("timed out"),
            "{out}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn browser_fetch_local_and_ssrf_block() {
        use axum::response::IntoResponse;
        async fn handler() -> impl IntoResponse {
            axum::response::Response::builder()
                .status(200)
                .header("content-type", "text/html")
                .body(axum::body::Body::from("<html><head><title>Test Page</title><script>evil()</script></head><body><h1>Hello</h1><p>visible text</p></body></html>"))
                .unwrap()
        }
        let app = axum::Router::new().route("/", axum::routing::get(handler));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let reg = default_registry();
        let dir = std::env::temp_dir().join(format!("zcode-browser-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ctx = ToolContext::new(dir.clone());
        ctx.permission_mode = PermissionMode::WorkspaceWrite;
        ctx.allow_private_network = true;
        let out = reg
            .execute(
                "browser_fetch",
                json!({"url": format!("http://{addr}/")}),
                &ctx,
            )
            .await
            .unwrap();
        assert_eq!(out["title"], "Test Page");
        assert!(out["text"].as_str().unwrap().contains("visible text"));
        assert!(!out["text"].as_str().unwrap().contains("evil"));
        // SSRF guard: loopback blocked when allow_private is false
        let mut ctx2 = ToolContext::new(dir.clone());
        ctx2.permission_mode = PermissionMode::WorkspaceWrite;
        let blocked = reg
            .execute(
                "browser_fetch",
                json!({"url": format!("http://{addr}/")}),
                &ctx2,
            )
            .await;
        assert!(
            blocked.is_err(),
            "loopback fetch should be blocked: {blocked:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn browser_fetch_redirect_revalidates() {
        use axum::response::IntoResponse;
        async fn target() -> impl IntoResponse {
            axum::response::Response::builder().status(200)
                .header("content-type", "text/html")
                .body(axum::body::Body::from("<html><head><title>Landed</title></head><body>redirect target text</body></html>"))
                .unwrap()
        }
        async fn redir() -> impl IntoResponse {
            axum::response::Response::builder()
                .status(302)
                .header("location", "/target")
                .body(axum::body::Body::empty())
                .unwrap()
        }
        async fn redir_file() -> impl IntoResponse {
            axum::response::Response::builder()
                .status(302)
                .header("location", "file:///etc/passwd")
                .body(axum::body::Body::empty())
                .unwrap()
        }
        let app = axum::Router::new()
            .route("/target", axum::routing::get(target))
            .route("/redir", axum::routing::get(redir))
            .route("/redir-file", axum::routing::get(redir_file));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let reg = default_registry();
        let dir = std::env::temp_dir().join(format!("zcode-browser-redir-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut ctx = ToolContext::new(dir.clone());
        ctx.permission_mode = PermissionMode::WorkspaceWrite;
        ctx.allow_private_network = true;
        let out = reg
            .execute(
                "browser_fetch",
                json!({"url": format!("http://{addr}/redir")}),
                &ctx,
            )
            .await
            .unwrap();
        assert_eq!(out["title"], "Landed");
        assert!(out["url"].as_str().unwrap().ends_with("/target"));
        let blocked = reg
            .execute(
                "browser_fetch",
                json!({"url": format!("http://{addr}/redir-file")}),
                &ctx,
            )
            .await;
        assert!(
            blocked.is_err(),
            "file:// redirect must be rejected: {blocked:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn computer_use_validates_and_gates_input() {
        let dir = std::env::temp_dir().join(format!("zcode-cu-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = ToolContext::new(dir.clone());
        let reg = default_registry();
        assert!(reg.names().iter().any(|n| n == "computer_use"));
        assert_eq!(
            super::classify_risk("computer_use", &json!({"op": "click"})).0,
            RiskLevel::High
        );
        // validation errors (before any desktop access)
        for (args, why) in [
            (json!({"op": "nope"}), "unknown op"),
            (json!({"op": "click", "x": 10}), "missing y"),
            (
                json!({"op": "click", "x": -1, "y": 10}),
                "negative coordinate",
            ),
            (
                json!({"op": "click", "x": 10, "y": 10, "button": "sideways"}),
                "bad button",
            ),
            (json!({"op": "type", "text": ""}), "empty type text"),
            (json!({"op": "key", "text": "hyperdrive"}), "unknown key"),
        ] {
            let err = reg.execute("computer_use", args, &ctx).await.unwrap_err();
            assert!(
                err.contains("computer_use")
                    || err.contains("key")
                    || err.contains("coordinate")
                    || err.contains("button")
                    || err.contains("type"),
                "{why}: {err}"
            );
        }
        // SendKeys combo tokens use ^/%/+/# prefixes, not literal "+"
        assert_eq!(key_token("ctrl+l").unwrap(), "^l");
        assert_eq!(key_token("ctrl+`").unwrap(), "^`");
        assert_eq!(key_token("alt+f4").unwrap(), "%{F4}");
        assert_eq!(key_token("shift+tab").unwrap(), "+{TAB}");
        assert_eq!(key_token("enter").unwrap(), "{ENTER}");
        assert!(key_token("ctrl+hyperdrive").is_err());
        // valid input op in Ask mode without an approver must be gated, never executed
        let err = reg
            .execute("computer_use", json!({"op": "click", "x": 1, "y": 1}), &ctx)
            .await
            .unwrap_err();
        assert!(
            err.contains("requires approval") || err.contains("denied"),
            "gating: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
