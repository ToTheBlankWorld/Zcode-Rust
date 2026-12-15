import { useCallback, useEffect, useMemo, useState } from "react";
import { api, API_BASE, type SessionSummary } from "./api";
import McpPanel from "./McpPanel";
import ExtensionsPanel from "./ExtensionsPanel";
import WindowControls, { headerDragStart, headerDragDoubleClick } from "./WindowControls";
import {
  IconArchive, IconBack, IconBot, IconBrain, IconChart, IconCursor, IconDatabase,
  IconDevice, IconFolder, IconFolderOpen, IconGit, IconGlobe, IconKeyboard, IconListChecks,
  IconMonitor, IconMoon, IconPlus, IconRefresh, IconSearch, IconSliders, IconSparkle,
  IconSun, IconTerminal, IconTrash, IconUser, IconWrench, IconAnchor, IconBox, IconBlocks,
} from "./icons";
import { Button } from "./components/ui/button";
import { Badge } from "./components/ui/badge";

export type SettingsPage =
  | "general" | "appearance" | "models" | "browser" | "computer" | "remote" | "shortcuts"
  | "personalization" | "behavior" | "memory" | "subagents" | "plugins" | "mcp" | "skills"
  | "commands" | "hooks" | "sync" | "usage" | "projects" | "worktrees" | "archive";

const NAV: { section: string; items: { id: SettingsPage; label: string; icon: React.ReactNode; blurb: string }[] }[] = [
  {
    section: "Basics",
    items: [
      { id: "general", label: "General", icon: <IconSliders />, blurb: "Workspace, permissions, and defaults" },
      { id: "appearance", label: "Appearance", icon: <IconSun />, blurb: "Theme and interface font size" },
      { id: "models", label: "Model settings", icon: <IconBox />, blurb: "Manage custom model providers. Once configured, they can be selected during chat." },
      { id: "browser", label: "Browser Use", icon: <IconGlobe />, blurb: "Fetch web pages with the SSRF-guarded browser_fetch tool" },
      { id: "computer", label: "Computer Use", icon: <IconMonitor />, blurb: "Desktop control (CUA) availability in this build" },
      { id: "remote", label: "Remote devices", icon: <IconDevice />, blurb: "Paired hosts for cross-host execution" },
      { id: "shortcuts", label: "Keyboard Shortcuts", icon: <IconKeyboard />, blurb: "Shortcuts implemented in this build" },
    ],
  },
  {
    section: "Agent capabilities",
    items: [
      { id: "personalization", label: "Personalization", icon: <IconUser />, blurb: "Instructions appended to every agent prompt" },
      { id: "behavior", label: "Behavior and tools", icon: <IconListChecks />, blurb: "Permission mode and per-tool enablement" },
      { id: "memory", label: "Memory", icon: <IconBrain />, blurb: "Workspace instruction files loaded into context" },
      { id: "subagents", label: "Subagents", icon: <IconBot />, blurb: "Run isolated subagent tasks" },
      { id: "plugins", label: "Plugins", icon: <IconBlocks />, blurb: "Workspace plugins (.zcode/plugins)" },
      { id: "mcp", label: "MCP Servers", icon: <IconWrench />, blurb: "Model Context Protocol servers (stdio and HTTP)" },
      { id: "skills", label: "Skills", icon: <IconSparkle />, blurb: "Workspace skills (.zcode/skills)" },
      { id: "commands", label: "Commands", icon: <IconTerminal />, blurb: "Slash commands available in the composer" },
      { id: "hooks", label: "Hooks", icon: <IconAnchor />, blurb: "Lifecycle hooks registered by plugins" },
    ],
  },
  {
    section: "Data and statistics",
    items: [
      { id: "sync", label: "Data sync", icon: <IconRefresh />, blurb: "Local storage and conversation export" },
      { id: "usage", label: "Usage stats", icon: <IconChart />, blurb: "Token usage across local conversations" },
      { id: "projects", label: "Project Management", icon: <IconFolderOpen />, blurb: "Workspaces referenced by local tasks" },
      { id: "worktrees", label: "Worktrees", icon: <IconGit />, blurb: "Git worktrees for this workspace" },
      { id: "archive", label: "Archive management", icon: <IconArchive />, blurb: "Archived tasks, restorable at any time" },
    ],
  },
];
const ALL_ITEMS = NAV.flatMap((s) => s.items);
const pageMeta = (id: SettingsPage) => ALL_ITEMS.find((i) => i.id === id) ?? ALL_ITEMS[0];

async function req(path: string, init?: RequestInit): Promise<any> {
  const r = await fetch(path.startsWith("/") ? `${API_BASE}${path}` : path, { headers: { "content-type": "application/json" }, ...init });
  if (!r.ok) throw new Error(`${r.status} ${await r.text()}`);
  return r.json();
}
function cleanPath(p: string): string {
  return typeof p === "string" ? p.split("\\\\?\\").join("") : p;
}
function baseName(p: string): string {
  const parts = cleanPath(p).split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? p;
}
function relTime(ts: number): string {
  const d = Date.now() - ts;
  if (d < 60_000) return "now";
  if (d < 3_600_000) return `${Math.floor(d / 60_000)}m ago`;
  if (d < 86_400_000) return `${Math.floor(d / 3_600_000)}h ago`;
  return `${Math.floor(d / 86_400_000)}d ago`;
}

interface Props {
  initialPage?: SettingsPage;
  onBack: () => void;
  theme: string;
  onThemeChange: (t: string) => void;
  workspacePath: string;
  onWorkspaceChange: (p: string) => void;
  model: string;
  onModelChange: (m: string) => void;
  pushToast: (msg: string, kind?: "ok" | "err" | "info") => void;
}

