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
use tokio::sync::{mpsc, Mutex};
use zcode_agent::AgentRuntime;
use zcode_core::{AgentEvent, AppConfig, Session};
use zcode_mcp::McpManager;
use zcode_persistence::Store;
use zcode_provider::build_provider;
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
    pub auth_token: Option<String>,
}
impl AppState {
    pub fn runtime(&self) -> AgentRuntime {
        let provider = build_provider(
            self.config.provider,
            &self.config.base_url,
            self.config.api_key(),
            120,
        );
        let mut rt = AgentRuntime::new(self.config.clone(), provider, Some(self.store.clone()))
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
            &self.config.workspace.to_string_lossy(),
            &self.config.data_dir,
            &disabled,
        );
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
    pub session_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}
#[derive(Deserialize)]
pub struct SessionBody {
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
}
fn summary(s: &Session) -> SessionSummary {
    SessionSummary {
        id: s.id.clone(),
        title: s.title.clone(),
        workspace: s.workspace.clone(),
        model: s.model.clone(),
        updated_at: s.updated_at,
        message_count: s.messages.len(),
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
async fn create_session(
    State(st): State<AppState>,
    Json(body): Json<SessionBody>,
) -> impl IntoResponse {
    let ws = body
        .workspace
        .clone()
        .unwrap_or_else(|| st.config.workspace.to_string_lossy().to_string());
    let mut s = Session::new(
        ws,
        body.model
            .clone()
            .unwrap_or_else(|| st.config.model.clone()),
    );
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
    Json(
        json!({"config": st.config, "has_api_key": st.config.api_key().is_some(), "provider": st.runtime().provider.name()}),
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
    }
    let mut runtime = st.runtime();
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
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: std::collections::HashMap<String, String>,
    #[serde(default = "default_enabled_true")]
    pub enabled: bool,
}
fn default_enabled_true() -> bool {
    true
}
fn mcp_view(cfg: &zcode_mcp::McpServerConfig, connected: bool) -> Value {
    let env_keys: Vec<String> = cfg.env.keys().cloned().collect();
    json!({"name": cfg.name, "command": cfg.command, "args": cfg.args, "env_keys": env_keys, "enabled": cfg.enabled, "connected": connected})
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
    let arr: Vec<Value> = configs.iter().map(|c| json!({"name": c.name, "command": c.command, "args": c.args, "env": c.env, "enabled": c.enabled})).collect();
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

pub fn router(state: AppState, static_dir: Option<std::path::PathBuf>) -> Router {
    let mut r = Router::new()
        .route("/health", get(health))
        .route("/api/config", get(get_config))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/sessions", get(list_sessions).post(create_session))
        .route("/api/sessions/:id", get(get_session).delete(delete_session))
        .route("/api/sessions/:id/chat", post(chat_sse))
        .route("/api/sessions/:id/cancel", post(cancel_session))
        .route("/api/tools", get(list_tools))
        .route("/api/tools/execute", post(execute_tool))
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
        .route("/api/extensions", get(list_extensions))
        .route("/api/extensions/toggle", post(toggle_extension))
        .route("/api/extensions/skills/:name", get(get_skill_content))
        .route("/api/approvals/pending", get(list_pending_approvals))
        .route("/api/approvals/history", get(approval_history))
        .route("/api/approvals/:id/decide", post(decide_approval))
        .route("/api/terminals", get(list_terminals).post(create_terminal))
        .route("/api/terminals/:id", axum::routing::delete(kill_terminal))
        .route("/api/terminals/:id/input", post(terminal_input))
        .route("/api/terminals/:id/resize", post(terminal_resize))
        .route("/ws/chat", get(ws_chat))
        .route("/ws/terminals/:id", get(ws_terminal))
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
    let workspace = config.workspace.clone();
    let state = AppState {
        config,
        store,
        cancels: Arc::new(Mutex::new(HashMap::new())),
        terminals: Arc::new(TerminalManager::new(workspace)),
        approvals: Arc::new(ApprovalManager::default()),
        mcp,
        auth_token: token,
    };
    let app = router(state, static_dir);
    let listener = tokio::net::TcpListener::bind(format!("{bind}:{port}")).await?;
    tracing::info!(%bind, port, "zcode-rust server listening");
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn health_and_mock_chat() {
        let dir = std::env::temp_dir().join(format!("zcode-server-test-{}", std::process::id()));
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
}
