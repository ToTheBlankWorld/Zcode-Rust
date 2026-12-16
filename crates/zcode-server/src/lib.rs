use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse,
    },
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, Mutex};
use zcode_agent::AgentRuntime;
use zcode_core::{AgentEvent, AppConfig, Session};
use zcode_mcp::McpManager;
use zcode_persistence::Store;
use zcode_provider::build_provider;
use zcode_provider::credentials::{self, CredentialStore};
use zcode_terminal::TerminalManager;
use zcode_tools::CancelToken;
use zcode_tools::{ApprovalDecision, ApprovalManager, ApprovalRequest};

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub store: Store,
    pub cancels: Arc<Mutex<HashMap<String, CancelToken>>>,
    pub terminals: Arc<TerminalManager>,
    pub approvals: Arc<ApprovalManager>,
    pub mcp: Arc<McpManager>,
    pub hosts: Arc<Mutex<std::collections::HashMap<String, HostRecord>>>,
    pub event_log: Arc<Mutex<Vec<(u64, Value, i64)>>>,
    pub next_seq: Arc<std::sync::atomic::AtomicU64>,
    pub acks: Arc<Mutex<std::collections::HashMap<String, u64>>>,
    pub file_events: broadcast::Sender<String>,
    pub credentials: Arc<dyn CredentialStore>,
    pub audit_log: Arc<std::sync::Mutex<Vec<Value>>>,
    pub auth_token: Option<String>,
}
impl AppState {
    /// Config with the active provider profile (if any) applied.
    pub fn effective_config(&self) -> AppConfig {
        let mut cfg = self.config.clone();
        if let Ok(Some(v)) = self.store.get_setting("workspace_override") {
            if let Some(ws) = v.as_str() {
                let path = std::path::PathBuf::from(ws);
                if path.is_dir() {
                    cfg.workspace = path;
                }
            }
        }
        if let Ok(Some(v)) = self.store.get_setting("permission_mode") {
            if let Some(m) = v.as_str() {
                cfg.permission_mode = match m {
                    "read_only" => zcode_core::PermissionMode::ReadOnly,
                    "workspace_write" => zcode_core::PermissionMode::WorkspaceWrite,
                    "full" => zcode_core::PermissionMode::Full,
                    _ => zcode_core::PermissionMode::Ask,
                };
            }
        }
        if let Ok(Some(active)) = self.store.get_setting("active_profile") {
            if let Some(id) = active.as_str() {
                if let Ok(Some(profiles)) = self.store.get_setting("provider_profiles") {
                    if let Some(arr) = profiles.as_array() {
                        if let Some(p) = arr
                            .iter()
                            .find(|p| p.get("id").and_then(|v| v.as_str()) == Some(id))
                        {
                            if let Some(kind) = p.get("kind").and_then(|v| v.as_str()) {
                                cfg.provider = zcode_core::ProviderKind::parse_kind(kind);
                            }
                            if let Some(model) = p.get("model").and_then(|v| v.as_str()) {
                                cfg.model = model.to_string();
                            }
                            if let Some(base) = p.get("base_url").and_then(|v| v.as_str()) {
                                cfg.base_url = base.to_string();
                            }
                        }
                    }
                }
            }
        }
        cfg
    }
    pub fn runtime(&self) -> AgentRuntime {
        let effective = self.effective_config();
        let provider = build_provider(
            effective.provider,
            &effective.base_url,
            credentials::resolve_api_key(&effective, Some(self.credentials.as_ref())),
            120,
        );
        let mut rt = AgentRuntime::new(effective.clone(), provider, Some(self.store.clone()))
            .with_approver(self.approvals.clone())
            .with_mcp(self.mcp.clone());
        let disabled = self
            .store
            .get_setting("extensions_disabled")
            .ok()
            .flatten()
            .map(|v| zcode_extensions::disabled_set(&v))
            .unwrap_or_default();
        rt.refresh_extensions(
            &effective.workspace.to_string_lossy(),
            &self.config.data_dir,
            &disabled,
        );
        // Settings → Hooks: user-defined hooks stored in the `user_hooks`
        // setting run alongside plugin hooks (plugin label "settings").
        if let Ok(Some(v)) = self.store.get_setting("user_hooks") {
            if let Some(arr) = v.as_array() {
                for item in arr {
                    let event = item
                        .get("event")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string();
                    let command: Vec<String> = item
                        .get("command")
                        .and_then(|x| x.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    if zcode_extensions::KNOWN_HOOK_EVENTS.contains(&event.as_str())
                        && !command.is_empty()
                    {
                        rt.hooks.push(zcode_agent::HookSpec {
                            plugin: "settings".into(),
                            event,
                            command,
                            dir: effective.workspace.clone(),
                        });
                    }
                }
            }
        }
        // Settings → Behavior and tools / Personalization, applied per turn.
        if let Ok(Some(v)) = self.store.get_setting("disabled_tools") {
            if let Some(arr) = v.as_array() {
                let names: std::collections::HashSet<String> = arr
                    .iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect();
                if !names.is_empty() {
                    rt.disable_tools(&names);
                }
            }
        }
        // Settings → Browser Use toggle (`browser_use_enabled=false` removes
        // the browser_fetch tool from the registry for the turn).
        if let Ok(Some(v)) = self.store.get_setting("browser_use_enabled") {
            if v.as_bool() == Some(false) {
                rt.disable_tools(&std::collections::HashSet::from([
                    "browser_fetch".to_string()
                ]));
            }
        }
        // Settings → Memory: Workspace Memory off clears file instructions
        // (personalization below still applies).
        if let Ok(Some(v)) = self.store.get_setting("workspace_memory") {
            if v.as_bool() == Some(false) {
                rt.workspace_instructions.clear();
            }
        }
        if let Ok(Some(v)) = self.store.get_setting("reply_language") {
            if let Some(lang) = v.as_str() {
                let lang: String = lang
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(50)
                    .collect::<String>()
                    .trim()
                    .to_string();
                if !lang.is_empty() {
                    rt.workspace_instructions =
                        format!("{}\n\nReply language: {}.", rt.workspace_instructions, lang);
                }
            }
        }
        if let Ok(Some(v)) = self.store.get_setting("token_budget_reminder") {
            if v.as_bool() == Some(true) {
                rt.workspace_instructions = format!(
                    "{}\n\nToken budget reminder: be concise and conserve context; prefer targeted reads over broad dumps.",
                    rt.workspace_instructions
                );
            }
        }
        if let Ok(Some(v)) = self.store.get_setting("thought_level") {
            let line = match v.as_str().unwrap_or("") {
                "low" => Some("Thought level: low. Be concise and direct."),
                "high" => Some("Thought level: high. Reason thoroughly, explore alternatives, and verify before answering."),
                _ => None,
            };
            if let Some(line) = line {
                rt.workspace_instructions = format!("{}\n\n{}", rt.workspace_instructions, line);
            }
        }
        // Settings → Computer Use: disabled unless explicitly enabled
        // (matches the original default-off behavior).
        let cu_enabled = matches!(
            self.store.get_setting("computer_use_enabled"),
            Ok(Some(ref v)) if v.as_bool() == Some(true)
        );
        if !cu_enabled {
            rt.disable_tools(&std::collections::HashSet::from([
                "computer_use".to_string()
            ]));
        }
        if let Ok(Some(v)) = self.store.get_setting("personalization") {
            if let Some(text) = v.as_str() {
                let trimmed: String = text.chars().take(100_000).collect();
                let trimmed = trimmed.trim();
                if !trimmed.is_empty() {
                    rt.workspace_instructions = format!(
                        "{}\n\nUser personalization instructions:\n{}",
                        rt.workspace_instructions, trimmed
                    );
                }
            }
        }
        {
            let log = self.audit_log.clone();
            rt.audit_sink = Some(std::sync::Arc::new(move |v: Value| {
                let mut guard = log.lock().unwrap();
                if guard.len() > 500 {
                    guard.remove(0);
                }
                guard.push(v);
            }));
        }
        rt
    }
    pub fn check_auth(
        &self,
        headers: &HeaderMap,
        query_token: Option<&str>,
    ) -> Result<(), StatusCode> {
        let Some(expected) = &self.auth_token else {
            return Ok(());
        };
        let provided = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim_start_matches("Bearer ").trim().to_string())
            .or_else(|| query_token.map(|s| s.to_string()));
        if provided.as_deref() == Some(expected.as_str()) {
            Ok(())
        } else {
            Err(StatusCode::UNAUTHORIZED)
        }
    }
}

#[derive(Deserialize)]
pub struct ChatBody {
    pub text: String,
    #[serde(default)]
    pub plan_mode: bool,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// Workspace-relative (or workspace-contained absolute) image paths to
    /// attach to this turn as multimodal content. Missing/oversized files
    /// are skipped silently.
    #[serde(default)]
    pub images: Vec<String>,
}
#[derive(Deserialize)]
pub struct SessionBody {
    #[serde(default)]
    pub host_id: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}
#[derive(Deserialize)]
pub struct ToolBody {
    pub name: String,
    pub arguments: Value,
    #[serde(default)]
    pub workspace: Option<String>,
}
#[derive(Deserialize)]
pub struct SettingsBody {
    pub values: HashMap<String, Value>,
}
#[derive(Deserialize)]
pub struct TokenQuery {
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Serialize)]
struct SessionSummary {
    id: String,
    title: String,
    workspace: String,
    model: String,
    updated_at: i64,
    message_count: usize,
    archived: bool,
}
fn summary(s: &Session) -> SessionSummary {
    SessionSummary {
        id: s.id.clone(),
        title: s.title.clone(),
        workspace: s.workspace.clone(),
        model: s.model.clone(),
        updated_at: s.updated_at,
        message_count: s.messages.len(),
        archived: s.archived,
    }
}

async fn health() -> Json<Value> {
    Json(json!({"status":"ok","service":"zcode-rust","version": env!("CARGO_PKG_VERSION")}))
}