export default function SettingsView(props: Props) {
  const [page, setPage] = useState<SettingsPage>(props.initialPage ?? "models");
  const [navQuery, setNavQuery] = useState("");
  const meta = pageMeta(page);
  const filteredNav = useMemo(() => {
    const q = navQuery.trim().toLowerCase();
    if (!q) return NAV;
    return NAV.map((s) => ({ ...s, items: s.items.filter((i) => i.label.toLowerCase().includes(q)) })).filter((s) => s.items.length > 0);
  }, [navQuery]);

  return (
    <div className="settings-shell">
      <aside className="settings-nav">
        <div className="settings-brand" onMouseDown={headerDragStart} onDoubleClick={headerDragDoubleClick}>
          <img className="logo-img" src="icon.png" alt="Zcode-Rust" />
        </div>
        <button className="settings-back" onClick={props.onBack}><IconBack /> Back to workspace</button>
        <label className="settings-search">
          <IconSearch />
          <input
            value={navQuery}
            onChange={(e) => setNavQuery(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter") { const first = filteredNav[0]?.items[0]; if (first) setPage(first.id); } }}
            placeholder="Search settings"
            aria-label="Search settings"
          />
        </label>
        {filteredNav.map((sec) => (
          <div key={sec.section} className="settings-nav-section">
            <div className="settings-nav-title">{sec.section}</div>
            {sec.items.map((it) => (
              <button key={it.id} className={`settings-nav-item ${page === it.id ? "active" : ""}`} onClick={() => setPage(it.id)}>
                <span className="settings-nav-icon">{it.icon}</span> {it.label}
              </button>
            ))}
          </div>
        ))}
        <div className="spacer" />
        <div className="sidebar-foot settings-foot">
          <img className="avatar-img" src="icon.png" alt="" />
          <span className="status-text">Local workspace</span>
        </div>
      </aside>
      <main className="settings-main">
        <header className="settings-topbar" onMouseDown={headerDragStart} onDoubleClick={headerDragDoubleClick}>
          <span className="spacer" />
          <WindowControls />
        </header>
        <div className="settings-content" key={page}>
          <h1 className="settings-title">{meta.label}</h1>
          <p className="settings-blurb">{meta.blurb}</p>
          {page === "general" && <GeneralPage {...props} />}
          {page === "appearance" && <AppearancePage {...props} />}
          {page === "models" && <ModelsPage {...props} />}
          {page === "browser" && <BrowserPage {...props} />}
          {page === "computer" && <ComputerPage />}
          {page === "remote" && <RemotePage {...props} />}
          {page === "shortcuts" && <ShortcutsPage />}
          {page === "personalization" && <PersonalizationPage {...props} />}
          {page === "behavior" && <BehaviorPage {...props} />}
          {page === "memory" && <MemoryPage {...props} />}
          {page === "subagents" && <SubagentsPage {...props} />}
          {page === "plugins" && <div className="settings-card"><ExtensionsPanel section="plugins" /></div>}
          {page === "mcp" && <div className="settings-card"><McpPanel /></div>}
          {page === "skills" && <div className="settings-card"><ExtensionsPanel section="skills" /></div>}
          {page === "commands" && <CommandsPage />}
          {page === "hooks" && <HooksPage />}
          {page === "sync" && <SyncPage {...props} />}
          {page === "usage" && <UsagePage />}
          {page === "projects" && <ProjectsPage {...props} />}
          {page === "worktrees" && <WorktreesPage {...props} />}
          {page === "archive" && <ArchivePage {...props} />}
        </div>
      </main>
    </div>
  );
}

function useSettings(): [Record<string, any>, (values: Record<string, any>) => Promise<void>, () => Promise<void>] {
  const [settings, setSettings] = useState<Record<string, any>>({});
  const load = useCallback(async () => {
    try { setSettings((await api.settings()).settings ?? {}); } catch { /* offline */ }
  }, []);
  useEffect(() => { void load(); }, [load]);
  const save = useCallback(async (values: Record<string, any>) => {
    await api.saveSettings(values);
    await load();
  }, [load]);
  return [settings, save, load];
}

function PageCard({ children }: { children: React.ReactNode }) {
  return <div className="settings-card">{children}</div>;
}
function Row({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div className="settings-row">
      <div className="settings-row-text"><strong>{label}</strong>{hint && <small>{hint}</small>}</div>
      <div className="settings-row-control">{children}</div>
    </div>
  );
}

function GeneralPage(props: Props) {
  const [, save] = useSettings();
  const [perm, setPerm] = useState("ask");
  const [planDefault, setPlanDefault] = useState(false);
  const [value, setValue] = useState(() => cleanPath(props.workspacePath));
  useEffect(() => { setValue(cleanPath(props.workspacePath)); }, [props.workspacePath]);
  useEffect(() => {
    void (async () => {
      try {
        const s = (await api.settings()).settings ?? {};
        setPerm(String(s.permission_mode ?? "ask"));
        setPlanDefault(s.default_plan_mode === true);
      } catch { /* ignore */ }
    })();
  }, []);
  return (
    <PageCard>
      <Row label="Workspace" hint="New tasks open in this folder">
        <input className="settings-input settings-input-wide" value={value} onChange={(e) => setValue(e.target.value)} aria-label="Workspace path" />
        <Button className="ml-2" onClick={() => { props.onWorkspaceChange(value); props.pushToast("Workspace updated"); }}>Save</Button>
      </Row>
      <Row label="Permission mode" hint="Applies to new agent turns">
        <select className="settings-input" value={perm} onChange={(e) => { setPerm(e.target.value); void save({ permission_mode: e.target.value }); props.pushToast(`Permission mode: ${e.target.value}`); }} aria-label="Permission mode">
          <option value="ask">Ask before changes</option>
          <option value="read_only">Read-only</option>
          <option value="workspace_write">Auto-approve edits</option>
          <option value="full">Full access</option>
        </select>
      </Row>
      <Row label="Plan mode by default" hint="New turns start in read-only planning mode">
        <input type="checkbox" className="settings-check" checked={planDefault} onChange={(e) => { setPlanDefault(e.target.checked); void save({ default_plan_mode: e.target.checked }); }} aria-label="Plan mode by default" />
      </Row>
      <Row label="Current model" hint="Selectable per task in the composer">
        <span className="muted">{props.model}</span>
      </Row>
    </PageCard>
  );
}

function AppearancePage(props: Props) {
  const [fontSize, setFontSize] = useState(() => Number(localStorage.getItem("zcode-ui-font-size") ?? 14));
  const applyFont = (v: number) => {
    setFontSize(v);
    document.documentElement.style.setProperty("--ui-font-size", `${v}px`);
    localStorage.setItem("zcode-ui-font-size", String(v));
  };
  const themes = [
    { id: "system", label: "System", icon: <IconMonitor /> },
    { id: "light", label: "Light", icon: <IconSun /> },
    { id: "dark", label: "Dark", icon: <IconMoon /> },
  ];
  return (
    <>
      <div className="theme-cards">
        {themes.map((t) => (
          <button key={t.id} className={`theme-card ${props.theme === t.id ? "active" : ""}`} onClick={() => props.onThemeChange(t.id)} aria-pressed={props.theme === t.id}>
            <span className={`theme-card-preview theme-preview-${t.id}`}>{t.icon}</span>
            <span>{t.label}</span>
          </button>
        ))}
      </div>
      <PageCard>
        <Row label="Interface font size" hint={`${fontSize}px — scales UI text like the original (--ui-font-size)`}>
          <input type="range" min={12} max={18} step={1} value={fontSize} onChange={(e) => applyFont(Number(e.target.value))} aria-label="Interface font size" />
        </Row>
        <p className="settings-preview" style={{ fontSize: `${fontSize}px` }}>The quick brown fox — preview at {fontSize}px</p>
      </PageCard>
    </>
  );
}

interface OfficialProvider { id: string; name: string; baseUrl: string; kind: string; models: string[]; note: string }
const OFFICIAL: OfficialProvider[] = [
  {
    id: "zai", name: "Z.ai", baseUrl: "https://api.z.ai/api/anthropic", kind: "anthropic",
    models: ["glm-5.4", "glm-5.3", "glm-5.3-flash", "glm-5.2", "glm-5.1"],
    note: "Official ZCode provider. The Rust build uses the same Anthropic-compatible endpoint with your own Z.ai API key (Coding Plan keys work the same way).",
  },
  {
    id: "start-plan", name: "Start Plan", baseUrl: "https://api.z.ai/api/anthropic", kind: "anthropic",
    models: ["glm-5.3-flash"],
    note: "Start Plan is a Z.ai subscription product; it is not sold or provisioned inside this Rust build. Configure a Z.ai API key under Z.ai instead.",
  },
];

function ModelsPage(props: Props) {
  const [profiles, setProfiles] = useState<any[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [selected, setSelected] = useState<string>("official:zai");
  const [liveModels, setLiveModels] = useState<string[]>([]);
  const [modelCount, setModelCount] = useState<number | null>(null);
  const [showAdd, setShowAdd] = useState(false);
  const [refreshing, setRefreshing] = useState(false);

  const load = useCallback(async () => {
    try {
      const r = await req("/api/profiles");
      setProfiles(Array.isArray(r.profiles) ? r.profiles : []);
      setActiveId(r.active_profile ?? null);
    } catch { /* offline */ }
  }, []);
  useEffect(() => { void load(); }, [load]);

  const official = OFFICIAL.find((o) => selected === `official:${o.id}`);
  const profile = profiles.find((p) => selected === `profile:${p.id}`);

  useEffect(() => {
    setLiveModels([]); setModelCount(null);
    const target = official ?? profile;
    if (!target) return;
    const kind = String(target.kind ?? "openai");
    const base = String(target.base_url ?? official?.baseUrl ?? "");
    let alive = true;
    void (async () => {
      try {
        const qs = new URLSearchParams({ kind, base_url: base });
        const r = await req(`/api/models?${qs.toString()}`);
        if (alive && Array.isArray(r.models) && r.models.length > 0) { setLiveModels(r.models); setModelCount(r.models.length); }
      } catch { /* keep offline/empty state */ }
    })();
    return () => { alive = false; };
  }, [selected]); // eslint-disable-line react-hooks/exhaustive-deps

  async function activate(id: string) {
    try {
      await req(`/api/profiles/${id}/activate`, { method: "POST" });
      await load();
      props.pushToast("Provider activated");
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "err"); }
  }
  async function removeProfile(id: string) {
    if (!window.confirm("Delete this provider profile?")) return;
    await req(`/api/profiles/${id}`, { method: "DELETE" }).catch(() => {});
    setSelected("official:zai");
    await load();
    props.pushToast("Provider removed");
  }
  async function refresh() {
    setRefreshing(true);
    await load();
    setRefreshing(false);
    props.pushToast("Providers refreshed");
  }

  return (
    <>
      <div className="settings-toolbar">
        <span className="spacer" />
        <Button variant="ghost" size="icon" title="Refresh providers" aria-label="Refresh providers" onClick={() => void refresh()}><span className={refreshing ? "spin" : ""}><IconRefresh /></span></Button>
        <Button variant="primary" className="provider-add-btn" onClick={() => setShowAdd((v) => !v)}><IconPlus /> Add provider</Button>
      </div>
      {showAdd && <AddProviderForm onDone={async (id) => { setShowAdd(false); await load(); setSelected(`profile:${id}`); }} pushToast={props.pushToast} />}
      <div className="models-layout">
        <div className="models-list">
          <div className="settings-nav-title">Providers</div>
          {OFFICIAL.map((o) => (
            <button key={o.id} className={`provider-row ${selected === `official:${o.id}` ? "active" : ""}`} onClick={() => setSelected(`official:${o.id}`)}>
              <span className="provider-icon">{o.id === "zai" ? <img src="icon.png" alt="" /> : <IconSparkle />}</span>
              <span className="provider-name">{o.name}</span>
              <span className="provider-dot orange" title="API key required" />
            </button>
          ))}
          <div className="settings-nav-title models-group">Custom providers</div>
          {profiles.map((p) => (
            <button key={p.id} className={`provider-row ${selected === `profile:${p.id}` ? "active" : ""}`} onClick={() => setSelected(`profile:${p.id}`)}>
              <span className="provider-icon"><IconBox /></span>
              <span className="provider-name">{p.name}</span>
              <span className="provider-dot green" title={p.id === activeId ? "Active provider" : "Configured"} />
            </button>
          ))}
          {profiles.length === 0 && <p className="muted models-empty">No custom providers yet.</p>}
        </div>
        <div className="models-detail">
          {official && (
            <>
              <div className="models-detail-head"><span className="provider-icon lg">{official.id === "zai" ? <img src="icon.png" alt="" /> : <IconSparkle />}</span><strong>{official.name}</strong></div>
              <div className="plan-card">
                <div className="plan-card-text">
                  <strong>{official.id === "zai" ? "Coding Plan" : "Subscription"}</strong>
                  <small>{official.note}</small>
                  <small className="mono">{official.baseUrl}</small>
                </div>
                <OfficialKeyForm official={official} onDone={async (id) => { await load(); setSelected(`profile:${id}`); }} pushToast={props.pushToast} />
              </div>
              <ModelList models={liveModels.length ? liveModels : official.models} count={modelCount} onSelect={(m) => { props.onModelChange(m); props.pushToast(`Model set: ${m}`); }} />
            </>
          )}
          {profile && (
            <>
              <div className="models-detail-head"><span className="provider-icon lg"><IconBox /></span><strong>{profile.name}</strong>
                {profile.id === activeId ? <Badge tone="ok">Active</Badge> : <Button size="sm" onClick={() => void activate(profile.id)}>Activate</Button>}
              </div>
              <PageCard>
                <Row label="Kind" hint={profile.kind ?? "—"}><span className="muted mono">{profile.kind}</span></Row>
                <Row label="Base URL" hint="API endpoint"><span className="muted mono wrap-any">{cleanPath(profile.base_url || "—")}</span></Row>
                <Row label="Model" hint="Default chat model for this provider"><span className="muted mono">{profile.model || "—"}</span></Row>
                <Row label="Auth" hint="Stored in the OS credential store, never in SQLite">
                  <span><Badge tone="ok">api_key</Badge>{" "}<Button size="sm" variant="outline" onClick={() => void removeProfile(profile.id)}>Delete provider</Button></span>
                </Row>
              </PageCard>
              <ModelList models={liveModels} count={modelCount} emptyHint="Live model discovery returned none (offline, or the provider needs a valid API key in Credential settings)." onSelect={(m) => { props.onModelChange(m); props.pushToast(`Model set: ${m}`); }} />
            </>
          )}
          {!official && !profile && <p className="muted">Select a provider.</p>}
        </div>
      </div>
    </>
  );
}

function ModelList({ models, count, onSelect, emptyHint }: { models: string[]; count: number | null; onSelect: (m: string) => void; emptyHint?: string }) {
  const [q, setQ] = useState("");
  const shown = models.filter((m) => !q || m.toLowerCase().includes(q.toLowerCase())).slice(0, 80);
  return (
    <div className="model-list-card">
      <div className="model-list-head">
        <strong>Models</strong>
        <span className="muted">{count !== null ? `${count} available` : models.length ? `${models.length} known` : ""}</span>
        <input className="settings-input model-list-filter" value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter models…" aria-label="Filter models" />
      </div>
      {shown.length === 0 && <p className="muted">{emptyHint ?? "No models returned."}</p>}
      {shown.map((m) => (
        <button key={m} className="model-row mono" onClick={() => onSelect(m)} title="Use as chat model">{m}</button>
      ))}
    </div>
  );
}

function OfficialKeyForm({ official, onDone, pushToast }: { official: OfficialProvider; onDone: (id: string) => void; pushToast: Props["pushToast"] }) {
  const [key, setKey] = useState("");
  const [model, setModel] = useState(official.models[0] ?? "");
  const [busy, setBusy] = useState(false);
  async function save() {
    if (!key.trim()) { pushToast("Paste your Z.ai API key first", "err"); return; }
    setBusy(true);
    try {
      await req("/api/credentials", { method: "POST", body: JSON.stringify({ provider: official.kind, api_key: key.trim() }) });
      const r = await req("/api/profiles", { method: "POST", body: JSON.stringify({ name: official.name, kind: official.kind, model, base_url: official.baseUrl }) });
      const id = r.profile?.id;
      if (id) await req(`/api/profiles/${id}/activate`, { method: "POST" });
      setKey("");
      pushToast(`${official.name} configured and activated`);
      if (id) onDone(id);
    } catch (e: any) { pushToast(String(e?.message ?? e), "err"); }
    setBusy(false);
  }
  return (
    <div className="official-key">
      <input type="password" className="settings-input" value={key} onChange={(e) => setKey(e.target.value)} placeholder="Z.ai API key" autoComplete="off" aria-label="Z.ai API key" />
      <input className="settings-input" value={model} onChange={(e) => setModel(e.target.value)} list={`models-${official.id}`} aria-label="Model" />
      <datalist id={`models-${official.id}`}>{official.models.map((m) => <option key={m} value={m} />)}</datalist>
      <Button size="sm" disabled={busy} onClick={() => void save()}>Save &amp; activate</Button>
    </div>
  );
}

function AddProviderForm({ onDone, pushToast }: { onDone: (id: string) => void; pushToast: Props["pushToast"] }) {
  const [name, setName] = useState("");
  const [kind, setKind] = useState("openai");
  const [baseUrl, setBaseUrl] = useState("https://openrouter.ai/api/v1");
  const [model, setModel] = useState("");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const presets: Record<string, string> = {
    openai: "https://openrouter.ai/api/v1",
    anthropic: "https://api.anthropic.com",
    mock: "",
  };
  async function save() {
    setBusy(true);
    try {
      if (key.trim() && kind !== "mock") {
        await req("/api/credentials", { method: "POST", body: JSON.stringify({ provider: kind, api_key: key.trim() }) });
      }
      const r = await req("/api/profiles", { method: "POST", body: JSON.stringify({ name: name.trim() || "New provider", kind, model, base_url: baseUrl }) });
      const id = r.profile?.id;
      if (id) await req(`/api/profiles/${id}/activate`, { method: "POST" });
      pushToast("Provider added and activated");
      if (id) onDone(id);
    } catch (e: any) { pushToast(String(e?.message ?? e), "err"); }
    setBusy(false);
  }
  return (
    <div className="settings-card add-provider">
      <Field label="Name"><input className="settings-input" value={name} onChange={(e) => setName(e.target.value)} placeholder="My provider" /></Field>
      <Field label="Kind">
        <select className="settings-input" value={kind} onChange={(e) => { setKind(e.target.value); setBaseUrl(presets[e.target.value] ?? ""); }}>
          <option value="openai">openai-compatible</option>
          <option value="anthropic">anthropic</option>
          <option value="mock">mock (offline)</option>
        </select>
      </Field>
      <Field label="Base URL"><input className="settings-input" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://openrouter.ai/api/v1" /></Field>
      <Field label="Model"><input className="settings-input" value={model} onChange={(e) => setModel(e.target.value)} placeholder="meta/muse-ember-1.1:free" /></Field>
      <Field label="API key (stored in OS keyring)"><input type="password" className="settings-input" value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" placeholder={kind === "mock" ? "not needed for mock" : "sk-…"} /></Field>
      <div className="settings-actions"><Button disabled={busy} onClick={() => void save()}>Add &amp; activate</Button></div>
    </div>
  );
}
function Field({ label, children }: { label: string; children: React.ReactNode }) {
  return <label className="settings-field"><span>{label}</span>{children}</label>;
}

function BrowserPage(props: Props) {
  const [settings, save] = useSettings();
  const [url, setUrl] = useState("https://example.com");
  const [out, setOut] = useState("");
  const [busy, setBusy] = useState(false);
  const enabled = settings.browser_use_enabled !== false;
  async function fetchUrl() {
    setBusy(true); setOut("");
    try {
      const r = await api.execTool("browser_fetch", { url });
      setOut(JSON.stringify(r.result ?? r, null, 2).slice(0, 6000));
    } catch (e: any) { setOut(String(e?.message ?? e)); }
    setBusy(false);
  }
  return (
    <>
      <PageCard>
        <Row label="Browser Use enabled" hint="When off, the browser_fetch tool is removed from agent turns">
          <input type="checkbox" className="settings-check" checked={enabled} onChange={(e) => { void save({ browser_use_enabled: e.target.checked }); props.pushToast(e.target.checked ? "Browser Use on" : "Browser Use off"); }} aria-label="Browser Use enabled" />
        </Row>
        <p className="muted">The agent fetches pages through the SSRF-guarded `browser_fetch` tool (private/loopback targets and redirect hops are revalidated). There is no embedded browser window or click automation in this build — see Computer Use.</p>
      </PageCard>
      <PageCard>
        <Field label="Test a URL"><input className="settings-input" value={url} onChange={(e) => setUrl(e.target.value)} /></Field>
        <div className="settings-actions"><Button disabled={busy} onClick={() => void fetchUrl()}>Fetch</Button></div>
        {out && <pre className="tool-out settings-out">{out}</pre>}
      </PageCard>
    </>
  );
}

function ComputerPage() {
  return (
    <PageCard>
      <div className="honest-card">
        <IconCursor />
        <div>
          <strong>Computer Use is not available in the Rust build</strong>
          <p className="muted">The original's CUA (mouse/keyboard desktop control) is not implemented here, and this page won't pretend otherwise. The agent works through workspace files, the terminal, Git, MCP servers, and plugin tools — all permission-gated and audited.</p>
        </div>
        <Badge tone="rust">Not implemented</Badge>
      </div>
    </PageCard>
  );
}

function RemotePage(props: Props) {
  const [hosts, setHosts] = useState<any[]>([]);
  const load = useCallback(async () => {
    try { setHosts((await req("/api/remote/hosts")).hosts ?? []); } catch { /* offline */ }
  }, []);
  useEffect(() => { void load(); }, [load]);
  async function remove(id: string) {
    await req(`/api/remote/hosts/${id}`, { method: "DELETE" }).catch(() => {});
    props.pushToast("Remote device removed");
    await load();
  }
  return (
    <PageCard>
      {hosts.length === 0 && <p className="muted">No remote devices paired. Run another Zcode-Rust instance and register it as a host (remote relay API: <span className="mono">POST /api/remote/hosts</span>), then sessions can execute tool calls on that host.</p>}
      {hosts.map((h) => (
        <div key={h.id} className="tool-row">
          <span>{h.name} <span className="muted mono">{cleanPath(h.workspace ?? "")}</span> · active {h.last_heartbeat ? relTime(h.last_heartbeat) : "never"}</span>
          <button onClick={() => void remove(h.id)}>remove</button>
        </div>
      ))}
    </PageCard>
  );
}

function ShortcutsPage() {
  const rows: [string, string][] = [
    ["Ctrl+N", "New task"],
    ["Ctrl+K / Ctrl+P", "Command palette"],
    ["Ctrl+,", "Settings"],
    ["Ctrl+Enter in palette", "Run selected command"],
    ["Enter", "Send message"],
    ["Shift+Enter", "New line in composer"],
    ["Esc", "Cancel running turn / close dialogs"],
    ["↑ / ↓ in palette", "Navigate commands"],
  ];
  return (
    <PageCard>
      {rows.map(([k, desc]) => (
        <div key={k} className="settings-row"><span>{desc}</span><kbd className="kbd-chip">{k}</kbd></div>
      ))}
    </PageCard>
  );
}

function PersonalizationPage(props: Props) {
  const [, save] = useSettings();
  const [text, setText] = useState("");
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    void (async () => {
      try {
        const s = (await api.settings()).settings ?? {};
        setText(String(s.personalization ?? ""));
      } catch { /* ignore */ }
      setLoaded(true);
    })();
  }, []);
  return (
    <PageCard>
      <Field label="Custom instructions">
        <textarea className="settings-textarea" rows={8} value={text} disabled={!loaded} onChange={(e) => setText(e.target.value)} placeholder="e.g. Prefer concise answers. Always run tests after a fix. Match the existing code style." />
      </Field>
      <p className="muted">Appended to every agent prompt (after AGENTS.md / .zcode/rules), capped at 8,000 characters.</p>
      <div className="settings-actions"><Button onClick={() => { void save({ personalization: text }); props.pushToast("Personalization saved"); }}>Save</Button></div>
    </PageCard>
  );
}

