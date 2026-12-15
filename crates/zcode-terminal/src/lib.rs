use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use zcode_core::{new_id, CoreError, Result};

#[derive(Debug, thiserror::Error)]
pub enum TerminalError {
    #[error("terminal session not found: {0}")]
    NotFound(String),
    #[error("terminal error: {0}")]
    Other(String),
}
impl From<TerminalError> for CoreError {
    fn from(e: TerminalError) -> Self {
        match e {
            TerminalError::NotFound(id) => CoreError::NotFound(id),
            TerminalError::Other(s) => CoreError::Other(s),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TerminalInfo {
    pub id: String,
    pub shell: String,
    pub cwd: String,
    pub alive: bool,
}

struct Session {
    info: TerminalInfo,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    tx: broadcast::Sender<Vec<u8>>,
}

pub struct TerminalManager {
    workspace_root: PathBuf,
    sessions: Arc<Mutex<HashMap<String, Session>>>,
}
impl TerminalManager {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            workspace_root,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn default_shell() -> String {
        // cmd.exe by default on Windows: PowerShell's PSReadLine issues a
        // cursor-position query (ESC[6n) and blocks until a terminal emulator
        // answers it — the web xterm.js frontend does answer, but cmd.exe is
        // the reliable headless default. Override with ZCODE_TERMINAL_SHELL.
        #[cfg(windows)]
        {
            std::env::var("ZCODE_TERMINAL_SHELL").unwrap_or_else(|_| "cmd.exe".into())
        }
        #[cfg(not(windows))]
        {
            std::env::var("ZCODE_TERMINAL_SHELL")
                .unwrap_or_else(|_| std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()))
        }
    }
    fn confined_cwd(&self, cwd: &Path) -> Result<PathBuf> {
        let root = std::fs::canonicalize(&self.workspace_root).map_err(CoreError::Io)?;
        let candidate = if cwd.is_absolute() {
            cwd.to_path_buf()
        } else {
            root.join(cwd)
        };
        let canon = std::fs::canonicalize(&candidate)
            .map_err(|_| CoreError::NotFound(candidate.display().to_string()))?;
        if !canon.starts_with(&root) {
            return Err(CoreError::PathEscape(format!(
                "terminal cwd escapes workspace: {}",
                cwd.display()
            )));
        }
        Ok(canon)
    }
    pub fn create(
        &self,
        cwd: Option<&Path>,
        cols: u16,
        rows: u16,
    ) -> std::result::Result<TerminalInfo, TerminalError> {
        let cwd_path = self
            .confined_cwd(cwd.unwrap_or(&self.workspace_root))
            .map_err(|e| TerminalError::Other(e.to_string()))?;
        // Strip the Windows verbatim prefix: cmd.exe rejects `\\?\` cwds
        // as UNC paths and falls back to C:\Windows.
        let cwd_path = match cwd_path.display().to_string().strip_prefix(r"\\?\") {
            Some(stripped) => PathBuf::from(stripped),
            None => cwd_path,
        };
        let shell = Self::default_shell();
        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| TerminalError::Other(e.to_string()))?;
        let mut cmd = CommandBuilder::new(&shell);
        cmd.cwd(&cwd_path);
        cmd.env("TERM", "xterm-256color");
        if let Ok(v) = std::env::var("ZCODE_TERMINAL_ARGS") {
            for a in v.split_whitespace() {
                cmd.arg(a);
            }
        }
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| TerminalError::Other(e.to_string()))?;
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| TerminalError::Other(e.to_string()))?;
        let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(
            pair.master
                .take_writer()
                .map_err(|e| TerminalError::Other(e.to_string()))?,
        ));
        let (tx, _rx) = broadcast::channel::<Vec<u8>>(1024);
        let tx_thread = tx.clone();
        let writer_thread = writer.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let chunk = &buf[..n];
                        // ConPTY/PSReadLine issue a cursor-position query
                        // (ESC[6n) and block until answered; a real terminal
                        // emulator (xterm.js) answers automatically, and for
                        // headless use we answer ESC[1;1R here.
                        if chunk.windows(4).any(|w| w == b"\x1b[6n") {
                            if let Ok(mut w) = writer_thread.lock() {
                                let _ = w.write_all(b"\x1b[1;1R");
                                let _ = w.flush();
                            }
                        }
                        let _ = tx_thread.send(chunk.to_vec());
                    }
                    Err(_) => break,
                }
            }
        });
        let id = new_id();
        let info = TerminalInfo {
            id: id.clone(),
            shell: shell.clone(),
            cwd: cwd_path.display().to_string(),
            alive: true,
        };
        let mut map = self.sessions.lock().unwrap();
        map.insert(
            id,
            Session {
                info: info.clone(),
                writer,
                master: pair.master,
                child,
                tx,
            },
        );
        Ok(info)
    }
    pub fn subscribe(
        &self,
        id: &str,
    ) -> std::result::Result<broadcast::Receiver<Vec<u8>>, TerminalError> {
        let map = self.sessions.lock().unwrap();
        match map.get(id) {
            Some(s) => Ok(s.tx.subscribe()),
            None => Err(TerminalError::NotFound(id.into())),
        }
    }
    pub fn write_input(&self, id: &str, data: &[u8]) -> std::result::Result<(), TerminalError> {
        let mut map = self.sessions.lock().unwrap();
        match map.get_mut(id) {
            Some(s) => {
                let mut w = s.writer.lock().unwrap();
                w.write_all(data)
                    .map_err(|e| TerminalError::Other(e.to_string()))?;
                w.flush().ok();
                Ok(())
            }
            None => Err(TerminalError::NotFound(id.into())),
        }
    }
    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> std::result::Result<(), TerminalError> {
        let map = self.sessions.lock().unwrap();
        match map.get(id) {
            Some(s) => s
                .master
                .resize(PtySize {
                    rows: rows.max(1),
                    cols: cols.max(1),
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| TerminalError::Other(e.to_string())),
            None => Err(TerminalError::NotFound(id.into())),
        }
    }
    pub fn is_alive(&self, id: &str) -> bool {
        let mut map = self.sessions.lock().unwrap();
        match map.get_mut(id) {
            Some(s) => matches!(s.child.try_wait(), Ok(None)),
            None => false,
        }
    }
    pub fn list(&self) -> Vec<TerminalInfo> {
        let mut map = self.sessions.lock().unwrap();
        let mut alive = Vec::new();
        for (id, s) in map.iter_mut() {
            s.info.alive = matches!(s.child.try_wait(), Ok(None));
            alive.push((s.info.clone(), s.info.alive));
            let _ = id;
        }
        alive.into_iter().map(|(i, _)| i).collect()
    }
    pub fn kill(&self, id: &str) -> std::result::Result<bool, TerminalError> {
        let mut map = self.sessions.lock().unwrap();
        match map.remove(id) {
            Some(mut s) => {
                let _ = s.child.kill();
                let _ = s.child.wait();
                Ok(true)
            }
            None => Ok(false),
        }
    }
    pub fn kill_all(&self) {
        let mut map = self.sessions.lock().unwrap();
        for (_, mut s) in map.drain() {
            let _ = s.child.kill();
            let _ = s.child.wait();
        }
    }
}
impl Drop for TerminalManager {
    fn drop(&mut self) {
        self.kill_all();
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
    #[tokio::test]
    async fn interactive_echo_round_trip() {
        let dir = std::env::temp_dir().join(format!("zcode-pty-test-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let mgr = TerminalManager::new(dir.clone());
        let info = mgr.create(Some(&dir), 80, 24).unwrap();
        let mut rx = mgr.subscribe(&info.id).unwrap();
        // Give the shell time to initialize (PowerShell/ConPTY startup is slow
        // on first run), then send; re-send once if the echo has not appeared.
        tokio::time::sleep(tokio::time::Duration::from_millis(1500)).await;
        mgr.write_input(&info.id, b"echo zcode-pty-marker-42\r\n")
            .unwrap();
        let mut out = Vec::new();
        let mut resent = false;
        let deadline = tokio::time::Instant::now() + tokio::time::Duration::from_secs(20);
        while tokio::time::Instant::now() < deadline
            && !String::from_utf8_lossy(&out).contains("zcode-pty-marker-42")
        {
            match tokio::time::timeout(tokio::time::Duration::from_millis(500), rx.recv()).await {
                Ok(Ok(bytes)) => out.extend_from_slice(&bytes),
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(_)) => break,
                Err(_) => {
                    if !resent {
                        resent = true;
                        let _ = mgr.write_input(&info.id, b"echo zcode-pty-marker-42\r\n");
                    }
                    if !mgr.is_alive(&info.id) {
                        break;
                    }
                }
            }
        }
        let text = String::from_utf8_lossy(&out).to_string();
        assert!(
            mgr.is_alive(&info.id),
            "session should be alive, got: {text}"
        );
        assert!(
            text.contains("zcode-pty-marker-42"),
            "pty output missing marker (shell={}): {text}",
            info.shell
        );
        assert!(mgr.kill(&info.id).unwrap());
        assert!(!mgr.is_alive(&info.id));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[tokio::test]
    async fn resize_and_cleanup() {
        let dir = std::env::temp_dir().join(format!("zcode-pty-resize-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let mgr = TerminalManager::new(dir.clone());
        let info = mgr.create(Some(&dir), 80, 24).unwrap();
        mgr.resize(&info.id, 120, 40).unwrap();
        mgr.resize(&info.id, 0, 0).unwrap(); // clamped, must not panic
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(mgr.is_alive(&info.id));
        assert!(mgr.kill(&info.id).unwrap());
        assert!(!mgr.is_alive(&info.id));
        assert!(mgr.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn cwd_escape_rejected() {
        let dir = std::env::temp_dir().join(format!("zcode-pty-confine-{}", uniq_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let mgr = TerminalManager::new(dir.clone());
        assert!(mgr.create(Some(dir.parent().unwrap()), 80, 24).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
