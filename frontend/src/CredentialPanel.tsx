import { useState } from "react";
import { API_BASE } from "./api";

async function req(path: string, init?: RequestInit): Promise<any> {
  const r = await fetch(path.startsWith("/") ? `${API_BASE}${path}` : path, { headers: { "content-type": "application/json" }, ...init });
  if (!r.ok) throw new Error(`${r.status} ${await r.text()}`);
  return r.json();
}

export default function CredentialPanel() {
  const [provider, setProvider] = useState("openai");
  const [key, setKey] = useState("");
  const [msg, setMsg] = useState("");

  async function check() {
    try {
      const s = await req(`/api/credentials/${provider}`);
      setMsg(`${provider}: ${s.present ? "present" : "not set"} (env=${s.in_env}, store=${s.in_store} via ${s.store})`);
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  async function save() {
    try {
      await req("/api/credentials", { method: "POST", body: JSON.stringify({ provider, api_key: key }) });
      setKey(""); setMsg("stored in OS credential store"); await check();
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  async function remove() {
    try { await req(`/api/credentials/${provider}`, { method: "DELETE" }); setMsg("deleted from credential store"); await check(); }
    catch (e: any) { setMsg(String(e?.message ?? e)); }
  }

  return (
    <section className="panel">
      <h2>API key (OS keyring)</h2>
      <label>Provider
        <select value={provider} onChange={(e) => setProvider(e.target.value)}>
          <option value="openai">openai</option>
          <option value="anthropic">anthropic</option>
        </select>
      </label>
      <label>API key<input type="password" value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" /></label>
      <div className="term-actions">
        <button onClick={() => void save()}>Store key</button>
        <button onClick={() => void check()}>Check</button>
        <button onClick={() => void remove()}>Delete</button>
      </div>
      {msg && <p className="muted">{msg}</p>}
      <p className="muted">Stored in the OS credential store (or env var). Never shown back, never written to SQLite/config.</p>
    </section>
  );
}
