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
        let conn = Connection::open(path).map_err(|e| CoreError::Storage(e.to_string()))?;
        let s = Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path.to_path_buf(),
        };
        s.migrate()?;
        Ok(s)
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
}
