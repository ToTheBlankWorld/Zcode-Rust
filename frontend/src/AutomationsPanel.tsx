import { useCallback, useEffect, useState } from "react";
import { api, API_BASE, streamChat, type AgentEvent } from "./api";
import { Button } from "./components/ui/button";

interface Automation { name: string; prompt: string; interval_minutes: number; enabled: boolean; last_run_at?: number }

function relTime(ts: number): string {
  const d = Date.now() - ts;
  if (d < 60_000) return "just now";
  if (d < 3_600_000) return `${Math.floor(d / 60_000)}m ago`;
  if (d < 86_400_000) return `${Math.floor(d / 3_600_000)}h ago`;
  return `${Math.floor(d / 86_400_000)}d ago`;
}

export default function AutomationsPanel() {
  const [items, setItems] = useState<Automation[]>([]);
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [interval, setInterval] = useState("1440");
  const [msg, setMsg] = useState("");
  const [running, setRunning] = useState<string | null>(null);
  const [output, setOutput] = useState("");

  const load = useCallback(async () => {
    try {
      const s = ((await api.settings()).settings ?? {}) as Record<string, any>;
      setItems(Array.isArray(s.automations) ? s.automations : []);
    } catch { /* offline */ }
  }, []);
  useEffect(() => { void load(); }, [load]);

  async function persist(next: Automation[]) {
    setItems(next);
    try {
      const r = await fetch(`${API_BASE}/api/settings`, {
        method: "PUT",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ values: { automations: next } }),
      });
      if (!r.ok) throw new Error(await r.text());
      setMsg("saved");
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  async function add() {
    if (!prompt.trim()) return;
    const item: Automation = {
      name: name.trim() || "Automation",
      prompt: prompt.trim(),
      interval_minutes: Math.max(1, Number(interval) || 1440),
      enabled: true,
    };
    setName(""); setPrompt("");
    await persist([...items, item]);
  }
  async function remove(i: number) {
    await persist(items.filter((_, j) => j !== i));
  }
  async function toggle(i: number) {
    await persist(items.map((x, j) => (j === i ? { ...x, enabled: !x.enabled } : x)));
  }
  async function runNow(item: Automation, i: number) {
    setRunning(item.name); setOutput("");
    try {
      const { session } = await api.createSession();
      const sid = session.id;
      // Title the run session like the scheduler does.
      await api.renameSession(sid, `Automation: ${item.name}`).catch(() => {});
      let text = "";
      const onEvent = (e: AgentEvent) => {
        if (e.type === "text_delta") { text += e.text; setOutput(text.slice(-4000)); }
        else if (e.type === "error") setOutput(`error: ${e.message}`);
      };
      await streamChat(sid, item.prompt, onEvent, undefined);
      const next = items.map((x, j) => (j === i ? { ...x, last_run_at: Date.now(), enabled: x.enabled } : x));
      await persist(next);
      setMsg(`Ran "${item.name}" now (session saved in the task list)`);
    } catch (e: any) {
      setMsg(String(e?.message ?? e));
    }
    setRunning(null);
  }
  return (
    <section className="panel">
      <h2>Automations</h2>
      <p className="muted">
        Recurring agent tasks. The server scheduler checks every 20 seconds and runs each enabled
        automation as a real agent turn in a fresh titled session once its interval elapses
        (<span className="mono">last_run_at</span> is stamped before each run).
      </p>
      {items.map((a, i) => (
        <div key={`${a.name}-${i}`} className="tool-row autom-row">
          <span>
            {a.name} · every {a.interval_minutes}m {a.enabled ? "· on" : "· off"}
            <small className="muted block">{a.last_run_at ? `last run ${relTime(a.last_run_at)}` : "never run"}</small>
          </span>
          <span>
            <button disabled={running === a.name} onClick={() => void runNow(a, i)}>{running === a.name ? "running…" : "run now"}</button>{" "}
            <button onClick={() => void toggle(i)}>{a.enabled ? "disable" : "enable"}</button>{" "}
            <button onClick={() => void remove(i)}>remove</button>
          </span>
        </div>
      ))}
      {items.length === 0 && <p className="muted">No automations defined.</p>}
      <label>Name<input value={name} onChange={(e) => setName(e.target.value)} placeholder="Nightly review" /></label>
      <label>Prompt<textarea value={prompt} onChange={(e) => setPrompt(e.target.value)} rows={3} placeholder="Review the repo and summarize changes…" /></label>
      <label>Interval (minutes)<input value={interval} onChange={(e) => setInterval(e.target.value)} inputMode="numeric" /></label>
      <div className="term-actions"><Button size="sm" disabled={!prompt.trim()} onClick={() => void add()}>Add automation</Button></div>
      {msg && <p className="muted">{msg}</p>}
      {output && <pre className="tool-out autom-out">{output}</pre>}
    </section>
  );
}
