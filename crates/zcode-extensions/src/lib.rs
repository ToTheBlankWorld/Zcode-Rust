//! Discovery for plugins and skills (metadata only — nothing here executes
//! third-party code). Plugins are directories containing `plugin.json`;
//! skills are directories containing `SKILL.md` (with optional YAML-ish
//! frontmatter `name:`/`description:`).
//!
//! Roots searched (workspace wins on name conflicts):
//! - `<workspace>/.zcode/plugins`, `<workspace>/.zcode/skills`
//! - `<workspace>/.agents/skills`
//! - `<user_root>/plugins`, `<user_root>/skills`

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginInfo {
    pub name: String,
    pub version: String,
    pub description: String,
    pub path: String,
    pub scope: String, // "workspace" | "user"
    pub enabled: bool,
    #[serde(default)]
    pub mcp_servers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<PluginToolDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hooks: Vec<PluginHookDef>,
}

/// A lifecycle hook declared in plugin.json: `{"event": "...", "command": ["argv0", ...]}`.
/// Execution is argv-only (no shell), gated on the plugin's `exec` capability.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginHookDef {
    pub event: String,
    pub command: Vec<String>,
}

/// Events the runtime actually fires.
pub const KNOWN_HOOK_EVENTS: &[&str] = &["on_turn_start", "on_tool_call"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginToolDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_tool_schema")]
    pub input_schema: Value,
    /// argv executed WITHOUT a shell; validated (non-empty, no shell metachars in argv[0]).
    pub command: Vec<String>,
    /// Declares the tool needs network access (requires the `net`
    /// capability AND explicit user opt-in; default-deny otherwise).
    #[serde(default)]
    pub network: bool,
}

/// Capabilities a plugin manifest may declare. Anything else is rejected
/// with a diagnostic (default-deny for unknown capabilities).
pub const KNOWN_CAPABILITIES: &[&str] = &[
    "exec",
    "fs:read",
    "fs:write",
    "net",
    "env",
    "mcp",
    "workspace",
];