function BehaviorPage(props: Props) {
  const [, save] = useSettings();
  const [tools, setTools] = useState<any[]>([]);
  const [disabled, setDisabled] = useState<string[]>([]);
  const [perm, setPerm] = useState("ask");
  useEffect(() => {
    void (async () => {
      try { setTools((await api.tools()).tools ?? []); } catch { /* ignore */ }
      try {
        const s = ((await api.settings()).settings ?? {}) as Record<string, any>;
        setPerm(String(s.permission_mode ?? "ask"));
        setDisabled(Array.isArray(s.disabled_tools) ? s.disabled_tools.map(String) : []);
      } catch { /* ignore */ }
    })();
  }, []);
  async function toggleTool(name: string, on: boolean) {
    const next = on ? disabled.filter((d) => d !== name) : [...disabled, name];
    setDisabled(next);
    await save({ disabled_tools: next });
    props.pushToast(on ? `${name} enabled` : `${name} disabled for new turns`);
  }
  return (
    <>
      <PageCard>
        <Row label="Permission mode" hint="Applies to new agent turns">
          <select className="settings-input" value={perm} onChange={(e) => { setPerm(e.target.value); void save({ permission_mode: e.target.value }); }}>
            <option value="ask">Ask before changes</option>
            <option value="read_only">Read-only</option>
            <option value="workspace_write">Auto-approve edits</option>
            <option value="full">Full access</option>
          </select>
        </Row>
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">Tools</h3>
        <p className="muted">Disabled tools are removed from the agent registry (like plan mode) — the model cannot call them at all.</p>
        {tools.map((t) => (
          <div key={t.name} className="settings-row">
            <span className="mono">{t.name}</span>
            <input type="checkbox" className="settings-check" checked={!disabled.includes(t.name)} onChange={(e) => void toggleTool(t.name, e.target.checked)} aria-label={`Enable ${t.name}`} />
          </div>
        ))}
        {tools.length === 0 && <p className="muted">Tool list unavailable (server offline).</p>}
      </PageCard>
    </>
  );
}

