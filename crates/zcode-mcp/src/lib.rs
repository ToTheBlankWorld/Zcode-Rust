//! Minimal Model Context Protocol (MCP) client over stdio transport.
//!
//! Protocol: newline-delimited JSON-RPC 2.0. Lifecycle implemented:
//! `initialize` -> `notifications/initialized` -> `tools/list` / `tools/call`.
//! Server stderr is captured for diagnostics. External schemas/results are
//! treated as untrusted (validated/sanitized before exposure as tools).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{oneshot, Mutex};
use zcode_core::CoreError;

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";

#[derive(Debug, thiserror::Error)]
pub enum McpError {
    #[error("mcp transport error: {0}")]
    Transport(String),
    #[error("mcp protocol error: {0}")]
    Protocol(String),
    #[error("mcp server error: {0}")]
    Server(String),
    #[error("mcp timeout")]
    Timeout,
}
impl From<McpError> for CoreError {
    fn from(e: McpError) -> Self {
        CoreError::Other(e.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}
fn default_true() -> bool {
    true
}
impl McpServerConfig {
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("server name must not be empty".into());
        }
        if self.command.trim().is_empty() {
            return Err("server command must not be empty".into());
        }
        if self
            .name
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
        {
            return Err("server name may only contain letters, digits, '-', '_' and '.'".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_schema")]
    pub input_schema: Value,
    #[serde(default)]
    pub server: String,
}
fn default_schema() -> Value {
    json!({"type": "object"})
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpCallResult {
    pub content: Vec<Value>,
    #[serde(default)]
    pub is_error: bool,
}
impl McpCallResult {
    pub fn text(&self) -> String {
        let mut out = Vec::new();
        for c in &self.content {
            match c.get("type").and_then(|t| t.as_str()) {
                Some("text") => out.push(
                    c.get("text")
                        .and_then(|t| t.as_str())
                        .unwrap_or("")
                        .to_string(),
                ),
                Some("image") => out.push("[image content omitted]".into()),
                _ => out.push(c.to_string()),
            }
        }
        out.join("\n")
    }
}

type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<std::result::Result<Value, String>>>>>;

pub struct McpClient {
    name: String,
    child: Arc<Mutex<Child>>,
    writer: Arc<Mutex<tokio::process::ChildStdin>>,
    pending: PendingMap,
    next_id: Arc<std::sync::atomic::AtomicU64>,
    tools: Arc<Mutex<Vec<McpToolDef>>>,
    server_info: Arc<Mutex<Value>>,
    stderr_log: Arc<Mutex<Vec<String>>>,
    alive: Arc<std::sync::atomic::AtomicBool>,
    timeout_secs: u64,
}
impl McpClient {
    pub async fn spawn(
        cfg: &McpServerConfig,
        timeout_secs: u64,
    ) -> std::result::Result<Self, McpError> {
        cfg.validate().map_err(McpError::Protocol)?;
        let mut cmd = Command::new(&cfg.command);
        cmd.args(&cfg.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for (k, v) in &cfg.env {
            cmd.env(k, v);
        }
        if let Some(cwd) = &cfg.cwd {
            cmd.current_dir(cwd);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| McpError::Transport(format!("failed to spawn '{}': {e}", cfg.command)))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpError::Transport("no stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpError::Transport("no stdout".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| McpError::Transport("no stderr".into()))?;
        let pending: PendingMap = Default::default();
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let stderr_log: Arc<Mutex<Vec<String>>> = Default::default();
        {
            let mut lines = BufReader::new(stderr).lines();
            let log = stderr_log.clone();
            tokio::spawn(async move {
                while let Ok(Some(line)) = lines.next_line().await {
                    let mut v = log.lock().await;
                    if v.len() > 200 {
                        v.remove(0);
                    }
                    v.push(line);
                }
            });
        }
        {
            let pending2 = pending.clone();
            let alive2 = alive.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let line = line.trim().to_string();
                    if line.is_empty() {
                        continue;
                    }
                    let Ok(v) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if let Some(id) = v.get("id").and_then(|x| x.as_u64()) {
                        let sender = pending2.lock().await.remove(&id);
                        if let Some(tx) = sender {
                            if let Some(err) = v.get("error") {
                                let _ = tx.send(Err(err.to_string()));
                            } else {
                                let _ =
                                    tx.send(Ok(v.get("result").cloned().unwrap_or(Value::Null)));
                            }
                        }
                    }
                    // notifications / server requests are ignored (logged by omission)
                }
                alive2.store(false, std::sync::atomic::Ordering::SeqCst);
                let mut map = pending2.lock().await;
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err("mcp server exited".into()));
                }
            });
        }
        let client = Self {
            name: cfg.name.clone(),
            child: Arc::new(Mutex::new(child)),
            writer: Arc::new(Mutex::new(stdin)),
            pending,
            next_id: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            tools: Default::default(),
            server_info: Default::default(),
            stderr_log,
            alive,
            timeout_secs,
        };
        // initialize handshake
        let init = client
            .request(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "zcode-rust", "version": env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        *client.server_info.lock().await = init;
        client
            .notify("notifications/initialized", json!({}))
            .await?;
        Ok(client)
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn is_alive(&self) -> bool {
        self.alive.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub async fn server_info(&self) -> Value {
        self.server_info.lock().await.clone()
    }
    pub async fn stderr_tail(&self) -> Vec<String> {
        self.stderr_log.lock().await.clone()
    }
    pub async fn shutdown(&self) {
        self.alive.store(false, std::sync::atomic::Ordering::SeqCst);
        let mut child = self.child.lock().await;
        let _ = child.kill().await;
    }
    async fn notify(&self, method: &str, params: Value) -> std::result::Result<(), McpError> {
        let msg = json!({"jsonrpc": "2.0", "method": method, "params": params});
        self.write_line(&msg).await
    }
    async fn write_line(&self, msg: &Value) -> std::result::Result<(), McpError> {
        let mut line = serde_json::to_string(msg).map_err(|e| McpError::Protocol(e.to_string()))?;
        line.push('\n');
        let mut w = self.writer.lock().await;
        w.write_all(line.as_bytes())
            .await
            .map_err(|e| McpError::Transport(e.to_string()))?;
        w.flush()
            .await
            .map_err(|e| McpError::Transport(e.to_string()))?;
        Ok(())
    }
    pub async fn request(
        &self,
        method: &str,
        params: Value,
    ) -> std::result::Result<Value, McpError> {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if let Err(e) = self.write_line(&msg).await {
            self.pending.lock().await.remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(std::time::Duration::from_secs(self.timeout_secs), rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(McpError::Server(e)),
            Ok(Err(_)) => Err(McpError::Transport("response channel closed".into())),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(McpError::Timeout)
            }
        }
    }
    pub async fn list_tools(&self) -> std::result::Result<Vec<McpToolDef>, McpError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut params = json!({});
            if let Some(c) = &cursor {
                params["cursor"] = Value::String(c.clone());
            }
            let resp = self.request("tools/list", params).await?;
            let Some(tools) = resp.get("tools").and_then(|t| t.as_array()) else {
                return Err(McpError::Protocol(
                    "tools/list response missing 'tools' array".into(),
                ));
            };
            for t in tools {
                let name = t
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if name.is_empty() {
                    continue;
                }
                all.push(McpToolDef {
                    name,
                    description: t
                        .get("description")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    input_schema: t.get("inputSchema").cloned().unwrap_or_else(default_schema),
                    server: self.name.clone(),
                });
            }
            cursor = resp
                .get("nextCursor")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            if cursor.is_none() {
                break;
            }
        }
        *self.tools.lock().await = all.clone();
        Ok(all)
    }
    pub async fn cached_tools(&self) -> Vec<McpToolDef> {
        self.tools.lock().await.clone()
    }
    pub async fn call_tool(
        &self,
        tool: &str,
        arguments: Value,
    ) -> std::result::Result<McpCallResult, McpError> {
        let resp = self
            .request("tools/call", json!({"name": tool, "arguments": arguments}))
            .await?;
        let content = resp
            .get("content")
            .and_then(|c| c.as_array())
            .cloned()
            .unwrap_or_default();
        let is_error = resp
            .get("isError")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        Ok(McpCallResult { content, is_error })
    }
    pub async fn ping(&self) -> std::result::Result<(), McpError> {
        self.request("ping", json!({})).await?;
        Ok(())
    }
}

/// Owns all configured MCP server connections. Servers are spawned lazily
/// on first tool discovery and killed on removal/shutdown.
#[derive(Default)]
pub struct McpManager {
    clients: Arc<Mutex<HashMap<String, Arc<McpClient>>>>,
    configs: Arc<Mutex<HashMap<String, McpServerConfig>>>,
    timeout_secs: u64,
}
impl McpManager {
    pub fn new(timeout_secs: u64) -> Self {
        Self {
            timeout_secs,
            ..Default::default()
        }
    }
    pub async fn upsert_config(&self, cfg: McpServerConfig) -> std::result::Result<(), String> {
        cfg.validate()?;
        self.configs.lock().await.insert(cfg.name.clone(), cfg);
        Ok(())
    }
    pub async fn remove_config(&self, name: &str) -> bool {
        let existed = self.configs.lock().await.remove(name).is_some();
        if let Some(client) = self.clients.lock().await.remove(name) {
            client.shutdown().await;
        }
        existed
    }
    pub async fn set_enabled(&self, name: &str, enabled: bool) -> bool {
        let mut map = self.configs.lock().await;
        match map.get_mut(name) {
            Some(c) => {
                c.enabled = enabled;
                true
            }
            None => false,
        }
    }
    pub async fn configs(&self) -> Vec<McpServerConfig> {
        let mut v: Vec<McpServerConfig> = self.configs.lock().await.values().cloned().collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }
    pub async fn client(&self, name: &str) -> std::result::Result<Arc<McpClient>, McpError> {
        if let Some(c) = self.clients.lock().await.get(name) {
            if c.is_alive() {
                return Ok(c.clone());
            }
        }
        let cfg = self
            .configs
            .lock()
            .await
            .get(name)
            .cloned()
            .ok_or_else(|| McpError::Protocol(format!("unknown mcp server '{name}'")))?;
        if !cfg.enabled {
            return Err(McpError::Protocol(format!(
                "mcp server '{name}' is disabled"
            )));
        }
        let client = Arc::new(McpClient::spawn(&cfg, self.timeout_secs).await?);
        self.clients
            .lock()
            .await
            .insert(name.to_string(), client.clone());
        Ok(client)
    }
    pub async fn is_connected(&self, name: &str) -> bool {
        match self.clients.lock().await.get(name) {
            Some(c) => c.is_alive(),
            None => false,
        }
    }
    pub async fn disconnect(&self, name: &str) -> bool {
        match self.clients.lock().await.remove(name) {
            Some(c) => {
                c.shutdown().await;
                true
            }
            None => false,
        }
    }
    pub async fn shutdown_all(&self) {
        let mut map = self.clients.lock().await;
        for (_, c) in map.drain() {
            c.shutdown().await;
        }
    }
    /// Discover tools across all enabled servers. Per-server failures are
    /// collected as diagnostics instead of failing the whole call.
    pub async fn discover_all(&self) -> (Vec<McpToolDef>, Vec<String>) {
        let mut all = Vec::new();
        let mut errors = Vec::new();
        for cfg in self.configs().await {
            if !cfg.enabled {
                continue;
            }
            match self.client(&cfg.name).await {
                Ok(c) => match c.list_tools().await {
                    Ok(mut tools) => all.append(&mut tools),
                    Err(e) => errors.push(format!("{}: tools/list failed: {e}", cfg.name)),
                },
                Err(e) => errors.push(format!("{}: connect failed: {e}", cfg.name)),
            }
        }
        (all, errors)
    }
    pub async fn call(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
    ) -> std::result::Result<McpCallResult, McpError> {
        let client = self.client(server).await?;
        client.call_tool(tool, arguments).await
    }
}

pub fn default_configs_from_settings(settings: &HashMap<String, Value>) -> Vec<McpServerConfig> {
    match settings.get("mcp_servers") {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect(),
        _ => Vec::new(),
    }
}

/// Scan the same config locations the original uses:
/// `<workspace>/.zcode/config.json` key `mcp.servers` and
/// `<workspace>/.agents/mcp.json` key `mcpServers` (also user-level dirs).
pub fn load_configs_from_dirs(dirs: &[std::path::PathBuf]) -> Vec<McpServerConfig> {
    let mut out: Vec<McpServerConfig> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        for (file, key) in [
            (".zcode/config.json", "mcp.servers"),
            (".agents/mcp.json", "mcpServers"),
        ] {
            let path = dir.join(file);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let Some(servers) = v.get(key).and_then(|x| x.as_object()) else {
                continue;
            };
            for (name, cfgv) in servers {
                if !seen.insert(name.clone()) {
                    continue;
                }
                let mut cfg = McpServerConfig {
                    name: name.clone(),
                    command: cfgv
                        .get("command")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .into(),
                    args: cfgv
                        .get("args")
                        .and_then(|x| x.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default(),
                    env: cfgv
                        .get("env")
                        .and_then(|x| x.as_object())
                        .map(|o| {
                            o.iter()
                                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                                .collect()
                        })
                        .unwrap_or_default(),
                    enabled: cfgv
                        .get("enabled")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(true),
                    cwd: None,
                };
                if cfg.command.is_empty() {
                    continue;
                }
                cfg.name = name.clone();
                out.push(cfg);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_validation() {
        let ok = McpServerConfig {
            name: "fs".into(),
            command: "python3".into(),
            args: vec![],
            env: Default::default(),
            enabled: true,
            cwd: None,
        };
        assert!(ok.validate().is_ok());
        let bad = McpServerConfig {
            name: "bad name!".into(),
            command: "x".into(),
            ..ok.clone()
        };
        assert!(bad.validate().is_err());
    }
    #[test]
    fn loads_original_style_configs() {
        let dir = std::env::temp_dir().join(format!("zcode-mcp-cfg-{}", std::process::id()));
        let agents = dir.join(".agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(
            agents.join("mcp.json"),
            r#"{"mcpServers":{"echo":{"command":"python3","args":["-m","x"],"enabled":false}}}"#,
        )
        .unwrap();
        let cfgs = load_configs_from_dirs(std::slice::from_ref(&dir));
        assert_eq!(cfgs.len(), 1);
        assert_eq!(cfgs[0].name, "echo");
        assert!(!cfgs[0].enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn stdio_handshake_list_and_call() {
        let script = std::env::temp_dir().join(format!("zcode-fake-mcp-{}.py", std::process::id()));
        std::fs::write(&script, FAKE_MCP_PY).unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let cfg = McpServerConfig {
            name: "fake".into(),
            command: python.into(),
            args: vec![script.to_string_lossy().to_string()],
            env: Default::default(),
            enabled: true,
            cwd: None,
        };
        let client = McpClient::spawn(&cfg, 10).await.unwrap();
        assert!(client.is_alive());
        let info = client.server_info().await;
        assert_eq!(
            info.pointer("/serverInfo/name").and_then(|v| v.as_str()),
            Some("fake-mcp")
        );
        let tools = client.list_tools().await.unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name, "echo");
        let result = client
            .call_tool("echo", json!({"text": "hello-mcp"}))
            .await
            .unwrap();
        assert!(!result.is_error);
        assert!(result.text().contains("echo:hello-mcp"));
        let bad = client.call_tool("missing_tool", json!({})).await.unwrap();
        assert!(bad.is_error);
        client.shutdown().await;
        let _ = std::fs::remove_file(&script);
    }
    #[tokio::test]
    async fn manager_discover_call_disconnect() {
        let script =
            std::env::temp_dir().join(format!("zcode-fake-mcp-mgr-{}.py", std::process::id()));
        std::fs::write(&script, FAKE_MCP_PY).unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let mgr = McpManager::new(10);
        mgr.upsert_config(McpServerConfig {
            name: "fake".into(),
            command: python.into(),
            args: vec![script.to_string_lossy().to_string()],
            env: Default::default(),
            enabled: true,
            cwd: None,
        })
        .await
        .unwrap();
        let (tools, errors) = mgr.discover_all().await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(tools.len(), 2);
        let result = mgr
            .call("fake", "add", json!({"a": 2, "b": 3}))
            .await
            .unwrap();
        assert!(result.text().contains("5"));
        assert!(mgr.is_connected("fake").await);
        assert!(mgr.disconnect("fake").await);
        assert!(!mgr.is_connected("fake").await);
        // disabled server is skipped by discovery
        mgr.set_enabled("fake", false).await;
        let (tools2, _errors2) = mgr.discover_all().await;
        assert!(tools2.is_empty());
        let _ = std::fs::remove_file(&script);
    }
    pub const FAKE_MCP_PY: &str = r#"
import sys, json
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    msg = json.loads(line)
    method = msg.get("method"); mid = msg.get("id")
    if method == "initialize":
        send({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake-mcp","version":"1.0"}}})
    elif method == "tools/list":
        send({"jsonrpc":"2.0","id":mid,"result":{"tools":[
            {"name":"echo","description":"echo text back","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}},
            {"name":"add","description":"add numbers","inputSchema":{"type":"object"}}]}})
    elif method == "tools/call":
        params = msg.get("params", {}); name = params.get("name"); args = params.get("arguments", {})
        if name == "echo":
            send({"jsonrpc":"2.0","id":mid,"result":{"content":[{"type":"text","text":"echo:" + str(args.get("text",""))}],"isError":False}})
        elif name == "add":
            send({"jsonrpc":"2.0","id":mid,"result":{"content":[{"type":"text","text":str(args.get("a",0)+args.get("b",0))}],"isError":False}})
        else:
            send({"jsonrpc":"2.0","id":mid,"result":{"content":[{"type":"text","text":"unknown tool"}],"isError":True}})
    elif method == "ping":
        send({"jsonrpc":"2.0","id":mid,"result":{}})
"#;
}
