import { useState } from "react";
import { api } from "./api";
import { Button } from "./components/ui/button";

export default function BrowserPanel() {
  const [url, setUrl] = useState("https://example.com");
  const [out, setOut] = useState("");
  const [busy, setBusy] = useState(false);

  async function fetchUrl() {
    setBusy(true); setOut("");
    try {
      const r = await api.execTool("browser_fetch", { url });
      const v: any = r.result ?? r;
      const text = typeof v === "string" ? v : String(v.text ?? v.content ?? JSON.stringify(v, null, 2));
      setOut(text.slice(0, 12000));
    } catch (e: any) { setOut(String(e?.message ?? e)); }
    setBusy(false);
  }
  return (
    <section className="panel">
      <h2>Browser</h2>
      <p className="muted">Fetch a page through the SSRF-guarded browser_fetch tool. This pane previews fetched text; there is no embedded browser window or click automation in this build (see Settings → Computer Use).</p>
      <label>URL<input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://example.com" /></label>
      <div className="term-actions"><Button size="sm" disabled={busy} onClick={() => void fetchUrl()}>{busy ? "Fetching…" : "Fetch"}</Button></div>
      {out && <pre className="tool-out browser-out">{out}</pre>}
    </section>
  );
}
