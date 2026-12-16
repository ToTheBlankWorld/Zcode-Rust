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
    #[serde(default)]
    pub command: String,
    /// "stdio" (default) or "http" (Streamable HTTP).
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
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
fn default_transport() -> String {
    "stdio".into()
}
impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: String::new(),
            transport: default_transport(),
            url: None,
            headers: Default::default(),
            args: Vec::new(),
            env: Default::default(),
            enabled: true,
            cwd: None,
        }
    }
}
pub fn validate_mcp_url(url: &str) -> std::result::Result<(), String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("mcp http url must start with http:// or https://".into());
    }
    if lower.contains('@')
        && lower
            .split('@')
            .next()
            .map(|pre| pre.contains("://"))
            .unwrap_or(false)
    {
        // userinfo in URL (embedded credentials) is rejected
        let after_scheme = lower.split("://").nth(1).unwrap_or("");
        if after_scheme.contains('@') {
            return Err("mcp http url must not embed credentials".into());
        }
    }
    if lower.contains("169.254.169.254") || lower.contains("metadata.google.internal") {
        return Err("mcp http url must not point at cloud metadata endpoints".into());
    }
    Ok(())
}
impl McpServerConfig {
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("server name must not be empty".into());
        }
        match self.transport.as_str() {
            "stdio" => {
                if self.command.trim().is_empty() {
                    return Err("server command must not be empty for stdio transport".into());
                }
            }
            "http" => {
                let url = self
                    .url
                    .as_deref()
                    .ok_or("server url is required for http transport")?;
                validate_mcp_url(url)?;
            }
            other => {
                return Err(format!(
                    "unknown mcp transport '{other}' (expected stdio|http)"
                ))
            }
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
pub struct McpPromptDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub server: String,
    /// Declared prompt arguments (raw MCP objects: name/description/required).
    #[serde(default)]
    pub arguments: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpResourceDef {
    pub uri: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub server: String,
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

/// Transport-agnostic MCP service surface (stdio and Streamable HTTP).
#[async_trait::async_trait]
pub trait McpService: Send + Sync {
    fn name(&self) -> &str;
    fn is_alive(&self) -> bool;
    async fn server_info(&self) -> Value;
    async fn stderr_tail(&self) -> Vec<String>;
    async fn shutdown(&self);
    async fn list_tools(&self) -> std::result::Result<Vec<McpToolDef>, McpError>;
    /// MCP prompts (template messages). Default: unsupported (empty list).
    async fn list_prompts(&self) -> std::result::Result<Vec<McpPromptDef>, McpError> {
        Ok(vec![])
    }
    async fn get_prompt(
        &self,
        _name: &str,
        _arguments: Value,
    ) -> std::result::Result<Value, McpError> {
        Err(McpError::Protocol(
            "prompts not supported by this server".into(),
        ))
    }
    /// MCP resources. Default: unsupported (empty list).
    async fn list_resources(&self) -> std::result::Result<Vec<McpResourceDef>, McpError> {
        Ok(vec![])
    }
    async fn read_resource(&self, _uri: &str) -> std::result::Result<Value, McpError> {
        Err(McpError::Protocol(
            "resources not supported by this server".into(),
        ))
    }
    async fn call_tool(
        &self,
        tool: &str,
        arguments: Value,
    ) -> std::result::Result<McpCallResult, McpError>;
    async fn ping(&self) -> std::result::Result<(), McpError>;
}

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
    pub async fn list_prompts(&self) -> std::result::Result<Vec<McpPromptDef>, McpError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut params = json!({});
            if let Some(c) = &cursor {
                params["cursor"] = Value::String(c.clone());
            }
            let resp = self.request("prompts/list", params).await?;
            let Some(prompts) = resp.get("prompts").and_then(|p| p.as_array()) else {
                return Err(McpError::Protocol(
                    "prompts/list response missing 'prompts' array".into(),
                ));
            };
            for p in prompts {
                let name = p
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if name.is_empty() {
                    continue;
                }
                all.push(McpPromptDef {
                    name,
                    description: p
                        .get("description")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    server: self.name.clone(),
                    arguments: p
                        .get("arguments")
                        .and_then(|x| x.as_array())
                        .cloned()
                        .unwrap_or_default(),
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
        Ok(all)
    }
    pub async fn get_prompt(
        &self,
        name: &str,
        arguments: Value,
    ) -> std::result::Result<Value, McpError> {
        self.request("prompts/get", json!({"name": name, "arguments": arguments}))
            .await
    }
    pub async fn list_resources(&self) -> std::result::Result<Vec<McpResourceDef>, McpError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut params = json!({});
            if let Some(c) = &cursor {
                params["cursor"] = Value::String(c.clone());
            }
            let resp = self.request("resources/list", params).await?;
            let Some(resources) = resp.get("resources").and_then(|r| r.as_array()) else {
                return Err(McpError::Protocol(
                    "resources/list response missing 'resources' array".into(),
                ));
            };
            for r in resources {
                let uri = r.get("uri").and_then(|x| x.as_str()).unwrap_or("");
                if uri.is_empty() {
                    continue;
                }
                all.push(McpResourceDef {
                    uri: uri.to_string(),
                    name: r
                        .get("name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    description: r
                        .get("description")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    mime_type: r
                        .get("mimeType")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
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
        Ok(all)
    }
    pub async fn read_resource(&self, uri: &str) -> std::result::Result<Value, McpError> {
        self.request("resources/read", json!({"uri": uri})).await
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

/// Streamable HTTP MCP client: single POST endpoint, JSON-RPC messages,
/// `Mcp-Session-Id` header captured from the initialize response and sent
/// on subsequent requests. Responses may be plain JSON or an SSE stream
/// (`data:` lines; the matching response id wins).
pub struct HttpMcpClient {
    name: String,
    url: String,
    headers: HashMap<String, String>,
    client: reqwest::Client,
    session_id: Arc<Mutex<Option<String>>>,
    server_info: Arc<Mutex<Value>>,
    tools: Arc<Mutex<Vec<McpToolDef>>>,
    next_id: Arc<std::sync::atomic::AtomicU64>,
    alive: Arc<std::sync::atomic::AtomicBool>,
    timeout_secs: u64,
}
impl HttpMcpClient {
    pub async fn spawn(
        cfg: &McpServerConfig,
        timeout_secs: u64,
    ) -> std::result::Result<Self, McpError> {
        cfg.validate().map_err(McpError::Protocol)?;
        let url = cfg.url.clone().unwrap_or_default();
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_secs.max(1)))
            .build()
            .map_err(|e| McpError::Transport(e.to_string()))?;
        let me = Self {
            name: cfg.name.clone(),
            url,
            headers: cfg.headers.clone(),
            client,
            session_id: Default::default(),
            server_info: Default::default(),
            tools: Default::default(),
            next_id: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            alive: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            timeout_secs,
        };
        let init = me
            .request(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "zcode-rust", "version": env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        *me.server_info.lock().await = init;
        let _ = me.notify("notifications/initialized", json!({})).await;
        Ok(me)
    }
    async fn notify(&self, method: &str, params: Value) -> std::result::Result<(), McpError> {
        let msg = json!({"jsonrpc": "2.0", "method": method, "params": params});
        let resp = self.post(&msg).await?;
        let _ = resp.text().await;
        Ok(())
    }
    async fn post(&self, msg: &Value) -> std::result::Result<reqwest::Response, McpError> {
        let mut req = self
            .client
            .post(&self.url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .json(msg);
        for (k, v) in &self.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(sid) = self.session_id.lock().await.clone() {
            req = req.header("mcp-session-id", sid);
        }
        req.send()
            .await
            .map_err(|e| McpError::Transport(e.to_string()))
    }
    pub async fn request(
        &self,
        method: &str,
        params: Value,
    ) -> std::result::Result<Value, McpError> {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let resp = self.post(&msg).await?;
        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *self.session_id.lock().await = Some(sid.to_string());
        }
        let status = resp.status();
        let ctype = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = tokio::time::timeout(
            std::time::Duration::from_secs(self.timeout_secs),
            resp.text(),
        )
        .await
        .map_err(|_| McpError::Timeout)?
        .map_err(|e| McpError::Transport(e.to_string()))?;
        if !status.is_success() {
            return Err(McpError::Server(format!("http {status}: {body}")));
        }
        parse_rpc_body(&body, &ctype, id)
    }
}
fn parse_rpc_body(body: &str, ctype: &str, want_id: u64) -> std::result::Result<Value, McpError> {
    if ctype.contains("text/event-stream") || body.trim_start().starts_with("data:") {
        let mut fallback: Option<Value> = None;
        for line in body.lines() {
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(data.trim()) else {
                continue;
            };
            if v.get("id").and_then(|x| x.as_u64()) == Some(want_id) {
                return rpc_result(v, want_id);
            }
            fallback = Some(v);
        }
        match fallback {
            Some(v) => rpc_result(v, want_id),
            None => Err(McpError::Protocol(
                "no JSON-RPC response in SSE stream".into(),
            )),
        }
    } else {
        let v: Value = serde_json::from_str(body)
            .map_err(|e| McpError::Protocol(format!("invalid JSON response: {e}")))?;
        rpc_result(v, want_id)
    }
}
fn rpc_result(v: Value, _id: u64) -> std::result::Result<Value, McpError> {
    if let Some(err) = v.get("error") {
        return Err(McpError::Server(err.to_string()));
    }
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

#[async_trait::async_trait]
impl McpService for McpClient {
    fn name(&self) -> &str {
        McpClient::name(self)
    }
    fn is_alive(&self) -> bool {
        McpClient::is_alive(self)
    }
    async fn server_info(&self) -> Value {
        McpClient::server_info(self).await
    }
    async fn stderr_tail(&self) -> Vec<String> {
        McpClient::stderr_tail(self).await
    }
    async fn shutdown(&self) {
        McpClient::shutdown(self).await
    }
    async fn list_tools(&self) -> std::result::Result<Vec<McpToolDef>, McpError> {
        McpClient::list_tools(self).await
    }
    async fn list_prompts(&self) -> std::result::Result<Vec<McpPromptDef>, McpError> {
        McpClient::list_prompts(self).await
    }
    async fn get_prompt(
        &self,
        name: &str,
        arguments: Value,
    ) -> std::result::Result<Value, McpError> {
        McpClient::get_prompt(self, name, arguments).await
    }
    async fn list_resources(&self) -> std::result::Result<Vec<McpResourceDef>, McpError> {
        McpClient::list_resources(self).await
    }
    async fn read_resource(&self, uri: &str) -> std::result::Result<Value, McpError> {
        McpClient::read_resource(self, uri).await
    }
    async fn call_tool(
        &self,
        tool: &str,
        arguments: Value,
    ) -> std::result::Result<McpCallResult, McpError> {
        McpClient::call_tool(self, tool, arguments).await
    }
    async fn ping(&self) -> std::result::Result<(), McpError> {
        McpClient::ping(self).await
    }
}

#[async_trait::async_trait]
impl McpService for HttpMcpClient {
    fn name(&self) -> &str {
        &self.name
    }
    fn is_alive(&self) -> bool {
        self.alive.load(std::sync::atomic::Ordering::SeqCst)
    }
    async fn server_info(&self) -> Value {
        self.server_info.lock().await.clone()
    }
    async fn stderr_tail(&self) -> Vec<String> {
        vec![]
    }
    async fn shutdown(&self) {
        self.alive.store(false, std::sync::atomic::Ordering::SeqCst);
    }
    async fn list_tools(&self) -> std::result::Result<Vec<McpToolDef>, McpError> {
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
    async fn list_prompts(&self) -> std::result::Result<Vec<McpPromptDef>, McpError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut params = json!({});
            if let Some(c) = &cursor {
                params["cursor"] = Value::String(c.clone());
            }
            let resp = self.request("prompts/list", params).await?;
            let Some(prompts) = resp.get("prompts").and_then(|p| p.as_array()) else {
                return Err(McpError::Protocol(
                    "prompts/list response missing 'prompts' array".into(),
                ));
            };
            for p in prompts {
                let name = p
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if name.is_empty() {
                    continue;
                }
                all.push(McpPromptDef {
                    name,
                    description: p
                        .get("description")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    server: self.name.clone(),
                    arguments: p
                        .get("arguments")
                        .and_then(|x| x.as_array())
                        .cloned()
                        .unwrap_or_default(),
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
        Ok(all)
    }
    async fn get_prompt(
        &self,
        name: &str,
        arguments: Value,
    ) -> std::result::Result<Value, McpError> {
        self.request("prompts/get", json!({"name": name, "arguments": arguments}))
            .await
    }
    async fn list_resources(&self) -> std::result::Result<Vec<McpResourceDef>, McpError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut params = json!({});
            if let Some(c) = &cursor {
                params["cursor"] = Value::String(c.clone());
            }
            let resp = self.request("resources/list", params).await?;
            let Some(resources) = resp.get("resources").and_then(|r| r.as_array()) else {
                return Err(McpError::Protocol(
                    "resources/list response missing 'resources' array".into(),
                ));
            };
            for r in resources {
                let uri = r.get("uri").and_then(|x| x.as_str()).unwrap_or("");
                if uri.is_empty() {
                    continue;
                }
                all.push(McpResourceDef {
                    uri: uri.to_string(),
                    name: r
                        .get("name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    description: r
                        .get("description")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    mime_type: r
                        .get("mimeType")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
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
        Ok(all)
    }
    async fn read_resource(&self, uri: &str) -> std::result::Result<Value, McpError> {
        self.request("resources/read", json!({"uri": uri})).await
    }
    async fn call_tool(
        &self,
        tool: &str,
        arguments: Value,
    ) -> std::result::Result<McpCallResult, McpError> {
        let resp = self
            .request("tools/call", json!({"name": tool, "arguments": arguments}))
            .await?;
        Ok(McpCallResult {
            content: resp
                .get("content")
                .and_then(|c| c.as_array())
                .cloned()
                .unwrap_or_default(),
            is_error: resp
                .get("isError")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
        })
    }
    async fn ping(&self) -> std::result::Result<(), McpError> {
        self.request("ping", json!({})).await?;
        Ok(())
    }
}

type ToolCache = HashMap<String, (std::time::Instant, Vec<McpToolDef>)>;

/// Owns all configured MCP server connections. Servers are spawned lazily
/// on first tool discovery and killed on removal/shutdown.
#[derive(Default)]
pub struct McpManager {
    clients: Arc<Mutex<HashMap<String, Arc<dyn McpService>>>>,
    configs: Arc<Mutex<HashMap<String, McpServerConfig>>>,
    /// Per-server tools/list cache with a short TTL: chat turns refresh MCP
    /// tools before every request, and a live round-trip per server per turn
    /// is wasteful when tool sets effectively never change mid-session.
    tool_cache: Arc<Mutex<ToolCache>>,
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
        self.tool_cache.lock().await.remove(&cfg.name);
        self.configs.lock().await.insert(cfg.name.clone(), cfg);
        Ok(())
    }
    pub async fn remove_config(&self, name: &str) -> bool {
        self.tool_cache.lock().await.remove(name);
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
    pub async fn client(&self, name: &str) -> std::result::Result<Arc<dyn McpService>, McpError> {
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
        let client: Arc<dyn McpService> = if cfg.transport == "http" {
            Arc::new(HttpMcpClient::spawn(&cfg, self.timeout_secs).await?)
        } else {
            Arc::new(McpClient::spawn(&cfg, self.timeout_secs).await?)
        };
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
        self.tool_cache.lock().await.remove(name);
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
        const TTL: std::time::Duration = std::time::Duration::from_secs(30);
        let mut all = Vec::new();
        let mut errors = Vec::new();
        for cfg in self.configs().await {
            if !cfg.enabled {
                continue;
            }
            if let Some((at, tools)) = self.tool_cache.lock().await.get(&cfg.name) {
                if at.elapsed() < TTL {
                    all.extend(tools.iter().cloned());
                    continue;
                }
            }
            match self.client(&cfg.name).await {
                Ok(c) => match c.list_tools().await {
                    Ok(tools) => {
                        self.tool_cache
                            .lock()
                            .await
                            .insert(cfg.name.clone(), (std::time::Instant::now(), tools.clone()));
                        all.extend(tools);
                    }
                    Err(e) => errors.push(format!("{}: tools/list failed: {e}", cfg.name)),
                },
                Err(e) => errors.push(format!("{}: connect failed: {e}", cfg.name)),
            }
        }
        (all, errors)
    }
    /// Discover prompts across all enabled servers (same lazy-connect and
    /// TTL-free live listing as tools; per-server failures are diagnostics).
    pub async fn discover_prompts(&self) -> (Vec<McpPromptDef>, Vec<String>) {
        let mut all = Vec::new();
        let mut errors = Vec::new();
        for cfg in self.configs().await {
            if !cfg.enabled {
                continue;
            }
            match self.client(&cfg.name).await {
                Ok(c) => match c.list_prompts().await {
                    Ok(mut prompts) => all.append(&mut prompts),
                    Err(e) => errors.push(format!("{}: prompts/list failed: {e}", cfg.name)),
                },
                Err(e) => errors.push(format!("{}: connect failed: {e}", cfg.name)),
            }
        }
        (all, errors)
    }

    pub async fn get_prompt(
        &self,
        server: &str,
        name: &str,
        arguments: Value,
    ) -> std::result::Result<Value, McpError> {
        let client = self.client(server).await?;
        client.get_prompt(name, arguments).await
    }

    /// Discover resources across all enabled servers.
    pub async fn discover_resources(&self) -> (Vec<McpResourceDef>, Vec<String>) {
        let mut all = Vec::new();
        let mut errors = Vec::new();
        for cfg in self.configs().await {
            if !cfg.enabled {
                continue;
            }
            match self.client(&cfg.name).await {
                Ok(c) => match c.list_resources().await {
                    Ok(mut resources) => all.append(&mut resources),
                    Err(e) => errors.push(format!("{}: resources/list failed: {e}", cfg.name)),
                },
                Err(e) => errors.push(format!("{}: connect failed: {e}", cfg.name)),
            }
        }
        (all, errors)
    }

    pub async fn read_resource(
        &self,
        server: &str,
        uri: &str,
    ) -> std::result::Result<Value, McpError> {
        let client = self.client(server).await?;
        client.read_resource(uri).await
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
                    transport: cfgv
                        .get("transport")
                        .and_then(|x| x.as_str())
                        .unwrap_or("stdio")
                        .to_string(),
                    url: cfgv
                        .get("url")
                        .and_then(|x| x.as_str())
                        .map(|s| s.to_string()),
                    headers: cfgv
                        .get("headers")
                        .and_then(|x| x.as_object())
                        .map(|o| {
                            o.iter()
                                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                                .collect()
                        })
                        .unwrap_or_default(),
                };
                if cfg.transport == "stdio" && cfg.command.is_empty() {
                    continue;
                }
                if cfg.transport == "http"
                    && cfg.url.as_deref().map(|u| u.is_empty()).unwrap_or(true)
                {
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
    #[test]
    fn config_validation() {
        let ok = McpServerConfig {
            name: "fs".into(),
            command: "python3".into(),
            args: vec![],
            env: Default::default(),
            enabled: true,
            cwd: None,
            ..Default::default()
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
        let dir = std::env::temp_dir().join(format!("zcode-mcp-cfg-{}", uniq_suffix()));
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
        let script = std::env::temp_dir().join(format!("zcode-fake-mcp-{}.py", uniq_suffix()));
        std::fs::write(&script, FAKE_MCP_PY).unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let cfg = McpServerConfig {
            name: "fake".into(),
            command: python.into(),
            args: vec![script.to_string_lossy().to_string()],
            env: Default::default(),
            enabled: true,
            cwd: None,
            ..Default::default()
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
        let prompts = client.list_prompts().await.unwrap();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].name, "greet");
        assert_eq!(prompts[0].server, "fake");
        assert!(prompts[0].description.contains("Greeting"));
        assert_eq!(prompts[0].arguments.len(), 1);
        assert_eq!(prompts[0].arguments[0]["name"], "who");
        assert_eq!(prompts[0].arguments[0]["required"], true);
        let got = client
            .get_prompt("greet", json!({"who": "Ada"}))
            .await
            .unwrap();
        assert_eq!(
            got.pointer("/messages/0/content/text")
                .and_then(|v| v.as_str()),
            Some("Say hello to Ada")
        );
        let resources = client.list_resources().await.unwrap();
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].uri, "fake://notes/greeting");
        assert_eq!(resources[0].mime_type, "text/plain");
        let read = client.read_resource("fake://notes/greeting").await.unwrap();
        assert_eq!(
            read.pointer("/contents/0/text").and_then(|v| v.as_str()),
            Some("Hello from resource")
        );
        client.shutdown().await;
        let _ = std::fs::remove_file(&script);
    }
    #[tokio::test]
    async fn manager_discover_call_disconnect() {
        let script = std::env::temp_dir().join(format!("zcode-fake-mcp-mgr-{}.py", uniq_suffix()));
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
            ..Default::default()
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
    #[test]
    fn http_url_validation_blocks_metadata_and_credentials() {
        assert!(validate_mcp_url("http://127.0.0.1:8080/mcp").is_ok());
        assert!(validate_mcp_url("https://mcp.example.com/mcp").is_ok());
        assert!(validate_mcp_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_mcp_url("http://user:pass@example.com/mcp").is_err());
        assert!(validate_mcp_url("file:///etc/passwd").is_err());
    }

    #[tokio::test]
    async fn http_transport_handshake_list_and_call() {
        use axum::response::IntoResponse;
        use axum::routing::post;
        async fn handler(
            headers: axum::http::HeaderMap,
            axum::Json(req): axum::Json<Value>,
        ) -> impl axum::response::IntoResponse {
            let method = req
                .get("method")
                .and_then(|m| m.as_str())
                .unwrap_or("")
                .to_string();
            let id = req.get("id").cloned().unwrap_or(Value::Null);
            let needs_session = method != "initialize";
            let has_session = headers.get("mcp-session-id").is_some();
            if needs_session && !has_session {
                return (
                    axum::http::StatusCode::BAD_REQUEST,
                    axum::Json(json!({"error": "missing session"})),
                )
                    .into_response();
            }
            let mut resp_headers = axum::http::HeaderMap::new();
            if method == "initialize" {
                resp_headers.insert("mcp-session-id", "test-session-42".parse().unwrap());
            }
            let result = match method.as_str() {
                "initialize" => {
                    json!({"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-http-mcp", "version": "1.0"}})
                }
                "tools/list" => {
                    json!({"tools": [{"name": "echo", "description": "echo", "inputSchema": {"type": "object"}}]})
                }
                "tools/call" => {
                    let args = req
                        .pointer("/params/arguments")
                        .cloned()
                        .unwrap_or(json!({}));
                    json!({"content": [{"type": "text", "text": format!("echo:{}", args.get("text").and_then(|t| t.as_str()).unwrap_or(""))}], "isError": false})
                }
                _ => json!({}),
            };
            (
                resp_headers,
                axum::Json(json!({"jsonrpc": "2.0", "id": id, "result": result})),
            )
                .into_response()
        }
        let app = axum::Router::new().route("/mcp", post(handler));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let cfg = McpServerConfig {
            name: "fakehttp".into(),
            transport: "http".into(),
            url: Some(format!("http://{addr}/mcp")),
            ..Default::default()
        };
        let client = HttpMcpClient::spawn(&cfg, 10).await.unwrap();
        assert_eq!(
            client
                .server_info()
                .await
                .pointer("/serverInfo/name")
                .and_then(|v| v.as_str()),
            Some("fake-http-mcp")
        );
        let tools = client.list_tools().await.unwrap();
        assert_eq!(tools.len(), 1);
        let result = client
            .call_tool("echo", json!({"text": "via-http"}))
            .await
            .unwrap();
        assert!(result.text().contains("echo:via-http"));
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
    elif method == "prompts/list":
        send({"jsonrpc":"2.0","id":mid,"result":{"prompts":[
            {"name":"greet","description":"Greeting prompt template","arguments":[{"name":"who","description":"Who to greet","required":True}]}]}})
    elif method == "prompts/get":
        params = msg.get("params", {}); pname = params.get("name"); pargs = params.get("arguments", {})
        who = pargs.get("who", "world") if isinstance(pargs, dict) else "world"
        if pname == "greet":
            send({"jsonrpc":"2.0","id":mid,"result":{"description":"Greeting prompt template","messages":[{"role":"user","content":{"type":"text","text":"Say hello to " + str(who)}}]}})
        else:
            send({"jsonrpc":"2.0","id":mid,"error":{"code":-32602,"message":"unknown prompt"}})
    elif method == "resources/list":
        send({"jsonrpc":"2.0","id":mid,"result":{"resources":[
            {"uri":"fake://notes/greeting","name":"Greeting note","description":"A greeting stored as a resource","mimeType":"text/plain"}]}})
    elif method == "resources/read":
        params = msg.get("params", {}); uri = params.get("uri")
        if uri == "fake://notes/greeting":
            send({"jsonrpc":"2.0","id":mid,"result":{"contents":[{"uri":uri,"mimeType":"text/plain","text":"Hello from resource"}]}})
        else:
            send({"jsonrpc":"2.0","id":mid,"error":{"code":-32602,"message":"unknown resource"}})
    elif method == "ping":
        send({"jsonrpc":"2.0","id":mid,"result":{}})
"#;
}
