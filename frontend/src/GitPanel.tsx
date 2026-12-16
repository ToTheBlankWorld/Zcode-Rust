import { useEffect, useState } from "react";
import { API_BASE } from "./api";
import { Badge } from "./components/ui/badge";
import { Button } from "./components/ui/button";
import { IconGit, IconRefresh } from "./icons";
import { useConfirmDialog } from "./ConfirmDialog";

async function req(path: string, init?: RequestInit): Promise<any> {
  const r = await fetch(path.startsWith("/") ? `${API_BASE}${path}` : path, { headers: { "content-type": "application/json" }, ...init });
  if (!r.ok) throw new Error(`${r.status} ${await r.text()}`);
  return r.json();
}
function statusTone(s: string): "ok" | "rust" | "danger" | "neutral" {
  if (s.includes("M")) return "rust";
  if (s.includes("A") || s.includes("?")) return "ok";
  if (s.includes("D")) return "danger";
  return "neutral";
}

function renderDiffLines(diff: string) {
  const numbered = (() => { try { return localStorage.getItem("zcode-code-line-numbers") !== "0"; } catch { return true; } })();
  let oldNo = 0;
  let newNo = 0;
  return diff.split("\n").map((line, i) => {
    let cls = "";
    let oldLabel = "";
    let newLabel = "";
    if (line.startsWith("@@")) {
      const m = line.match(/@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
      if (m) { oldNo = Number(m[1]); newNo = Number(m[2]); }
      cls = "diff-hunk";
    } else if (line.startsWith("+") && !line.startsWith("+++")) {
      cls = "diff-add"; newLabel = String(newNo); newNo += 1;
    } else if (line.startsWith("-") && !line.startsWith("---")) {
      cls = "diff-del"; oldLabel = String(oldNo); oldNo += 1;
    } else if (!line.startsWith("index ") && !line.startsWith("diff ") && !line.startsWith("---") && !line.startsWith("+++")) {
      oldLabel = String(oldNo); newLabel = String(newNo); oldNo += 1; newNo += 1;
    }
    return (
      <span key={i} className={cls}>
        {numbered && <><span className="diff-ln">{oldLabel}</span><span className="diff-ln">{newLabel}</span></>}
        {line}{"\n"}
      </span>
    );
  });
}

export default function GitPanel() {
  const [branch, setBranch] = useState("");
  const [files, setFiles] = useState<any[]>([]);
  const [selected, setSelected] = useState("");
  const [diff, setDiff] = useState("");
  const [checked, setChecked] = useState<Set<string>>(new Set());
  const [commitMsg, setCommitMsg] = useState("");
  const [checkpoints, setCheckpoints] = useState<any[]>([]);
  const [msg, setMsg] = useState("");
  const [busy, setBusy] = useState(false);
  const { confirm, dialog: confirmDialog } = useConfirmDialog();

  async function loadStatus() {
    try {
      const st = await req("/api/git/status");
      setBranch(st.branch ?? "");
      setFiles(st.files ?? []);
      setMsg("");
    } catch (e: any) { setMsg(`Not a git repository (${String(e?.message ?? e).slice(0, 120)})`); setFiles([]); }
  }
  async function loadCheckpoints() {
    try { const r = await req("/api/git/checkpoints"); setCheckpoints(r.checkpoints ?? []); } catch { /* none */ }
  }
  async function loadAll() { await loadStatus(); await loadCheckpoints(); }
  useEffect(() => { void loadAll(); }, []);

  async function openFile(path: string) {
    setSelected(path);
    try {
      const r = await req(`/api/git/diff?file=${encodeURIComponent(path)}`);
      setDiff(r.diff ?? "");
    } catch (e: any) { setDiff(`error: ${e?.message ?? e}`); }
  }
  function toggle(path: string) {
    setChecked((prev) => { const n = new Set(prev); if (n.has(path)) n.delete(path); else n.add(path); return n; });
  }
  async function stage() {
    setBusy(true);
    try { await req("/api/git/stage", { method: "POST", body: JSON.stringify({ files: [...checked] }) }); setMsg(`Staged ${checked.size} file(s)`); setChecked(new Set()); await loadStatus(); }
    catch (e: any) { setMsg(String(e?.message ?? e)); }
    setBusy(false);
  }
  async function unstage() {
    setBusy(true);
    try { await req("/api/git/unstage", { method: "POST", body: JSON.stringify({ files: [...checked] }) }); setMsg(`Unstaged ${checked.size} file(s)`); setChecked(new Set()); await loadStatus(); }
    catch (e: any) { setMsg(String(e?.message ?? e)); }
    setBusy(false);
  }
  async function commit() {
    if (!commitMsg.trim()) { setMsg("Enter a commit message first."); return; }
    setBusy(true);
    try {
      const r = await req("/api/git/commit", { method: "POST", body: JSON.stringify({ message: commitMsg }) });
      setMsg(r.ok ? `Committed: ${commitMsg}` : `Commit failed: ${r.stderr || r.stdout || ""}`);
      if (r.ok) setCommitMsg("");
      await loadStatus();
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
    setBusy(false);
  }
  async function checkpoint() {
    setBusy(true);
    try {
      const r = await req("/api/git/checkpoint", { method: "POST", body: JSON.stringify({}) });
      setMsg(r.ok ? `Checkpoint created: ${r.checkpoint?.ref ?? ""}` : "Checkpoint failed");
      await loadCheckpoints();
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
    setBusy(false);
  }
  async function restore(ref: string) {
    let description = `Restore checkpoint ${ref}? This overwrites tracked files with that snapshot.`;
    try {
      const preview = await req(`/api/git/restore-preview?ref=${encodeURIComponent(ref)}`);
      const untracked: string[] = Array.isArray(preview.untracked) ? preview.untracked : [];
      const count = Number(preview.untracked_count ?? untracked.length);
      if (count > 0) {
        const shown = untracked.slice(0, 5);
        description += ` ${count} untracked file${count === 1 ? "" : "s"} will remain untouched${shown.length ? `: ${shown.join(", ")}` : ""}${count > shown.length ? "…" : ""}.`;
      } else {
        description += " No untracked files will be left behind.";
      }
    } catch {
      description += " Files created after the checkpoint are not deleted.";
    }
    if (!(await confirm({ title: "Restore checkpoint?", description, confirmLabel: "Restore checkpoint", destructive: true }))) return;
    setBusy(true);
    try {
      const r = await req("/api/git/restore", { method: "POST", body: JSON.stringify({ ref_: ref }) });
      setMsg(r.ok ? `Restored ${ref}` : "Restore failed");
      await loadStatus();
      if (selected) await openFile(selected);
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
    setBusy(false);
  }

  return (
    <section>
      <div className="flex items-center gap-2">
        <IconGit />
        <h3 className="flex-1">Git changes{branch ? ` · ${branch}` : ""}</h3>
        <Button variant="ghost" size="iconXs" onClick={() => void loadAll()} aria-label="Refresh git status"><IconRefresh /></Button>
      </div>
      {msg && <p className="muted" role="status">{msg}</p>}
      {files.length === 0 && !msg && <p className="muted">Working tree clean.</p>}
      <div className="git-files">
        {files.map((f) => (
          <div key={f.path} className={`git-row ${selected === f.path ? "active" : ""}`}>
            <input type="checkbox" checked={checked.has(f.path)} onChange={() => toggle(f.path)} aria-label={`Select ${f.path}`} />
            <button className="git-path" onClick={() => void openFile(f.path)}>{f.path}</button>
            <Badge tone={statusTone(f.status)}>{f.status}</Badge>
          </div>
        ))}
      </div>
      {files.length > 0 && (
        <div className="flex gap-2 py-2">
          <Button size="sm" disabled={busy || checked.size === 0} onClick={() => void stage()}>Stage selected</Button>
          <Button size="sm" variant="outline" disabled={busy || checked.size === 0} onClick={() => void unstage()}>Unstage</Button>
        </div>
      )}
      {selected && (
        <div className="git-diff" aria-label={`Diff for ${selected}`}>
          <div className="git-diff-head"><span>{selected}</span></div>
          <pre>{diff ? renderDiffLines(diff) : <span className="muted">No diff (binary, or staged-clean).</span>}</pre>
        </div>
      )}
      <div className="git-commit">
        <input value={commitMsg} onChange={(e) => setCommitMsg(e.target.value)} placeholder="Commit message (staged files)" aria-label="Commit message" />
        <Button size="sm" variant="primary" disabled={busy} onClick={() => void commit()}>Commit</Button>
      </div>
      <div className="git-checkpoints">
        <div className="flex items-center gap-2">
          <h4 className="flex-1">Checkpoints</h4>
          <Button size="sm" disabled={busy} onClick={() => void checkpoint()}>Create checkpoint</Button>
        </div>
        {checkpoints.length === 0 && <p className="muted">No checkpoints yet.</p>}
        {checkpoints.map((c) => (
          <div key={c.ref} className="tool-row">
            <span title={c.ref}>{c.commit} · {c.date}</span>
            <button onClick={() => void restore(c.ref)}>restore</button>
          </div>
        ))}
      </div>
      {confirmDialog}
    </section>
  );
}