function MemoryPage(props: Props) {
  const [files, setFiles] = useState<{ path: string; content: string }[]>([]);
  const [note, setNote] = useState("Loading workspace instruction files…");
  useEffect(() => {
    void (async () => {
      const found: { path: string; content: string }[] = [];
      async function read(path: string) {
        try {
          const r = await api.execTool("read_file", { path });
          const v = r.result ?? r;
          const content = typeof v === "string" ? v : String(v.content ?? JSON.stringify(v, null, 2));
          found.push({ path, content: content.slice(0, 4000) });
        } catch { /* absent */ }
      }
      await read("AGENTS.md");
      try {
        const r = await api.execTool("list_dir", { path: ".zcode/rules" });
        const v = r.result ?? r;
        const entries: string[] = Array.isArray(v.entries) ? v.entries : [];
        for (const e of entries) {
          if (e.endsWith(".md")) await read(`.zcode/rules/${e.replace(/\\/g, "/").split("/").pop()}`);
        }
      } catch { /* no rules dir */ }
      setFiles(found);
      setNote(found.length ? "" : "No AGENTS.md or .zcode/rules/*.md in this workspace — those files are loaded into every prompt when present.");
      void props;
    })();
  }, []);
  return (
    <PageCard>
      {note && <p className="muted">{note}</p>}
      {files.map((f) => (
        <div key={f.path} className="memory-file">
          <div className="mono">{f.path}</div>
          <pre className="tool-out">{f.content}</pre>
        </div>
      ))}
    </PageCard>
  );
}