async fn list_sessions(State(st): State<AppState>) -> impl IntoResponse {
    match st.store.list_sessions(100) {
        Ok(v) => {
            Json(json!({"sessions": v.iter().map(summary).collect::<Vec<_>>()} )).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
#[derive(Debug, Deserialize)]
pub struct SessionSearchQuery {
    pub q: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Full-text search across session message bodies (user/assistant text).
async fn search_sessions(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SessionSearchQuery>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let needle = q.q.trim().to_lowercase();
    if needle.is_empty() {
        return Json(json!({"results": []})).into_response();
    }
    let limit = q.limit.unwrap_or(20).clamp(1, 50);
    let mut results = Vec::new();
    if let Ok(sessions) = st.store.list_sessions(200) {
        for summary in &sessions {
            if results.len() >= limit {
                break;
            }
            let Ok(Some(full)) = st.store.load_session(&summary.id) else {
                continue;
            };
            let mut matches = 0usize;
            let mut snippet: Option<String> = None;
            let mut role = "";
            for m in &full.messages {
                if !matches!(m.role, zcode_core::Role::User | zcode_core::Role::Assistant) {
                    continue;
                }
                let lower = m.content.to_lowercase();
                if let Some(byte_idx) = lower.find(&needle) {
                    matches += 1;
                    if snippet.is_none() {
                        let chars: Vec<char> = m.content.chars().collect();
                        let char_idx = m.content[..byte_idx.min(m.content.len())].chars().count();
                        let start = char_idx.saturating_sub(60);
                        let end = (char_idx + 120).min(chars.len());
                        snippet = Some(
                            chars[start..end]
                                .iter()
                                .collect::<String>()
                                .replace('\n', " "),
                        );
                        role = m.role.as_str();
                    }
                }
            }
            if matches > 0 {
                results.push(json!({
                    "id": full.id,
                    "title": full.title,
                    "workspace": full.workspace,
                    "updated_at": full.updated_at,
                    "matches": matches,
                    "role": role,
                    "snippet": snippet.unwrap_or_default(),
                }));
            }
        }
    }
    Json(json!({"results": results})).into_response()
}

async fn create_session(
    State(st): State<AppState>,
    Json(body): Json<SessionBody>,
) -> impl IntoResponse {
    let ws = body.workspace.clone().unwrap_or_else(|| {
        st.effective_config()
            .workspace
            .to_string_lossy()
            .to_string()
    });
    let mut s = Session::new(
        ws,
        body.model
            .clone()
            .unwrap_or_else(|| st.effective_config().model),
    );
    s.host_id = body.host_id.clone();
    if let Some(t) = body.title {
        s.title = t;
    }
    match st.store.save_session(&s) {
        Ok(()) => Json(json!({"session": s})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
async fn get_session(State(st): State<AppState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.store.load_session(&id) {
        Ok(Some(s)) => Json(json!({"session": s})).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"session not found"})),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
async fn delete_session(State(st): State<AppState>, Path(id): Path<String>) -> impl IntoResponse {
    match st.store.delete_session(&id) {
        Ok(d) => Json(json!({"deleted": d})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
async fn get_config(State(st): State<AppState>) -> impl IntoResponse {
    let effective = st.effective_config();
    Json(
        json!({"config": effective, "has_api_key": st.config.api_key().is_some(), "provider": st.runtime().provider.name()}),
    )
}
async fn get_settings(State(st): State<AppState>) -> impl IntoResponse {
    match st.store.all_settings() {
        Ok(v) => Json(json!({"settings": v})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
async fn put_settings(
    State(st): State<AppState>,
    Json(body): Json<SettingsBody>,
) -> impl IntoResponse {
    for (k, v) in &body.values {
        if k.contains("api_key") || k == "apiKey" {
            continue;
        }
        let _ = st.store.set_setting(k, v);
    }
    // Live-apply environment-backed settings: terminal shell is read per
    // spawn (ZCODE_TERMINAL_SHELL) and reqwest clients are built per call,
    // so these take effect without a restart.
    if let Some(shell) = body.values.get("terminal_shell").and_then(|v| v.as_str()) {
        let mapped = match shell {
            "powershell" => Some("powershell.exe"),
            "cmd" => Some("cmd.exe"),
            "gitbash" => {
                let candidate = std::path::PathBuf::from(r"C:\Program Files\Git\bin\bash.exe");
                if candidate.exists() {
                    // SAFETY: value is a static literal we just checked exists.
                    Some(
                        Box::leak(candidate.to_string_lossy().into_owned().into_boxed_str())
                            as &str,
                    )
                } else {
                    Some("bash.exe")
                }
            }
            _ => Some("cmd.exe"), // auto
        };
        if let Some(m) = mapped {
            std::env::set_var("ZCODE_TERMINAL_SHELL", m);
        }
    }
    if let Some(proxy) = body.values.get("http_proxy") {
        let val = proxy.as_str().unwrap_or("").trim();
        for key in ["HTTP_PROXY", "http_proxy"] {
            if val.is_empty() {
                std::env::remove_var(key);
            } else {
                std::env::set_var(key, val);
            }
        }
    }
    if let Some(ignore_cert) = body.values.get("browser_ignore_cert_errors") {
        if ignore_cert.as_bool() == Some(true) {
            std::env::set_var("ZCODE_BROWSER_IGNORE_CERTS", "1");
        } else {
            std::env::remove_var("ZCODE_BROWSER_IGNORE_CERTS");
        }
    }
    if let Some(no_proxy) = body.values.get("no_proxy") {
        let val = no_proxy.as_str().unwrap_or("").trim();
        for key in ["NO_PROXY", "no_proxy"] {
            if val.is_empty() {
                std::env::remove_var(key);
            } else {
                std::env::set_var(key, val);
            }
        }
    }
    Json(json!({"saved": body.values.len()})).into_response()
}
async fn list_tools(State(st): State<AppState>) -> impl IntoResponse {
    Json(json!({"tools": st.runtime().tool_list_json()}))
}
async fn execute_tool(State(st): State<AppState>, Json(body): Json<ToolBody>) -> impl IntoResponse {
    let ws = body
        .workspace
        .clone()
        .unwrap_or_else(|| st.config.workspace.to_string_lossy().to_string());
    match st
        .runtime()
        .execute_tool(&body.name, body.arguments, &ws)
        .await
    {
        Ok(v) => Json(json!({"result": v})).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}
async fn cancel_session(State(st): State<AppState>, Path(id): Path<String>) -> impl IntoResponse {
    let mut map = st.cancels.lock().await;
    if let Some(t) = map.remove(&id) {
        t.cancel();
        Json(json!({"cancelled": true})).into_response()
    } else {
        Json(json!({"cancelled": false})).into_response()
    }
}

fn b64_encode(data: &[u8]) -> String {
    const ALPHA: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHA[(n >> 18) as usize & 63] as char);
        out.push(ALPHA[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHA[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHA[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Expand requested image paths to data URLs. Paths (relative or absolute)
/// must canonicalize inside the session workspace; capped at 4 images / 5MB.
fn image_data_urls(workspace: &str, paths: &[String]) -> Vec<String> {
    let ws = std::path::Path::new(workspace);
    let Ok(ws_canon) = std::fs::canonicalize(ws) else {
        return vec![];
    };
    let mut out = Vec::new();
    for p in paths.iter().take(4) {
        // Frontend-rendered images (e.g. whiteboard sketches) arrive as
        // data URLs directly; cap the encoded size at ~5MB of binary.
        if p.starts_with("data:image/") {
            if p.len() <= 7_500_000 {
                out.push(p.clone());
            }
            continue;
        }
        let mime = match p
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            _ => continue,
        };
        let candidate = if std::path::Path::new(p).is_absolute() {
            std::path::PathBuf::from(p)
        } else {
            ws.join(p)
        };
        let Ok(canon) = std::fs::canonicalize(&candidate) else {
            continue;
        };
        if !canon.starts_with(&ws_canon) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&canon) else {
            continue;
        };
        if !meta.is_file() || meta.len() > 5 * 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&canon) else {
            continue;
        };
        out.push(format!("data:{mime};base64,{}", b64_encode(&bytes)));
    }
    out
}

async fn chat_sse(
    State(st): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    Json(body): Json<ChatBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, q.token.as_deref()) {
        return (code, Json(json!({"error":"unauthorized"}))).into_response();
    }
    let mut session = match st.store.load_session(&id) {
        Ok(Some(s)) => s,
        Ok(None) => Session::new(
            st.config.workspace.to_string_lossy().to_string(),
            st.config.model.clone(),
        ),
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    session.id = id.clone();
    if let Some(m) = &body.model {
        session.model = m.clone();
    } else {
        // Follow the active profile's model so sessions created before a
        // profile switch (or with a placeholder default) use the real one.
        session.model = st.effective_config().model;
    }
    let mut runtime = st.runtime();
    if body.plan_mode {
        runtime.enable_plan_mode();
    }
    if !body.images.is_empty() {
        let urls = image_data_urls(&session.workspace, &body.images);
        *runtime
            .user_images
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = urls;
    }
    let _ = runtime.refresh_mcp_tools().await;
    let cancel = CancelToken::new();
    st.cancels.lock().await.insert(id.clone(), cancel.clone());
    let (tx, rx) = mpsc::channel::<AgentEvent>(128);
    let store = st.store.clone();
    tokio::spawn(async move {
        let mut s = session;
        let _ = runtime
            .run_turn(&mut s, &body.text, cancel, tx.clone())
            .await;
        let _ = store.save_session(&s);
        drop(tx);
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|ev| {
            (
                Ok::<Event, std::convert::Infallible>(
                    Event::default()
                        .event("agent")
                        .data(serde_json::to_string(&ev).unwrap_or_default()),
                ),
                rx,
            )
        })
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(15)))
        .into_response()
}

async fn ws_chat(
    State(st): State<AppState>,
    ws: axum::extract::WebSocketUpgrade,
    Query(q): Query<TokenQuery>,
) -> impl IntoResponse {
    ws.on_upgrade(move |mut socket| async move {
        use futures_util::StreamExt;
        while let Some(Ok(msg)) = socket.next().await {
            let axum::extract::ws::Message::Text(text) = msg else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let session_id = v
                .get("session_id")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let text_in = v
                .get("text")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            if text_in.is_empty() {
                continue;
            }
            let mut session = st
                .store
                .load_session(&session_id)
                .unwrap_or(None)
                .unwrap_or_else(|| {
                    Session::new(
                        st.config.workspace.to_string_lossy().to_string(),
                        st.config.model.clone(),
                    )
                });
            if !session_id.is_empty() {
                session.id = session_id.clone();
            }
            let runtime = st.runtime();
            let (tx, mut rx) = mpsc::channel::<AgentEvent>(128);
            let cancel = CancelToken::new();
            let handle = tokio::spawn(async move {
                let _ = runtime.run_turn(&mut session, &text_in, cancel, tx).await;
            });
            while let Some(ev) = rx.recv().await {
                let payload = serde_json::to_string(&ev).unwrap_or_default();
                if socket
                    .send(axum::extract::ws::Message::Text(payload))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            let _ = handle.await;
            let _ = q.token.clone();
        }
    })
}

#[derive(Deserialize)]
pub struct TerminalCreateBody {
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub cols: Option<u16>,
    #[serde(default)]
    pub rows: Option<u16>,
}
#[derive(Deserialize)]
pub struct TerminalInputBody {
    pub data: String,
}
#[derive(Deserialize)]
pub struct TerminalResizeBody {
    pub cols: u16,
    pub rows: u16,
}

async fn create_terminal(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<TerminalCreateBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error":"unauthorized"}))).into_response();
    }
    let cwd = body.cwd.as_deref().map(std::path::Path::new);
    match st
        .terminals
        .create(cwd, body.cols.unwrap_or(80), body.rows.unwrap_or(24))
    {
        Ok(info) => Json(json!({"terminal": info})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
async fn list_terminals(State(st): State<AppState>) -> impl IntoResponse {
    Json(json!({"terminals": st.terminals.list()}))
}
async fn kill_terminal(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error":"unauthorized"}))).into_response();
    }
    match st.terminals.kill(&id) {
        Ok(d) => Json(json!({"killed": d})).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({"error": e.to_string()}))).into_response(),
    }
}
async fn terminal_input(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<TerminalInputBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error":"unauthorized"}))).into_response();
    }
    match st.terminals.write_input(&id, body.data.as_bytes()) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({"error": e.to_string()}))).into_response(),
    }
}
async fn terminal_resize(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<TerminalResizeBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error":"unauthorized"}))).into_response();
    }
    match st.terminals.resize(&id, body.cols, body.rows) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({"error": e.to_string()}))).into_response(),
    }
}
async fn ws_terminal(
    State(st): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(q): Query<TokenQuery>,
    ws: axum::extract::WebSocketUpgrade,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, q.token.as_deref()) {
        return (code, Json(json!({"error":"unauthorized"}))).into_response();
    }
    let mgr = st.terminals.clone();
    match mgr.subscribe(&id) {
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({"error": e.to_string()}))).into_response(),
        Ok(mut rx) => ws.on_upgrade(move |mut socket| async move {
            use futures_util::StreamExt;
            loop {
                tokio::select! {
                    msg = socket.next() => {
                        match msg {
                            Some(Ok(axum::extract::ws::Message::Text(text))) => {
                                if mgr.write_input(&id, text.as_bytes()).is_err() { break; }
                            }
                            Some(Ok(axum::extract::ws::Message::Close(_))) | None => break,
                            Some(Ok(_)) => {}
                            Some(Err(_)) => break,
                        }
                    }
                    out = rx.recv() => {
                        match out {
                            Ok(bytes) => {
                                let text = String::from_utf8_lossy(&bytes).to_string();
                                if socket.send(axum::extract::ws::Message::Text(text)).await.is_err() { break; }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(_) => break,
                        }
                    }
                }
            }
        }).into_response(),
    }
}

#[derive(Deserialize)]
pub struct DecideBody {
    pub decision: String,
}
#[derive(Serialize)]
struct ApprovalView {
    id: String,
    tool: String,
    arguments: Value,
    risk: String,
    reason: String,
    workspace: String,
    expires_at: i64,
}
fn approval_view(r: &ApprovalRequest) -> ApprovalView {
    ApprovalView {
        id: r.id.clone(),
        tool: r.tool.clone(),
        arguments: r.arguments.clone(),
        risk: r.risk.as_str().into(),
        reason: r.reason.clone(),
        workspace: r.workspace.clone(),
        expires_at: r.expires_at,
    }
}
async fn list_pending_approvals(State(st): State<AppState>) -> impl IntoResponse {
    Json(
        json!({"pending": st.approvals.pending_list().iter().map(approval_view).collect::<Vec<_>>()}),
    )
}
async fn decide_approval(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<DecideBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let Some(decision) = ApprovalDecision::parse(&body.decision) else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": format!("invalid decision '{}' (allow_once|allow_session|deny)", body.decision)}))).into_response();
    };
    let pending_tool = st
        .approvals
        .pending_list()
        .into_iter()
        .find(|r| r.id == id)
        .map(|r| (r.tool.clone(), r.risk.as_str().to_string()));
    let ok = st.approvals.decide(&id, decision);
    if ok {
        if let Some((tool, risk)) = pending_tool {
            let _ = st
                .store
                .record_approval(&id, &tool, &risk, decision.as_str());
        }
    }
    Json(json!({"decided": ok, "id": id, "decision": decision.as_str()})).into_response()
}
async fn approval_history(State(st): State<AppState>) -> impl IntoResponse {
    let stored = st.store.list_approvals(100).unwrap_or_default();
    let live: Vec<Value> = st.approvals.history().iter().map(|r| json!({"id": r.id, "tool": r.tool, "risk": r.risk, "decision": r.decision, "created_at": r.created_at})).collect();
    Json(json!({"history": stored, "session_history": live})).into_response()
}

#[derive(Deserialize)]
pub struct McpServerBody {
    pub name: String,
    #[serde(default)]
    pub command: String,
    #[serde(default = "default_transport_stdio")]
    pub transport: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: std::collections::HashMap<String, String>,
    #[serde(default = "default_enabled_true")]
    pub enabled: bool,
}
fn default_transport_stdio() -> String {
    "stdio".into()
}
fn default_enabled_true() -> bool {
    true
}
fn mcp_view(cfg: &zcode_mcp::McpServerConfig, connected: bool) -> Value {
    let env_keys: Vec<String> = cfg.env.keys().cloned().collect();
    let header_keys: Vec<String> = cfg.headers.keys().cloned().collect();
    json!({"name": cfg.name, "command": cfg.command, "transport": cfg.transport, "url": cfg.url, "args": cfg.args, "env_keys": env_keys, "header_keys": header_keys, "enabled": cfg.enabled, "connected": connected})
}
async fn list_mcp_servers(State(st): State<AppState>) -> impl IntoResponse {
    let mut views = Vec::new();
    for cfg in st.mcp.configs().await {
        let connected = st.mcp.is_connected(&cfg.name).await;
        views.push(mcp_view(&cfg, connected));
    }
    Json(json!({"servers": views})).into_response()
}
fn persist_mcp_settings(st: &AppState, configs: &[zcode_mcp::McpServerConfig]) {
    let arr: Vec<Value> = configs.iter().map(|c| json!({"name": c.name, "command": c.command, "transport": c.transport, "url": c.url, "headers": c.headers, "args": c.args, "env": c.env, "enabled": c.enabled})).collect();
    let _ = st.store.set_setting("mcp_servers", &Value::Array(arr));
}
async fn upsert_mcp_server(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<McpServerBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let cfg = zcode_mcp::McpServerConfig {
        name: body.name.clone(),
        command: body.command.clone(),
        args: body.args.clone(),
        env: body.env.clone(),
        enabled: body.enabled,
        cwd: None,
        transport: body.transport.clone(),
        url: body.url.clone(),
        headers: body.headers.clone(),
    };
    match st.mcp.upsert_config(cfg).await {
        Ok(()) => {
            persist_mcp_settings(&st, &st.mcp.configs().await);
            Json(json!({"saved": body.name})).into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}
async fn delete_mcp_server(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let removed = st.mcp.remove_config(&name).await;
    persist_mcp_settings(&st, &st.mcp.configs().await);
    Json(json!({"removed": removed})).into_response()
}
#[derive(Deserialize)]
pub struct McpEnabledBody {
    pub enabled: bool,
}
async fn set_mcp_enabled(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(body): Json<McpEnabledBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let ok = st.mcp.set_enabled(&name, body.enabled).await;
    if !body.enabled {
        st.mcp.disconnect(&name).await;
    }
    persist_mcp_settings(&st, &st.mcp.configs().await);
    Json(json!({"updated": ok})).into_response()
}
async fn disconnect_mcp_server(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    Json(json!({"disconnected": st.mcp.disconnect(&name).await})).into_response()
}
async fn list_mcp_tools(State(st): State<AppState>, Path(name): Path<String>) -> impl IntoResponse {
    match st.mcp.client(&name).await {
        Ok(c) => match c.list_tools().await {
            Ok(tools) => {
                Json(json!({"server": name, "tools": tools, "server_info": c.server_info().await}))
                    .into_response()
            }
            Err(e) => (
                StatusCode::BAD_GATEWAY,
                Json(json!({"error": e.to_string()})),
            )
                .into_response(),
        },
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
async fn discover_mcp(State(st): State<AppState>) -> impl IntoResponse {
    let (tools, errors) = st.mcp.discover_all().await;
    Json(json!({"tools": tools, "diagnostics": errors})).into_response()
}

async fn discover_mcp_prompts(State(st): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let (prompts, errors) = st.mcp.discover_prompts().await;
    Json(json!({"prompts": prompts, "diagnostics": errors})).into_response()
}

#[derive(Debug, Deserialize)]
pub struct McpPromptGetQuery {
    pub server: String,
    pub name: String,
    #[serde(default)]
    pub arguments: Option<String>,
}

async fn get_mcp_prompt(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<McpPromptGetQuery>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let arguments: Value = match &q.arguments {
        Some(s) if !s.trim().is_empty() => match serde_json::from_str(s) {
            Ok(v) => v,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error": format!("invalid arguments JSON: {e}")})),
                )
                    .into_response()
            }
        },
        _ => json!({}),
    };
    match st.mcp.get_prompt(&q.server, &q.name, arguments).await {
        Ok(result) => {
            Json(json!({"server": q.server, "name": q.name, "result": result})).into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
async fn discover_mcp_resources(
    State(st): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let (resources, errors) = st.mcp.discover_resources().await;
    Json(json!({"resources": resources, "diagnostics": errors})).into_response()
}

#[derive(Debug, Deserialize)]
pub struct McpResourceReadQuery {
    pub server: String,
    pub uri: String,
}

async fn read_mcp_resource(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<McpResourceReadQuery>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    match st.mcp.read_resource(&q.server, &q.uri).await {
        Ok(result) => {
            Json(json!({"server": q.server, "uri": q.uri, "result": result})).into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn ping_mcp_server(
    State(st): State<AppState>,
    Path(name): Path<String>,
) -> impl IntoResponse {
    match st.mcp.client(&name).await {
        Ok(c) => match c.ping().await {
            Ok(()) => {
                Json(json!({"ok": true, "stderr_tail": c.stderr_tail().await})).into_response()
            }
            Err(e) => (
                StatusCode::BAD_GATEWAY,
                Json(json!({"error": e.to_string()})),
            )
                .into_response(),
        },
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct ExtensionsQuery {
    #[serde(default)]
    pub workspace: Option<String>,
}
#[derive(Deserialize)]
pub struct ExtensionToggleBody {
    pub kind: String,
    pub name: String,
    pub enabled: bool,
}
fn discover_for(st: &AppState, workspace: &str) -> zcode_extensions::Extensions {
    let disabled = st
        .store
        .get_setting("extensions_disabled")
        .ok()
        .flatten()
        .map(|v| zcode_extensions::disabled_set(&v))
        .unwrap_or_default();
    zcode_extensions::discover(
        std::path::Path::new(workspace),
        &st.config.data_dir,
        &disabled,
    )
}
async fn list_extensions(
    State(st): State<AppState>,
    Query(q): Query<ExtensionsQuery>,
) -> impl IntoResponse {
    let ws = q
        .workspace
        .clone()
        .unwrap_or_else(|| st.config.workspace.to_string_lossy().to_string());
    Json(json!({"extensions": discover_for(&st, &ws)})).into_response()
}
async fn toggle_extension(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ExtensionToggleBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if body.kind != "plugin" && body.kind != "skill" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "kind must be plugin|skill"})),
        )
            .into_response();
    }
    let mut set = st
        .store
        .get_setting("extensions_disabled")
        .ok()
        .flatten()
        .map(|v| zcode_extensions::disabled_set(&v))
        .unwrap_or_default();
    let key = format!("{}:{}", body.kind, body.name);
    if body.enabled {
        set.remove(&key);
    } else {
        set.insert(key);
    }
    let _ = st.store.set_setting(
        "extensions_disabled",
        &zcode_extensions::disabled_value(&set),
    );
    Json(json!({"updated": true, "disabled": zcode_extensions::disabled_value(&set)}))
        .into_response()
}
async fn get_skill_content(
    State(st): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<ExtensionsQuery>,
) -> impl IntoResponse {
    let ws = q
        .workspace
        .clone()
        .unwrap_or_else(|| st.config.workspace.to_string_lossy().to_string());
    let ext = discover_for(&st, &ws);
    match zcode_extensions::read_skill(&ext, &name) {
        Ok(content) => Json(json!({"name": name, "content": content})).into_response(),
        Err(e) => (StatusCode::NOT_FOUND, Json(json!({"error": e}))).into_response(),
    }
}

// ----- Remote relay (host registry, leases, ack/replay event log) -----
#[derive(Debug, Clone, Serialize)]
pub struct HostRecord {
    pub id: String,
    pub name: String,
    pub workspace: String,
    pub registered_at: i64,
    pub last_heartbeat: i64,
    pub lease_expires_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
}
#[derive(Deserialize)]
pub struct HostRegisterBody {
    pub name: String,
    #[serde(default)]
    pub endpoint_url: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub ttl_secs: Option<i64>,
}
#[derive(Deserialize)]
pub struct RemoteEventBody {
    pub event: Value,
}
#[derive(Deserialize)]
pub struct RemoteEventsQuery {
    #[serde(default)]
    pub since: Option<u64>,
}
#[derive(Deserialize)]
pub struct AckBody {
    pub seq: u64,
}

fn prune_hosts(map: &mut std::collections::HashMap<String, HostRecord>) {
    let now = zcode_core::now_ms();
    map.retain(|_, h| h.lease_expires_at > now);
}
async fn register_host(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<HostRegisterBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let now = zcode_core::now_ms();
    let ttl = body.ttl_secs.unwrap_or(30).clamp(1, 3600) * 1000;
    let rec = HostRecord {
        id: zcode_core::new_id(),
        name: body.name.clone(),
        workspace: body
            .workspace
            .clone()
            .unwrap_or_else(|| st.config.workspace.to_string_lossy().to_string()),
        registered_at: now,
        last_heartbeat: now,
        lease_expires_at: now + ttl,
        endpoint_url: body.endpoint_url.clone(),
    };
    let view = serde_json::to_value(&rec).unwrap_or(Value::Null);
    st.hosts.lock().await.insert(rec.id.clone(), rec);
    Json(json!({"host": view})).into_response()
}
async fn heartbeat_host(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let now = zcode_core::now_ms();
    let mut map = st.hosts.lock().await;
    prune_hosts(&mut map);
    match map.get_mut(&id) {
        Some(h) => {
            h.last_heartbeat = now;
            h.lease_expires_at = now + 30_000;
            Json(json!({"ok": true, "lease_expires_at": h.lease_expires_at})).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "unknown or expired host"})),
        )
            .into_response(),
    }
}
async fn list_hosts(State(st): State<AppState>) -> impl IntoResponse {
    let mut map = st.hosts.lock().await;
    prune_hosts(&mut map);
    let hosts: Vec<Value> = map
        .values()
        .map(|h| serde_json::to_value(h).unwrap_or(Value::Null))
        .collect();
    Json(json!({"hosts": hosts})).into_response()
}
async fn delete_host(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let removed = st.hosts.lock().await.remove(&id).is_some();
    Json(json!({"removed": removed})).into_response()
}
async fn append_remote_event(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RemoteEventBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    // Idempotent append: a repeated client event id returns the original seq.
    if let Some(eid) = body.event.get("id").and_then(|v| v.as_str()) {
        let log = st.event_log.lock().await;
        if let Some((existing, _, _)) = log
            .iter()
            .find(|(_, e, _)| e.get("id").and_then(|v| v.as_str()) == Some(eid))
        {
            return Json(json!({"seq": existing, "duplicate": true})).into_response();
        }
    }
    let seq = st
        .next_seq
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    st.event_log
        .lock()
        .await
        .push((seq, body.event, zcode_core::now_ms()));
    Json(json!({"seq": seq})).into_response()
}
async fn replay_remote_events(
    State(st): State<AppState>,
    Query(q): Query<RemoteEventsQuery>,
) -> impl IntoResponse {
    let since = q.since.unwrap_or(0);
    let log = st.event_log.lock().await;
    let events: Vec<Value> = log
        .iter()
        .filter(|(s, _, _)| *s > since)
        .map(|(s, e, ts)| json!({"seq": s, "event": e, "ts": ts}))
        .collect();
    Json(json!({"events": events})).into_response()
}
async fn ack_remote_event(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AckBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let mut acks = st.acks.lock().await;
    let cur = acks.entry(id.clone()).or_insert(0);
    if body.seq > *cur {
        *cur = body.seq;
    }
    Json(json!({"host": id, "acked_seq": *cur})).into_response()
}

// ----- Subagents -----
#[derive(Deserialize)]
pub struct SubagentBody {
    pub prompt: String,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub allow_write: bool,
    #[serde(default)]
    pub worktree: bool,
}
#[derive(Deserialize)]
pub struct SubagentBatchBody {
    pub tasks: Vec<SubagentBody>,
    #[serde(default)]
    pub concurrency: Option<usize>,
}
fn to_subagent_req(b: SubagentBody, default_ws: &str) -> zcode_agent::SubagentRequest {
    zcode_agent::SubagentRequest {
        prompt: b.prompt,
        workspace: Some(b.workspace.unwrap_or_else(|| default_ws.to_string())),
        model: b.model,
        allow_write: b.allow_write,
        worktree: b.worktree,
    }
}
async fn run_subagent_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SubagentBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let req = to_subagent_req(body, &st.config.workspace.to_string_lossy());
    match st.runtime().run_subagent(req).await {
        Ok(out) => Json(json!({"result": out})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
async fn run_subagents_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SubagentBatchBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let default_ws = st.config.workspace.to_string_lossy().to_string();
    let reqs: Vec<zcode_agent::SubagentRequest> = body
        .tasks
        .into_iter()
        .map(|b| to_subagent_req(b, &default_ws))
        .collect();
    let results = st
        .runtime()
        .run_subagents(reqs, body.concurrency.unwrap_or(2))
        .await;
    let views: Vec<Value> = results
        .iter()
        .map(|r| match r {
            Ok(out) => json!({"ok": true, "result": out}),
            Err(e) => json!({"ok": false, "error": e}),
        })
        .collect();
    Json(json!({"results": views})).into_response()
}

// ----- File watcher -----
pub fn spawn_file_watcher(
    root: std::path::PathBuf,
    tx: broadcast::Sender<String>,
) -> Option<notify::RecommendedWatcher> {
    use notify::{Config, RecursiveMode, Watcher};
    let (std_tx, std_rx) = std::sync::mpsc::channel::<String>();
    let mut watcher = notify::RecommendedWatcher::new(
        move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                for path in ev.paths {
                    let s = path.display().to_string();
                    if s.contains(".git") || s.contains("target") || s.contains("node_modules") {
                        continue;
                    }
                    let kind = format!("{:?}", ev.kind).to_ascii_lowercase();
                    let _ = std_tx.send(json!({"path": s, "kind": kind}).to_string());
                }
            }
        },
        Config::default(),
    )
    .ok()?;
    watcher.watch(&root, RecursiveMode::Recursive).ok()?;
    std::thread::spawn(move || {
        while let Ok(msg) = std_rx.recv() {
            let _ = tx.send(msg);
        }
    });
    Some(watcher)
}
async fn ws_files(
    State(st): State<AppState>,
    ws: axum::extract::WebSocketUpgrade,
) -> impl IntoResponse {
    let mut rx = st.file_events.subscribe();
    ws.on_upgrade(move |mut socket| async move {
        loop {
            match rx.recv().await {
                Ok(msg) => {
                    if socket
                        .send(axum::extract::ws::Message::Text(msg))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    })
}

#[derive(Deserialize)]
pub struct CredentialBody {
    pub provider: String,
    pub api_key: String,
}
fn env_present_for(provider: &str) -> bool {
    match provider {
        "openai" => std::env::var("OPENAI_API_KEY")
            .map(|v| !v.is_empty())
            .unwrap_or(false),
        "anthropic" => std::env::var("ANTHROPIC_API_KEY")
            .map(|v| !v.is_empty())
            .unwrap_or(false),
        _ => false,
    }
}
async fn set_credential(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CredentialBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if body.provider != "openai" && body.provider != "anthropic" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "provider must be openai|anthropic"})),
        )
            .into_response();
    }
    if body.api_key.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "api_key must not be empty"})),
        )
            .into_response();
    }
    match st.credentials.set(&body.provider, &body.api_key) {
        Ok(()) => Json(
            json!({"stored": true, "provider": body.provider, "store": st.credentials.describe()}),
        )
        .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response(),
    }
}
async fn delete_credential(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(provider): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    match st.credentials.delete(&provider) {
        Ok(deleted) => Json(json!({"deleted": deleted, "provider": provider})).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response(),
    }
}
async fn credential_status(
    State(st): State<AppState>,
    Path(provider): Path<String>,
) -> impl IntoResponse {
    let in_store = st.credentials.get(&provider).ok().flatten().is_some();
    Json(json!({"provider": provider, "present": env_present_for(&provider) || in_store, "in_env": env_present_for(&provider), "in_store": in_store, "store": st.credentials.describe()})).into_response()
}
#[derive(Debug, Default, Deserialize)]
pub struct HealthQuery {
    pub kind: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
}

