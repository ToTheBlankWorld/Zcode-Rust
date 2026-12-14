use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    #[default]
    Ask,
    ReadOnly,
    WorkspaceWrite,
    Full,
}
impl PermissionMode {
    pub fn allows_write(&self) -> bool {
        matches!(self, Self::WorkspaceWrite | Self::Full)
    }
    pub fn allows_bash(&self) -> bool {
        matches!(self, Self::WorkspaceWrite | Self::Full)
    }
    pub fn allows_all(&self) -> bool {
        matches!(self, Self::Full)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    Mock,
    OpenAi,
    Anthropic,
}
impl ProviderKind {
    pub fn parse_kind(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "openai" | "openai_compatible" | "openai-compatible" | "compatible" => Self::OpenAi,
            "anthropic" | "claude" => Self::Anthropic,
            _ => Self::Mock,
        }
    }
    pub fn default_base_url(&self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Mock => "",
        }
    }
    pub fn default_model(&self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-4o-mini",
            Self::Anthropic => "claude-3-5-sonnet-latest",
            Self::Mock => "mock-1",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub workspace: PathBuf,
    pub data_dir: PathBuf,
    pub provider: ProviderKind,
    pub model: String,
    pub base_url: String,
    pub api_key_env: String,
    pub permission_mode: PermissionMode,
    pub max_turns: usize,
    pub tool_timeout_secs: u64,
    #[serde(default)]
    pub temperature: f32,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
    /// Approximate character budget for conversation context; older turns
    /// are compacted away when exceeded (see zcode-agent).
    #[serde(default = "default_context_budget")]
    pub context_char_budget: usize,
}
fn default_context_budget() -> usize {
    160_000
}
fn default_max_tokens() -> u32 {
    4096
}
impl AppConfig {
    pub fn new(workspace: PathBuf) -> Self {
        let data_dir = default_data_dir();
        Self {
            workspace,
            data_dir,
            provider: ProviderKind::Mock,
            model: "mock-1".into(),
            base_url: String::new(),
            api_key_env: "OPENAI_API_KEY".into(),
            permission_mode: PermissionMode::Ask,
            max_turns: 25,
            tool_timeout_secs: 120,
            temperature: 0.2,
            max_tokens: default_max_tokens(),
            context_char_budget: default_context_budget(),
        }
    }
    pub fn from_env(workspace: PathBuf) -> Self {
        let mut c = Self::new(workspace);
        if let Ok(v) = std::env::var("ZCODE_PROVIDER") {
            c.provider = ProviderKind::parse_kind(&v);
            c.model = c.provider.default_model().into();
        }
        if let Ok(v) = std::env::var("ZCODE_MODEL") {
            c.model = v;
        }
        if let Ok(v) = std::env::var("ZCODE_BASE_URL") {
            c.base_url = v;
        }
        if let Ok(v) = std::env::var("ZCODE_PERMISSION_MODE") {
            c.permission_mode = match v.as_str() {
                "read_only" => PermissionMode::ReadOnly,
                "workspace_write" => PermissionMode::WorkspaceWrite,
                "full" => PermissionMode::Full,
                _ => PermissionMode::Ask,
            };
        }
        if let Ok(v) = std::env::var("ZCODE_DATA_DIR") {
            c.data_dir = PathBuf::from(v);
        }
        c
    }
    pub fn api_key(&self) -> Option<String> {
        std::env::var(&self.api_key_env)
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("ANTHROPIC_API_KEY").ok())
            .or_else(|| std::env::var("OPENAI_API_KEY").ok())
    }
    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("zcode-rust.db")
    }
    pub fn save(&self) -> crate::error::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        let p = self.data_dir.join("config.json");
        std::fs::write(&p, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
    pub fn load_or_default(workspace: PathBuf) -> Self {
        let base = Self::from_env(workspace);
        let p = base.data_dir.join("config.json");
        if let Ok(t) = std::fs::read_to_string(&p) {
            if let Ok(mut c) = serde_json::from_str::<AppConfig>(&t) {
                c.workspace = base.workspace.clone();
                return c;
            }
        }
        base
    }
}
pub fn default_data_dir() -> PathBuf {
    if let Ok(v) = std::env::var("ZCODE_DATA_DIR") {
        return PathBuf::from(v);
    }
    #[cfg(windows)]
    {
        if let Ok(v) = std::env::var("APPDATA") {
            return PathBuf::from(v).join("zcode-rust");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".zcode-rust");
    }
    PathBuf::from(".zcode-rust")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_parse() {
        assert_eq!(ProviderKind::parse_kind("openai"), ProviderKind::OpenAi);
        assert_eq!(
            ProviderKind::parse_kind("anthropic"),
            ProviderKind::Anthropic
        );
    }
}
