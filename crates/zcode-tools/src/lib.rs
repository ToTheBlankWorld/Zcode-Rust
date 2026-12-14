use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use zcode_core::{CoreError, PermissionMode, Result, ToolSpec};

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

#[derive(Clone)]
pub struct ToolContext {
    pub workspace: PathBuf,
    pub permission_mode: PermissionMode,
    pub approved_tools: HashSet<String>,
    pub timeout_secs: u64,
    pub cancel: CancelToken,
}
impl ToolContext {
    pub fn new(workspace: PathBuf) -> Self {
        Self {
            workspace,
            permission_mode: PermissionMode::Ask,
            approved_tools: HashSet::new(),
            timeout_secs: 120,
            cancel: CancelToken::new(),
        }
    }
    pub fn require_write(&self, tool: &str) -> Result<()> {
        if self.approved_tools.contains(tool) {
            return Ok(());
        }
        if self.permission_mode.allows_write() {
            return Ok(());
        }
        Err(CoreError::PermissionDenied(format!("tool '{tool}' requires write permission (mode={:?}); approve it or set workspace_write", self.permission_mode)))
    }
    pub fn require_bash(&self, tool: &str) -> Result<()> {
        self.require_write(tool)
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
        ctx.require_write("write_file")?;
        let rel = arg_str(&args, "path")?;
        let content = arg_str(&args, "content")?;
        let path = confine_path(&ctx.workspace, &rel)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        // atomic write via temp file in same dir
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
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
        ctx.require_write("edit_file")?;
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
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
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
    "Find files matching a simple glob pattern (supports '*') relative to workspace.",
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
        ctx.cancel.check()?; ctx.require_bash("bash")?;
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

simple_tool!(GitTool, "git", "Run a git read-only inspection command: git_status, git_log, git_diff, git_branch selected by 'op'. Read-only ops allowed in ask mode.",
    obj_schema(json!({"op":{"type":"string","enum":["status","log","diff","branch"]},"args":{"type":"string"}}), &["op"]), args, ctx, {
        ctx.cancel.check()?; ctx.require_read()?;
        let op = arg_str(&args, "op")?;
        let extra = arg_opt(&args, "args").unwrap_or_default();
        let git_args: Vec<String> = match op.as_str() {
            "status" => vec!["status".into(), "--short".into(), "--branch".into()],
            "log" => { let mut v = vec!["log".into(), "--oneline".into(), "-20".into()]; if !extra.is_empty() { v.push(extra); } v }
            "diff" => { let mut v = vec!["diff".into(), "--stat".into()]; if !extra.is_empty() { v.push(extra); } v }
            "branch" => vec!["branch".into(), "-a".into()],
            _ => return Err(CoreError::InvalidInput(format!("unknown git op '{op}'"))),
        };
        let ws = std::fs::canonicalize(&ctx.workspace)?;
        let out = tokio::time::timeout(std::time::Duration::from_secs(30), tokio::process::Command::new("git").args(&git_args).current_dir(&ws).output()).await
            .map_err(|_| CoreError::Timeout("git timed out".into()))?.map_err(|e| CoreError::Tool(format!("git not available: {e}")))?;
        Ok(json!({"op": op, "exit_code": out.status.code(), "stdout": truncate(&String::from_utf8_lossy(&out.stdout), 32_768), "stderr": truncate(&String::from_utf8_lossy(&out.stderr), 8_192)}))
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
fn glob_match(pattern: &str, path: &str) -> bool {
    // convert glob with * to simple recursive wildcard match on chars
    let (p, s): (Vec<char>, Vec<char>) = (pattern.chars().collect(), path.chars().collect());
    fn inner(p: &[char], s: &[char]) -> bool {
        if p.is_empty() {
            return s.is_empty();
        }
        if p[0] == '*' {
            for i in 0..=s.len() {
                if inner(&p[1..], &s[i..]) {
                    return true;
                }
            }
            false
        } else if p[0] == '?' {
            !s.is_empty() && inner(&p[1..], &s[1..])
        } else {
            !s.is_empty() && p[0] == s[0] && inner(&p[1..], &s[1..])
        }
    }
    inner(&p, &s)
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

#[derive(Default)]
pub struct ToolRegistry {
    tools: HashMap<String, Arc<dyn Tool>>,
}
impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register(&mut self, t: Arc<dyn Tool>) {
        self.tools.insert(t.name().to_string(), t);
    }
    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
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
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn write_and_read_confined() {
        let dir = std::env::temp_dir().join(format!("zcode-tools-test-{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("zcode-edit-test-{}", std::process::id()));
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
}