async fn provider_health(
    State(st): State<AppState>,
    Query(q): Query<HealthQuery>,
) -> impl IntoResponse {
    // With ?kind= (and optional base_url/model) test that specific profile
    // configuration; otherwise test the active runtime provider.
    let provider: std::sync::Arc<dyn zcode_provider::ModelProvider> = if q.kind.is_some() {
        let mut cfg = st.effective_config();
        if let Some(kind) = &q.kind {
            cfg.provider = zcode_core::ProviderKind::parse_kind(kind);
        }
        if let Some(base) = &q.base_url {
            cfg.base_url = base.clone();
        }
        if let Some(model) = &q.model {
            cfg.model = model.clone();
        }
        build_provider(
            cfg.provider,
            &cfg.base_url,
            credentials::resolve_api_key(&cfg, Some(st.credentials.as_ref())),
            30,
        )
    } else {
        st.runtime().provider
    };
    match provider.health().await {
        Ok(health) => Json(json!({"provider": provider.name(), "ok": health.ok, "detail": health.detail, "models": health.models})).into_response(),
        Err(e) => Json(json!({"provider": provider.name(), "ok": false, "detail": e.to_string(), "models": []})).into_response(),
    }
}

#[derive(Deserialize)]
pub struct HostExecuteBody {
    pub prompt: String,
    #[serde(default)]
    pub workspace: Option<String>,
}
#[derive(Deserialize)]
pub struct ExecuteLocalBody {
    pub prompt: String,
    #[serde(default)]
    pub workspace: Option<String>,
}

async fn execute_on_host(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<HostExecuteBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let endpoint = {
        let mut map = st.hosts.lock().await;
        prune_hosts(&mut map);
        match map.get(&id) {
            Some(h) => h.endpoint_url.clone(),
            None => None,
        }
    };
    let Some(endpoint) = endpoint else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("host {id} unknown, expired, or has no endpoint_url")})),
        )
            .into_response();
    };
    let url = format!(
        "{}/api/remote/execute-local",
        endpoint.trim_end_matches('/')
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .unwrap_or_default();
    let mut req = client
        .post(&url)
        .json(&json!({"prompt": body.prompt, "workspace": body.workspace}));
    if let Some(token) = &st.auth_token {
        req = req.bearer_auth(token);
    }
    // routing audit (prompt content itself is not logged)
    {
        let mut log = st.audit_log.lock().unwrap();
        log.push(json!({"kind": "remote_route", "host_id": id, "endpoint": endpoint, "prompt_chars": body.prompt.len(), "ts": zcode_core::now_ms()}));
    }
    match req.send().await {
        Ok(resp) => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            match serde_json::from_str::<Value>(&text) {
                Ok(v) if status.is_success() => Json(json!({"routed_to": id, "result": v})).into_response(),
                _ => (StatusCode::BAD_GATEWAY, Json(json!({"error": format!("host {id} returned {status}: {text}"), "routed_to": id}))).into_response(),
            }
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": format!("host {id} unreachable: {e}"), "routed_to": id})),
        )
            .into_response(),
    }
}