/// Registration gate for one plugin tool.
pub fn tool_gate(
    def: &PluginToolDef,
    permissions: &[String],
    allow_network: bool,
) -> std::result::Result<(), String> {
    if !permissions.iter().any(|p| p == "exec") {
        return Err("missing required capability 'exec'".into());
    }
    if def.network {
        if !permissions.iter().any(|p| p == "net") {
            return Err("tool declares network use but manifest lacks 'net' capability".into());
        }
        if !allow_network {
            return Err("network capability not enabled by user (set ZCODE_PLUGIN_ALLOW_NETWORK=1 to opt in)".into());
        }
    }
    Ok(())
}
fn default_tool_schema() -> Value {
    Value::Object(Default::default())
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub path: String,
    pub scope: String,
    pub enabled: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Extensions {
    pub plugins: Vec<PluginInfo>,
    pub skills: Vec<SkillInfo>,
    pub diagnostics: Vec<String>,
}
impl Extensions {
    pub fn enabled_skills(&self) -> Vec<&SkillInfo> {
        self.skills.iter().filter(|s| s.enabled).collect()
    }
    /// System-prompt section listing enabled skills (the agent reads the
    /// SKILL.md files on demand with read_file).
    pub fn prompt_context(&self) -> String {
        let skills = self.enabled_skills();
        if skills.is_empty() && self.plugins.iter().filter(|p| p.enabled).count() == 0 {
            return String::new();
        }
        let mut out = String::new();
        if !skills.is_empty() {
            out.push_str("\nAvailable skills (read the SKILL.md before following one):");
            for s in skills {
                out.push_str(&format!("\n- {}: {} ({})", s.name, s.description, s.path));
            }
        }
        let plugins: Vec<&PluginInfo> = self.plugins.iter().filter(|p| p.enabled).collect();
        if !plugins.is_empty() {
            out.push_str("\nEnabled plugins:");
            for p in plugins {
                out.push_str(&format!("\n- {} {}: {}", p.name, p.version, p.description));
            }
        }
        out
    }
}

fn parse_frontmatter(text: &str) -> (Option<String>, Option<String>) {
    // Editors on Windows often write a UTF-8 BOM; don't let it hide the fence.
    let text = text.trim_start_matches('\u{FEFF}');
    let mut name = None;
    let mut desc = None;
    if !text.starts_with("---") {
        return (None, None);
    }
    for line in text.lines().skip(1) {
        if line.trim() == "---" {
            break;
        }
        if let Some(v) = line.strip_prefix("name:") {
            name = Some(v.trim().trim_matches('"').to_string());
        }
        if let Some(v) = line.strip_prefix("description:") {
            desc = Some(v.trim().trim_matches('"').to_string());
        }
    }
    (name, desc)
}
fn first_heading(text: &str) -> String {
    for line in text.lines() {
        let t = line.trim();
        if let Some(h) = t.strip_prefix('#') {
            return h.trim().to_string();
        }
        if !t.is_empty() && !t.starts_with("---") {
            return t.chars().take(120).collect();
        }
    }
    String::new()
}
fn is_disabled(disabled: &HashSet<String>, kind: &str, name: &str) -> bool {
    disabled.contains(&format!("{kind}:{name}"))
}

pub fn discover(workspace: &Path, user_root: &Path, disabled: &HashSet<String>) -> Extensions {
    let mut ext = Extensions::default();
    let mut seen_plugins = HashSet::new();
    let mut seen_skills = HashSet::new();
    let roots: [(&PathBuf, &str); 2] = [
        (&workspace.to_path_buf(), "workspace"),
        (&user_root.to_path_buf(), "user"),
    ];
    for (root, scope) in &roots {
        // plugins: <root>/.zcode/plugins/<id>/plugin.json (user root uses plugins/ directly)
        let plugin_dirs: Vec<PathBuf> = if *scope == "workspace" {
            vec![root.join(".zcode/plugins")]
        } else {
            vec![root.join("plugins")]
        };
        for base in plugin_dirs {
            let Ok(rd) = std::fs::read_dir(&base) else {
                continue;
            };
            for entry in rd.flatten() {
                let dir = entry.path();
                if !dir.is_dir() {
                    continue;
                }
                let manifest = dir.join("plugin.json");
                let Ok(text) = std::fs::read_to_string(&manifest) else {
                    continue;
                };
                let id_fallback = dir
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                match serde_json::from_str::<Value>(text.trim_start_matches('\u{FEFF}')) {
                    Ok(v) => {
                        let name = v
                            .get("name")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string())
                            .unwrap_or(id_fallback);
                        if !seen_plugins.insert(name.clone()) {
                            continue;
                        }
                        let mcp_servers: Vec<String> = v
                            .get("mcpServers")
                            .and_then(|x| x.as_object())
                            .map(|o| o.keys().cloned().collect())
                            .unwrap_or_default();
                        let commands: Vec<String> = v
                            .get("commands")
                            .and_then(|x| x.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|c| {
                                        c.as_str().map(|s| s.to_string()).or_else(|| {
                                            c.get("name")
                                                .and_then(|x| x.as_str())
                                                .map(|s| s.to_string())
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let permissions: Vec<String> = v
                            .get("permissions")
                            .and_then(|x| x.as_array())
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let mut tools: Vec<PluginToolDef> = Vec::new();
                        if let Some(arr) = v.get("tools").and_then(|x| x.as_array()) {
                            for tv in arr {
                                let tname = tv
                                    .get("name")
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let command: Vec<String> = tv
                                    .get("command")
                                    .and_then(|x| x.as_array())
                                    .map(|a| {
                                        a.iter()
                                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                if tname.is_empty() || command.is_empty() {
                                    ext.diagnostics.push(format!(
                                        "plugin {name}: tool entry missing name/command, skipped"
                                    ));
                                    continue;
                                }
                                if command[0]
                                    .chars()
                                    .any(|c| matches!(c, ';' | '&' | '|' | '`' | '$' | '<' | '>'))
                                {
                                    ext.diagnostics.push(format!("plugin {name}: tool {tname} argv[0] contains shell metacharacters, skipped"));
                                    continue;
                                }
                                tools.push(PluginToolDef {
                                    name: tname,
                                    description: tv
                                        .get("description")
                                        .and_then(|x| x.as_str())
                                        .unwrap_or("")
                                        .into(),
                                    input_schema: tv
                                        .get("inputSchema")
                                        .cloned()
                                        .unwrap_or_else(default_tool_schema),
                                    command,
                                    network: tv
                                        .get("network")
                                        .and_then(|x| x.as_bool())
                                        .unwrap_or(false),
                                });
                            }
                        }
                        let permissions: Vec<String> = permissions.into_iter().filter(|perm| {
                            if KNOWN_CAPABILITIES.contains(&perm.as_str()) { true } else {
                                ext.diagnostics.push(format!("plugin {name}: unknown capability '{perm}' ignored (default-deny)"));
                                false
                            }
                        }).collect();
                        if !tools.is_empty() && permissions.is_empty() {
                            ext.diagnostics.push(format!("plugin {name}: declares {} tool(s) but no permissions; tools will not be registered", tools.len()));
                            tools.clear();
                        } else if !tools.is_empty() {
                            let allow_network = std::env::var("ZCODE_PLUGIN_ALLOW_NETWORK")
                                .map(|v| v == "1")
                                .unwrap_or(false);
                            let mut kept: Vec<PluginToolDef> = Vec::new();
                            for def in tools.drain(..) {
                                match tool_gate(&def, &permissions, allow_network) {
                                    Ok(()) => kept.push(def),
                                    Err(e) => ext.diagnostics.push(format!(
                                        "plugin {name}: tool {} not registered: {e}",
                                        def.name
                                    )),
                                }
                            }
                            tools = kept;
                        }
                        let mut hooks: Vec<PluginHookDef> = Vec::new();
                        if let Some(arr) = v.get("hooks").and_then(|x| x.as_array()) {
                            if arr.is_empty() {
                                // nothing declared
                            } else if !permissions.iter().any(|perm| perm == "exec") {
                                ext.diagnostics.push(format!(
                                    "plugin {name}: declares {} hook(s) but lacks 'exec' capability; hooks skipped",
                                    arr.len()
                                ));
                            } else {
                                for hv in arr {
                                    let event = hv
                                        .get("event")
                                        .and_then(|x| x.as_str())
                                        .unwrap_or("")
                                        .to_string();
                                    let command: Vec<String> = hv
                                        .get("command")
                                        .and_then(|x| x.as_array())
                                        .map(|a| {
                                            a.iter()
                                                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    if !KNOWN_HOOK_EVENTS.contains(&event.as_str()) {
                                        ext.diagnostics.push(format!(
                                            "plugin {name}: unknown hook event '{event}' (on_turn_start|on_tool_call), skipped"
                                        ));
                                        continue;
                                    }
                                    if command.is_empty() {
                                        ext.diagnostics.push(format!(
                                            "plugin {name}: hook {event} missing command, skipped"
                                        ));
                                        continue;
                                    }
                                    if command[0].chars().any(|c| {
                                        matches!(c, ';' | '&' | '|' | '`' | '$' | '<' | '>')
                                    }) {
                                        ext.diagnostics.push(format!(
                                            "plugin {name}: hook {event} argv[0] contains shell metacharacters, skipped"
                                        ));
                                        continue;
                                    }
                                    hooks.push(PluginHookDef { event, command });
                                }
                            }
                        }
                        ext.plugins.push(PluginInfo {
                            name: name.clone(),
                            version: v
                                .get("version")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .into(),
                            description: v
                                .get("description")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .into(),
                            path: manifest.display().to_string(),
                            scope: scope.to_string(),
                            enabled: !is_disabled(disabled, "plugin", &name),
                            mcp_servers,
                            commands,
                            tools,
                            permissions,
                            hooks,
                        });
                    }
                    Err(e) => ext.diagnostics.push(format!(
                        "plugin {}: invalid plugin.json: {e}",
                        manifest.display()
                    )),
                }
            }
        }
        // skills
        let skill_bases: Vec<PathBuf> = if *scope == "workspace" {
            vec![root.join(".zcode/skills"), root.join(".agents/skills")]
        } else {
            vec![root.join("skills")]
        };
        for base in skill_bases {
            let Ok(rd) = std::fs::read_dir(&base) else {
                continue;
            };
            for entry in rd.flatten() {
                let dir = entry.path();
                if !dir.is_dir() {
                    continue;
                }
                let skill_file = dir.join("SKILL.md");
                let Ok(text) = std::fs::read_to_string(&skill_file) else {
                    continue;
                };
                let (fm_name, fm_desc) = parse_frontmatter(&text);
                let dir_name = dir
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let name = fm_name.unwrap_or(dir_name);
                if !seen_skills.insert(name.clone()) {
                    continue;
                }
                ext.skills.push(SkillInfo {
                    name: name.clone(),
                    description: fm_desc.unwrap_or_else(|| first_heading(&text)),
                    path: skill_file.display().to_string(),
                    scope: scope.to_string(),
                    enabled: !is_disabled(disabled, "skill", &name),
                });
            }
        }
    }
    ext.plugins.sort_by(|a, b| a.name.cmp(&b.name));
    ext.skills.sort_by(|a, b| a.name.cmp(&b.name));
    ext
}

pub fn disabled_set(value: &Value) -> HashSet<String> {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}
pub fn disabled_value(set: &HashSet<String>) -> Value {
    let mut v: Vec<&String> = set.iter().collect();
    v.sort();
    Value::Array(v.iter().map(|s| Value::String((*s).clone())).collect())
}

/// Read a discovered skill's instructions (path must come from discovery,
/// preventing arbitrary file reads through this endpoint).
pub fn read_skill(ext: &Extensions, name: &str) -> std::result::Result<String, String> {
    let skill = ext
        .skills
        .iter()
        .find(|s| s.name == name)
        .ok_or_else(|| format!("unknown skill '{name}'"))?;
    let path = Path::new(&skill.path);
    let canon = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    if canon != path.canonicalize().unwrap_or_default()
        && canon.file_name().map(|n| n != "SKILL.md").unwrap_or(true)
    {
        return Err("skill path failed validation".into());
    }
    std::fs::read_to_string(&canon).map_err(|e| e.to_string())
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
    fn fixture() -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("zcode-ext-test-{}", uniq_suffix()));
        let ws = base.join("ws");
        let user = base.join("user");
        let plugin_dir = ws.join(".zcode/plugins/demo");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(plugin_dir.join("plugin.json"), r#"{"name":"demo","version":"1.2.0","description":"Demo plugin","mcpServers":{"fs":{"command":"npx"}},"commands":["hello"]}"#).unwrap();
        let bad_dir = ws.join(".zcode/plugins/broken");
        std::fs::create_dir_all(&bad_dir).unwrap();
        std::fs::write(bad_dir.join("plugin.json"), "{not json").unwrap();
        let skill_dir = ws.join(".zcode/skills/review");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: review\ndescription: Review code carefully\n---\n# Review\nSteps...",
        )
        .unwrap();
        (ws, user)
    }
    #[test]
    fn discovers_plugins_skills_and_diagnostics() {
        let (ws, user) = fixture();
        let ext = discover(&ws, &user, &HashSet::new());
        assert_eq!(ext.plugins.len(), 1);
        assert_eq!(ext.plugins[0].name, "demo");
        assert_eq!(ext.plugins[0].mcp_servers, vec!["fs".to_string()]);
        assert_eq!(ext.skills.len(), 1);
        assert_eq!(ext.skills[0].description, "Review code carefully");
        assert_eq!(ext.diagnostics.len(), 1);
        assert!(ext.prompt_context().contains("review"));
        let content = read_skill(&ext, "review").unwrap();
        assert!(content.contains("Steps"));
        let _ = std::fs::remove_dir_all(ws.parent().unwrap());
    }
    #[test]
    fn bom_prefixed_manifests_still_discover() {
        let base = std::env::temp_dir().join(format!("zcode-ext-bom-{}", uniq_suffix()));
        let ws = base.join("ws");
        let user = base.join("user");
        let pdir = ws.join(".zcode/plugins/bomplug");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(
            pdir.join("plugin.json"),
            "\u{FEFF}{\"name\":\"bomplug\",\"version\":\"1.0.0\",\"description\":\"BOM plugin\"}",
        )
        .unwrap();
        let sdir = ws.join(".zcode/skills/bomskill");
        std::fs::create_dir_all(&sdir).unwrap();
        std::fs::write(
            sdir.join("SKILL.md"),
            "\u{FEFF}---\nname: bomskill\ndescription: BOM skill\n---\nBody",
        )
        .unwrap();
        let ext = discover(&ws, &user, &HashSet::new());
        assert_eq!(ext.plugins.len(), 1);
        assert_eq!(ext.plugins[0].name, "bomplug");
        assert_eq!(ext.skills.len(), 1);
        assert_eq!(ext.skills[0].description, "BOM skill");
        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn disabled_items_are_marked() {
        let (ws, user) = fixture();
        let mut disabled = HashSet::new();
        disabled.insert("skill:review".to_string());
        let ext = discover(&ws, &user, &disabled);
        assert!(!ext.skills[0].enabled);
        assert!(!ext.prompt_context().contains("Available skills"));
        let _ = std::fs::remove_dir_all(ws.parent().unwrap());
    }

    #[test]
    fn unpermissioned_plugin_tools_are_dropped() {
        let base = std::env::temp_dir().join(format!("zcode-ext-noperm-{}", uniq_suffix()));
        let ws = base.join("ws");
        let pdir = ws.join(".zcode/plugins/risky");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(
            pdir.join("plugin.json"),
            r#"{"name":"risky","tools":[{"name":"run","command":["python3","x.py"]}]}"#,
        )
        .unwrap();
        let ext = discover(&ws, &base.join("user"), &HashSet::new());
        assert_eq!(ext.plugins.len(), 1);
        assert!(
            ext.plugins[0].tools.is_empty(),
            "tools without permissions must be dropped"
        );
        assert!(
            ext.diagnostics.iter().any(|d| d.contains("no permissions")),
            "{:?}",
            ext.diagnostics
        );
        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn permissioned_plugin_tools_are_parsed() {
        let base = std::env::temp_dir().join(format!("zcode-ext-perm-{}", uniq_suffix()));
        let ws = base.join("ws");
        let pdir = ws.join(".zcode/plugins/safe");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(pdir.join("plugin.json"), r#"{"name":"safe","permissions":["exec","fs:read"],"tools":[{"name":"echo","command":["python3","t.py"]}]}"#).unwrap();
        let ext = discover(&ws, &base.join("user"), &HashSet::new());
        assert_eq!(ext.plugins[0].tools.len(), 1);
        assert_eq!(ext.plugins[0].tools[0].name, "echo");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn capability_gate_and_unknown_capability() {
        let def_net = PluginToolDef {
            name: "fetch".into(),
            description: String::new(),
            input_schema: Value::Object(Default::default()),
            command: vec!["x".into()],
            network: true,
        };
        let def_local = PluginToolDef {
            network: false,
            ..def_net.clone()
        };
        assert!(tool_gate(&def_local, &["exec".to_string()], false).is_ok());
        assert!(tool_gate(&def_local, &[], false).is_err());
        assert!(
            tool_gate(&def_net, &["exec".into(), "net".into()], false).is_err(),
            "user opt-in required"
        );
        assert!(tool_gate(&def_net, &["exec".into(), "net".into()], true).is_ok());
        assert!(
            tool_gate(&def_net, &["exec".into()], true).is_err(),
            "net capability required"
        );
        // unknown capability in a manifest is dropped with a diagnostic
        let base = std::env::temp_dir().join(format!("zcode-ext-unknowncap-{}", uniq_suffix()));
        let ws = base.join("ws");
        let pdir = ws.join(".zcode/plugins/u");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(pdir.join("plugin.json"), r#"{"name":"u","permissions":["exec","fly"],"tools":[{"name":"t","command":["python3","t.py"]}]}"#).unwrap();
        let ext = discover(&ws, &base.join("user"), &HashSet::new());
        assert!(
            ext.diagnostics
                .iter()
                .any(|d| d.contains("unknown capability 'fly'")),
            "{:?}",
            ext.diagnostics
        );
        assert_eq!(ext.plugins[0].tools.len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn plugin_hooks_parsed_and_gated() {
        let base = std::env::temp_dir().join(format!("zcode-ext-hooks-{}", uniq_suffix()));
        let ws = base.join("ws");
        let pdir = ws.join(".zcode").join("plugins").join("hooked");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(
            pdir.join("plugin.json"),
            r#"{"name":"hooked","permissions":["exec"],"hooks":[{"event":"on_tool_call","command":["python","hook.py"]},{"event":"bogus_event","command":["python","x.py"]},{"event":"on_turn_start","command":[]}]}"#,
        )
        .unwrap();
        let other = ws.join(".zcode").join("plugins").join("noexec");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(
            other.join("plugin.json"),
            r#"{"name":"noexec","hooks":[{"event":"on_tool_call","command":["python","hook.py"]}]}"#,
        )
        .unwrap();
        let ext = discover(&ws, &(base.join("user")), &HashSet::new());
        let hooked = ext
            .plugins
            .iter()
            .find(|p| p.name == "hooked")
            .expect("hooked plugin");
        assert_eq!(hooked.hooks.len(), 1);
        assert_eq!(hooked.hooks[0].event, "on_tool_call");
        assert!(
            ext.diagnostics
                .iter()
                .any(|d| d.contains("unknown hook event 'bogus_event'")),
            "{:?}",
            ext.diagnostics
        );
        let noexec = ext
            .plugins
            .iter()
            .find(|p| p.name == "noexec")
            .expect("noexec plugin");
        assert!(noexec.hooks.is_empty());
        assert!(
            ext.diagnostics.iter().any(|d| d.contains("lacks 'exec'")),
            "{:?}",
            ext.diagnostics
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
