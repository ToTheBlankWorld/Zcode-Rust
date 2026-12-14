import { useCallback, useEffect, useRef, useState } from "react";
import { api, ensureDesktopBackend, streamChat, type AgentEvent, type SessionSummary, type ToolSpec } from "./api";
import TerminalPanel from "./TerminalPanel";
import McpPanel from "./McpPanel";
import ExtensionsPanel from "./ExtensionsPanel";
import CredentialPanel from "./CredentialPanel";
import UpdatePanel from "./UpdatePanel";

interface UiMsg { role: string; content: string; toolName?: string; success?: boolean; }

export default function App() {
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [activeId, setActiveId] = useState<string>("");
  const [messages, setMessages] = useState<UiMsg[]>([]);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("connecting…");
  const [tools, setTools] = useState<ToolSpec[]>([]);
  const [provider, setProvider] = useState("mock");
  const [model, setModel] = useState("mock-1");
  const [usage, setUsage] = useState({ prompt_tokens: 0, completion_tokens: 0, total_tokens: 0 });
  const [toolArg, setToolArg] = useState("{}");
  const [pendingApprovals, setPendingApprovals] = useState<any[]>([]);
  const [theme, setTheme] = useState(() => localStorage.getItem("zcode-theme") ?? "dark");
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem("zcode-theme", theme);
  }, [theme]);
  const [toolOut, setToolOut] = useState("");
  const abortRef = useRef<AbortController | null>(null);
  const bottomRef = useRef<HTMLDivElement>(null);

  const refreshSessions = useCallback(async () => { try { setSessions((await api.sessions()).sessions); } catch { /* server offline */ } }, []);
  useEffect(() => { bottomRef.current?.scrollIntoView({ behavior: "smooth" }); }, [messages]);

  useEffect(() => {
    (async () => {
      try {
        await ensureDesktopBackend();
        // Backend (embedded in desktop, or `zcode-rust serve`) may take a
        // moment to bind; retry health a few times before giving up.
        let h: any = null;
        for (let attempt = 0; attempt < 12; attempt++) {
          try { h = await api.health(); break; }
          catch { await new Promise((r) => setTimeout(r, 500)); }
        }
        if (!h) throw new Error("server unreachable");
        setStatus(`server ${h.status} · v${h.version}`);
        const cfg = await api.config();
        setProvider(String(cfg.config?.provider ?? "mock").replace("open_ai", "openai")); setModel(String(cfg.config?.model ?? "mock-1"));
        setTools((await api.tools()).tools);
        await refreshSessions();
        const list = (await api.sessions()).sessions;
        if (list[0]) { setActiveId(list[0].id); await loadSession(list[0].id); }
      } catch (e) { setStatus(`offline — start the Rust server (zcode-rust serve)`); }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function loadSession(id: string) {
    setActiveId(id);
    try {
      const { session } = await api.getSession(id);
      setMessages(session.messages.filter((m: any) => m.role !== "system").map((m: any) => ({ role: m.role, content: m.content, toolName: m.name })));
    } catch { setMessages([]); }
  }
  async function newSession() {
    const { session } = await api.createSession(model);
    setActiveId(session.id); setMessages([]); await refreshSessions();
  }
  async function send() {
    const text = input.trim(); if (!text || busy) return;
    setInput(""); setBusy(true);
    let sid = activeId;
    if (!sid) { const { session } = await api.createSession(model); sid = session.id; setActiveId(sid); }
    setMessages((m) => [...m, { role: "user", content: text }]);
    const ac = new AbortController(); abortRef.current = ac;
    let assistantStarted = false;
    const onEvent = (e: AgentEvent) => {
      if (e.type === "text_delta") {
        if (!e.text) return;
        setMessages((m) => {
          if (assistantStarted && m[m.length - 1]?.role === "assistant") { const c = [...m]; c[c.length - 1] = { ...c[c.length - 1], content: c[c.length - 1].content + e.text }; return c; }
          assistantStarted = true; return [...m, { role: "assistant", content: e.text }];
        });
      } else if (e.type === "tool_call_start") {
        setMessages((m) => [...m, { role: "tool_call", content: JSON.stringify(e.arguments), toolName: e.name }]);
      } else if (e.type === "tool_result") {
        setMessages((m) => [...m, { role: "tool_result", content: e.output, toolName: e.name, success: e.success }]);
      } else if (e.type === "approval_requested") {
        setPendingApprovals((p) => [...p.filter((x) => x.id !== e.id), e]);
        setMessages((m) => [...m, { role: "approval", content: `${e.tool} (${e.risk}) — ${e.reason}`, toolName: e.tool }]);
      } else if (e.type === "usage") setUsage(e.usage);
      else if (e.type === "error") setMessages((m) => [...m, { role: "error", content: e.message }]);
    };
    try { await streamChat(sid, text, onEvent, ac.signal); } catch (err: any) { if (err?.name !== "AbortError") setMessages((m) => [...m, { role: "error", content: String(err?.message ?? err) }]); }
    setBusy(false); void refreshSessions();
  }
  async function cancel() { abortRef.current?.abort(); if (activeId) await api.cancel(activeId).catch(() => {}); setBusy(false); }
  async function decide(id: string, decision: string) {
    await api.decideApproval(id, decision).catch(() => {});
    setPendingApprovals((p) => p.filter((x) => x.id !== id));
  }
  async function runTool(name: string) {
    try { const args = JSON.parse(toolArg || "{}"); const r = await api.execTool(name, args); setToolOut(JSON.stringify(r, null, 2)); }
    catch (e: any) { setToolOut(String(e?.message ?? e)); }
  }
  async function saveProvider() { await api.saveSettings({ provider, model }); setStatus(`saved provider=${provider} model=${model} (restart server to apply provider)`); }

  return (
    <div className="layout">
      <aside className="sidebar">
        <h1>Zcode-Rust</h1>
        <button onClick={() => setTheme(theme === "dark" ? "light" : "dark")} aria-label="toggle theme">{theme === "dark" ? "☀ Light" : "☾ Dark"}</button>
        <p className="muted">{status}</p>
        <button onClick={newSession}>+ New session</button>
        <div className="session-list">
          {sessions.map((s) => (
            <button key={s.id} className={s.id === activeId ? "session active" : "session"} onClick={() => loadSession(s.id)}>
              <span>{s.title}</span><small>{s.message_count} msgs · {s.model}</small>
            </button>
          ))}
          {sessions.length === 0 && <p className="muted">No sessions yet.</p>}
        </div>
        <section className="panel">
          <h2>Provider</h2>
          <label>Kind<select value={provider} onChange={(e) => setProvider(e.target.value)}><option value="mock">mock (offline)</option><option value="openai">openai-compatible</option><option value="anthropic">anthropic</option></select></label>
          <label>Model<input value={model} onChange={(e) => setModel(e.target.value)} /></label>
          <button onClick={saveProvider}>Save settings</button>
          <p className="muted">API keys are read from environment variables on the server, never stored in the browser.</p>
          <p className="muted">Usage this turn: {usage.total_tokens} tokens</p>
        </section>
        <CredentialPanel />
        <UpdatePanel />
        <section className="panel">
          <h2>Tools</h2>
          {tools.map((t) => <div key={t.name} className="tool-row"><span>{t.name}</span><button onClick={() => runTool(t.name)}>run</button></div>)}
          <textarea value={toolArg} onChange={(e) => setToolArg(e.target.value)} rows={3} aria-label="tool arguments JSON" />
          {toolOut && <pre className="tool-out">{toolOut}</pre>}
        </section>
        <ExtensionsPanel />
        <McpPanel />
        <TerminalPanel />
      </aside>
      <main className="main">
        <div className="messages">
          {messages.map((m, i) => (
            <article key={i} className={`msg ${m.role}`}>
              <header>{m.role}{m.toolName ? ` · ${m.toolName}` : ""}{m.success === false ? " · failed" : ""}</header>
              <pre>{m.content}</pre>
            </article>
          ))}
          {pendingApprovals.map((a) => (
            <article key={a.id} className="msg approval-card">
              <header>Approval required · {a.tool} · risk: {a.risk}</header>
              <p>{a.reason}</p>
              <pre>{JSON.stringify(a.arguments, null, 2)}</pre>
              <div className="approval-actions">
                <button onClick={() => void decide(a.id, "allow_once")}>Allow once</button>
                <button onClick={() => void decide(a.id, "allow_session")}>Allow for session</button>
                <button className="danger" onClick={() => void decide(a.id, "deny")}>Deny</button>
              </div>
            </article>
          ))}
          {messages.length === 0 && <p className="muted center">Ask the agent to read, edit, search or run commands in your workspace.</p>}
          <div ref={bottomRef} />
        </div>
        <form className="composer" onSubmit={(e) => { e.preventDefault(); void send(); }}>
          <textarea value={input} onChange={(e) => setInput(e.target.value)} rows={3} placeholder="Message Zcode-Rust… (Enter to send)" onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); void send(); } }} />
          {busy ? <button type="button" onClick={cancel}>Cancel</button> : <button type="submit">Send</button>}
        </form>
      </main>
    </div>
  );
}