async fn execute_local(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ExecuteLocalBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let req = zcode_agent::SubagentRequest {
        prompt: body.prompt,
        workspace: Some(
            body.workspace
                .unwrap_or_else(|| st.config.workspace.to_string_lossy().to_string()),
        ),
        model: None,
        allow_write: false,
        worktree: false,
    };
    match st.runtime().run_subagent(req).await {
        Ok(out) => Json(json!({"result": out})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

async fn plugin_audit(State(st): State<AppState>) -> impl IntoResponse {
    let log = st.audit_log.lock().unwrap().clone();
    Json(json!({"audit": log})).into_response()
}

#[derive(Deserialize)]
pub struct ProfileBody {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default = "default_auth_method")]
    pub auth_method: String,
}
fn default_auth_method() -> String {
    "api_key".into()
}
fn load_profiles(st: &AppState) -> Vec<Value> {
    st.store
        .get_setting("provider_profiles")
        .ok()
        .flatten()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}
fn save_profiles(st: &AppState, profiles: &[Value]) {
    let _ = st
        .store
        .set_setting("provider_profiles", &Value::Array(profiles.to_vec()));
}
async fn list_profiles(State(st): State<AppState>) -> impl IntoResponse {
    let active = st
        .store
        .get_setting("active_profile")
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(|s| s.to_string()));
    Json(json!({"profiles": load_profiles(&st), "active_profile": active})).into_response()
}
async fn create_profile(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ProfileBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if body.auth_method != "api_key" {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": format!("auth_method '{}' is not implemented (only api_key); OAuth flows are not invented here", body.auth_method)}))).into_response();
    }
    let kind = zcode_core::ProviderKind::parse_kind(&body.kind);
    let profile = json!({
        "id": zcode_core::new_id(),
        "name": body.name,
        "kind": match kind { zcode_core::ProviderKind::OpenAi => "openai", zcode_core::ProviderKind::Anthropic => "anthropic", zcode_core::ProviderKind::Mock => "mock" },
        "model": body.model.unwrap_or_default(),
        "base_url": body.base_url.unwrap_or_default(),
        "auth_method": "api_key",
        "credential_user": match kind { zcode_core::ProviderKind::OpenAi => "openai", zcode_core::ProviderKind::Anthropic => "anthropic", zcode_core::ProviderKind::Mock => "mock" },
    });
    let mut profiles = load_profiles(&st);
    profiles.push(profile.clone());
    save_profiles(&st, &profiles);
    Json(json!({"profile": profile})).into_response()
}
async fn delete_profile(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let mut profiles = load_profiles(&st);
    let before = profiles.len();
    profiles.retain(|pr| pr.get("id").and_then(|v| v.as_str()) != Some(id.as_str()));
    save_profiles(&st, &profiles);
    Json(json!({"deleted": profiles.len() != before})).into_response()
}
async fn activate_profile(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if !load_profiles(&st)
        .iter()
        .any(|pr| pr.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
    {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "profile not found"})),
        )
            .into_response();
    }
    let _ = st
        .store
        .set_setting("active_profile", &Value::String(id.clone()));
    Json(json!({"active": id})).into_response()
}

#[derive(Deserialize)]
pub struct ArchiveBody {
    pub archived: bool,
}
async fn archive_session(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ArchiveBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    match st.store.load_session(&id) {
        Ok(Some(mut s)) => {
            s.archived = body.archived;
            s.touch();
            match st.store.save_session(&s) {
                Ok(()) => Json(json!({"session": s})).into_response(),
                Err(e) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": e.to_string()})),
                )
                    .into_response(),
            }
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "session not found"})),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct RenameBody {
    pub title: String,
}
async fn rename_session(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<RenameBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let title = body.title.trim();
    if title.is_empty() || title.len() > 200 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "title must be 1..200 chars"})),
        )
            .into_response();
    }
    match st.store.load_session(&id) {
        Ok(Some(mut s)) => {
            s.title = title.to_string();
            s.touch();
            match st.store.save_session(&s) {
                Ok(()) => Json(json!({"session": s})).into_response(),
                Err(e) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": e.to_string()})),
                )
                    .into_response(),
            }
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "session not found"})),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

// ----- Git panel API -----
#[derive(Deserialize)]
pub struct GitQuery {
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
}
#[derive(Deserialize)]
pub struct GitFilesBody {
    #[serde(default)]
    pub workspace: Option<String>,
    pub files: Vec<String>,
}
#[derive(Deserialize)]
pub struct GitCommitBody {
    #[serde(default)]
    pub workspace: Option<String>,
    pub message: String,
}
#[derive(Deserialize)]
pub struct GitCheckpointBody {
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub ref_: Option<String>,
}

fn git_ws(
    st: &AppState,
    ws: Option<&str>,
) -> std::result::Result<std::path::PathBuf, (StatusCode, Json<Value>)> {
    let raw = ws.map(|s| s.to_string()).unwrap_or_else(|| {
        st.effective_config()
            .workspace
            .to_string_lossy()
            .to_string()
    });
    let path = std::path::PathBuf::from(raw);
    let canon = std::fs::canonicalize(&path).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("workspace not found: {e}")})),
        )
    })?;
    if !canon.is_dir() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "workspace is not a directory"})),
        ));
    }
    Ok(canon)
}
async fn run_git(ws: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let out = tokio::process::Command::new("git")
        .args(args)
        .current_dir(ws)
        .output()
        .await;
    match out {
        Ok(o) => (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).to_string(),
            String::from_utf8_lossy(&o.stderr).to_string(),
        ),
        Err(e) => (-1, String::new(), e.to_string()),
    }
}
async fn git_status_ep(State(st): State<AppState>, Query(q): Query<GitQuery>) -> impl IntoResponse {
    let ws = match git_ws(&st, q.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let (code, out, err) = run_git(&ws, &["status", "--porcelain=v1", "--branch"]).await;
    if code != 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("not a git repository: {}", err.trim())})),
        )
            .into_response();
    }
    let mut branch = String::new();
    let mut files = Vec::new();
    for line in out.lines() {
        if let Some(b) = line.strip_prefix("## ") {
            branch = b.trim_end_matches("...origin/main").trim().to_string();
            if let Some((local, _)) = branch.split_once("...") {
                branch = local.to_string();
            }
            continue;
        }
        if line.len() >= 4 {
            let status = line[..2].trim().to_string();
            let path = line[3..].trim().trim_matches('"').to_string();
            files.push(json!({"status": status, "path": path}));
        }
    }
    Json(json!({"workspace": ws.display().to_string(), "branch": branch, "files": files}))
        .into_response()
}
async fn git_diff_ep(State(st): State<AppState>, Query(q): Query<GitQuery>) -> impl IntoResponse {
    let ws = match git_ws(&st, q.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let file = q.file.unwrap_or_default();
    if file.is_empty() || file.contains("..") {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "file parameter required (no ..)"})),
        )
            .into_response();
    }
    let (code, out, _err) = run_git(&ws, &["diff", "--", &file]).await;
    let mut text = out;
    let mut staged = false;
    if text.trim().is_empty() {
        let (c2, out2, _) = run_git(&ws, &["diff", "--cached", "--", &file]).await;
        if c2 == 0 && !out2.trim().is_empty() {
            text = out2;
            staged = true;
        }
    }
    if text.trim().is_empty() {
        // untracked file: preview its content as additions
        let target = ws.join(&file);
        if let Ok(content) = tokio::fs::read_to_string(&target).await {
            text = content
                .lines()
                .map(|l| format!("+{l}"))
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    let _ = code;
    Json(json!({"file": file, "staged": staged, "diff": text.chars().take(65_536).collect::<String>()})).into_response()
}
async fn git_stage_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<GitFilesBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let ws = match git_ws(&st, body.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let mut args = vec!["add", "--"];
    args.extend(body.files.iter().map(|s| s.as_str()));
    let (code, out, err) = run_git(&ws, &args).await;
    Json(json!({"ok": code == 0, "exit_code": code, "stdout": out, "stderr": err})).into_response()
}

async fn git_unstage_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<GitFilesBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let ws = match git_ws(&st, body.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let mut args = vec!["restore", "--staged", "--"];
    args.extend(body.files.iter().map(|s| s.as_str()));
    let (code, out, err) = run_git(&ws, &args).await;
    Json(json!({"ok": code == 0, "exit_code": code, "stdout": out, "stderr": err})).into_response()
}
async fn git_commit_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<GitCommitBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if body.message.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "commit message required"})),
        )
            .into_response();
    }
    let ws = match git_ws(&st, body.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let (code, out, err) = run_git(&ws, &["commit", "-m", body.message.trim()]).await;
    Json(json!({"ok": code == 0, "exit_code": code, "stdout": out, "stderr": err})).into_response()
}
async fn git_checkpoints_ep(
    State(st): State<AppState>,
    Query(q): Query<GitQuery>,
) -> impl IntoResponse {
    let ws = match git_ws(&st, q.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let (code, out, _) = run_git(
        &ws,
        &[
            "for-each-ref",
            "--sort=-creatordate",
            "--format=%(refname) %(objectname:short) %(creatordate:iso8601)",
            "refs/zcode-rust/checkpoints",
        ],
    )
    .await;
    let checkpoints: Vec<Value> = if code == 0 {
        out.lines()
            .filter_map(|l| {
                let mut parts = l.splitn(3, ' ');
                let r = parts.next()?;
                let c = parts.next().unwrap_or("");
                let d = parts.next().unwrap_or("");
                Some(json!({"ref": r, "commit": c, "date": d}))
            })
            .collect()
    } else {
        vec![]
    };
    Json(json!({"checkpoints": checkpoints})).into_response()
}
async fn git_checkpoint_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<GitCheckpointBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let ws = match git_ws(&st, body.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let mut rt = st.runtime();
    rt.config.permission_mode = zcode_core::PermissionMode::WorkspaceWrite;
    match rt
        .execute_tool("git", json!({"op": "checkpoint"}), &ws.to_string_lossy())
        .await
    {
        Ok(v) => Json(json!({"ok": true, "checkpoint": v})).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}
async fn git_restore_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<GitCheckpointBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let Some(refname) = &body.ref_ else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "ref required"})),
        )
            .into_response();
    };
    let ws = match git_ws(&st, body.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let mut rt = st.runtime();
    rt.config.permission_mode = zcode_core::PermissionMode::Full;
    match rt
        .execute_tool(
            "git",
            json!({"op": "restore_checkpoint", "ref": refname}),
            &ws.to_string_lossy(),
        )
        .await
    {
        Ok(v) => Json(json!({"ok": true, "result": v})).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

#[derive(Deserialize)]
pub struct GitRestorePreviewQuery {
    #[serde(rename = "ref")]
    pub ref_: String,
    #[serde(default)]
    pub workspace: Option<String>,
}

/// Preview a checkpoint restore without touching the worktree: validates the
/// ref and lists untracked files a restore would leave in place, so the UI
/// can say exactly what survives before the user confirms.
async fn git_restore_preview_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GitRestorePreviewQuery>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let ws = match git_ws(&st, q.workspace.as_deref()) {
        Ok(w) => w,
        Err((c, j)) => return (c, j).into_response(),
    };
    let rt = st.runtime();
    match rt
        .execute_tool(
            "git",
            json!({"op": "restore_preview", "ref": q.ref_}),
            &ws.to_string_lossy(),
        )
        .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

#[derive(Deserialize)]
pub struct ModelsQuery {
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
}
async fn list_models_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ModelsQuery>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let mut cfg = st.effective_config();
    if let Some(k) = &q.kind {
        cfg.provider = zcode_core::ProviderKind::parse_kind(k);
    }
    if let Some(b) = &q.base_url {
        cfg.base_url = b.clone();
    }
    let provider = build_provider(
        cfg.provider,
        &cfg.base_url,
        credentials::resolve_api_key(&cfg, Some(st.credentials.as_ref())),
        20,
    );
    match tokio::time::timeout(std::time::Duration::from_secs(25), provider.list_models()).await {
        Ok(Ok(models)) => Json(json!({"provider": provider.name(), "kind": format!("{:?}", cfg.provider), "models": models})).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_GATEWAY, Json(json!({"error": e.to_string().chars().take(300).collect::<String>()}))).into_response(),
        Err(_) => (StatusCode::GATEWAY_TIMEOUT, Json(json!({"error": "model listing timed out"}))).into_response(),
    }
}

#[derive(Deserialize)]
pub struct RawFileQuery {
    pub path: String,
    #[serde(default)]
    pub workspace: Option<String>,
}
/// Serve a confined workspace file's raw bytes (e.g. computer_use screenshots
/// for <img> preview). Extension-based content type; 16 MiB cap.
async fn get_raw_file(
    State(st): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<RawFileQuery>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let ws = q.workspace.clone().unwrap_or_else(|| {
        st.effective_config()
            .workspace
            .to_string_lossy()
            .to_string()
    });
    let abs = match zcode_tools::confine_path(std::path::Path::new(&ws), &q.path) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    let meta = match std::fs::metadata(&abs) {
        Ok(m) if m.is_file() => m,
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "file not found"})),
            )
                .into_response()
        }
    };
    if meta.len() > 16 * 1024 * 1024 {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({"error": "file too large"})),
        )
            .into_response();
    }
    let bytes = match std::fs::read(&abs) {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    let ctype = match abs
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "md" => "text/markdown; charset=utf-8",
        "txt" | "log" => "text/plain; charset=utf-8",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    ([(axum::http::header::CONTENT_TYPE, ctype)], bytes).into_response()
}

#[derive(Deserialize)]
pub struct HookRunBody {
    pub event: String,
    #[serde(default)]
    pub plugin: Option<String>,
    #[serde(default)]
    pub input: Option<Value>,
}
async fn run_hooks_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<HookRunBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if !matches!(body.event.as_str(), "on_turn_start" | "on_tool_call") {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("unknown hook event '{}'", body.event)})),
        )
            .into_response();
    }
    let rt = st.runtime();
    let input = body.input.unwrap_or_else(|| json!({"manual": true}));
    let mut results: Vec<Value> = rt
        .run_hooks_detailed(&body.event, input)
        .await
        .into_iter()
        .filter(|r| body.plugin.as_deref().map(|p| p == r.plugin).unwrap_or(true))
        .map(|r| {
            json!({"plugin": r.plugin, "event": r.event, "exit_code": r.exit_code, "stdout": r.stdout, "stderr": r.stderr})
        })
        .collect();
    if results.is_empty() {
        results.push(json!({"note": "no enabled plugin hooks matched"}));
    }
    Json(json!({"results": results})).into_response()
}