function SubagentsPage(props: Props) {
  const [prompt, setPrompt] = useState("");
  const [allowWrite, setAllowWrite] = useState(false);
  const [out, setOut] = useState("");
  const [busy, setBusy] = useState(false);
  async function run() {
    if (!prompt.trim()) return;
    setBusy(true); setOut("");
    try {
      const r = await req("/api/subagents", { method: "POST", body: JSON.stringify({ prompt, allow_write: allowWrite }) });
      const o = r.outcome ?? r;
      setOut(`${String(o.summary ?? JSON.stringify(r)).slice(0, 4000)}${o.turns ? `\n\n(turns: ${o.turns})` : ""}`);
    } catch (e: any) { setOut(String(e?.message ?? e)); }
    setBusy(false);
    void props;
  }
  return (
    <PageCard>
      <p className="muted">Subagents run an isolated agent task and return a summary. They are read-only unless you explicitly allow writes.</p>
      <Field label="Task prompt"><textarea className="settings-textarea" rows={4} value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="Investigate how X is implemented and summarize." /></Field>
      <label className="settings-inline-check"><input type="checkbox" checked={allowWrite} onChange={(e) => setAllowWrite(e.target.checked)} /> Allow writes</label>
      <div className="settings-actions"><Button disabled={busy || !prompt.trim()} onClick={() => void run()}>{busy ? "Running…" : "Run subagent"}</Button></div>
      {out && <pre className="tool-out settings-out">{out}</pre>}
    </PageCard>
  );
}

