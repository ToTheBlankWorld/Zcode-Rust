import { useEffect, useState } from "react";
import { API_BASE } from "./api";

async function req(path: string, init?: RequestInit): Promise<any> {
  const r = await fetch(path.startsWith("/") ? `${API_BASE}${path}` : path, { headers: { "content-type": "application/json" }, ...init });
  if (!r.ok) throw new Error(`${r.status} ${await r.text()}`);
  return r.json();
}

export default function ExtensionsPanel({ section = "all" }: { section?: "all" | "plugins" | "skills" }) {
  const [ext, setExt] = useState<any>(null);
  const [msg, setMsg] = useState("");

  async function load() {
    try { setExt((await req("/api/extensions")).extensions); } catch { /* offline */ }
  }
  useEffect(() => { void load(); }, []);

  async function toggle(kind: string, name: string, enabled: boolean) {
    await req("/api/extensions/toggle", { method: "POST", body: JSON.stringify({ kind, name, enabled: !enabled }) }).catch(() => {});
    await load();
  }
  async function viewSkill(name: string) {
    try {
      const r = await req(`/api/extensions/skills/${encodeURIComponent(name)}`);
      setMsg(`${name}:\n${String(r.content).slice(0, 600)}`);
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }

  if (!ext) return null;
  const plugins = section === "skills" ? [] : (ext.plugins ?? []);
  const skills = section === "plugins" ? [] : (ext.skills ?? []);
  return (
    <section className="panel">
      <h2>{section === "plugins" ? "Plugins" : section === "skills" ? "Skills" : "Plugins & skills"}</h2>
      {plugins.map((p: any) => (
        <div key={`p-${p.name}`} className="tool-row">
          <span>plugin {p.name} {p.enabled ? "· on" : "· off"}</span>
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
      {plugins.length === 0 && skills.length === 0 && (
        <p className="muted">None discovered. Add <code>.zcode/plugins/&lt;id&gt;/plugin.json</code> or <code>.zcode/skills/&lt;name&gt;/SKILL.md</code> to the workspace.</p>
      )}
      {(ext.diagnostics ?? []).map((d: string, i: number) => <p key={i} className="muted">⚠ {d}</p>)}
      {msg && <pre className="tool-out">{msg}</pre>}
    </section>
  );
}