/// Indexes of automations due at `now_ms`: enabled and either never run
/// (`last_run_at` missing/0) or interval elapsed since the last run.
fn due_automation_indexes(items: &[Value], now_ms: i64) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| {
            if it.get("enabled").and_then(|v| v.as_bool()) != Some(true) {
                return None;
            }
            let interval_min = it
                .get("interval_minutes")
                .and_then(|v| v.as_i64())
                .unwrap_or(1440)
                .max(1);
            let last = it.get("last_run_at").and_then(|v| v.as_i64()).unwrap_or(0);
            if last <= 0 || now_ms - last >= interval_min * 60_000 {
                Some(i)
            } else {
                None
            }
        })
        .collect()
}

/// Background scheduler: every 20s, run due automations from the
/// `automations` setting as real agent turns in fresh titled sessions.
/// `last_run_at` is stamped before the run so overlapping ticks cannot
/// double-run an item.
async fn automation_scheduler(st: AppState) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        let items: Vec<Value> = match st.store.get_setting("automations") {
            Ok(Some(Value::Array(a))) => a,
            _ => continue,
        };
        if items.is_empty() {
            continue;
        }
        let now = zcode_core::now_ms();
        // Auto-archive (Settings → Archive management): archive sessions
        // whose last update is older than the retention window.
        let auto_archive = matches!(
            st.store.get_setting("archive_auto"),
            Ok(Some(ref v)) if v.as_bool() == Some(true)
        );
        if auto_archive {
            let retention_days = st
                .store
                .get_setting("archive_retention_days")
                .ok()
                .flatten()
                .and_then(|v| v.as_i64())
                .unwrap_or(30)
                .clamp(1, 3650);
            let cutoff = now - retention_days * 86_400_000;
            if let Ok(sessions) = st.store.list_sessions(500) {
                for mut sess in sessions {
                    if !sess.archived && sess.updated_at < cutoff {
                        sess.archived = true;
                        let _ = st.store.save_session(&sess);
                    }
                }
            }
        }
        for idx in due_automation_indexes(&items, now) {
            let (name, prompt) = {
                let items_now: Vec<Value> = match st.store.get_setting("automations") {
                    Ok(Some(Value::Array(a))) => a,
                    _ => continue,
                };
                let Some(item) = items_now.get(idx) else {
                    continue;
                };
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Automation")
                    .to_string();
                let prompt = item
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if prompt.is_empty() {
                    continue;
                }
                // Stamp last_run_at before running (at-most-once per tick).
                let mut stamped = items_now.clone();
                if let Some(obj) = stamped[idx].as_object_mut() {
                    obj.insert("last_run_at".into(), json!(now));
                }
                let _ = st.store.set_setting("automations", &Value::Array(stamped));
                (name, prompt)
            };
            let eff = st.effective_config();
            let mut sess = Session::new(
                eff.workspace.to_string_lossy().to_string(),
                eff.model.clone(),
            );
            sess.title = format!("Automation: {name}");
            let _ = st.store.save_session(&sess);
            let mut rt = st.runtime();
            let _ = rt.refresh_mcp_tools().await;
            let (tx, mut rx) = mpsc::channel::<AgentEvent>(128);
            let run = rt.run_turn(&mut sess, &prompt, CancelToken::new(), tx);
            let drain = async { while rx.recv().await.is_some() {} };
            let _ = tokio::join!(run, drain);
            let _ = st.store.save_session(&sess);
            eprintln!("[automations] ran '{name}' -> session {}", sess.id);
        }
    }
}

#[derive(Deserialize)]
pub struct PluginInstallBody {
    pub source: String,
}
fn valid_plugin_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}
fn copy_plugin_dir(
    src: &std::path::Path,
    dest: &std::path::Path,
    count: &mut u32,
    bytes: &mut u64,
) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_symlink() {
            return Err(format!(
                "refusing to copy symlink {}",
                entry.path().display()
            ));
        }
        *count += 1;
        if *count > 300 {
            return Err("plugin contains more than 300 entries".into());
        }
        let to = dest.join(entry.file_name());
        if ft.is_dir() {
            copy_plugin_dir(&entry.path(), &to, count, bytes)?;
        } else if ft.is_file() {
            let size = entry.metadata().map_err(|e| e.to_string())?.len();
            *bytes += size;
            if *bytes > 20 * 1024 * 1024 {
                return Err("plugin exceeds 20 MiB".into());
            }
            std::fs::copy(entry.path(), &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
/// Install a plugin from a local folder (must contain plugin.json) into
/// `<workspace>/.zcode/plugins/<name>`. No network fetch, no overwrite.
async fn install_plugin(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PluginInstallBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let ws = st.effective_config().workspace;
    let src_raw = std::path::PathBuf::from(&body.source);
    let src_joined = if src_raw.is_absolute() {
        src_raw
    } else {
        ws.join(src_raw)
    };
    let src = match std::fs::canonicalize(&src_joined) {
        Ok(p) if p.is_dir() => p,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": format!("source folder not found: {}", body.source)})),
            )
                .into_response()
        }
    };
    let manifest = src.join("plugin.json");
    let text = match std::fs::read_to_string(&manifest) {
        Ok(t) => t,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "source folder must contain plugin.json"})),
            )
                .into_response()
        }
    };
    let v: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": format!("invalid plugin.json: {e}")})),
            )
                .into_response()
        }
    };
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .or_else(|| src.file_name().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_default();
    if !valid_plugin_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("invalid plugin name '{name}'")})),
        )
            .into_response();
    }
    let dest = ws.join(".zcode").join("plugins").join(&name);
    if dest.exists() {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": format!("plugin '{name}' is already installed at {}; remove it first", dest.display())})),
        )
            .into_response();
    }
    let (mut count, mut bytes) = (0u32, 0u64);
    match copy_plugin_dir(&src, &dest, &mut count, &mut bytes) {
        Ok(()) => {
            Json(json!({"installed": name, "path": dest.display().to_string(), "entries": count}))
                .into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

#[derive(Deserialize)]
pub struct SkillInstallBody {
    pub source: String,
}
/// Install a skill from a local folder (must contain SKILL.md) into
/// `<workspace>/.zcode/skills/<name>`. Name comes from SKILL.md frontmatter
/// (`name:`) or the folder name.
async fn install_skill(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SkillInstallBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let ws = st.effective_config().workspace;
    let src_raw = std::path::PathBuf::from(&body.source);
    let src_joined = if src_raw.is_absolute() {
        src_raw
    } else {
        ws.join(src_raw)
    };
    let src = match std::fs::canonicalize(&src_joined) {
        Ok(p) if p.is_dir() => p,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": format!("source folder not found: {}", body.source)})),
            )
                .into_response()
        }
    };
    let skill_md = src.join("SKILL.md");
    let text = match std::fs::read_to_string(&skill_md) {
        Ok(t) => t,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "source folder must contain SKILL.md"})),
            )
                .into_response()
        }
    };
    let from_frontmatter = text.lines().find_map(|l| {
        let t = l.trim();
        t.strip_prefix("name:")
            .map(|v| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
    });
    let name = from_frontmatter
        .filter(|s| !s.is_empty())
        .or_else(|| src.file_name().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_default();
    if !valid_plugin_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("invalid skill name '{name}'")})),
        )
            .into_response();
    }
    let dest = ws.join(".zcode").join("skills").join(&name);
    if dest.exists() {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": format!("skill '{name}' is already installed at {}; remove it first", dest.display())})),
        )
            .into_response();
    }
    let (mut count, mut bytes) = (0u32, 0u64);
    match copy_plugin_dir(&src, &dest, &mut count, &mut bytes) {
        Ok(()) => {
            Json(json!({"installed": name, "path": dest.display().to_string(), "entries": count}))
                .into_response()
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    }
}

#[derive(Deserialize)]
pub struct SessionImportBody {
    pub sessions: Value,
}
/// Import exported conversations ({sessions:[...]} from Settings → Data sync).
/// New ids are assigned; messages are validated by deserialization.
async fn import_sessions(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SessionImportBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let arr = match body.sessions.as_array() {
        Some(a) if a.len() <= 100 => a.clone(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "sessions must be an array of at most 100 items"})),
            )
                .into_response()
        }
    };
    let eff = st.effective_config();
    let mut ids: Vec<String> = Vec::new();
    let mut skipped = 0usize;
    for item in &arr {
        let messages: Vec<zcode_core::Message> =
            match item.get("messages").cloned().map(serde_json::from_value) {
                Some(Ok(m)) => m,
                _ => {
                    skipped += 1;
                    continue;
                }
            };
        if messages.len() > 1000 {
            skipped += 1;
            continue;
        }
        let ws = item
            .get("workspace")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| eff.workspace.to_string_lossy().to_string());
        let model = item
            .get("model")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| eff.model.clone());
        let mut sess = Session::new(ws, model);
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Imported task")
            .trim();
        sess.title = if title.is_empty() {
            "Imported task".into()
        } else {
            title.chars().take(200).collect()
        };
        sess.messages = messages;
        if let Some(c) = item.get("created_at").and_then(|v| v.as_i64()) {
            if c > 0 {
                sess.created_at = c;
            }
        }
        if let Some(u) = item.get("updated_at").and_then(|v| v.as_i64()) {
            if u > 0 {
                sess.updated_at = u;
            }
        }
        if let Some(u) = item
            .get("total_usage")
            .and_then(|v| serde_json::from_value::<zcode_core::Usage>(v.clone()).ok())
        {
            sess.total_usage = u;
        }
        if st.store.save_session(&sess).is_ok() {
            ids.push(sess.id.clone());
        } else {
            skipped += 1;
        }
    }
    Json(json!({"imported": ids.len(), "skipped": skipped, "ids": ids})).into_response()
}

/// Remove an installed skill/plugin directory from a known extensions root.
/// Only workspace/user roots are searched; the target must stay inside the
/// root (canonicalized) and contain the expected manifest.
async fn delete_extension_dir(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path((kind, name)): Path<(String, String)>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if !valid_plugin_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("invalid name '{name}'")})),
        )
            .into_response();
    }
    let ws = st.effective_config().workspace;
    let (roots, manifest): (Vec<std::path::PathBuf>, &str) = match kind.as_str() {
        "skills" => (
            vec![
                ws.join(".zcode").join("skills"),
                ws.join(".agents").join("skills"),
                st.config.data_dir.join("skills"),
            ],
            "SKILL.md",
        ),
        "plugins" => (
            vec![
                ws.join(".zcode").join("plugins"),
                st.config.data_dir.join("plugins"),
            ],
            "plugin.json",
        ),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "kind must be skills|plugins"})),
            )
                .into_response()
        }
    };
    for root in roots {
        let candidate = root.join(&name);
        let Ok(canon_root) = std::fs::canonicalize(&root) else {
            continue;
        };
        let Ok(canon) = std::fs::canonicalize(&candidate) else {
            continue;
        };
        if !canon.starts_with(&canon_root) || !canon.is_dir() || !canon.join(manifest).exists() {
            continue;
        }
        return match std::fs::remove_dir_all(&canon) {
            Ok(()) => {
                Json(json!({"deleted": name, "path": canon.display().to_string()})).into_response()
            }
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e.to_string()})),
            )
                .into_response(),
        };
    }
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": format!("{kind} '{name}' not found in any extensions root")})),
    )
        .into_response()
}

// ----- Whiteboards: named stroke sketches stored under <ws>/.zcode/whiteboards -----

fn whiteboard_dir(ws: &std::path::Path) -> std::path::PathBuf {
    ws.join(".zcode").join("whiteboards")
}

fn valid_board_name(name: &str) -> bool {
    valid_plugin_name(name) && !name.to_ascii_lowercase().ends_with(".json")
}

fn board_counts(v: &Value) -> (usize, usize) {
    let Some(strokes) = v.get("strokes").and_then(|s| s.as_array()) else {
        return (0, 0);
    };
    // Strokes are either legacy point arrays or {c, p} colored objects.
    let points: usize = strokes
        .iter()
        .map(|s| {
            if let Some(a) = s.as_array() {
                a.len()
            } else if let Some(p) = s.get("p").and_then(|x| x.as_array()) {
                p.len()
            } else {
                0
            }
        })
        .sum();
    (strokes.len(), points)
}

fn valid_stroke_shape(s: &Value) -> bool {
    fn pairs_ok(v: &Value) -> bool {
        v.as_array()
            .map(|pts| {
                pts.iter().all(|p| {
                    p.as_array()
                        .map(|pair| pair.len() == 2 && pair.iter().all(|n| n.is_number()))
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false)
    }
    if s.as_array().is_some() {
        return pairs_ok(s);
    }
    // Colored stroke object: {"c": "#rrggbb", "p": [[x, y], ...]}
    match s.get("p") {
        Some(p) => pairs_ok(p) && s.get("c").map(|c| c.is_string()).unwrap_or(true),
        None => false,
    }
}

async fn list_whiteboards(State(st): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let dir = whiteboard_dir(&st.effective_config().workspace);
    let mut boards = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e != "json").unwrap_or(true) {
                continue;
            }
            let Some(name) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else {
                continue;
            };
            let (strokes, points) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{FEFF}')).ok())
                .map(|v| board_counts(&v))
                .unwrap_or((0, 0));
            let updated_at = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            boards.push(json!({"name": name, "strokes": strokes, "points": points, "updated_at": updated_at}));
        }
    }
    boards.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Json(json!({"boards": boards})).into_response()
}

async fn get_whiteboard(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if !valid_board_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid board name"})),
        )
            .into_response();
    }
    let path = whiteboard_dir(&st.effective_config().workspace).join(format!("{name}.json"));
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<Value>(text.trim_start_matches('\u{FEFF}')) {
            Ok(v) => Json(v).into_response(),
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e.to_string()})),
            )
                .into_response(),
        },
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("whiteboard '{name}' not found")})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct WhiteboardSaveBody {
    pub name: String,
    pub strokes: Value,
}

async fn save_whiteboard(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<WhiteboardSaveBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if !valid_board_name(&body.name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid board name"})),
        )
            .into_response();
    }
    let strokes_ok = body
        .strokes
        .as_array()
        .map(|arr| arr.iter().all(valid_stroke_shape))
        .unwrap_or(false);
    if !strokes_ok {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "strokes must be an array of [x, y] point arrays"})),
        )
            .into_response();
    }
    let dir = whiteboard_dir(&st.effective_config().workspace);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let doc = json!({"name": body.name, "strokes": body.strokes, "updated_at": now});
    let path = dir.join(format!("{}.json", body.name));
    match std::fs::write(&path, serde_json::to_string_pretty(&doc).unwrap_or_default()) {
        Ok(()) => Json(json!({"saved": body.name, "strokes": doc["strokes"].as_array().map(|a| a.len()).unwrap_or(0)})).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response(),
    }
}