export const SLASH_COMMANDS: [string, string][] = [
  ["/help", "List slash commands"],
  ["/new", "Start a new task"],
  ["/plan", "Toggle plan mode (read-only planning)"],
  ["/settings", "Open Settings"],
  ["/files", "Open Files pane"],
  ["/terminal", "Open Terminal pane"],
  ["/git", "Open Git changes pane"],
  ["/tools", "Open Tools pane"],
  ["/mcp", "Open MCP pane"],
  ["/plugins", "Open Plugins pane"],
  ["/theme [dark|light]", "Switch theme"],
  ["/model <id>", "Set the chat model"],
  ["/clear", "Clear the visible conversation (does not delete the stored session)"],
];
function CommandsPage() {
  return (
    <PageCard>
      <p className="muted">Type a command in the composer and press Enter. Unknown <span className="mono">/commands</span> show help instead of being sent to the model.</p>
      {SLASH_COMMANDS.map(([cmd, desc]) => (
        <div key={cmd} className="settings-row"><span className="mono">{cmd}</span><span className="muted">{desc}</span></div>
      ))}
    </PageCard>
  );
}

function HooksPage() {
  const [ext, setExt] = useState<any>(null);
  useEffect(() => { void (async () => { try { setExt((await req("/api/extensions")).extensions); } catch { /* offline */ } })(); }, []);
  const hooks: string[] = [];
  for (const p of ext?.plugins ?? []) {
    for (const h of p.hooks ?? []) hooks.push(`${p.name}: ${typeof h === "string" ? h : JSON.stringify(h)}`);
  }
  return (
    <PageCard>
      {hooks.length === 0 && <p className="muted">No lifecycle hooks are registered in this workspace. In the Rust build, plugins declare permissioned tools (.zcode/plugins/&lt;id&gt;/plugin.json); lifecycle hooks from the original extension host are not executed here.</p>}
      {hooks.map((h, i) => <p key={i} className="mono">{h}</p>)}
    </PageCard>
  );
}

