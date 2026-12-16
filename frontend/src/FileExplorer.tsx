import { useEffect, useRef, useState } from "react";
import { api, API_BASE, WS_BASE } from "./api";
import { IconFolder } from "./icons";
import { codeLineNumbersEnabled, renderCodeLines } from "./codeHighlight";

function langFor(path: string): string {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  const map: Record<string, string> = { rs: "rust", ts: "typescript", tsx: "typescript", js: "javascript", jsx: "javascript", py: "python", json: "json", md: "markdown", sh: "bash", bash: "bash", toml: "toml", yml: "yaml", yaml: "yaml", css: "css", html: "html", c: "c", cpp: "cpp", go: "go", java: "java" };
  return map[ext] ?? "";
}

/** Workspace file browser backed by the real list_dir/read_file tools. */
export default function FileExplorer() {
  const [dir, setDir] = useState("");
  const [entries, setEntries] = useState<string[]>([]);
  const [preview, setPreview] = useState<{ path: string; text: string; image?: boolean; html?: boolean } | null>(null);
  const [err, setErr] = useState("");

  async function load(path: string) {
    setErr("");
    try {
      const r = await api.execTool("list_dir", path ? { path } : {});
      setEntries((r.result?.entries ?? []) as string[]);
      setDir(path);
    } catch (e: any) { setErr(String(e?.message ?? e)); }
  }
  useEffect(() => { void load(""); }, []);

  // Live-refresh on external workspace changes (server file watcher /ws/files):
  // reload the current directory and re-read an open preview when its file changes.
  const dirRef = useRef("");
  const previewRef = useRef<typeof preview>(null);
  useEffect(() => { dirRef.current = dir; }, [dir]);
  useEffect(() => { previewRef.current = preview; }, [preview]);
  useEffect(() => {
    let ws: WebSocket | null = null;
    let timer: number | undefined;
    let closed = false;
    const connect = () => {
      try { ws = new WebSocket(`${WS_BASE}/ws/files`); } catch { return; }
      ws.onmessage = () => {
        window.clearTimeout(timer);
        timer = window.setTimeout(() => {
          void load(dirRef.current);
          const pv = previewRef.current;
          if (pv && !pv.image) {
            void api.execTool("read_file", { path: pv.path })
              .then((r) => setPreview({ path: pv.path, text: String(r.result?.content ?? ""), html: pv.html }))
              .catch(() => { /* file may have been deleted; keep last preview */ });
          }
        }, 250);
      };
      ws.onclose = () => {
        if (!closed) window.setTimeout(connect, 3000);
      };
    };
    connect();
    return () => { closed = true; window.clearTimeout(timer); ws?.close(); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function open(entry: string) {
    const rel = dir ? `${dir}/${entry.replace(/\/$/, "")}` : entry.replace(/\/$/, "");
    if (entry.endsWith("/")) { await load(rel); return; }
    if (/\.(png|jpe?g|gif|webp|svg)$/i.test(rel)) { setPreview({ path: rel, text: "", image: true }); return; }
    if (/\.(exe|dll|zip|tar|gz|7z|pdf|class|jar|ico|woff2?|ttf|otf|mp3|mp4|mov|bin|dat)$/i.test(rel)) { setPreview({ path: rel, text: "Binary file — preview unavailable. Open it from your file manager, or reference it with @ in chat." }); return; }
    if (/\.html?$/i.test(rel) && localStorage.getItem("zcode-browser-open-html") === "1") {
      try {
        const r = await api.execTool("read_file", { path: rel });
        setPreview({ path: rel, text: String(r.result?.content ?? ""), html: true });
        return;
      } catch { /* fall through to source preview */ }
    }
    try {
      const r = await api.execTool("read_file", { path: rel });
      setPreview({ path: rel, text: String(r.result?.content ?? "") });
    } catch (e: any) { setErr(String(e?.message ?? e)); }
  }

  const [newName, setNewName] = useState<string | null>(null);
  const [newDirName, setNewDirName] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);
  useEffect(() => { setConfirmDelete(false); }, [preview?.path]);
  const [renameVal, setRenameVal] = useState<string | null>(null);
  useEffect(() => { setRenameVal(null); }, [preview?.path]);
  async function submitRename() {
    if (!preview || renameVal === null || !renameVal.trim()) return;
    const base = renameVal.trim();
    if (base.includes("/") || base.includes("\\")) { setErr("Use a plain file name (no path separators)."); return; }
    const parent = preview.path.includes("/") ? preview.path.slice(0, preview.path.lastIndexOf("/") + 1) : "";
    const to = parent + base;
    if (to === preview.path) { setRenameVal(null); return; }
    try {
      const r = await fetch(`${API_BASE}/api/files/rename`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ from: preview.path, to }) });
      if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error ?? `${r.status}`);
      setPreview({ ...preview, path: to });
      setRenameVal(null);
      await load(dir);
    } catch (e: any) { setErr(String(e?.message ?? e)); }
  }
  async function deletePreviewFile() {
    if (!preview) return;
    if (!confirmDelete) { setConfirmDelete(true); return; }
    try {
      const r = await fetch(`${API_BASE}/api/files/delete`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ path: preview.path }) });
      if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error ?? `${r.status}`);
      setPreview(null);
      setConfirmDelete(false);
      await load(dir);
    } catch (e: any) { setErr(String(e?.message ?? e)); }
  }
  async function createFile() {
    if (newName === null || !newName.trim()) { setNewName(null); return; }
    const fname = newName.trim();
    if (fname.includes("/") || fname.includes("\\")) { setErr("Use a plain file name (no path separators)."); return; }
    if (entries.includes(fname)) { setErr(`"${fname}" already exists.`); return; }
    const rel = dir ? `${dir}/${fname}` : fname;
    try {
      const r = await fetch(`${API_BASE}/api/files/create`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ path: rel }) });
      if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error ?? `${r.status}`);
      setNewName(null);
      await load(dir);
    } catch (e: any) { setErr(String(e?.message ?? e)); }
  }
  async function createDirectory() {
    if (newDirName === null || !newDirName.trim()) { setNewDirName(null); return; }
    const fname = newDirName.trim();
    if (fname.includes("/") || fname.includes("\\")) { setErr("Use a plain folder name (no path separators)."); return; }
    if (entries.includes(fname) || entries.includes(`${fname}/`)) { setErr(`"${fname}" already exists.`); return; }
    const rel = dir ? `${dir}/${fname}` : fname;
    try {
      const r = await fetch(`${API_BASE}/api/files/mkdir`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ path: rel }) });
      if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error ?? `${r.status}`);
      setNewDirName(null);
      await load(dir);
    } catch (e: any) { setErr(String(e?.message ?? e)); }
  }

  return (
    <div>
      <div className="file-crumbs">
        <button onClick={() => void load("")}>⌂ root</button>
        {dir && <button onClick={() => void load(dir.split("/").slice(0, -1).join("/"))}>↑ up</button>}
        <span className="muted">{dir || "workspace"}</span>
        <input className="file-filter" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filter…" aria-label="Filter files" />
        <span className="spacer" />
        <button onClick={() => { setNewDirName(null); setNewName(""); }}>+ New file</button>
        <button onClick={() => { setNewName(null); setNewDirName(""); }}>+ New folder</button>
      </div>
      {newName !== null && (
        <form className="file-new-form" onSubmit={(e) => { e.preventDefault(); void createFile(); }}>
          <input autoFocus value={newName} onChange={(e) => setNewName(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") setNewName(null); }} placeholder="file name (current folder)" aria-label="New file name" />
          <button type="submit">Create</button>
          <button type="button" onClick={() => setNewName(null)}>Cancel</button>
        </form>
      )}
      {newDirName !== null && (
        <form className="file-new-form" onSubmit={(e) => { e.preventDefault(); void createDirectory(); }}>
          <input autoFocus value={newDirName} onChange={(e) => setNewDirName(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") setNewDirName(null); }} placeholder="folder name (current folder)" aria-label="New folder name" />
          <button type="submit">Create folder</button>
          <button type="button" onClick={() => setNewDirName(null)}>Cancel</button>
        </form>
      )}
      {err && <p className="muted error-text">{err}</p>}
      <div className="file-list">
        {entries.filter((e) => !filter.trim() || e.toLowerCase().includes(filter.trim().toLowerCase())).map((e) => (
          <button key={e} className="file-row" onClick={() => void open(e)}>
            {e.endsWith("/") ? <IconFolder /> : <span className="file-dot" />}
            <span>{e}</span>
          </button>
        ))}
        {entries.length === 0 && !err && <p className="muted">Empty directory.</p>}
        {entries.length > 0 && filter.trim() && !entries.some((e) => e.toLowerCase().includes(filter.trim().toLowerCase())) && <p className="muted">No files match “{filter.trim()}”.</p>}
      </div>
      {preview && (
        <div className="file-preview">
          <div className="file-preview-head">
            <span>{preview.path}</span>
            <button onClick={() => { window.dispatchEvent(new CustomEvent("zcode-attach-path", { detail: { path: preview.path } })); }}>Attach to composer</button>
            <button className={confirmDelete ? "danger-once" : ""} onClick={() => void deletePreviewFile()}>{confirmDelete ? "Confirm delete" : "Delete"}</button>
            <button onClick={() => setRenameVal(preview.path.split("/").pop() ?? preview.path)}>Rename</button>
            <button onClick={() => setPreview(null)}>close</button>
          </div>
          {renameVal !== null && (
            <form className="file-new-form" onSubmit={(e) => { e.preventDefault(); void submitRename(); }}>
              <input autoFocus value={renameVal} onChange={(e) => setRenameVal(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") setRenameVal(null); }} aria-label="Rename file to" />
              <button type="submit">Save rename</button>
              <button type="button" onClick={() => setRenameVal(null)}>Cancel</button>
            </form>
          )}
          {preview.html ? (
            <iframe className="file-preview-html" sandbox="" srcDoc={preview.text} title={preview.path} />
          ) : preview.image ? (
            <img className="file-preview-img" src={`${API_BASE}/api/files/raw?path=${encodeURIComponent(preview.path)}`} alt={preview.path} />
          ) : (
            <pre>{renderCodeLines(preview.text, langFor(preview.path), codeLineNumbersEnabled(), "file")}</pre>
          )}
        </div>
      )}
    </div>
  );
}
