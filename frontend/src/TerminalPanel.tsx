import { useEffect, useRef, useState } from "react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";

export default function TerminalPanel() {
  const hostRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<Terminal | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const idRef = useRef<string>("");
  const [status, setStatus] = useState("idle");

  async function start() {
    if (!hostRef.current) return;
    setStatus("starting…");
    const r = await fetch("/api/terminals", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ cols: 80, rows: 24 }),
    });
    if (!r.ok) { setStatus(`create failed: ${r.status}`); return; }
    const { terminal } = await r.json();
    idRef.current = terminal.id;
    const term = new Terminal({ cursorBlink: true, fontSize: 12, theme: { background: "#0d1117" } });
    const fit = new FitAddon();
    term.loadAddon(fit);
    termRef.current = term;
    term.open(hostRef.current);
    fit.fit();
    const proto = location.protocol === "https:" ? "wss:" : "ws:";
    const ws = new WebSocket(`${proto}//${location.host}/ws/terminals/${terminal.id}`);
    wsRef.current = ws;
    ws.onopen = () => setStatus(`connected · ${terminal.shell}`);
    ws.onmessage = (e) => { term.write(String(e.data)); };
    ws.onclose = () => setStatus("closed");
    ws.onerror = () => setStatus("websocket error");
    term.onData((d) => { if (ws.readyState === WebSocket.OPEN) ws.send(d); });
    term.onResize(({ cols, rows }) => {
      void fetch(`/api/terminals/${terminal.id}/resize`, {
        method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ cols, rows }),
      });
    });
  }

  async function kill() {
    wsRef.current?.close();
    termRef.current?.dispose();
    termRef.current = null;
    if (idRef.current) await fetch(`/api/terminals/${idRef.current}`, { method: "DELETE" }).catch(() => {});
    idRef.current = "";
    setStatus("killed");
  }

  useEffect(() => () => { wsRef.current?.close(); termRef.current?.dispose(); }, []);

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
