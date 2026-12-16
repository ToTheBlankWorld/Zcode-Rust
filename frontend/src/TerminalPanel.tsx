import { useEffect, useRef, useState } from "react";
import { API_BASE, WS_BASE } from "./api";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import "@xterm/xterm/css/xterm.css";

export default function TerminalPanel({ embedded = false }: { embedded?: boolean }) {
  const hostRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const idRef = useRef<string>("");
  const [status, setStatus] = useState("idle");

  async function start() {
    if (!hostRef.current) return;
    setStatus("starting…");
    const r = await fetch(`${API_BASE}/api/terminals`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ cols: 80, rows: 24 }),
    });
    if (!r.ok) { setStatus(`create failed: ${r.status}`); return; }
    const { terminal } = await r.json();
    idRef.current = terminal.id;
    const term = new Terminal({ cursorBlink: true, fontSize: 12, fontFamily: localStorage.getItem("zcode-terminal-font") || undefined, theme: { background: "#0d1117" } });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.loadAddon(new WebLinksAddon());
    termRef.current = term;
    term.open(hostRef.current);
    fit.fit();
    const ws = new WebSocket(`${WS_BASE}/ws/terminals/${terminal.id}`);
    wsRef.current = ws;
    ws.onopen = () => setStatus(`connected · ${terminal.shell}`);
    ws.onmessage = (e) => { term.write(String(e.data)); };
    ws.onclose = () => setStatus("closed");
    ws.onerror = () => setStatus("websocket error");
    term.onData((d) => { if (ws.readyState === WebSocket.OPEN) ws.send(d); });
    term.onResize(({ cols, rows }) => {
      void fetch(`${API_BASE}/api/terminals/${terminal.id}/resize`, {
        method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ cols, rows }),
      });
    });
  }

  async function kill() {
    wsRef.current?.close();
    termRef.current?.dispose();
    termRef.current = null;
    if (idRef.current) await fetch(`${API_BASE}/api/terminals/${idRef.current}`, { method: "DELETE" }).catch(() => {});
    idRef.current = "";
    setStatus("killed");
  }

  useEffect(() => () => {
    wsRef.current?.close();
    termRef.current?.dispose();
    if (embedded && idRef.current) {
      void fetch(`${API_BASE}/api/terminals/${idRef.current}`, { method: "DELETE" }).catch(() => {});
    }
  }, [embedded]);
  useEffect(() => { if (embedded) void start(); }, [embedded]); // eslint-disable-line react-hooks/exhaustive-deps

  if (embedded) {
    return <div ref={hostRef} className="term-host term-host-embedded" aria-label="Terminal" />;
  }

  return (
    <section className="panel terminal-panel">
      <h2>Terminal</h2>
      <p className="muted">{status}</p>
      <div className="term-actions">
        <button onClick={() => void start()}>New terminal</button>
        <button onClick={() => void kill()}>Kill</button>
      </div>
      <div ref={hostRef} className="term-host" />
    </section>
  );
}
