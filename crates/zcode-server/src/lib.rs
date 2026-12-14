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
use zcode_persistence::Store;
use zcode_provider::build_provider;
use zcode_tools::CancelToken;

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub store: Store,
    pub cancels: Arc<Mutex<HashMap<String, CancelToken>>>,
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
        AgentRuntime::new(self.config.clone(), provider, Some(self.store.clone()))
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
    let runtime = st.runtime();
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
        .route("/ws/chat", get(ws_chat))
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
    let state = AppState {
        config,
        store,
        cancels: Arc::new(Mutex::new(HashMap::new())),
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
        let _ = std::fs::remove_dir_all(&dir);
    }
}