function SyncPage(props: Props) {
  const [dataDir, setDataDir] = useState("");
  useEffect(() => {
    void (async () => {
      try {
        const cfg = (await api.config()).config ?? {};
        setDataDir(String(cfg.data_dir ?? ""));
      } catch { /* ignore */ }
    })();
  }, []);
  async function exportAll() {
    try {
      const list = (await api.sessions()).sessions ?? [];
      const full: any[] = [];
      for (const s of list.slice(0, 100)) {
        try { full.push((await api.getSession(s.id)).session); } catch { /* skip */ }
      }
      const blob = new Blob([JSON.stringify({ exported_at: new Date().toISOString(), sessions: full }, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url; a.download = "zcode-rust-conversations.json"; a.click();
      URL.revokeObjectURL(url);
      props.pushToast(`Exported ${full.length} conversations`);
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "err"); }
  }
  return (
    <PageCard>
      <div className="honest-card">
        <IconDatabase />
        <div>
          <strong>Local-first storage</strong>
          <p className="muted">Sessions, settings, profiles, and approvals live in a local SQLite database{dataDir ? <> at <span className="mono wrap-any">{cleanPath(dataDir)}</span></> : ""}. There is no cloud sync account in the Rust build; export below is the supported way to move or back up conversations.</p>
        </div>
      </div>
      <div className="settings-actions"><Button onClick={() => void exportAll()}>Export all conversations (JSON)</Button></div>
    </PageCard>
  );
}

function UsagePage() {
  const [agg, setAgg] = useState<any>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    void (async () => {
      try {
        const list = (await api.sessions()).sessions ?? [];
        let prompt = 0, completion = 0, total = 0, messages = 0;
        const byModel = new Map<string, number>();
        const byDay = new Map<string, number>();
        for (const s of list.slice(0, 50)) {
          try {
            const full: any = (await api.getSession(s.id)).session;
            const u = full.total_usage ?? { prompt_tokens: 0, completion_tokens: 0, total_tokens: 0 };
            prompt += Number(u.prompt_tokens ?? 0); completion += Number(u.completion_tokens ?? 0); total += Number(u.total_tokens ?? 0);
            messages += (full.messages ?? []).length;
            byModel.set(String(full.model ?? "unknown"), (byModel.get(String(full.model ?? "unknown")) ?? 0) + Number(u.total_tokens ?? 0));
            const day = new Date(s.updated_at).toISOString().slice(0, 10);
            byDay.set(day, (byDay.get(day) ?? 0) + Number(u.total_tokens ?? 0));
          } catch { /* skip */ }
        }
        setAgg({ tasks: list.length, prompt, completion, total, messages, byModel: [...byModel.entries()].sort((a, b) => b[1] - a[1]), byDay: [...byDay.entries()].sort() });
      } catch (e: any) { setError(String(e?.message ?? e)); }
    })();
  }, []);
  if (error) return <PageCard><p className="error-text">{error}</p></PageCard>;
  if (!agg) return <PageCard><p className="muted">Computing usage…</p></PageCard>;
  const maxDay = Math.max(1, ...agg.byDay.map((d: any) => d[1]));
  return (
    <>
      <div className="usage-stats">
        {[
          ["Total tokens", agg.total.toLocaleString()],
          ["Prompt tokens", agg.prompt.toLocaleString()],
          ["Completion tokens", agg.completion.toLocaleString()],
          ["Tasks", String(agg.tasks)],
          ["Messages", String(agg.messages)],
        ].map(([label, value]) => (
          <div key={label} className="usage-stat"><span>{value}</span><small>{label}</small></div>
        ))}
      </div>
      <PageCard>
        <h3 className="settings-card-title">Tokens by day (last task activity)</h3>
        {agg.byDay.length === 0 && <p className="muted">No usage recorded yet.</p>}
        <div className="usage-bars">
          {agg.byDay.slice(-14).map(([day, v]: any) => (
            <div key={day} className="usage-bar-col" title={`${day}: ${Number(v).toLocaleString()} tokens`}>
              <div className="usage-bar" style={{ height: `${Math.max(3, Math.round((Number(v) / maxDay) * 96))}px` }} />
              <small>{day.slice(5)}</small>
            </div>
          ))}
        </div>
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">By model</h3>
        {agg.byModel.map(([m, v]: any) => (
          <div key={m} className="settings-row"><span className="mono">{m}</span><span className="muted">{Number(v).toLocaleString()} tok</span></div>
        ))}
      </PageCard>
    </>
  );
}

