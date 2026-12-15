export interface SessionSummary { id: string; title: string; workspace: string; model: string; updated_at: number; message_count: number; archived?: boolean; }
export interface Session { id: string; title: string; workspace: string; model: string; messages: any[]; }
export interface ToolSpec { name: string; description: string; parameters: any; }
export type AgentEvent =
  | { type: "text_delta"; text: string }
  | { type: "tool_call_start"; id: string; name: string; arguments: any }
  | { type: "tool_result"; id: string; name: string; output: string; success: boolean }
  | { type: "usage"; usage: { prompt_tokens: number; completion_tokens: number; total_tokens: number } }
  | { type: "done"; turns: number }
  | { type: "approval_requested"; id: string; tool: string; arguments: any; risk: string; reason: string; expires_at: number }
  | { type: "context_compacted"; omitted: number }
  | { type: "error"; message: string };

declare global { interface Window { __TAURI__?: any; __TAURI_INTERNALS__?: any; } }

/** In the Tauri webview the page origin is tauri://localhost, so relative
 *  API paths would miss the embedded backend. Use an absolute loopback
 *  base there; in the browser/dev-server case stay same-origin (Vite proxy). */
export const isTauriShell = (): boolean =>
  typeof window !== "undefined" && !!(window.__TAURI__ || window.__TAURI_INTERNALS__);
export const API_BASE = isTauriShell() ? "http://127.0.0.1:3030" : "";
export const WS_BASE = isTauriShell()
  ? "ws://127.0.0.1:3030"
  : `${location.protocol === "https:" ? "wss:" : "ws:"}//${location.host}`;

/** When running inside the Tauri shell, ask it to start the embedded
 *  backend (idempotent; the shell also auto-starts it on setup). */
export async function ensureDesktopBackend(): Promise<void> {
  const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI_INTERNALS__?.invoke;
  if (typeof invoke === "function") {
    try { await invoke("start_backend", { workspace: "", port: 3030 }); } catch { /* backend may already run */ }
  }
}

async function req<T>(path: string, init?: RequestInit): Promise<T> {
  const r = await fetch(path.startsWith("/") ? `${API_BASE}${path}` : path, { headers: { "content-type": "application/json" }, ...init });
  if (!r.ok) throw new Error(`${r.status} ${await r.text()}`);
  return r.json() as Promise<T>;
}
export const api = {
  health: () => req<any>("/health"),
  sessions: () => req<{ sessions: SessionSummary[] }>("/api/sessions"),
  createSession: (model?: string, workspace?: string) => req<{ session: Session }>("/api/sessions", { method: "POST", body: JSON.stringify({ model, workspace }) }),
  getSession: (id: string) => req<{ session: Session }>(`/api/sessions/${id}`),
  deleteSession: (id: string) => req<any>(`/api/sessions/${id}`, { method: "DELETE" }),
  renameSession: (id: string, title: string) => req<any>(`/api/sessions/${id}`, { method: "PUT", body: JSON.stringify({ title }) }),
  archiveSession: (id: string, archived: boolean) => req<any>(`/api/sessions/${id}/archive`, { method: "POST", body: JSON.stringify({ archived }) }),
  tools: () => req<{ tools: ToolSpec[] }>("/api/tools"),
  config: () => req<any>("/api/config"),
  settings: () => req<{ settings: Record<string, any> }>("/api/settings"),
  saveSettings: (values: Record<string, any>) => req<any>("/api/settings", { method: "PUT", body: JSON.stringify({ values }) }),
  cancel: (id: string) => req<any>(`/api/sessions/${id}/cancel`, { method: "POST" }),
  execTool: (name: string, arguments_: any) => req<any>("/api/tools/execute", { method: "POST", body: JSON.stringify({ name, arguments: arguments_ }) }),
  pendingApprovals: () => req<any>("/api/approvals/pending"),
  decideApproval: (id: string, decision: string) => req<any>(`/api/approvals/${id}/decide`, { method: "POST", body: JSON.stringify({ decision }) }),
};

/** POST chat and stream SSE `agent` events line-by-line. */
export async function streamChat(sessionId: string, text: string, onEvent: (e: AgentEvent) => void, signal?: AbortSignal, model?: string, planMode?: boolean, images?: string[]): Promise<void> {
  const r = await fetch(`${API_BASE}/api/sessions/${sessionId}/chat`, {
    method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ text, model, plan_mode: planMode ?? false, ...(images?.length ? { images } : {}) }), signal,
  });
  if (!r.ok || !r.body) throw new Error(`chat failed: ${r.status} ${await r.text().catch(() => "")}`);
  const reader = r.body.getReader();
  const decoder = new TextDecoder();
  let buf = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buf += decoder.decode(value, { stream: true });
    let idx: number;
    while ((idx = buf.indexOf("\n\n")) >= 0) {
      const frame = buf.slice(0, idx); buf = buf.slice(idx + 2);
      const dataLines = frame.split("\n").filter((l) => l.startsWith("data:")).map((l) => l.slice(5).trim());
      if (!dataLines.length) continue;
      try { onEvent(JSON.parse(dataLines.join("\n")) as AgentEvent); } catch { /* keepalive / partial */ }
    }
  }
}
