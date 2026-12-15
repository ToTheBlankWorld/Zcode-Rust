import { useCallback, useEffect, useState } from "react";
import { api, API_BASE } from "./api";
import { Button } from "./components/ui/button";

interface Automation { name: string; prompt: string; interval_minutes: number; enabled: boolean }

export default function AutomationsPanel() {
  const [items, setItems] = useState<Automation[]>([]);
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [interval, setInterval] = useState("1440");
  const [msg, setMsg] = useState("");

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
  return (
    <section className="panel">
      <h2>Automations</h2>
      <p className="muted">
        Recurring agent tasks as in the original. Definitions are stored locally in this build — a
        background scheduler is not included yet, so automations do not run automatically. Create
        one to keep the definition with your workspace settings.
      </p>
      {items.map((a, i) => (
        <div key={`${a.name}-${i}`} className="tool-row">
          <span>{a.name} · every {a.interval_minutes}m {a.enabled ? "· on" : "· off"}</span>
          <span>
            <button onClick={() => void persist(items.map((x, j) => (j === i ? { ...x, enabled: !x.enabled } : x)))}>{a.enabled ? "disable" : "enable"}</button>{" "}
            <button onClick={() => void persist(items.filter((_, j) => j !== i))}>remove</button>
          </span>
        </div>
      ))}
      {items.length === 0 && <p className="muted">No automations defined.</p>}
      <label>Name<input value={name} onChange={(e) => setName(e.target.value)} placeholder="Nightly review" /></label>
      <label>Prompt<textarea value={prompt} onChange={(e) => setPrompt(e.target.value)} rows={3} placeholder="Review the repo and summarize changes…" /></label>
      <label>Interval (minutes)<input value={interval} onChange={(e) => setInterval(e.target.value)} inputMode="numeric" /></label>
      <div className="term-actions"><Button size="sm" disabled={!prompt.trim()} onClick={() => void add()}>Add automation</Button></div>
      {msg && <p className="muted">{msg}</p>}
      <p className="muted">To run a prompt now, start a task in the composer — automations here never send prompts on a timer in this build.</p>
    </section>
  );
}