async fn delete_whiteboard(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if !valid_board_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid board name"})),
        )
            .into_response();
    }
    let path = whiteboard_dir(&st.effective_config().workspace).join(format!("{name}.json"));
    match std::fs::remove_file(&path) {
        Ok(()) => Json(json!({"deleted": name})).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("whiteboard '{name}' not found")})),
        )
            .into_response(),
    }
}

/// Host-header allowlist: only loopback names and RFC1918 address literals
/// may reach the API. This blocks DNS-rebinding style attacks (a public
/// hostname resolving to 127.0.0.1) while keeping LAN relay endpoints
/// (http://192.168.x.x:3030) working. Missing Host (HTTP/1.0 clients) passes.
fn host_allowed(host: &str) -> bool {
    let h = host.trim();
    let hostname = match h.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => h,
    }
    .trim_matches(|c| c == '[' || c == ']')
    .to_ascii_lowercase();
    if hostname == "localhost" || hostname == "host.docker.internal" {
        return true;
    }
    if let Ok(ip) = hostname.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private();
    }
    hostname == "::1"
}

async fn host_guard(
    req: axum::http::Request<axum::body::Body>,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if let Some(host) = req.headers().get("host").and_then(|v| v.to_str().ok()) {
        if !host_allowed(host) {
            return (StatusCode::MISDIRECTED_REQUEST, "host not allowed").into_response();
        }
    }
    next.run(req).await
}

// ----- Database backups: list snapshots; restore queues a pending swap
// that Store::open applies on next launch (restart required). -----

fn backup_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("zcode-rust.db.bak-")
                || name.starts_with("zcode-rust.db.pre-restore-")
            {
                out.push(e.path());
            }
        }
    }
    out.sort();
    out.reverse();
    out
}

async fn list_backups(State(st): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let backups: Vec<Value> = backup_files(&st.config.data_dir)
        .iter()
        .map(|p| {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let (size, modified_at) = p
                .metadata()
                .map(|m| {
                    (
                        m.len(),
                        m.modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0),
                    )
                })
                .unwrap_or((0, 0));
            json!({"name": name, "size": size, "modified_at": modified_at})
        })
        .collect();
    Json(json!({"backups": backups})).into_response()
}

