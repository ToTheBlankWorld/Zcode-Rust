import { useEffect, useState } from "react";
import { API_BASE } from "./api";

async function req(path: string, init?: RequestInit): Promise<any> {
  const r = await fetch(path.startsWith("/") ? `${API_BASE}${path}` : path, { headers: { "content-type": "application/json" }, ...init });
  if (!r.ok) throw new Error(`${r.status} ${await r.text()}`);
  return r.json();
}

export default function McpPanel() {
  const [servers, setServers] = useState<any[]>([]);
  const [name, setName] = useState("");
  const [command, setCommand] = useState("");
  const [argsText, setArgsText] = useState("");
  const [msg, setMsg] = useState("");

  async function load() {
    try { setServers((await req("/api/mcp/servers")).servers ?? []); } catch { /* offline */ }
  }
  useEffect(() => { void load(); }, []);

  async function add() {
    try {
      await req("/api/mcp/servers", { method: "POST", body: JSON.stringify({ name, command, args: argsText.split(/\s+/).filter(Boolean), env: {}, enabled: true }) });
      setName(""); setCommand(""); setArgsText(""); setMsg("saved"); await load();
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  async function toggle(s: any) {
    await req(`/api/mcp/servers/${encodeURIComponent(s.name)}/enabled`, { method: "POST", body: JSON.stringify({ enabled: !s.enabled }) }).catch(() => {});
    await load();
  }
  async function remove(s: any) {
    await req(`/api/mcp/servers/${encodeURIComponent(s.name)}`, { method: "DELETE" }).catch(() => {});
    await load();
  }
  async function discover() {
    try {
      const r = await req("/api/mcp/discover");
      setMsg(`discovered ${r.tools?.length ?? 0} tools` + (r.diagnostics?.length ? ` · ${r.diagnostics.join("; ")}` : ""));
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }

  return (
    <section className="panel">
      <h2>MCP servers</h2>
      {servers.map((s) => (
        <div key={s.name} className="tool-row">
          <span>{s.name} {s.enabled ? "· on" : "· off"}{s.connected ? " · connected" : ""}</span>
          <span>
            <button onClick={() => void toggle(s)}>{s.enabled ? "disable" : "enable"}</button>{" "}
            <button onClick={() => void remove(s)}>remove</button>
          </span>
        </div>
      ))}
      {servers.length === 0 && <p className="muted">No MCP servers configured. Add a stdio server such as <code>npx -y @modelcontextprotocol/server-filesystem /path</code>.</p>}
      <label>Name<input value={name} onChange={(e) => setName(e.target.value)} placeholder="filesystem" /></label>
      <label>Command<input value={command} onChange={(e) => setCommand(e.target.value)} placeholder="npx" /></label>
      <label>Args (space separated)<input value={argsText} onChange={(e) => setArgsText(e.target.value)} placeholder="-y @modelcontextprotocol/server-filesystem ." /></label>
      <div className="term-actions">
        <button onClick={() => void add()}>Add server</button>
        <button onClick={() => void discover()}>Discover tools</button>
      </div>
      {msg && <p className="muted">{msg}</p>}
    </section>
  );
}