function ProjectsPage(props: Props) {
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  useEffect(() => { void (async () => { try { setSessions((await api.sessions()).sessions ?? []); } catch { /* ignore */ } })(); }, []);
  const groups = useMemo(() => {
    const map = new Map<string, SessionSummary[]>();
    for (const s of sessions) {
      const key = cleanPath(s.workspace);
      if (!map.has(key)) map.set(key, []);
      map.get(key)!.push(s);
    }
    return [...map.entries()];
  }, [sessions]);
  return (
    <PageCard>
      {groups.length === 0 && <p className="muted">No projects yet. Start a task in any folder and it will appear here.</p>}
      {groups.map(([ws, list]) => (
        <div key={ws} className="settings-row">
          <span><IconFolder className="inline-icon" /> <strong>{baseName(ws)}</strong> <span className="muted mono">{ws}</span></span>
          <span>
            <span className="muted">{list.length} task{list.length === 1 ? "" : "s"}</span>{" "}
            <Button size="sm" variant="outline" onClick={() => { props.onWorkspaceChange(ws); props.onBack(); }}>Open workspace</Button>
          </span>
        </div>
      ))}
    </PageCard>
  );
}

function WorktreesPage(props: Props) {
  const [out, setOut] = useState("");
  const [path, setPath] = useState("");
  const [branch, setBranch] = useState("");
  const load = useCallback(async () => {
    try {
      const r = await api.execTool("git", { op: "worktree_list" });
      const v = r.result ?? r;
      setOut(String(v.stdout ?? v.output ?? JSON.stringify(v, null, 2)));
    } catch (e: any) { setOut(String(e?.message ?? e)); }
  }, []);
  useEffect(() => { void load(); }, [load]);
  async function create() {
    try {
      const r = await api.execTool("git", { op: "worktree_create", path, ...(branch ? { branch } : {}) });
      setOut(JSON.stringify(r.result ?? r, null, 2));
      props.pushToast("Worktree created");
      await load();
    } catch (e: any) { setOut(String(e?.message ?? e)); }
  }
  return (
    <>
      <PageCard>
        <div className="settings-actions"><Button variant="outline" size="sm" onClick={() => void load()}><IconRefresh /> Refresh</Button></div>
        <pre className="tool-out settings-out">{out || "Loading…"}</pre>
      </PageCard>
      <PageCard>
        <Field label="New worktree path (relative to workspace parent)"><input className="settings-input" value={path} onChange={(e) => setPath(e.target.value)} placeholder="../my-worktree" /></Field>
        <Field label="Branch (optional)"><input className="settings-input" value={branch} onChange={(e) => setBranch(e.target.value)} placeholder="feature/xyz" /></Field>
        <div className="settings-actions"><Button disabled={!path.trim()} onClick={() => void create()}>Create worktree</Button></div>
      </PageCard>
    </>
  );
}

function ArchivePage(props: Props) {
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const load = useCallback(async () => {
    try { setSessions((await api.sessions()).sessions ?? []); } catch { /* ignore */ }
  }, []);
  useEffect(() => { void load(); }, [load]);
  const archived = sessions.filter((s) => s.archived);
  const active = sessions.filter((s) => !s.archived);
  async function setArchived(id: string, archivedFlag: boolean) {
    try {
      await req(`/api/sessions/${id}/archive`, { method: "POST", body: JSON.stringify({ archived: archivedFlag }) });
      props.pushToast(archivedFlag ? "Task archived" : "Task restored");
      await load();
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "err"); }
  }
  async function remove(id: string) {
    if (!window.confirm("Delete this conversation permanently?")) return;
    await api.deleteSession(id).catch(() => {});
    props.pushToast("Conversation deleted");
    await load();
  }
  return (
    <>
      <PageCard>
        <h3 className="settings-card-title">Archived</h3>
        {archived.length === 0 && <p className="muted">Nothing archived. Archived tasks leave the task list but keep their full history.</p>}
        {archived.map((s) => (
          <div key={s.id} className="settings-row">
            <span>{s.title} <span className="muted">{relTime(s.updated_at)}</span></span>
            <span>
              <Button size="sm" variant="outline" onClick={() => void setArchived(s.id, false)}>Restore</Button>{" "}
              <Button size="sm" variant="danger" onClick={() => void remove(s.id)}><IconTrash /> Delete</Button>
            </span>
          </div>
        ))}
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">Active tasks</h3>
        {active.map((s) => (
          <div key={s.id} className="settings-row">
            <span>{s.title} <span className="muted">{relTime(s.updated_at)}</span></span>
            <Button size="sm" variant="outline" onClick={() => void setArchived(s.id, true)}>Archive</Button>
          </div>
        ))}
        {active.length === 0 && <p className="muted">No active tasks.</p>}
      </PageCard>
    </>
  );
}