async fn restore_backup(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let valid = (name.starts_with("zcode-rust.db.bak-")
        || name.starts_with("zcode-rust.db.pre-restore-"))
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..");
    if !valid {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid backup name"})),
        )
            .into_response();
    }
    if !st.config.data_dir.join(&name).exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("backup '{name}' not found")})),
        )
            .into_response();
    }
    match std::fs::write(st.config.data_dir.join("restore-pending.txt"), &name) {
        Ok(()) => Json(json!({"restore_pending": name, "restart_required": true})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct FileCreateBody {
    pub path: String,
}

/// Create an empty workspace file (Files pane "New file"). Direct endpoint
/// rather than the agent tool path: tool execution in Ask mode waits for a
/// chat approval that panel-initiated calls can never receive.
async fn create_file_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FileCreateBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let rel = body.path.trim().replace('\\', "/");
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.split('/').any(|seg| seg == ".." || seg == ".git")
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "path must be workspace-relative without '..' or '.git'"})),
        )
            .into_response();
    }
    let ws = st.effective_config().workspace;
    let Ok(ws_canon) = std::fs::canonicalize(&ws) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "workspace unavailable"})),
        )
            .into_response();
    };
    let target = ws.join(&rel);
    if target.exists() {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": format!("file '{rel}' already exists")})),
        )
            .into_response();
    }
    let Some(parent) = target.parent() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid path"})),
        )
            .into_response();
    };
    match std::fs::canonicalize(parent) {
        Ok(parent_canon) if parent_canon.starts_with(&ws_canon) => {}
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "path escapes the workspace"})),
            )
                .into_response()
        }
    }
    match std::fs::write(&target, b"") {
        Ok(()) => Json(json!({"created": rel})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

/// Create a workspace directory (Files pane "New folder"). The parent must
/// already exist inside the workspace; no intermediate directories are made.
async fn mkdir_file_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FileCreateBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let rel = body.path.trim().replace('\\', "/");
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.split('/').any(|seg| seg == ".." || seg == ".git")
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "path must be workspace-relative without '..' or '.git'"})),
        )
            .into_response();
    }
    let ws = st.effective_config().workspace;
    let Ok(ws_canon) = std::fs::canonicalize(&ws) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "workspace unavailable"})),
        )
            .into_response();
    };
    let target = ws.join(&rel);
    if target.exists() {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": format!("path '{rel}' already exists")})),
        )
            .into_response();
    }
    let Some(parent) = target.parent() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid path"})),
        )
            .into_response();
    };
    let parent_canon = match std::fs::canonicalize(parent) {
        Ok(c) if c.starts_with(&ws_canon) && c.is_dir() => c,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "parent folder must exist inside the workspace"})),
            )
                .into_response()
        }
    };
    let Some(file_name) = target.file_name() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid path"})),
        )
            .into_response();
    };
    match std::fs::create_dir(parent_canon.join(file_name)) {
        Ok(()) => Json(json!({"created_dir": rel})).into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (
            StatusCode::CONFLICT,
            Json(json!({"error": format!("path '{rel}' already exists")})),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct FileDeleteBody {
    pub path: String,
}

/// Delete a workspace file (Files pane). Confined to the workspace, files
/// only (never directories, never .git internals).
async fn delete_file_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FileDeleteBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let rel = body.path.trim().replace('\\', "/");
    if rel.is_empty()
        || rel.starts_with('/')
        || rel.split('/').any(|seg| seg == "..")
        || rel.starts_with(".git/")
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "path must be workspace-relative without '..'"})),
        )
            .into_response();
    }
    let ws = st.effective_config().workspace;
    let Ok(ws_canon) = std::fs::canonicalize(&ws) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "workspace unavailable"})),
        )
            .into_response();
    };
    let target = ws.join(&rel);
    let Ok(canon) = std::fs::canonicalize(&target) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("file '{rel}' not found")})),
        )
            .into_response();
    };
    if !canon.starts_with(&ws_canon) || !canon.is_file() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "path escapes the workspace or is not a file"})),
        )
            .into_response();
    }
    match std::fs::remove_file(&canon) {
        Ok(()) => Json(json!({"deleted": rel})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct FileRenameBody {
    pub from: String,
    pub to: String,
}

/// Rename/move a workspace file (Files pane). Both paths must be
/// workspace-relative without '..' or .git internals; target must not exist.
async fn rename_file_ep(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FileRenameBody>,
) -> impl IntoResponse {
    if let Err(code) = st.check_auth(&headers, None) {
        return (code, Json(json!({"error": "unauthorized"}))).into_response();
    }
    let clean = |p: &str| p.trim().replace('\\', "/");
    let from = clean(&body.from);
    let to = clean(&body.to);
    let valid = |p: &str| {
        !p.is_empty()
            && !p.starts_with('/')
            && !p.split('/').any(|seg| seg == "..")
            && !p.starts_with(".git/")
            && p != ".git"
    };
    if !valid(&from) || !valid(&to) || from == to {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid from/to path"})),
        )
            .into_response();
    }
    let ws = st.effective_config().workspace;
    let Ok(ws_canon) = std::fs::canonicalize(&ws) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "workspace unavailable"})),
        )
            .into_response();
    };
    let src = ws.join(&from);
    let Ok(src_canon) = std::fs::canonicalize(&src) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("file '{from}' not found")})),
        )
            .into_response();
    };
    if !src_canon.starts_with(&ws_canon) || !src_canon.is_file() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "source escapes the workspace or is not a file"})),
        )
            .into_response();
    }
    let dest = ws.join(&to);
    if dest.exists() {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": format!("file '{to}' already exists")})),
        )
            .into_response();
    }
    let Some(parent) = dest.parent() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid target path"})),
        )
            .into_response();
    };
    match std::fs::canonicalize(parent) {
        Ok(parent_canon) if parent_canon.starts_with(&ws_canon) => {}
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "target escapes the workspace"})),
            )
                .into_response()
        }
    }
    match std::fs::rename(&src_canon, &dest) {
        Ok(()) => Json(json!({"renamed": from, "to": to})).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

pub fn router(state: AppState, static_dir: Option<std::path::PathBuf>) -> Router {
    // CORS: allow the Tauri webview origin and local dev origins only.
    // (The release desktop app serves the UI from tauri://localhost /
    // http://tauri.localhost, which is cross-origin to the HTTP API.)
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(
            [
                "http://tauri.localhost",
                "https://tauri.localhost",
                "tauri://localhost",
                "http://localhost:5173",
                "http://127.0.0.1:5173",
                "http://localhost:3030",
                "http://127.0.0.1:3030",
            ]
            .iter()
            .map(|s| axum::http::HeaderValue::from_str(s).expect("static origin"))
            .collect::<Vec<_>>(),
        )
        .allow_methods(tower_http::cors::Any)
        .allow_headers(tower_http::cors::Any);
    let mut r = Router::new()
        .route("/health", get(health))
        .route("/api/config", get(get_config))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/sessions", get(list_sessions).post(create_session))
        .route("/api/sessions/search", get(search_sessions))
        .route(
            "/api/sessions/:id",
            get(get_session)
                .delete(delete_session)
                .put(rename_session)
                .post(archive_session),
        )
        .route("/api/sessions/:id/chat", post(chat_sse))
        .route("/api/sessions/:id/cancel", post(cancel_session))
        .route("/api/tools", get(list_tools))
        .route("/api/tools/execute", post(execute_tool))
        .route("/api/files/raw", get(get_raw_file))
        .route("/api/files/create", post(create_file_ep))
        .route("/api/files/mkdir", post(mkdir_file_ep))
        .route("/api/files/delete", post(delete_file_ep))
        .route("/api/files/rename", post(rename_file_ep))
        .route("/api/extensions/hooks/run", post(run_hooks_ep))
        .route("/api/extensions/install", post(install_plugin))
        .route("/api/extensions/install-skill", post(install_skill))
        .route(
            "/api/extensions/delete/:kind/:name",
            axum::routing::delete(delete_extension_dir),
        )
        .route("/api/sessions/import", post(import_sessions))
        .route(
            "/api/mcp/servers",
            get(list_mcp_servers).post(upsert_mcp_server),
        )
        .route(
            "/api/mcp/servers/:name",
            axum::routing::delete(delete_mcp_server),
        )
        .route("/api/mcp/servers/:name/enabled", post(set_mcp_enabled))
        .route(
            "/api/mcp/servers/:name/disconnect",
            post(disconnect_mcp_server),
        )
        .route("/api/mcp/servers/:name/tools", get(list_mcp_tools))
        .route("/api/mcp/servers/:name/ping", post(ping_mcp_server))
        .route("/api/mcp/discover", get(discover_mcp))
        .route("/api/mcp/prompts", get(discover_mcp_prompts))
        .route("/api/mcp/prompts/get", get(get_mcp_prompt))
        .route("/api/mcp/resources", get(discover_mcp_resources))
        .route("/api/mcp/resources/read", get(read_mcp_resource))
        .route("/api/extensions", get(list_extensions))
        .route("/api/extensions/toggle", post(toggle_extension))
        .route(
            "/api/whiteboards",
            get(list_whiteboards).post(save_whiteboard),
        )
        .route(
            "/api/whiteboards/:name",
            get(get_whiteboard).delete(delete_whiteboard),
        )
        .route("/api/backups", get(list_backups))
        .route("/api/backups/:name/restore", post(restore_backup))
        .route("/api/extensions/skills/:name", get(get_skill_content))
        .route("/api/profiles", get(list_profiles).post(create_profile))
        .route("/api/profiles/:id", axum::routing::delete(delete_profile))
        .route("/api/profiles/:id/activate", post(activate_profile))
        .route("/api/credentials", post(set_credential))
        .route(
            "/api/credentials/:provider",
            get(credential_status).delete(delete_credential),
        )
        .route("/api/providers/health", get(provider_health))
        .route("/api/models", get(list_models_ep))
        .route("/api/git/status", get(git_status_ep))
        .route("/api/git/diff", get(git_diff_ep))
        .route("/api/git/stage", post(git_stage_ep))
        .route("/api/git/unstage", post(git_unstage_ep))
        .route("/api/git/commit", post(git_commit_ep))
        .route("/api/git/checkpoints", get(git_checkpoints_ep))
        .route("/api/git/checkpoint", post(git_checkpoint_ep))
        .route("/api/git/restore", post(git_restore_ep))
        .route("/api/git/restore-preview", get(git_restore_preview_ep))
        .route("/api/approvals/pending", get(list_pending_approvals))
        .route("/api/approvals/history", get(approval_history))
        .route("/api/approvals/:id/decide", post(decide_approval))
        .route("/api/terminals", get(list_terminals).post(create_terminal))
        .route("/api/terminals/:id", axum::routing::delete(kill_terminal))
        .route("/api/terminals/:id/input", post(terminal_input))
        .route("/api/terminals/:id/resize", post(terminal_resize))
        .route("/ws/chat", get(ws_chat))
        .route("/ws/terminals/:id", get(ws_terminal))
        .route("/ws/files", get(ws_files))
        .route("/api/remote/hosts", get(list_hosts).post(register_host))
        .route("/api/remote/hosts/:id", axum::routing::delete(delete_host))
        .route("/api/remote/hosts/:id/heartbeat", post(heartbeat_host))
        .route("/api/remote/hosts/:id/ack", post(ack_remote_event))
        .route(
            "/api/remote/events",
            get(replay_remote_events).post(append_remote_event),
        )
        .route("/api/remote/hosts/:id/execute", post(execute_on_host))
        .route("/api/remote/execute-local", post(execute_local))
        .route("/api/plugins/audit", get(plugin_audit))
        .route("/api/subagents", post(run_subagent_ep))
        .route("/api/subagents/batch", post(run_subagents_ep))
        .layer(cors)
        .layer(axum::middleware::from_fn(host_guard))
        .with_state(state);
    if let Some(dir) = static_dir {
        if dir.exists() {
            r = r.fallback_service(
                tower_http::services::ServeDir::new(dir).append_index_html_on_directories(true),
            );
        }
    }
    r
}

pub async fn serve(
    config: AppConfig,
    bind: String,
    port: u16,
    static_dir: Option<std::path::PathBuf>,
) -> anyhow::Result<()> {
    let store = Store::open(&config.db_path())?;
    let token = std::env::var("ZCODE_RUST_TOKEN")
        .ok()
        .filter(|s| !s.is_empty());
    let mcp = Arc::new(McpManager::new(30));
    {
        let mut dirs = vec![config.workspace.clone(), config.data_dir.clone()];
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(std::path::PathBuf::from(home));
        }
        #[cfg(windows)]
        if let Ok(profile) = std::env::var("USERPROFILE") {
            dirs.push(std::path::PathBuf::from(profile));
        }
        let mut found = zcode_mcp::load_configs_from_dirs(&dirs);
        if let Ok(Some(saved)) = store.get_setting("mcp_servers") {
            let saved_cfgs: Vec<zcode_mcp::McpServerConfig> =
                serde_json::from_value(saved).unwrap_or_default();
            for c in saved_cfgs {
                if !found.iter().any(|f| f.name == c.name) {
                    found.push(c);
                }
            }
        }
        for cfg in found {
            let _ = mcp.upsert_config(cfg).await;
        }
    }
    let (file_tx, _file_rx) = broadcast::channel::<String>(256);
    let _file_watcher = spawn_file_watcher(config.workspace.clone(), file_tx.clone());
    let workspace = config.workspace.clone();
    let state = AppState {
        config,
        store,
        cancels: Arc::new(Mutex::new(HashMap::new())),
        terminals: Arc::new(TerminalManager::new(workspace)),
        approvals: Arc::new(ApprovalManager::default()),
        mcp,
        hosts: Arc::new(Mutex::new(Default::default())),
        event_log: Arc::new(Mutex::new(Vec::new())),
        next_seq: Arc::new(std::sync::atomic::AtomicU64::new(1)),
        acks: Arc::new(Mutex::new(Default::default())),
        file_events: file_tx.clone(),
        credentials: credentials::store_from_env()
            .unwrap_or_else(|| Arc::new(credentials::NoopCredentialStore)),
        audit_log: Arc::new(std::sync::Mutex::new(Vec::new())),
        auth_token: token,
    };
    tokio::spawn(automation_scheduler(state.clone()));
    let app = router(state, static_dir);
    let listener = tokio::net::TcpListener::bind(format!("{bind}:{port}")).await?;
    tracing::info!(%bind, port, "zcode-rust server listening");
    axum::serve(listener, app).await?;
    Ok(())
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
    #[tokio::test]
    async fn health_and_mock_chat() {
        let dir = std::env::temp_dir().join(format!("zcode-server-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = AppConfig::new(dir.clone());
        cfg.data_dir = dir.join(".data");
        let store = Store::open(&cfg.db_path()).unwrap();
        let state = AppState {
            config: cfg.clone(),
            store,
            cancels: Arc::new(Mutex::new(Default::default())),
            terminals: Arc::new(TerminalManager::new(cfg.workspace.clone())),
            approvals: Arc::new(ApprovalManager::default()),
            mcp: Arc::new(McpManager::new(30)),
            hosts: Arc::new(Mutex::new(Default::default())),
            event_log: Arc::new(Mutex::new(Vec::new())),
            next_seq: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            acks: Arc::new(Mutex::new(Default::default())),
            file_events: broadcast::channel(256).0,
            credentials: Arc::new(credentials::MemoryCredentialStore::default()),
            audit_log: Arc::new(std::sync::Mutex::new(Vec::new())),
            auth_token: None,
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(state, None);
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = reqwest::Client::new();
        let base = format!("http://{addr}");
        let h: Value = client
            .get(format!("{base}/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(h["status"], "ok");
        let s: Value = client
            .post(format!("{base}/api/sessions"))
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let sid = s["session"]["id"].as_str().unwrap().to_string();
        let resp = client
            .post(format!("{base}/api/sessions/{sid}/chat"))
            .json(&json!({"text":"hello there"}))
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success());
        let body = resp.text().await.unwrap();
        assert!(
            body.contains("Mock response") || body.contains("hello"),
            "body: {body}"
        );
        // Terminal lifecycle over HTTP: create -> list -> input -> kill.
        let t: Value = client
            .post(format!("{base}/api/terminals"))
            .json(&json!({"cols": 80, "rows": 24}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let tid = t["terminal"]["id"].as_str().unwrap().to_string();
        assert!(!tid.is_empty());
        let list: Value = client
            .get(format!("{base}/api/terminals"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(list["terminals"].as_array().unwrap().len(), 1);
        let inp = client
            .post(format!("{base}/api/terminals/{tid}/input"))
            .json(&json!({"data": "echo http-marker\r\n"}))
            .send()
            .await
            .unwrap();
        assert!(inp.status().is_success());
        let killed: Value = client
            .delete(format!("{base}/api/terminals/{tid}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(killed["killed"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn spawn_test_server(tag: &str) -> (String, std::path::PathBuf) {
        spawn_test_server_with_token(tag, None).await
    }
    async fn spawn_test_server_with_token(
        tag: &str,
        token: Option<&str>,
    ) -> (String, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("zcode-server-{tag}-{}", uniq_suffix()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cfg = AppConfig::new(dir.clone());
        cfg.data_dir = dir.join(".data");
        let store = Store::open(&cfg.db_path()).unwrap();
        let state = AppState {
            config: cfg.clone(),
            store,
            cancels: Arc::new(Mutex::new(Default::default())),
            terminals: Arc::new(TerminalManager::new(cfg.workspace.clone())),
            approvals: Arc::new(ApprovalManager::default()),
            mcp: Arc::new(McpManager::new(30)),
            hosts: Arc::new(Mutex::new(Default::default())),
            event_log: Arc::new(Mutex::new(Vec::new())),
            next_seq: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            acks: Arc::new(Mutex::new(Default::default())),
            file_events: broadcast::channel(256).0,
            credentials: Arc::new(credentials::MemoryCredentialStore::default()),
            audit_log: Arc::new(std::sync::Mutex::new(Vec::new())),
            auth_token: token.map(|s| s.to_string()),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(state, None);
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{addr}"), dir)
    }

    #[tokio::test]
    async fn remote_lease_heartbeat_replay_ack() {
        let (base, dir) = spawn_test_server("remote").await;
        let client = reqwest::Client::new();
        let h: Value = client
            .post(format!("{base}/api/remote/hosts"))
            .json(&json!({"name": "host-a", "ttl_secs": 30}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let hid = h["host"]["id"].as_str().unwrap().to_string();
        let h2: Value = client
            .post(format!("{base}/api/remote/hosts"))
            .json(&json!({"name": "host-b", "ttl_secs": 1}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let hid2 = h2["host"]["id"].as_str().unwrap().to_string();
        let hb: Value = client
            .post(format!("{base}/api/remote/hosts/{hid}/heartbeat"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(hb["ok"], true);
        let ev: Value = client
            .post(format!("{base}/api/remote/events"))
            .json(&json!({"event": {"type": "ping"}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let seq = ev["seq"].as_u64().unwrap();
        assert!(seq >= 1);
        let replay: Value = client
            .get(format!("{base}/api/remote/events?since=0"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(replay["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["seq"] == seq));
        let ack: Value = client
            .post(format!("{base}/api/remote/hosts/{hid}/ack"))
            .json(&json!({"seq": seq}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ack["acked_seq"], seq);
        tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
        let hosts: Value = client
            .get(format!("{base}/api/remote/hosts"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let ids: Vec<&str> = hosts["hosts"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h["id"].as_str())
            .collect();
        assert!(
            ids.contains(&hid.as_str()),
            "heartbeated host should survive: {ids:?}"
        );
        assert!(
            !ids.contains(&hid2.as_str()),
            "expired host should be pruned: {ids:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn subagent_endpoints_mock() {
        let (base, dir) = spawn_test_server("sub").await;
        let client = reqwest::Client::new();
        let r: Value = client
            .post(format!("{base}/api/subagents"))
            .json(&json!({"prompt": "summarize the workspace"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            r["result"]["summary"]
                .as_str()
                .unwrap()
                .contains("summarize the workspace"),
            "resp: {r}"
        );
        let batch: Value = client.post(format!("{base}/api/subagents/batch")).json(&json!({"concurrency": 2, "tasks": [{"prompt": "alpha task"}, {"prompt": "beta task"}]})).send().await.unwrap().json().await.unwrap();
        assert_eq!(batch["results"].as_array().unwrap().len(), 2);
        assert_eq!(batch["results"][0]["ok"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn file_watcher_emits_events() {
        let dir = std::env::temp_dir().join(format!("zcode-watch-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, mut rx) = broadcast::channel::<String>(64);
        let _watcher = spawn_file_watcher(dir.clone(), tx);
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        std::fs::write(dir.join("watched.txt"), "hello").unwrap();
        let mut found = false;
        let deadline = tokio::time::Instant::now() + tokio::time::Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(std::time::Duration::from_millis(500), rx.recv()).await {
                Ok(Ok(msg)) if msg.contains("watched.txt") => {
                    found = true;
                    break;
                }
                Ok(Ok(_)) => continue,
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(_)) => break,
                Err(_) => continue,
            }
        }
        assert!(found, "watcher should emit an event for watched.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn multi_host_routing_and_dedup() {
        // Host B: a second isolated server instance (its own workspace/db).
        let (base_b, dir_b) = spawn_test_server("hostb").await;
        let (base_a, dir_a) = spawn_test_server("hosta").await;
        let client = reqwest::Client::new();
        // Register B as a host of A with its execute-local endpoint.
        let h: Value = client
            .post(format!("{base_a}/api/remote/hosts"))
            .json(&json!({"name": "host-b", "endpoint_url": base_b, "ttl_secs": 60}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let hid = h["host"]["id"].as_str().unwrap().to_string();
        // Route an execution A -> B; the result must come from B's workspace.
        let routed: Value = client
            .post(format!("{base_a}/api/remote/hosts/{hid}/execute"))
            .json(&json!({"prompt": "remote routed task"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let ws = routed["result"]["result"]["workspace"]
            .as_str()
            .unwrap_or("");
        assert!(
            ws.contains("hostb"),
            "outcome workspace should be B's, got: {routed}"
        );
        assert!(routed["result"]["result"]["summary"]
            .as_str()
            .unwrap_or("")
            .contains("remote routed task"));
        // Dead host -> 502, not a crash.
        let h2: Value = client
            .post(format!("{base_a}/api/remote/hosts"))
            .json(&json!({"name": "dead", "endpoint_url": "http://127.0.0.1:1", "ttl_secs": 60}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let hid2 = h2["host"]["id"].as_str().unwrap().to_string();
        let dead = client
            .post(format!("{base_a}/api/remote/hosts/{hid2}/execute"))
            .json(&json!({"prompt": "nobody home"}))
            .send()
            .await
            .unwrap();
        assert_eq!(dead.status().as_u16(), 502);
        // Dedup: same client event id returns the original seq.
        let e1: Value = client
            .post(format!("{base_a}/api/remote/events"))
            .json(&json!({"event": {"id": "evt-1", "type": "x"}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let e2: Value = client
            .post(format!("{base_a}/api/remote/events"))
            .json(&json!({"event": {"id": "evt-1", "type": "x"}}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(e1["seq"], e2["seq"]);
        assert_eq!(e2["duplicate"], true);
        let _ = std::fs::remove_dir_all(&dir_a);
        let _ = std::fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn host_allowlist_blocks_rebinding_names() {
        assert!(host_allowed("127.0.0.1:3030"));
        assert!(host_allowed("localhost:5173"));
        assert!(host_allowed("[::1]:3030"));
        assert!(host_allowed("192.168.1.20:3030"));
        assert!(host_allowed("10.0.0.5:3030"));
        assert!(host_allowed("host.docker.internal:3030"));
        assert!(!host_allowed("evil.example.com:3030"));
        assert!(!host_allowed("8.8.8.8:3030"));
        assert!(!host_allowed("172.32.0.1:3030"));
    }

    #[tokio::test]
    async fn session_content_search() {
        let (base, dir) = spawn_test_server("contentsearch").await;
        let client = reqwest::Client::new();
        let sess: Value = client
            .post(format!("{base}/api/sessions"))
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let id = sess["session"]["id"].as_str().unwrap().to_string();
        let chat = client
            .post(format!("{base}/api/sessions/{id}/chat"))
            .json(&json!({"text": "please remember the needleword42 token"}))
            .send()
            .await
            .unwrap();
        assert!(chat.status().is_success());
        let _ = chat.text().await.unwrap();
        let found: Value = client
            .get(format!("{base}/api/sessions/search?q=needleword42"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let results = found["results"].as_array().unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["id"], id);
        assert!(results[0]["matches"].as_u64().unwrap_or(0) >= 1);
        assert!(results[0]["snippet"]
            .as_str()
            .unwrap()
            .contains("needleword42"));
        let none: Value = client
            .get(format!("{base}/api/sessions/search?q=zzz-no-such-text"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(none["results"].as_array().unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn file_create_roundtrip() {
        let (base, dir) = spawn_test_server("filecreate").await;
        let client = reqwest::Client::new();
        let ok = client
            .post(format!("{base}/api/files/create"))
            .json(&json!({"path": "notes-test.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status().as_u16(), 200);
        assert!(dir.join("notes-test.txt").exists());
        let dup = client
            .post(format!("{base}/api/files/create"))
            .json(&json!({"path": "notes-test.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(dup.status().as_u16(), 409);
        let del = client
            .post(format!("{base}/api/files/delete"))
            .json(&json!({"path": "notes-test.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(del.status().as_u16(), 200);
        assert!(!dir.join("notes-test.txt").exists());
        let del_again = client
            .post(format!("{base}/api/files/delete"))
            .json(&json!({"path": "notes-test.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(del_again.status().as_u16(), 404);
        let del_evil = client
            .post(format!("{base}/api/files/delete"))
            .json(&json!({"path": "../evil.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(del_evil.status().as_u16(), 400);
        let evil = client
            .post(format!("{base}/api/files/create"))
            .json(&json!({"path": "../evil.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(evil.status().as_u16(), 400);
        // Rename: create -> rename -> old gone, new present; conflicts/self/missing rejected.
        let cr2 = client
            .post(format!("{base}/api/files/create"))
            .json(&json!({"path": "to-rename.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(cr2.status().as_u16(), 200);
        let ren = client
            .post(format!("{base}/api/files/rename"))
            .json(&json!({"from": "to-rename.txt", "to": "renamed.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(ren.status().as_u16(), 200);
        assert!(dir.join("renamed.txt").exists());
        assert!(!dir.join("to-rename.txt").exists());
        let ren_self = client
            .post(format!("{base}/api/files/rename"))
            .json(&json!({"from": "renamed.txt", "to": "renamed.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(ren_self.status().as_u16(), 400);
        let ren_missing = client
            .post(format!("{base}/api/files/rename"))
            .json(&json!({"from": "nope.txt", "to": "x.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(ren_missing.status().as_u16(), 404);
        // Mkdir: create -> duplicate/file conflicts and escapes rejected.
        let mk = client
            .post(format!("{base}/api/files/mkdir"))
            .json(&json!({"path": "notes-dir"}))
            .send()
            .await
            .unwrap();
        assert_eq!(mk.status().as_u16(), 200);
        assert!(dir.join("notes-dir").is_dir());
        let mk_dup = client
            .post(format!("{base}/api/files/mkdir"))
            .json(&json!({"path": "notes-dir"}))
            .send()
            .await
            .unwrap();
        assert_eq!(mk_dup.status().as_u16(), 409);
        let mk_file = client
            .post(format!("{base}/api/files/mkdir"))
            .json(&json!({"path": "renamed.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(mk_file.status().as_u16(), 409);
        let mk_inside = client
            .post(format!("{base}/api/files/mkdir"))
            .json(&json!({"path": "notes-dir/inner"}))
            .send()
            .await
            .unwrap();
        assert_eq!(mk_inside.status().as_u16(), 200);
        assert!(dir.join("notes-dir").join("inner").is_dir());
        let mk_evil = client
            .post(format!("{base}/api/files/mkdir"))
            .json(&json!({"path": "../evil-dir"}))
            .send()
            .await
            .unwrap();
        assert_eq!(mk_evil.status().as_u16(), 400);
        let mk_git = client
            .post(format!("{base}/api/files/mkdir"))
            .json(&json!({"path": ".git/evil-dir"}))
            .send()
            .await
            .unwrap();
        assert_eq!(mk_git.status().as_u16(), 400);
        let cr_git = client
            .post(format!("{base}/api/files/create"))
            .json(&json!({"path": ".git/evil.txt"}))
            .send()
            .await
            .unwrap();
        assert_eq!(cr_git.status().as_u16(), 400);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn whiteboard_roundtrip() {
        let (base, dir) = spawn_test_server("whiteboards").await;
        let client = reqwest::Client::new();
        let saved: Value = client
            .post(format!("{base}/api/whiteboards"))
            .json(&json!({"name": "sketch1", "strokes": [[[0.1, 0.2], [0.3, 0.4]], [[0.5, 0.5]], {"c": "#f74c00", "p": [[0.9, 0.9]]}]}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(saved["saved"], "sketch1");
        assert_eq!(saved["strokes"], 3);
        let list: Value = client
            .get(format!("{base}/api/whiteboards"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(list["boards"][0]["name"], "sketch1");
        assert_eq!(list["boards"][0]["strokes"], 3);
        assert_eq!(list["boards"][0]["points"], 4);
        let one: Value = client
            .get(format!("{base}/api/whiteboards/sketch1"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(one["strokes"].as_array().unwrap().len(), 3);
        assert_eq!(one["strokes"][2]["c"], "#f74c00");
        let bad = client
            .post(format!("{base}/api/whiteboards"))
            .json(&json!({"name": "../evil", "strokes": []}))
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status().as_u16(), 400);
        // BOM-prefixed board files (common from Windows editors) still parse.
        let bom_dir = dir.join(".zcode/whiteboards");
        std::fs::create_dir_all(&bom_dir).unwrap();
        std::fs::write(
            bom_dir.join("bom.json"),
            "\u{FEFF}{\"name\":\"bom\",\"strokes\":[[[0.0,0.0],[1.0,1.0]]],\"updated_at\":1}",
        )
        .unwrap();
        let bom: Value = client
            .get(format!("{base}/api/whiteboards/bom"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(bom["strokes"].as_array().unwrap().len(), 1);
        let del = client
            .delete(format!("{base}/api/whiteboards/sketch1"))
            .send()
            .await
            .unwrap();
        assert_eq!(del.status().as_u16(), 200);
        let gone = client
            .get(format!("{base}/api/whiteboards/sketch1"))
            .send()
            .await
            .unwrap();
        assert_eq!(gone.status().as_u16(), 404);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn profiles_activate_and_credential_never_leaks() {
        let (base, dir) = spawn_test_server("profiles").await;
        let client = reqwest::Client::new();
        let prof: Value = client
            .post(format!("{base}/api/profiles"))
            .json(&json!({"name": "work", "kind": "openai", "model": "gpt-4o-mini"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let pid = prof["profile"]["id"].as_str().unwrap().to_string();
        let act = client
            .post(format!("{base}/api/profiles/{pid}/activate"))
            .send()
            .await
            .unwrap();
        assert!(act.status().is_success());
        let cfg: Value = client
            .get(format!("{base}/api/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(cfg["config"]["model"], "gpt-4o-mini");
        assert_eq!(cfg["config"]["provider"], "open_ai");
        // Regression: sessions created after activation inherit the profile model
        // (previously they defaulted to mock-1 and real providers rejected them).
        let sess: Value = client
            .post(format!("{base}/api/sessions"))
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(sess["session"]["model"], "gpt-4o-mini");
        // Rename + composer permission override round-trip
        let sid2 = sess["session"]["id"].as_str().unwrap().to_string();
        let renamed: Value = client
            .put(format!("{base}/api/sessions/{sid2}"))
            .json(&json!({"title": "Renamed check"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(renamed["session"]["title"], "Renamed check");
        client
            .put(format!("{base}/api/settings"))
            .json(&json!({"values": {"permission_mode": "workspace_write"}}))
            .send()
            .await
            .unwrap();
        let cfg2: Value = client
            .get(format!("{base}/api/config"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(cfg2["config"]["permission_mode"], "workspace_write");
        // oauth is explicitly not invented
        let bad = client
            .post(format!("{base}/api/profiles"))
            .json(&json!({"name": "x", "kind": "openai", "auth_method": "oauth2"}))
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status().as_u16(), 400);
        // credential: set via memory store, status must never echo the secret
        let secret = "sk-test-SECRETVALUE123";
        let stored = client
            .post(format!("{base}/api/credentials"))
            .json(&json!({"provider": "openai", "api_key": secret}))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(!stored.contains(secret), "set response leaked secret");
        let status_body = client
            .get(format!("{base}/api/credentials/openai"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(
            !status_body.contains(secret),
            "status leaked secret: {status_body}"
        );
        assert!(status_body.contains("\"present\":true"));
        let del = client
            .delete(format!("{base}/api/credentials/openai"))
            .send()
            .await
            .unwrap();
        assert!(del.status().is_success());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn remote_execution_requires_auth_when_token_set() {
        let (base, dir) = spawn_test_server_with_token("authed", Some("test-token-123")).await;
        let client = reqwest::Client::new();
        // no token -> 401 on register and execute-local
        let unauth = client
            .post(format!("{base}/api/remote/hosts"))
            .json(&json!({"name": "x"}))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status().as_u16(), 401);
        let unauth2 = client
            .post(format!("{base}/api/remote/execute-local"))
            .json(&json!({"prompt": "hi"}))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth2.status().as_u16(), 401);
        // with token -> works (mock provider)
        let ok = client
            .post(format!("{base}/api/remote/execute-local"))
            .bearer_auth("test-token-123")
            .json(&json!({"prompt": "authed task"}))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status().as_u16(), 200);
        let body: Value = ok.json().await.unwrap();
        assert!(body["result"]["summary"]
            .as_str()
            .unwrap_or("")
            .contains("authed task"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn git_panel_endpoints_roundtrip() {
        let (base, dir) = spawn_test_server("gitpanel").await;
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap()
        };
        assert!(git(&["init", "-q"]).status.success());
        assert!(git(&["config", "user.email", "t@example.com"])
            .status
            .success());
        assert!(git(&["config", "user.name", "Tester"]).status.success());
        std::fs::write(dir.join("f.txt"), "v1\n").unwrap();
        assert!(git(&["add", "-A"]).status.success());
        assert!(git(&["commit", "-qm", "initial"]).status.success());
        std::fs::write(dir.join("f.txt"), "v2\n").unwrap();
        let client = reqwest::Client::new();
        let st: Value = client
            .get(format!("{base}/api/git/status"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            st["files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["path"] == "f.txt"),
            "status: {st}"
        );
        let diff: Value = client
            .get(format!("{base}/api/git/diff?file=f.txt"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let dtext = diff["diff"].as_str().unwrap();
        assert!(
            dtext.contains("-v1") && dtext.contains("+v2"),
            "diff: {dtext}"
        );
        let staged: Value = client
            .post(format!("{base}/api/git/stage"))
            .json(&json!({"files": ["f.txt"]}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(staged["ok"], true, "{staged}");
        let committed: Value = client
            .post(format!("{base}/api/git/commit"))
            .json(&json!({"message": "panel commit"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(committed["ok"], true, "{committed}");
        std::fs::write(dir.join("f.txt"), "v3\n").unwrap();
        let cp: Value = client
            .post(format!("{base}/api/git/checkpoint"))
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(cp["ok"], true, "{cp}");
        assert!(cp["checkpoint"]["ref"]
            .as_str()
            .unwrap()
            .starts_with("refs/zcode-rust/checkpoints/"));
        let list: Value = client
            .get(format!("{base}/api/git/checkpoints"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(list["checkpoints"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn models_endpoint_lists_mock_models() {
        let (base, dir) = spawn_test_server("models").await;
        let client = reqwest::Client::new();
        let r: Value = client
            .get(format!("{base}/api/models?kind=mock"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let models: Vec<&str> = r["models"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m.as_str())
            .collect();
        assert!(models.contains(&"mock-1"), "{r}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn raw_file_endpoint_serves_confined_files_only() {
        let (base, dir) = spawn_test_server("rawfile").await;
        std::fs::write(dir.join("pic.png"), [137u8, 80, 78, 71, 13, 10]).unwrap();
        std::fs::write(dir.join("note.txt"), "hello raw").unwrap();
        let client = reqwest::Client::new();
        let ok = client
            .get(format!("{base}/api/files/raw?path=pic.png"))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status().as_u16(), 200);
        assert_eq!(
            ok.headers().get("content-type").unwrap().to_str().unwrap(),
            "image/png"
        );
        assert_eq!(ok.bytes().await.unwrap().len(), 6);
        let txt = client
            .get(format!("{base}/api/files/raw?path=note.txt"))
            .send()
            .await
            .unwrap();
        assert_eq!(txt.text().await.unwrap(), "hello raw");
        let escape = client
            .get(format!("{base}/api/files/raw?path=../secret.txt"))
            .send()
            .await
            .unwrap();
        assert_eq!(escape.status().as_u16(), 400);
        let missing = client
            .get(format!("{base}/api/files/raw?path=nope.png"))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status().as_u16(), 404);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn automation_due_logic() {
        let now = 1_700_000_000_000i64;
        let items = vec![
            json!({"name": "a", "enabled": true, "interval_minutes": 60}), // never run -> due
            json!({"name": "b", "enabled": true, "interval_minutes": 60, "last_run_at": now - 3_599_000}), // not yet
            json!({"name": "c", "enabled": true, "interval_minutes": 60, "last_run_at": now - 3_600_000}), // exactly due
            json!({"name": "d", "enabled": false, "interval_minutes": 1}), // disabled
            json!({"name": "e", "enabled": true, "interval_minutes": 0, "last_run_at": now - 1}), // clamped to 1m, not due
        ];
        assert_eq!(super::due_automation_indexes(&items, now), vec![0, 2]);
    }
    #[tokio::test]
    async fn plugin_install_and_session_import_roundtrip() {
        let (base, dir) = spawn_test_server("installimport").await;
        // plugin install from a local folder
        let srcdir = dir.join("incoming").join("demo");
        std::fs::create_dir_all(&srcdir).unwrap();
        std::fs::write(
            srcdir.join("plugin.json"),
            r#"{"name":"demo","version":"1.0.0","description":"demo","permissions":["exec"],"tools":[{"name":"echo","command":["python","t.py"]}]}"#,
        )
        .unwrap();
        std::fs::write(srcdir.join("t.py"), "print('hi')\n").unwrap();
        let client = reqwest::Client::new();
        let ok = client
            .post(format!("{base}/api/extensions/install"))
            .json(&json!({"source": "incoming/demo"}))
            .send()
            .await
            .unwrap();
        assert_eq!(
            ok.status().as_u16(),
            200,
            "{:?}",
            ok.text().await.unwrap_or_default()
        );
        assert!(dir.join(".zcode/plugins/demo/plugin.json").exists());
        let dup = client
            .post(format!("{base}/api/extensions/install"))
            .json(&json!({"source": "incoming/demo"}))
            .send()
            .await
            .unwrap();
        assert_eq!(dup.status().as_u16(), 409);
        // bad plugin name rejected
        let bad = dir.join("incoming2");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("plugin.json"), r#"{"name":"../evil"}"#).unwrap();
        let badresp = client
            .post(format!("{base}/api/extensions/install"))
            .json(&json!({"source": "incoming2"}))
            .send()
            .await
            .unwrap();
        assert_eq!(badresp.status().as_u16(), 400);
        // discovery sees the installed plugin
        let ext: Value = client
            .get(format!("{base}/api/extensions"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(ext["extensions"]["plugins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "demo"));
        // session import
        let payload = json!({"sessions": [
            {"title": "Imported one", "workspace": dir.to_string_lossy(), "model": "mock-1",
             "messages": [{"id": "m1", "role": "user", "content": "hello import", "created_at": 1700000000000i64}]},
            {"title": "broken", "messages": "nope"}
        ]});
        let imp: Value = client
            .post(format!("{base}/api/sessions/import"))
            .json(&payload)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(imp["imported"].as_u64(), Some(1), "{imp}");
        assert_eq!(imp["skipped"].as_u64(), Some(1));
        let list: Value = client
            .get(format!("{base}/api/sessions"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["title"] == "Imported one"));
        // skill install from a local folder
        let skilldir = dir.join("incoming-skills").join("reviewer");
        std::fs::create_dir_all(&skilldir).unwrap();
        std::fs::write(
            skilldir.join("SKILL.md"),
            "---\nname: reviewer\ndescription: Reviews code\n---\n# Reviewer\nBe thorough.\n",
        )
        .unwrap();
        let sok = client
            .post(format!("{base}/api/extensions/install-skill"))
            .json(&json!({"source": "incoming-skills/reviewer"}))
            .send()
            .await
            .unwrap();
        assert_eq!(
            sok.status().as_u16(),
            200,
            "{:?}",
            sok.text().await.unwrap_or_default()
        );
        assert!(dir.join(".zcode/skills/reviewer/SKILL.md").exists());
        let skext: Value = client
            .get(format!("{base}/api/extensions"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(skext["extensions"]["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "reviewer"));
        // delete installed skill + plugin
        let del_skill = client
            .delete(format!("{base}/api/extensions/delete/skills/reviewer"))
            .send()
            .await
            .unwrap();
        assert_eq!(del_skill.status().as_u16(), 200);
        assert!(!dir.join(".zcode/skills/reviewer").exists());
        let del_plugin = client
            .delete(format!("{base}/api/extensions/delete/plugins/demo"))
            .send()
            .await
            .unwrap();
        assert_eq!(del_plugin.status().as_u16(), 200);
        assert!(!dir.join(".zcode/plugins/demo").exists());
        let del_again = client
            .delete(format!("{base}/api/extensions/delete/skills/reviewer"))
            .send()
            .await
            .unwrap();
        assert_eq!(del_again.status().as_u16(), 404);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
