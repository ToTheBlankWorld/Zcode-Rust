use rusqlite::{params, Connection};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zcode_core::{now_ms, CoreError, Result, Session};

pub const SCHEMA_VERSION: i64 = 1;

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
    path: PathBuf,
}
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        Self::apply_pending_restore(path);
        Self::snapshot_if_stale(path);
        let conn = Connection::open(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        let s = Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path.to_path_buf(),
        };
        s.migrate()?;
        Ok(s)
    }
    /// If a restore was queued (marker file `restore-pending.txt` naming a
    /// backup next to the DB), swap it in before opening: park the current
    /// DB as `pre-restore-<ts>`, copy the backup over, drop WAL sidecars.
    /// Best-effort; the marker is always consumed.
    fn apply_pending_restore(path: &Path) {
        if path == Path::new(":memory:") {
            return;
        }
        let Some(parent) = path.parent() else { return };
        let marker = parent.join("restore-pending.txt");
        let Ok(name) = std::fs::read_to_string(&marker) else {
            return;
        };
        let name = name.trim().to_string();
        let _ = std::fs::remove_file(&marker);
        if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
            return;
        }
        let src = parent.join(&name);
        if !src.exists() {
            return;
        }
        if path.exists() {
            let parked = parent.join(format!("zcode-rust.db.pre-restore-{}", now_ms()));
            let _ = std::fs::copy(path, parked);
        }
        if std::fs::copy(&src, path).is_ok() {
            let fname = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            for suffix in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(parent.join(format!("{fname}{suffix}")));
            }
        }
    }

    /// Before migrations run against a database older than the current
    /// schema, copy it to `<name>.bak-<now_ms>` (keeping the newest 3).
    /// Best-effort: any failure is ignored so startup never hard-fails on
    /// backup problems.
    fn snapshot_if_stale(path: &Path) {
        // Highest schema version produced by migrate().
        const CURRENT: i64 = 2;
        if path == Path::new(":memory:") {
            return;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            return;
        };
        if meta.len() == 0 {
            return;
        }
        let version = (|| -> Option<i64> {
            let conn =
                Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .ok()?;
            conn.query_row("PRAGMA user_version", [], |r| r.get(0)).ok()
        })();
        let Some(v) = version else { return };
        if v >= CURRENT {
            return;
        }
        let Some(parent) = path.parent() else {
            return;
        };
        let stem = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let dest = parent.join(format!("{stem}.bak-{}", now_ms()));
        if std::fs::copy(path, &dest).is_err() {
            return;
        }
        // Rotate: keep the newest 3 backups for this database.
        let prefix = format!("{stem}.bak-");
        let mut backups: Vec<PathBuf> = std::fs::read_dir(parent)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.file_name()
                            .map(|n| n.to_string_lossy().starts_with(&prefix))
                            .unwrap_or(false)
                    })
                    .collect()
            })
            .unwrap_or_default();
        backups.sort();
        for old in backups.iter().take(backups.len().saturating_sub(3)) {
            let _ = std::fs::remove_file(old);
        }
    }
    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory().map_err(|e| CoreError::Storage(e.to_string()))?;
        let s = Self {
            conn: Arc::new(Mutex::new(conn)),
            path: PathBuf::from(":memory:"),
        };
        s.migrate()?;
        Ok(s)
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    fn migrate(&self) -> Result<()> {
        let c = self.conn.lock().unwrap();
        let version: i64 = c
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        if version < 1 {
            c.execute_batch("CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, title TEXT NOT NULL, workspace TEXT NOT NULL, model TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, payload TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS idx_sessions_updated ON sessions(updated_at DESC);")
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            c.execute("PRAGMA user_version = 1", [])
                .map_err(|e| CoreError::Storage(e.to_string()))?;
        }
        if version < 2 {
            c.execute_batch("CREATE TABLE IF NOT EXISTS approvals (id TEXT PRIMARY KEY, tool TEXT NOT NULL, risk TEXT NOT NULL, decision TEXT NOT NULL, created_at INTEGER NOT NULL);")
                .map_err(|e| CoreError::Storage(e.to_string()))?;
            c.execute("PRAGMA user_version = 2", [])
                .map_err(|e| CoreError::Storage(e.to_string()))?;
        }
        Ok(())
    }
    pub fn count_sessions(&self) -> Result<i64> {
        let c = self.conn.lock().unwrap();
        c.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .map_err(|e| CoreError::Storage(e.to_string()))
    }
    pub fn record_approval(&self, id: &str, tool: &str, risk: &str, decision: &str) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("INSERT OR REPLACE INTO approvals(id,tool,risk,decision,created_at) VALUES(?1,?2,?3,?4,?5)", params![id, tool, risk, decision, now_ms()])
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }
    pub fn list_approvals(&self, limit: usize) -> Result<Vec<Value>> {
        let c = self.conn.lock().unwrap();
        let mut stmt = c.prepare("SELECT id,tool,risk,decision,created_at FROM approvals ORDER BY created_at DESC LIMIT ?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let iter = stmt
            .query_map(params![limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in iter {
            let (id, tool, risk, decision, created_at) =
                row.map_err(|e| CoreError::Storage(e.to_string()))?;
            out.push(serde_json::json!({"id": id, "tool": tool, "risk": risk, "decision": decision, "created_at": created_at}));
        }
        Ok(out)
    }
    pub fn save_session(&self, s: &Session) -> Result<()> {
        let payload = serde_json::to_string(s)?;
        let c = self.conn.lock().unwrap();
        c.execute("INSERT INTO sessions(id,title,workspace,model,created_at,updated_at,payload) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET title=excluded.title, workspace=excluded.workspace, model=excluded.model, updated_at=excluded.updated_at, payload=excluded.payload",
            params![s.id, s.title, s.workspace, s.model, s.created_at, s.updated_at, payload]).map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }
    pub fn load_session(&self, id: &str) -> Result<Option<Session>> {
        let c = self.conn.lock().unwrap();
        let mut stmt = c
            .prepare("SELECT payload FROM sessions WHERE id=?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let rows: std::result::Result<String, _> = stmt.query_row(params![id], |r| r.get(0));
        match rows {
            Ok(p) => Ok(Some(serde_json::from_str(&p)?)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }
    pub fn list_sessions(&self, limit: usize) -> Result<Vec<Session>> {
        let c = self.conn.lock().unwrap();
        let mut stmt = c
            .prepare("SELECT payload FROM sessions ORDER BY updated_at DESC LIMIT ?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let iter = stmt
            .query_map(params![limit as i64], |r| r.get::<_, String>(0))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in iter {
            let p = row.map_err(|e| CoreError::Storage(e.to_string()))?;
            out.push(serde_json::from_str::<Session>(&p)?);
        }
        Ok(out)
    }
    pub fn delete_session(&self, id: &str) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        Ok(c.execute("DELETE FROM sessions WHERE id=?1", params![id])
            .map_err(|e| CoreError::Storage(e.to_string()))?
            > 0)
    }
    pub fn set_setting(&self, key: &str, value: &Value) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at", params![key, value.to_string(), now_ms()]).map_err(|e| CoreError::Storage(e.to_string()))?;
        Ok(())
    }
    pub fn get_setting(&self, key: &str) -> Result<Option<Value>> {
        let c = self.conn.lock().unwrap();
        let mut stmt = c
            .prepare("SELECT value FROM settings WHERE key=?1")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        match stmt.query_row(params![key], |r| r.get::<_, String>(0)) {
            Ok(v) => Ok(Some(serde_json::from_str(&v)?)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Storage(e.to_string())),
        }
    }
    pub fn all_settings(&self) -> Result<std::collections::HashMap<String, Value>> {
        let c = self.conn.lock().unwrap();
        let mut stmt = c
            .prepare("SELECT key, value FROM settings ORDER BY key")
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let iter = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| CoreError::Storage(e.to_string()))?;
        let mut out: std::collections::HashMap<String, Value> = Default::default();
        for row in iter {
            let (k, v) = row.map_err(|e| CoreError::Storage(e.to_string()))?;
            out.insert(k, serde_json::from_str(&v).unwrap_or(Value::String(v)));
        }
        Ok(out)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crud_roundtrip() {
        let s = Store::in_memory().unwrap();
        let mut sess = Session::new("E:/ws", "mock-1");
        sess.messages.push(zcode_core::Message::user("hi"));
        s.save_session(&sess).unwrap();
        let loaded = s.load_session(&sess.id).unwrap().unwrap();
        assert_eq!(loaded.messages.len(), 1);
        assert_eq!(s.list_sessions(10).unwrap().len(), 1);
        s.set_setting("provider", &serde_json::json!("openai"))
            .unwrap();
        assert_eq!(
            s.get_setting("provider").unwrap().unwrap(),
            serde_json::json!("openai")
        );
        assert!(s.delete_session(&sess.id).unwrap());
        // approvals history (schema v2)
        s.record_approval("a1", "write_file", "medium", "allow_once")
            .unwrap();
        let approvals = s.list_approvals(10).unwrap();
        assert_eq!(approvals.len(), 1);
        assert_eq!(approvals[0]["tool"], "write_file");
        assert_eq!(approvals[0]["decision"], "allow_once");
    }
    #[test]
    fn stale_schema_db_is_snapshotted_on_open() {
        let dir = std::env::temp_dir().join(format!("zcode-persist-test-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("zcode-rust.db");
        {
            let s = Store::open(&db).unwrap();
            drop(s);
        }
        // Roll the schema version back so the next open looks stale.
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute("PRAGMA user_version = 1", []).unwrap();
        }
        let before: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".bak-"))
            .collect();
        assert!(before.is_empty());
        {
            let _s = Store::open(&db).unwrap();
        }
        let after: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".bak-"))
            .collect();
        assert_eq!(
            after.len(),
            1,
            "expected one pre-migration snapshot, got {after:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn pending_restore_swaps_db_on_open() {
        let dir = std::env::temp_dir().join(format!("zcode-persist-restore-{}", now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("zcode-rust.db");
        {
            let s = Store::open(&db).unwrap();
            let mut sess = Session::new("E:/ws", "mock-1");
            sess.title = "current".into();
            s.save_session(&sess).unwrap();
        }
        let backup_name = "zcode-rust.db.bak-123";
        {
            let s = Store::open(&dir.join(backup_name)).unwrap();
            let mut sess = Session::new("E:/ws", "mock-1");
            sess.title = "restored-marker".into();
            s.save_session(&sess).unwrap();
        }
        std::fs::write(dir.join("restore-pending.txt"), backup_name).unwrap();
        {
            let s = Store::open(&db).unwrap();
            let titles: Vec<String> = s
                .list_sessions(10)
                .unwrap()
                .iter()
                .map(|x| x.title.clone())
                .collect();
            assert_eq!(titles, vec!["restored-marker".to_string()]);
        }
        assert!(!dir.join("restore-pending.txt").exists(), "marker consumed");
        let parked: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains("pre-restore"))
            .collect();
        assert_eq!(parked.len(), 1, "current db parked before swap: {parked:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
