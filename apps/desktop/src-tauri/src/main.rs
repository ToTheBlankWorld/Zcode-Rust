#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static BACKEND_STARTED: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn app_info() -> serde_json::Value {
    serde_json::json!({"name": "Zcode-Rust", "version": env!("CARGO_PKG_VERSION"), "backend": "rust (zcode-server)"})
}

fn default_workspace() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn spawn_backend(workspace: PathBuf, port: u16) {
    if BACKEND_STARTED.swap(true, Ordering::SeqCst) {
        eprintln!("[zcode-desktop] backend already started; ignoring duplicate start request");
        return;
    }
    let ws = std::fs::canonicalize(&workspace).unwrap_or(workspace);
    let cfg = zcode_core::AppConfig::from_env(ws);
    std::thread::Builder::new()
        .name("zcode-backend".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("[zcode-desktop] failed to build tokio runtime: {e}");
                    BACKEND_STARTED.store(false, Ordering::SeqCst);
                    return;
                }
            };
            runtime.block_on(async move {
                if let Err(e) = zcode_server::serve(cfg, "127.0.0.1".into(), port, None).await {
                    eprintln!("[zcode-desktop] backend server exited with error: {e}");
                    BACKEND_STARTED.store(false, Ordering::SeqCst);
                }
            });
        })
        .expect("failed to spawn backend thread");
}

/// Start the embedded Axum backend on 127.0.0.1 (default port 3030).
/// Idempotent: only the first call actually binds the port. The backend is
/// also auto-started from the Tauri setup hook, so the webview UI works
/// without any IPC call; this command exists for explicit control/retry.
#[tauri::command]
async fn start_backend(workspace: String, port: u16) -> std::result::Result<String, String> {
    let ws = if workspace.is_empty() { default_workspace() } else { PathBuf::from(workspace) };
    spawn_backend(ws, if port == 0 { 3030 } else { port });
    Ok(format!("backend starting on 127.0.0.1:{}", if port == 0 { 3030 } else { port }))
}

fn main() {
    let port: u16 = std::env::var("ZCODE_DESKTOP_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(3030);
    tauri::Builder::default()
        // Secure updater: signature verification is enforced by the plugin
        // against the configured pubkey. Shipped disabled (active=false in
        // tauri.conf) until the release owner provides production pubkey +
        // HTTPS endpoint — unsigned updates are never accepted.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(move |_app| {
            // Auto-start the embedded backend so the UI is functional on
            // first paint (previously the frontend never invoked the
            // backend and every API call failed).
            spawn_backend(default_workspace(), port);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![app_info, start_backend])
        .run(tauri::generate_context!())
        .expect("error while running Zcode-Rust desktop app");
}
