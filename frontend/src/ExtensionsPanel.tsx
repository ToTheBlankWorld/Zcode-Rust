import { useEffect, useState } from "react";
import { API_BASE } from "./api";
import { Button } from "./components/ui/button";

async function req(path: string, init?: RequestInit): Promise<any> {
  const r = await fetch(path.startsWith("/") ? `${API_BASE}${path}` : path, { headers: { "content-type": "application/json" }, ...init });
  if (!r.ok) throw new Error(`${r.status} ${await r.text()}`);
  return r.json();
}

export default function ExtensionsPanel({ section = "all", query = "", variant = "pane" }: { section?: "all" | "plugins" | "skills"; query?: string; variant?: "pane" | "settings" }) {
  const [ext, setExt] = useState<any>(null);
  const [msg, setMsg] = useState("");
  const [installSource, setInstallSource] = useState("");

  async function load() {
    try { setExt((await req("/api/extensions")).extensions); } catch { /* offline */ }
  }
  useEffect(() => { void load(); }, []);

  async function toggle(kind: string, name: string, enabled: boolean) {
    await req("/api/extensions/toggle", { method: "POST", body: JSON.stringify({ kind, name, enabled: !enabled }) }).catch(() => {});
    await load();
  }
  async function install() {
    if (!installSource.trim()) return;
    try {
      const r = await req("/api/extensions/install", { method: "POST", body: JSON.stringify({ source: installSource.trim() }) });
      setMsg(`installed ${r.installed} -> ${r.path}`);
      setInstallSource("");
      await load();
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  async function viewSkill(name: string) {
    try {
      const r = await req(`/api/extensions/skills/${encodeURIComponent(name)}`);
      setMsg(`${name}:\n${String(r.content).slice(0, 600)}`);
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }

  if (!ext) return null;
  const q = query.trim().toLowerCase();
  const plugins = (section === "skills" ? [] : (ext.plugins ?? [])).filter((p: any) => !q || String(p.name).toLowerCase().includes(q));
  const skills = (section === "plugins" ? [] : (ext.skills ?? [])).filter((sk: any) => !q || String(sk.name).toLowerCase().includes(q));
  return (
    <section className="panel">
      {variant !== "settings" && <h2>{section === "plugins" ? "Plugins" : section === "skills" ? "Skills" : "Plugins & skills"}</h2>}
      {plugins.map((p: any) => (
        <div key={`p-${p.name}`} className="tool-row">
          <span>plugin {p.name} {p.enabled ? "· on" : "· off"}<small className="muted block">{p.version ? `${p.version} · ` : ""}{p.scope ?? ""}{p.permissions?.length ? ` · caps: ${p.permissions.join(", ")}` : ""}{p.tools?.length ? ` · tools: ${p.tools.map((x: any) => x.name).join(", ")}` : ""}{p.hooks?.length ? ` · hooks: ${p.hooks.length}` : ""}</small><small className="muted block mono">{p.path}</small></span>
          <button onClick={() => void toggle("plugin", p.name, p.enabled)}>{p.enabled ? "disable" : "enable"}</button>
        </div>
      ))}
      {skills.map((s: any) => (
        <div key={`s-${s.name}`} className="tool-row">
          <span>skill {s.name} {s.enabled ? "· on" : "· off"}</span>
          <span>
            <button onClick={() => void viewSkill(s.name)}>view</button>{" "}
            <button onClick={() => void toggle("skill", s.name, s.enabled)}>{s.enabled ? "disable" : "enable"}</button>
          </span>
        </div>
      ))}
      {plugins.length === 0 && skills.length === 0 && variant === "settings" && (
        <div className="settings-empty-box">
          <strong>{section === "skills" ? "No skills installed" : "No plugins installed"}</strong>
          <p className="muted">{section === "skills" ? "Discover and install skills to teach the agent new workflows." : "Discover and install plugins to add MCPs, skills, and more."}</p>
          <Button size="sm" className="provider-add-btn" onClick={() => document.getElementById(section === "skills" ? "skill-install-source" : "plugin-install-source")?.focus()}>{section === "skills" ? "+ Browse skill marketplace" : "+ Browse plugin marketplace"}</Button>
        </div>
      )}
      {plugins.length === 0 && skills.length === 0 && variant !== "settings" && (
        <p className="muted">None discovered. Add <code>.zcode/plugins/&lt;id&gt;/plugin.json</code> or <code>.zcode/skills/&lt;name&gt;/SKILL.md</code> to the workspace.</p>
      )}
      {section !== "skills" && (
        <div className="install-plugin">
          <label>Install plugin from local folder (must contain plugin.json)
            <input id="plugin-install-source" value={installSource} onChange={(e) => setInstallSource(e.target.value)} placeholder="C:\path\to\my-plugin or ./incoming/my-plugin" />
          </label>
          <div className="term-actions"><button onClick={() => void install()} disabled={!installSource.trim()}>Install</button></div>
        </div>
      )}
      {(ext.diagnostics ?? []).map((d: string, i: number) => <p key={i} className="muted">⚠ {d}</p>)}
      {msg && <pre className="tool-out">{msg}</pre>}
    </section>
  );
}
