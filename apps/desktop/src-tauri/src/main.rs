
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use std::path::PathBuf;

#[tauri::command]
fn app_info() -> serde_json::Value {
    serde_json::json!({"name": "Zcode-Rust", "version": env!("CARGO_PKG_VERSION"), "backend": "rust (zcode-server)"})
}

/// Start the embedded Axum backend on 127.0.0.1:3030 in a background Tokio
/// runtime. The webview talks to it over the same HTTP/SSE API as the web UI.
#[tauri::command]
async fn start_backend(workspace: String, port: u16) -> std::result::Result<String, String> {
    let ws = PathBuf::from(if workspace.is_empty() { ".".into() } else { workspace });
    let ws = std::fs::canonicalize(&ws).unwrap_or(ws);
    let cfg = zcode_core::AppConfig::from_env(ws);
    tokio::spawn(async move {
        let _ = zcode_server::serve(cfg, "127.0.0.1".into(), port, None).await;
    });
    Ok(format!("backend starting on 127.0.0.1:{port}"))
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![app_info, start_backend])
        .run(tauri::generate_context!())
        .expect("error while running Zcode-Rust desktop app");
}
