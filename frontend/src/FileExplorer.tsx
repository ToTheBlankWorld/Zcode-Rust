import { useEffect, useState } from "react";
import { api, API_BASE } from "./api";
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

  return (
    <div>
      <div className="file-crumbs">
        <button onClick={() => void load("")}>⌂ root</button>
        {dir && <button onClick={() => void load(dir.split("/").slice(0, -1).join("/"))}>↑ up</button>}
        <span className="muted">{dir || "workspace"}</span>
      </div>
      {err && <p className="muted error-text">{err}</p>}
      <div className="file-list">
        {entries.map((e) => (
          <button key={e} className="file-row" onClick={() => void open(e)}>
            {e.endsWith("/") ? <IconFolder /> : <span className="file-dot" />}
            <span>{e}</span>
          </button>
        ))}
        {entries.length === 0 && !err && <p className="muted">Empty directory.</p>}
      </div>
      {preview && (
        <div className="file-preview">
          <div className="file-preview-head">
            <span>{preview.path}</span>
            <button onClick={() => { window.dispatchEvent(new CustomEvent("zcode-attach-path", { detail: { path: preview.path } })); }}>Attach to composer</button>
            <button onClick={() => setPreview(null)}>close</button>
          </div>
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
