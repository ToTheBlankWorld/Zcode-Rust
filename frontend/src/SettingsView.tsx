import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, API_BASE, type SessionSummary } from "./api";
import { SLASH_COMMANDS } from "./slashCommands";
import McpPanel from "./McpPanel";
import ExtensionsPanel from "./ExtensionsPanel";
import WindowControls, { headerDragStart, headerDragDoubleClick } from "./WindowControls";
import {
  IconArchive, IconBack, IconBot, IconBrain, IconChart, IconCursor, IconDatabase,
  IconDevice, IconFolder, IconFolderOpen, IconGit, IconGlobe, IconKeyboard, IconListChecks,
  IconMonitor, IconMoon, IconChevronRight, IconChevronDown, IconMore, IconPencil, IconPlus, IconRefresh, IconSearch, IconSliders, IconSparkle,
  IconSun, IconTerminal, IconTrash, IconUser, IconWrench, IconAnchor, IconBox, IconBlocks, IconHelp, IconMigrate,
} from "./icons";
import { Button } from "./components/ui/button";
import { Badge } from "./components/ui/badge";
import { useConfirmDialog } from "./ConfirmDialog";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "./components/ui/dropdown-menu";

export type SettingsPage =
  | "general" | "appearance" | "models" | "browser" | "computer" | "remote" | "shortcuts"
  | "personalization" | "behavior" | "memory" | "subagents" | "plugins" | "mcp" | "skills"
  | "commands" | "hooks" | "sync" | "usage" | "projects" | "worktrees" | "archive";

const NAV: { section: string; items: { id: SettingsPage; label: string; icon: React.ReactNode; blurb: string }[] }[] = [
  {
    section: "Basics",
    items: [
      { id: "general", label: "General", icon: <IconSliders />, blurb: "" },
      { id: "appearance", label: "Appearance", icon: <IconSun />, blurb: "" },
      { id: "models", label: "Model settings", icon: <IconBox />, blurb: "Manage custom model providers. Once configured, they can be selected during chat." },
      { id: "browser", label: "Browser Use", icon: <IconGlobe />, blurb: "" },
      { id: "computer", label: "Computer Use", icon: <IconMonitor />, blurb: "" },
      { id: "remote", label: "Remote devices", icon: <IconDevice />, blurb: "Manage your servers, WSL distributions, and Docker containers." },
      { id: "shortcuts", label: "Keyboard Shortcuts", icon: <IconKeyboard />, blurb: "" },
    ],
  },
  {
    section: "Agent capabilities",
    items: [
      { id: "personalization", label: "Personalization", icon: <IconUser />, blurb: "Add custom instructions to personalize Agent responses. Instructions apply to future conversations of the local Agent; remote devices need separate configuration." },
      { id: "behavior", label: "Behavior and tools", icon: <IconListChecks />, blurb: "" },
      { id: "memory", label: "Memory", icon: <IconBrain />, blurb: "" },
      { id: "subagents", label: "Subagents", icon: <IconBot />, blurb: "" },
      { id: "plugins", label: "Plugins", icon: <IconBlocks />, blurb: "" },
      { id: "mcp", label: "MCP Servers", icon: <IconWrench />, blurb: "" },
      { id: "skills", label: "Skills", icon: <IconSparkle />, blurb: "" },
      { id: "commands", label: "Commands", icon: <IconTerminal />, blurb: "" },
      { id: "hooks", label: "Hooks", icon: <IconAnchor />, blurb: "" },
    ],
  },
  {
    section: "Data and statistics",
    items: [
      { id: "sync", label: "Data sync", icon: <IconRefresh />, blurb: "Sync local configuration to remote devices." },
      { id: "usage", label: "Usage stats", icon: <IconChart />, blurb: "" },
      { id: "projects", label: "Project Management", icon: <IconFolderOpen />, blurb: "Removing a project takes it out of the sidebar and the project picker. Its sessions stay in Recent and search, and nothing on disk is touched." },
      { id: "worktrees", label: "Worktrees", icon: <IconGit />, blurb: "" },
      { id: "archive", label: "Archive management", icon: <IconArchive />, blurb: "" },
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
/** Normalize a workspace path for grouping: forward slashes, no trailing separator. */
function normWs(p: string): string {
  return cleanPath(p).replace(/\\/g, "/").trim().replace(/\/+$/, "").replace(/\/\.+$/, "");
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
  pushToast: (msg: string, kind?: "ok" | "error" | "info") => void;
  onAfterDataChange?: () => void;
  onOpenPaneTab?: (tab: string) => void;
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
          <a className="icon-btn" href="https://github.com/ToTheBlankWorld/Zcode-Rust" target="_blank" rel="noreferrer" aria-label="Documentation"><IconHelp /></a>
          <WindowControls />
        </header>
        <div className="settings-content" key={page}>
          <div className="settings-title-row">
            <h1 className="settings-title">{meta.label}</h1>
            {page === "usage" && <span className="settings-title-pill">App usage</span>}
          </div>
          {meta.blurb && <p className="settings-blurb">{meta.blurb}</p>}
          {page === "general" && <GeneralPage {...props} />}
          {page === "appearance" && <AppearancePage {...props} />}
          {page === "models" && <ModelsPage {...props} />}
          {page === "browser" && <BrowserPage {...props} />}
          {page === "computer" && <ComputerPage {...props} />}
          {page === "remote" && <RemotePage {...props} />}
          {page === "shortcuts" && <ShortcutsPage {...props} />}
          {page === "personalization" && <PersonalizationPage {...props} />}
          {page === "behavior" && <BehaviorPage {...props} />}
          {page === "memory" && <MemoryPage {...props} />}
          {page === "subagents" && <SubagentsPage {...props} />}
          {page === "plugins" && <PluginsSettingsPage goPage={setPage} {...props} />}
          {page === "mcp" && <McpSettingsPage goPage={setPage} {...props} />}
          {page === "skills" && <SkillsSettingsPage goPage={setPage} {...props} />}
          {page === "commands" && <CommandsPage {...props} />}
          {page === "hooks" && <HooksSettingsPage goPage={setPage} {...props} />}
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

function SmallSwitch({ checked, disabled, onChange, label }: { checked: boolean; disabled?: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <span
      className={`settings-switch ${checked ? "on" : ""} ${disabled ? "disabled" : ""}`}
      role="switch"
      aria-checked={checked}
      aria-label={label}
      tabIndex={disabled ? -1 : 0}
      onClick={() => { if (!disabled) onChange(!checked); }}
      onKeyDown={(e) => { if (!disabled && (e.key === " " || e.key === "Enter")) { e.preventDefault(); onChange(!checked); } }}
    ><span className="knob" /></span>
  );
}

function GeneralPage(props: Props) {
  const [settings, save] = useSettings();
  const [perm, setPerm] = useState("ask");
  const [planDefault, setPlanDefault] = useState(false);
  const [value, setValue] = useState(() => cleanPath(props.workspacePath));
  const [termFont, setTermFont] = useState(() => localStorage.getItem("zcode-terminal-font") ?? "");
  const [proxy, setProxy] = useState("");
  const [noProxy, setNoProxy] = useState("");
  useEffect(() => { setValue(cleanPath(props.workspacePath)); }, [props.workspacePath]);
  useEffect(() => {
    setPerm(String(settings.permission_mode ?? "ask"));
    setPlanDefault(settings.default_plan_mode === true);
    setProxy(String(settings.http_proxy ?? ""));
    setNoProxy(String(settings.no_proxy ?? ""));
  }, [settings]);
  const ifaceMode = String(settings.interface_mode ?? "coding");
  const proactive = settings.proactive_suggestions === true;
  const inheritTerm = settings.terminal_inherit_profile !== false;
  const termShell = String(settings.terminal_shell ?? "auto");
  return (
    <>
      <PageCard>
        <Row label="Language" hint="Choose the display language used by the application UI.">
          <select className="settings-input" value="en" onChange={(e) => { void save({ ui_language: e.target.value }); props.pushToast("Language saved (UI strings are English in this build)"); }} aria-label="Language">
            <option value="en">English</option>
            <option value="zh" disabled>简体中文 (coming soon)</option>
            <option value="ja" disabled>日本語 (coming soon)</option>
          </select>
        </Row>
      </PageCard>
      <PageCard>
        <Row label="Interface mode" hint="Office mode focuses on summaries and results. Coding mode shows commands, output, and code changes.">
          <select className="settings-input" value={ifaceMode} onChange={(e) => { void save({ interface_mode: e.target.value }); localStorage.setItem("zcode-interface-mode", e.target.value); window.dispatchEvent(new Event("zcode-iface-mode")); props.pushToast(e.target.value === "office" ? "Office mode: tool-call lines hidden" : "Coding mode: tool activity shown"); }} aria-label="Interface mode">
            <option value="coding">Coding mode</option>
            <option value="office">Office mode</option>
          </select>
        </Row>
        <Row label="Proactive task suggestions" hint="Available only in Office mode.">
          <SmallSwitch label="Proactive task suggestions" checked={proactive} disabled={ifaceMode !== "office"} onChange={(v) => void save({ proactive_suggestions: v })} />
        </Row>
      </PageCard>
      <PageCard>
        <Row label="Inherit system terminal profile" hint="When launching the built-in terminal, inherit login shell environment, proxy, Kubernetes variables, and local terminal font when possible.">
          <SmallSwitch label="Inherit system terminal profile" checked={inheritTerm} onChange={(v) => void save({ terminal_inherit_profile: v })} />
        </Row>
        <Row label="Terminal font" hint="Leave blank to auto-detect system terminal settings; set a value to override the ZCode terminal font.">
          <span className="cu-inline">
            <input className="settings-input" value={termFont} onChange={(e) => setTermFont(e.target.value)} placeholder="Leave blank to inherit, e.g. MesloLGS NF, monospace" aria-label="Terminal font" />
            <Button size="sm" variant="outline" onClick={() => { localStorage.setItem("zcode-terminal-font", termFont); void save({ terminal_font: termFont }); props.pushToast("Terminal font saved (applies to new terminals)"); }}>Save</Button>
          </span>
        </Row>
        <Row label="Integrated terminal shell" hint="Used in new sessions and sessions restored after an app restart. Active sessions keep their current shell. On Windows, Bash uses this shell; Auto tries Git Bash, then cmd.exe.">
          <select className="settings-input" value={termShell} onChange={(e) => { void save({ terminal_shell: e.target.value }); props.pushToast("Terminal shell saved (applies to new terminals)"); }} aria-label="Integrated terminal shell">
            <option value="auto">Auto</option>
            <option value="powershell">PowerShell</option>
            <option value="cmd">cmd.exe</option>
            <option value="gitbash">Git Bash</option>
          </select>
        </Row>
      </PageCard>
      <PageCard>
        <Row label="HTTP Proxy" hint="Route model, MCP, command-tool, extension, and app renderer egress traffic through this proxy; system environment variables are not read. Leave blank and that traffic connects directly, while the embedded browser follows your system proxy settings. Restart the app to take effect; for extensions you can also run “Reload extensions” from the command center.">
          <span className="cu-inline">
            <input className="settings-input" value={proxy} onChange={(e) => setProxy(e.target.value)} placeholder="Blank means the embedded browser follows the system proxy, e.g. http://127.0.0.1:7890" aria-label="HTTP Proxy" />
            <Button size="sm" variant="outline" onClick={() => { void save({ http_proxy: proxy }); props.pushToast("HTTP proxy saved (applies to new requests)"); }}>Save</Button>
          </span>
        </Row>
        <Row label="No proxy" hint="Requests matching these hosts connect directly instead of using the HTTP proxy. Separate rules with commas. Restart the app to take effect.">
          <span className="cu-inline">
            <input className="settings-input" value={noProxy} onChange={(e) => setNoProxy(e.target.value)} placeholder="localhost, 127.0.0.1" aria-label="No proxy" />
            <Button size="sm" variant="outline" onClick={() => { void save({ no_proxy: noProxy }); props.pushToast("No proxy saved"); }}>Save</Button>
          </span>
        </Row>
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">Workspace &amp; permissions</h3>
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
    </>
  );
}

function AppearancePage(props: Props) {
  const [, save] = useSettings();
  const [fontSize, setFontSize] = useState(() => Number(localStorage.getItem("zcode-ui-font-size") ?? 14));
  const [codeSize, setCodeSizeState] = useState(() => Number(localStorage.getItem("zcode-code-font-size") ?? 12));
  const [lineNumbers, setLineNumbers] = useState(() => localStorage.getItem("zcode-code-line-numbers") !== "0");
  const [wrap, setWrap] = useState(() => localStorage.getItem("zcode-code-wrap") === "wrap");
  const [lightCodeTheme, setLightCodeTheme] = useState("GitHub Light");
  const [darkCodeTheme, setDarkCodeTheme] = useState("GitHub Dark");
  useEffect(() => {
    void (async () => {
      try {
        const s = ((await api.settings()).settings ?? {}) as Record<string, any>;
        if (typeof s.code_theme_light === "string") setLightCodeTheme(s.code_theme_light);
        if (typeof s.code_theme_dark === "string") setDarkCodeTheme(s.code_theme_dark);
        if (typeof s.code_line_numbers === "boolean") setLineNumbers(s.code_line_numbers);
        if (typeof s.code_wrap === "boolean") { setWrap(s.code_wrap); }
      } catch { /* offline */ }
    })();
  }, []);
  const applyFont = (v: number) => {
    const n = Math.max(12, Math.min(18, Math.round(v || 14)));
    setFontSize(n);
    document.documentElement.style.setProperty("--ui-font-size", `${n}px`);
    localStorage.setItem("zcode-ui-font-size", String(n));
  };
  const applyCodeSize = (v: number) => {
    const n = Math.max(10, Math.min(20, Math.round(v || 12)));
    setCodeSizeState(n);
    document.documentElement.style.setProperty("--code-font-size", `${n}px`);
    localStorage.setItem("zcode-code-font-size", String(n));
  };
  const toggleLineNumbers = (v: boolean) => {
    setLineNumbers(v);
    localStorage.setItem("zcode-code-line-numbers", v ? "1" : "0");
    void save({ code_line_numbers: v });
  };
  const toggleWrap = (v: boolean) => {
    setWrap(v);
    document.documentElement.dataset.codeWrap = v ? "wrap" : "nowrap";
    localStorage.setItem("zcode-code-wrap", v ? "wrap" : "nowrap");
    void save({ code_wrap: v });
  };
  const isDark = props.theme === "dark" || (props.theme === "system" && !window.matchMedia("(prefers-color-scheme: light)").matches);
  const codeThemeOptions = ["GitHub Light", "GitHub Dark", "Monokai", "Solarized Light", "Solarized Dark"];
  const previewLines = (dark: boolean) => {
    const kw = dark ? "#ff7b72" : "#d73a49";
    const ty = dark ? "#d2a8ff" : "#8250df";
    const str = dark ? "#a5d6ff" : "#0a3069";
    const num = dark ? "#79c0ff" : "#0550ae";
    const plain = dark ? "#e6edf3" : "#1f2328";
    return [
      [<span style={{ color: kw }}>const</span>, <span style={{ color: plain }}> themePreview: </span>, <span style={{ color: ty }}>ThemeConfig</span>, <span style={{ color: plain }}> = {"{"}</span>],
      [<span style={{ color: plain }}>  surface: </span>, <span style={{ color: str }}>"sidebar"</span>, <span style={{ color: plain }}>,</span>],
      [<span style={{ color: plain }}>  accent: </span>, <span style={{ color: str }}>"#339CFF"</span>, <span style={{ color: plain }}>,</span>],
      [<span style={{ color: plain }}>  contrast: </span>, <span style={{ color: num }}>45</span>, <span style={{ color: plain }}>,</span>],
      [<span style={{ color: plain }}>{"}"}</span>],
    ];
  };
  const previewCard = (label: string, themeName: string, dark: boolean, badge: string) => (
    <div className="code-preview">
      <div className="code-preview-head">
        <span><strong>{label}</strong><small>{themeName}</small></span>
        <span className="preview-badge">{badge}</span>
      </div>
      <pre className={`code-preview-body ${dark ? "dark" : "light"}`}>
        {previewLines(dark).map((line, i) => (
          <span key={i} className="cp-line">{lineNumbers && <span className="code-ln">{i + 1}</span>}{line}</span>
        ))}
      </pre>
    </div>
  );
  return (
    <>
      <h2 className="settings-section-title">Interface Setting</h2>
      <p className="settings-section-blurb">Choose the app theme and interface text size.</p>
      <PageCard>
        <Row label="App theme" hint="Choose light, dark, or follow the system theme.">
          <select className="settings-input" value={props.theme} onChange={(e) => props.onThemeChange(e.target.value)} aria-label="App theme">
            <option value="system">System</option>
            <option value="light">Light</option>
            <option value="dark">Dark</option>
          </select>
        </Row>
        <Row label="UI font size" hint="Adjust interface text without changing icons or layout dimensions.">
          <span className="px-input">
            <input type="number" className="settings-input px-field" value={fontSize} min={12} max={18} onChange={(e) => applyFont(Number(e.target.value))} aria-label="UI font size" />
            <span className="muted">px</span>
          </span>
        </Row>
      </PageCard>
      <h2 className="settings-section-title">Code settings</h2>
      <p className="settings-section-blurb">Choose code themes, font size, and display options independently from the interface font size.</p>
      <PageCard>
        <Row label="Light code theme" hint="Highlighting theme used for code content in the light interface.">
          <select className="settings-input" value={lightCodeTheme} onChange={(e) => { setLightCodeTheme(e.target.value); void save({ code_theme_light: e.target.value }); }} aria-label="Light code theme">
            {codeThemeOptions.map((o) => <option key={o}>{o}</option>)}
          </select>
        </Row>
        <Row label="Dark code theme" hint="Highlighting theme used for code content in the dark interface.">
          <select className="settings-input" value={darkCodeTheme} onChange={(e) => { setDarkCodeTheme(e.target.value); void save({ code_theme_dark: e.target.value }); }} aria-label="Dark code theme">
            {codeThemeOptions.map((o) => <option key={o}>{o}</option>)}
          </select>
        </Row>
        <Row label="Show line numbers" hint="Display line numbers in code and diff views.">
          <span className={`settings-switch ${lineNumbers ? "on" : ""}`} role="switch" aria-checked={lineNumbers} tabIndex={0} onClick={() => toggleLineNumbers(!lineNumbers)} onKeyDown={(e) => { if (e.key === " " || e.key === "Enter") { e.preventDefault(); toggleLineNumbers(!lineNumbers); } }} aria-label="Show line numbers"><span className="knob" /></span>
        </Row>
        <Row label="Wrap long lines" hint="Wrap long code lines automatically.">
          <span className={`settings-switch ${wrap ? "on" : ""}`} role="switch" aria-checked={wrap} tabIndex={0} onClick={() => toggleWrap(!wrap)} onKeyDown={(e) => { if (e.key === " " || e.key === "Enter") { e.preventDefault(); toggleWrap(!wrap); } }} aria-label="Wrap long lines"><span className="knob" /></span>
        </Row>
        <Row label="Code font size" hint="Adjust the default font size for code blocks, file previews, and diff views.">
          <span className="px-input">
            <input type="number" className="settings-input px-field" value={codeSize} min={10} max={20} onChange={(e) => applyCodeSize(Number(e.target.value))} aria-label="Code font size" />
            <span className="muted">px</span>
          </span>
        </Row>
      </PageCard>
      <h2 className="settings-section-title">Code preview</h2>
      <p className="settings-section-blurb">Preview the light and dark code themes together. The theme used by the current interface is marked as active.</p>
      <div className="code-preview-grid">
        {previewCard("Light preview", lightCodeTheme, false, isDark ? "Light" : "Active")}
        {previewCard("Dark preview", darkCodeTheme, true, isDark ? "Active" : "Dark")}
      </div>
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
  const { confirm, dialog: confirmDialog } = useConfirmDialog();
  const [profiles, setProfiles] = useState<any[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [selected, setSelected] = useState<string>("official:zai");
  const [liveModels, setLiveModels] = useState<string[]>([]);
  const [modelCount, setModelCount] = useState<number | null>(null);
  const [showAdd, setShowAdd] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [testMsg, setTestMsg] = useState("");
  const [testing, setTesting] = useState(false);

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
    setLiveModels([]); setModelCount(null); setTestMsg("");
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
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "error"); }
  }
  async function removeProfile(id: string) {
    const profile = profiles.find((p) => p.id === id);
    const name = profile?.name ? `"${String(profile.name)}"` : "this provider profile";
    if (!(await confirm({
      title: "Delete provider profile?",
      description: `Delete ${name}? The profile will be removed from this device. Credentials stored in the OS keyring are not deleted automatically.`,
      confirmLabel: "Delete profile",
      destructive: true,
    }))) return;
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
  async function testConnection(kind: string, baseUrl: string, model?: string) {
    setTesting(true);
    setTestMsg("Testing connection…");
    try {
      const qs = new URLSearchParams({ kind, base_url: baseUrl });
      if (model) qs.set("model", model);
      const r = await req(`/api/providers/health?${qs.toString()}`);
      const msg = r.ok ? `Connected to ${r.provider} — ${r.detail}` : `Connection failed: ${r.detail}`;
      setTestMsg(msg);
      props.pushToast(msg, r.ok ? undefined : "error");
    } catch (e: any) {
      const msg = `Connection failed: ${String(e?.message ?? e)}`;
      setTestMsg(msg);
      props.pushToast(msg, "error");
    }
    setTesting(false);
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
              <div className="models-detail-head"><span className="provider-icon lg">{official.id === "zai" ? <img src="icon.png" alt="" /> : <IconSparkle />}</span><strong>{official.name}</strong><span className="spacer" /><Button size="sm" variant="outline" disabled={testing} onClick={() => void testConnection(official.kind, official.baseUrl)}>{testing ? "Testing…" : "Test connection"}</Button></div>
              {testMsg && <p className="muted models-test-msg">{testMsg}</p>}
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
                <span className="spacer" />
                <Button size="sm" variant="outline" disabled={testing} onClick={() => void testConnection(String(profile.kind ?? "openai"), String(profile.base_url ?? ""), profile.model ? String(profile.model) : undefined)}>{testing ? "Testing…" : "Test connection"}</Button>
                {profile.id === activeId ? <Badge tone="ok">Active</Badge> : <Button size="sm" onClick={() => void activate(profile.id)}>Activate</Button>}
              </div>
              {testMsg && <p className="muted models-test-msg">{testMsg}</p>}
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
      {confirmDialog}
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
    if (!key.trim()) { pushToast("Paste your Z.ai API key first", "error"); return; }
    setBusy(true);
    try {
      await req("/api/credentials", { method: "POST", body: JSON.stringify({ provider: official.kind, api_key: key.trim() }) });
      const r = await req("/api/profiles", { method: "POST", body: JSON.stringify({ name: official.name, kind: official.kind, model, base_url: official.baseUrl }) });
      const id = r.profile?.id;
      if (id) await req(`/api/profiles/${id}/activate`, { method: "POST" });
      setKey("");
      pushToast(`${official.name} configured and activated`);
      if (id) onDone(id);
    } catch (e: any) { pushToast(String(e?.message ?? e), "error"); }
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
    } catch (e: any) { pushToast(String(e?.message ?? e), "error"); }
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
  const openHtml = settings.browser_open_html === true;
  const ignoreCert = settings.browser_ignore_cert_errors === true;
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
        <Row label="Enable browser control" hint="Enable the official Browser Use plugin so new sessions can access and control web pages through a browser.">
          <SmallSwitch label="Enable browser control" checked={enabled} onChange={(v) => { void save({ browser_use_enabled: v }); props.pushToast(v ? "Browser control on" : "Browser control off"); }} />
        </Row>
        <Row label="Default browser" hint="Choose the built-in browser or an external browser, such as Google Chrome.">
          <select className="settings-input" value={String(settings.browser_default ?? "builtin")} onChange={(e) => { void save({ browser_default: e.target.value }); props.pushToast("Default browser saved"); }} aria-label="Default browser">
            <option value="builtin">Built-in browser</option>
            <option value="chrome">Google Chrome</option>
            <option value="edge">Microsoft Edge</option>
            <option value="firefox">Firefox</option>
          </select>
        </Row>
      </PageCard>
      <h2 className="settings-section-title">Opening files</h2>
      <PageCard>
        <Row label="Open HTML files in the built-in browser on click" hint="When on, clicking a local .html file in the file tree opens it in the built-in browser. When off, it opens the source preview. Open in the context menu always opens the source preview.">
          <SmallSwitch label="Open HTML files in the built-in browser on click" checked={openHtml} onChange={(v) => { localStorage.setItem("zcode-browser-open-html", v ? "1" : "0"); void save({ browser_open_html: v }); }} />
        </Row>
      </PageCard>
      <h2 className="settings-section-title">Security</h2>
      <PageCard>
        <Row label="Ignore certificate errors" hint="When enabled, the built-in browser stops verifying HTTPS certificates. Affects the built-in browser only. Restart to take effect.">
          <SmallSwitch label="Ignore certificate errors" checked={ignoreCert} onChange={(v) => { void save({ browser_ignore_cert_errors: v }); props.pushToast(v ? "Certificate verification disabled for browser_fetch" : "Certificate verification enabled"); }} />
        </Row>
      </PageCard>
      <h2 className="settings-section-title">Browser data</h2>
      <PageCard>
        <Row label="Clear built-in browser cache" hint="Clear HTTP cache, Cache Storage, and service workers while keeping cookies, local site data, and recent visits.">
          <Button size="sm" variant="outline" onClick={() => props.pushToast("Nothing to clear: browser_fetch is stateless in this build (no persisted cache)")}>Clear cache</Button>
        </Row>
        <Row label="Clear all browser data" hint="Delete cookies, site data, cache, and recent visits from the built-in browser. This cannot be undone.">
          <Button size="sm" className="danger-btn" onClick={() => props.pushToast("Nothing to clear: no browser data is persisted in this build")}>Clear all</Button>
        </Row>
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">Fetch test</h3>
        <p className="muted">Pages are fetched with the SSRF-guarded <span className="mono">browser_fetch</span> tool (private/loopback targets and redirect hops revalidated). The Browser pane previews fetched text.</p>
        <Field label="URL"><input className="settings-input" value={url} onChange={(e) => setUrl(e.target.value)} /></Field>
        <div className="settings-actions"><Button disabled={busy} onClick={() => void fetchUrl()}>Fetch</Button></div>
        {out && <pre className="tool-out settings-out">{out}</pre>}
      </PageCard>
    </>
  );
}

function ComputerPage(props: Props) {
  const [shot, setShot] = useState<string | null>(null);
  const [msg, setMsg] = useState("");
  const [actMsg, setActMsg] = useState("");
  const [busy, setBusy] = useState(false);
  const [tx, setTx] = useState("400");
  const [ty, setTy] = useState("300");
  const [typeText, setTypeText] = useState("");
  const [keyName, setKeyName] = useState("enter");
  async function runTool(args: any): Promise<any> {
    const r = await api.execTool("computer_use", args);
    return r.result ?? r;
  }
  async function screenshot() {
    setBusy(true); setMsg("");
    try {
      const v = await runTool({ op: "screenshot" });
      setShot(String(v.path));
      setMsg(`Saved ${v.path} (${v.width}×${v.height}, ${Number(v.bytes ?? 0).toLocaleString()} bytes)`);
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
    setBusy(false);
  }
  async function act(args: any, label: string) {
    setBusy(true); setActMsg("");
    try {
      const cfg = ((await api.config()).config ?? {}) as Record<string, any>;
      const mode = String(cfg.permission_mode ?? "");
      if (mode !== "full") {
        setActMsg(`${label} needs Full access mode: desktop input is approval-gated per action during chat turns, and direct tests require Full mode. Switch in the composer permission menu (or General settings), then retry.`);
        setBusy(false);
        return;
      }
      const v = await runTool(args);
      setActMsg(`${label}: ${JSON.stringify(v)}`);
    } catch (e: any) { setActMsg(String(e?.message ?? e)); }
    setBusy(false);
  }
  const num = (s: string) => Math.max(0, Math.round(Number(s) || 0));
  const [cuSettings, saveCu] = useSettings();
  const cuEnabled = cuSettings.computer_use_enabled === true;
  const cuShow = cuSettings.cu_show_button === true;
  function setCuEnabled(v: boolean) {
    void saveCu({ computer_use_enabled: v });
    localStorage.setItem("zcode-cu-enabled", v ? "1" : "0");
    window.dispatchEvent(new Event("zcode-cu-changed"));
    props.pushToast(v ? "Computer Use enabled" : "Computer Use disabled");
  }
  function setCuShow(v: boolean) {
    void saveCu({ cu_show_button: v });
    localStorage.setItem("zcode-cu-show", v ? "1" : "0");
    window.dispatchEvent(new Event("zcode-cu-changed"));
  }
  return (
    <>
      <PageCard>
        <Row label="Enable Computer Use" hint="Turning this on enables Computer Use — its MCP server and skills.">
          <SmallSwitch label="Enable Computer Use" checked={cuEnabled} onChange={setCuEnabled} />
        </Row>
        <Row label="Show Computer Use button in the composer" hint="Turn on Computer Use first to show this button in the composer.">
          <SmallSwitch label="Show Computer Use button in the composer" checked={cuShow} disabled={!cuEnabled} onChange={setCuShow} />
        </Row>
      </PageCard>
      <PageCard>
        <Row label="Desktop host" hint="Windows: GDI screen capture + user32 mouse_event + SendKeys (no shell). Other platforms report unsupported.">
          <Badge tone="ok">Windows interop</Badge>
        </Row>
        <Row label="Permission model" hint="Input actions (move/click/type/key/scroll) require Full mode or explicit chat approval; denied in read-only mode. Screenshot is observation-only.">
          <Badge tone="rust">Approval-gated</Badge>
        </Row>
        <p className="muted">Agents use the same <span className="mono">computer_use</span> tool during chat. Screenshots save to <span className="mono">.zcode/screenshots/</span> in the workspace — open them here or in the Files pane. Text-only models receive the saved path; vision-capable providers can be given the file via @mention. Every input action is written to the audit log.</p>
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">Screenshot</h3>
        <div className="settings-actions">
          <Button disabled={busy} onClick={() => void screenshot()}>Capture primary screen</Button>
        </div>
        {shot && <img className="cu-shot" src={`${API_BASE}/api/files/raw?path=${encodeURIComponent(shot)}`} alt={`Screenshot ${shot}`} />}
        {msg && <p className="muted wrap-any">{msg}</p>}
        {shot && <p className="muted mono">{shot}</p>}
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">Input tests (Full access mode required)</h3>
        <div className="cu-row">
          <Field label="X"><input className="settings-input cu-num" value={tx} onChange={(e) => setTx(e.target.value)} inputMode="numeric" /></Field>
          <Field label="Y"><input className="settings-input cu-num" value={ty} onChange={(e) => setTy(e.target.value)} inputMode="numeric" /></Field>
          <div className="settings-actions">
            <Button variant="outline" disabled={busy} onClick={() => void act({ op: "move", x: num(tx), y: num(ty) }, "Move")}>Move</Button>
            <Button variant="outline" disabled={busy} onClick={() => void act({ op: "click", x: num(tx), y: num(ty) }, "Click")}>Click</Button>
          </div>
        </div>
        <Field label="Type text into the focused window">
          <span className="cu-inline"><input className="settings-input" value={typeText} onChange={(e) => setTypeText(e.target.value)} placeholder="text to type…" /><Button variant="outline" disabled={busy || !typeText} onClick={() => void act({ op: "type", text: typeText }, "Type")}>Type</Button></span>
        </Field>
        <Field label="Key (enter, tab, esc, f5, ctrl+l, …)">
          <span className="cu-inline"><input className="settings-input" value={keyName} onChange={(e) => setKeyName(e.target.value)} placeholder="enter" /><Button variant="outline" disabled={busy || !keyName.trim()} onClick={() => void act({ op: "key", text: keyName.trim() }, "Key")}>Press</Button></span>
        </Field>
        {actMsg && <p className="muted wrap-any">{actMsg}</p>}
      </PageCard>
    </>
  );
}

function RemotePage(props: Props) {
  const [settings, save] = useSettings();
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
  const [showRegister, setShowRegister] = useState(false);
  const [regName, setRegName] = useState("This PC");
  async function register() {
    if (!regName.trim()) return;
    try {
      await req("/api/remote/hosts", { method: "POST", body: JSON.stringify({ name: regName.trim(), workspace: props.workspacePath }) });
      props.pushToast("Remote device registered");
      setShowRegister(false);
      await load();
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "error"); }
  }
  async function heartbeat(id: string) {
    try {
      await req(`/api/remote/hosts/${id}/heartbeat`, { method: "POST", body: JSON.stringify({}) });
      props.pushToast("Heartbeat sent");
      await load();
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "error"); }
  }
  return (
    <>
      <h2 className="settings-section-title">Preferences</h2>
      <PageCard>
        <Row label="Hide device names in project rows" hint="Hide remote device names in task list project rows. Hover to view them.">
          <SmallSwitch label="Hide device names in project rows" checked={settings.remote_hide_names === true} onChange={(v) => void save({ remote_hide_names: v })} />
        </Row>
        <Row label="Reconnect automatically at startup" hint="Reconnects devices seen online in the last 7 days at startup. Changes take effect on the next startup.">
          <SmallSwitch label="Reconnect automatically at startup" checked={settings.remote_reconnect !== false} onChange={(v) => void save({ remote_reconnect: v })} />
        </Row>
      </PageCard>
      {hosts.length === 0 ? (
        <div className="settings-empty">
          <p>No remote device connections yet.</p>
          <Button className="provider-add-btn" onClick={() => setShowRegister(true)}><IconPlus /> New connection</Button>
        </div>
      ) : (
        <PageCard>
          <div className="settings-actions"><Button className="provider-add-btn" size="sm" onClick={() => setShowRegister(true)}><IconPlus /> New connection</Button></div>
          {hosts.map((h) => (
            <div key={h.id} className="tool-row">
              <span>{h.name} <span className="muted mono">{cleanPath(h.workspace ?? "")}</span> · active {h.last_heartbeat ? relTime(h.last_heartbeat) : "never"}</span>
              <span>
                <button onClick={() => void heartbeat(h.id)}>heartbeat</button>{" "}
                <button onClick={() => void remove(h.id)}>remove</button>
              </span>
            </div>
          ))}
        </PageCard>
      )}
      {showRegister && (
        <form className="inline-form-row" onSubmit={(e) => { e.preventDefault(); void register(); }}>
          <input autoFocus value={regName} onChange={(e) => setRegName(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") setShowRegister(false); }} placeholder="New remote connection name" aria-label="Remote connection name" />
          <Button type="submit" size="sm" disabled={!regName.trim()}>Register</Button>
          <Button type="button" size="sm" variant="ghost" onClick={() => setShowRegister(false)}>Cancel</Button>
        </form>
      )}
    </>
  );
}

const SHORTCUT_ROWS: { id: string; label: string; defaults: string[]; scope: string; rebindable: boolean }[] = [
  { id: "palette", label: "Open Command Center", defaults: ["ctrl+k", "ctrl+shift+p"], scope: "Global", rebindable: true },
  { id: "settings", label: "Open Settings", defaults: ["ctrl+,"], scope: "Global", rebindable: true },
  { id: "findInTask", label: "Find in Task", defaults: ["ctrl+f"], scope: "Global", rebindable: true },
  { id: "toggleSidebar", label: "Toggle Sidebar", defaults: ["ctrl+b"], scope: "Global", rebindable: true },
  { id: "switchTheme", label: "Toggle Light/Dark Theme", defaults: ["ctrl+shift+l"], scope: "Global", rebindable: true },
  { id: "toggleTerminal", label: "Toggle Terminal", defaults: ["ctrl+j"], scope: "Global", rebindable: true },
  { id: "toggleSidePane", label: "Toggle Side Pane", defaults: ["ctrl+alt+b"], scope: "Global", rebindable: true },
  { id: "toggleSidePaneFullView", label: "Enter or Exit Full View", defaults: ["ctrl+shift+f"], scope: "Global", rebindable: true },
  { id: "previousConversation", label: "Previous Task", defaults: ["ctrl+shift+["], scope: "Global", rebindable: true },
  { id: "nextConversation", label: "Next Task", defaults: ["ctrl+shift+]"], scope: "Global", rebindable: true },
  { id: "navigateBack", label: "Navigate Back", defaults: ["ctrl+["], scope: "Global", rebindable: true },
  { id: "navigateForward", label: "Navigate Forward", defaults: ["ctrl+]"], scope: "Global", rebindable: true },
  { id: "openModelMenu", label: "Open Model Menu", defaults: ["ctrl+m"], scope: "Global", rebindable: true },
  { id: "cycleSessionMode", label: "Cycle Session Mode", defaults: ["ctrl+shift+m"], scope: "Global", rebindable: true },
  { id: "cycleThoughtLevel", label: "Cycle Thought Level", defaults: ["ctrl+t"], scope: "Global", rebindable: true },
  { id: "newTask", label: "New Task", defaults: ["ctrl+n"], scope: "Global", rebindable: true },
  { id: "openWorkspace", label: "Open Workspace", defaults: ["ctrl+o"], scope: "Global", rebindable: true },
  { id: "closeActiveContext", label: "Close Current Context", defaults: ["ctrl+w"], scope: "Global", rebindable: true },
  { id: "zoomIn", label: "Zoom In", defaults: ["ctrl+="], scope: "Global", rebindable: true },
  { id: "zoomOut", label: "Zoom Out", defaults: ["ctrl+-"], scope: "Global", rebindable: true },
  { id: "resetZoom", label: "Reset Zoom", defaults: ["ctrl+0"], scope: "Global", rebindable: true },
  { id: "toggleInterfaceMode", label: "Toggle Interface Mode", defaults: ["ctrl+shift+u"], scope: "Global", rebindable: true },
  { id: "openOnboarding", label: "Open Onboarding", defaults: ["ctrl+shift+o"], scope: "Global", rebindable: true },
  { id: "toggleVoiceInput", label: "Start or Stop Voice Input", defaults: ["ctrl+shift+d"], scope: "Global", rebindable: true },
  { id: "composerSend", label: "Send Message", defaults: ["Enter"], scope: "Composer", rebindable: true },
  { id: "composerInsertNewline", label: "Insert Newline in Composer", defaults: ["Shift+Enter"], scope: "Composer", rebindable: true },
];
const CAPTURE_CODE_TO_KEY: Record<string, string> = {
  BracketLeft: "[", BracketRight: "]", Equal: "=", Minus: "-", Comma: ",", Period: ".",
  Slash: "/", Semicolon: ";", Quote: "'", Backquote: "`", Backslash: "\\",
};
function keycaps(combo: string): string[] {
  return combo.split("+").filter(Boolean).map((p) => {
    const l = p.toLowerCase();
    if (l === "ctrl" || l === "control") return "Ctrl";
    if (l === "shift") return "Shift";
    if (l === "alt") return "Alt";
    if (l === "meta" || l === "cmd") return "Meta";
    return p.length === 1 ? p.toUpperCase() : p;
  });
}
function ShortcutsPage(props: Props) {
  const [, save] = useSettings();
  const [bindings, setBindings] = useState<Record<string, string>>(() => {
    try { return JSON.parse(localStorage.getItem("zcode-shortcuts") ?? "{}") as Record<string, string>; } catch { return {}; }
  });
  const [capturing, setCapturing] = useState<string | null>(null);
  const [q, setQ] = useState("");
  useEffect(() => {
    if (!capturing) return;
    const handler = (e: KeyboardEvent) => {
      e.preventDefault(); e.stopPropagation();
      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return;
      const parts: string[] = [];
      if (e.ctrlKey) parts.push("ctrl");
      if (e.altKey) parts.push("alt");
      if (e.shiftKey) parts.push("shift");
      if (e.metaKey) parts.push("meta");
      parts.push((CAPTURE_CODE_TO_KEY[e.code] ?? e.key).toLowerCase());
      const combo = parts.join("+");
      const next = { ...bindings, [capturing]: combo };
      setBindings(next);
      localStorage.setItem("zcode-shortcuts", JSON.stringify(next));
      void save({ shortcuts: next });
      setCapturing(null);
      props.pushToast(`Shortcut updated: ${combo}`);
    };
    window.addEventListener("keydown", handler, true);
    return () => window.removeEventListener("keydown", handler, true);
  }, [capturing, bindings, props, save]);
  function resetAll() {
    setBindings({});
    localStorage.removeItem("zcode-shortcuts");
    void save({ shortcuts: {} });
    props.pushToast("Shortcuts reset to defaults");
  }
  function clearOne(id: string) {
    const next = { ...bindings, [id]: "" };
    setBindings(next);
    localStorage.setItem("zcode-shortcuts", JSON.stringify(next));
    void save({ shortcuts: next });
  }
  const rows = SHORTCUT_ROWS.filter((r) => !q || r.label.toLowerCase().includes(q.toLowerCase()));
  return (
    <>
      <div className="shortcuts-head">
        <Button variant="outline" size="sm" onClick={resetAll}><IconRefresh /> Reset all to defaults</Button>
        <span className="spacer" />
        <label className="settings-search shortcuts-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search shortcuts…" aria-label="Search shortcuts" /></label>
      </div>
      <div className="settings-card shortcuts-card">
        <div className="sc-head"><span>Command</span><span>Keybinding</span><span>Scope</span><span>Actions</span></div>
        {rows.map((r) => {
          const override = bindings[r.id];
          const shown = override === undefined ? r.defaults : override === "" ? [] : [override];
          const isCap = capturing === r.id;
          return (
            <div key={r.id} className="sc-row">
              <span>{r.label}</span>
              <span className="sc-keys">
                {isCap ? (
                  <span className="muted">Press keys…</span>
                ) : shown.length === 0 ? (
                  <span className="muted">Unbound</span>
                ) : (
                  shown.map((combo, ci) => (
                    <span key={ci} className="sc-combo">
                      {keycaps(combo).map((cap, i) => <kbd key={i} className="keycap">{cap}</kbd>)}
                      {r.rebindable && <button type="button" className="icon-btn sc-edit" aria-label={`Rebind shortcut for "${r.label}"`} onClick={() => setCapturing(r.id)}><IconPencil /></button>}
                    </span>
                  ))
                )}
                {r.rebindable && shown.length === 0 && <button type="button" className="icon-btn sc-edit" aria-label={`Rebind shortcut for "${r.label}"`} onClick={() => setCapturing(r.id)}><IconPencil /></button>}
              </span>
              <span className="muted">{r.scope}</span>
              <span>
                {r.rebindable && (
                  <button type="button" className="icon-btn sc-clear" aria-label={`Clear shortcut for "${r.label}"`} title="Clear shortcut" onClick={() => clearOne(r.id)}><IconTrash /></button>
                )}
              </span>
            </div>
          );
        })}
        {rows.length === 0 && <p className="muted sc-empty">No shortcuts match “{q}”.</p>}
      </div>
    </>
  );
}

function PersonalizationPage(props: Props) {
  const [, save] = useSettings();
  const [text, setText] = useState("");
  const [saved, setSaved] = useState("");
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    void (async () => {
      try {
        const s = ((await api.settings()).settings ?? {}) as Record<string, any>;
        setText(String(s.personalization ?? ""));
        setSaved(String(s.personalization ?? ""));
      } catch { /* ignore */ }
      setLoaded(true);
    })();
  }, []);
  const kb = Math.round(new TextEncoder().encode(text).length / 1024);
  function doSave() {
    void save({ personalization: text });
    setSaved(text);
    props.pushToast("Personalization saved");
  }
  return (
    <>
      <textarea
        className="settings-textarea persp-textarea"
        value={text}
        disabled={!loaded}
        onChange={(e) => setText(e.target.value)}
        placeholder="Add custom instructions…"
        aria-label="Custom instructions"
      />
      <div className="persp-foot">
        <span className="muted">{kb} KB / 100 KB</span>
        <span className="cu-inline">
          <Button size="sm" onClick={doSave}>Save</Button>
          <Button size="sm" variant="ghost" onClick={() => setText(saved)}>Cancel</Button>
        </span>
      </div>
    </>
  );
}

function BehaviorPage(props: Props) {
  const [settings, save] = useSettings();
  const [tools, setTools] = useState<any[]>([]);
  const [disabled, setDisabled] = useState<string[]>([]);
  const [perm, setPerm] = useState("ask");
  const [replyLang, setReplyLang] = useState("");
  useEffect(() => {
    void (async () => {
      try { setTools((await api.tools()).tools ?? []); } catch { /* ignore */ }
      try {
        const s = ((await api.settings()).settings ?? {}) as Record<string, any>;
        setPerm(String(s.permission_mode ?? "ask"));
        setDisabled(Array.isArray(s.disabled_tools) ? s.disabled_tools.map(String) : []);
        setReplyLang(String(s.reply_language ?? ""));
      } catch { /* ignore */ }
    })();
  }, []);
  async function toggleTool(name: string, on: boolean) {
    const next = on ? disabled.filter((d) => d !== name) : [...disabled, name];
    setDisabled(next);
    await save({ disabled_tools: next });
    props.pushToast(on ? `${name} enabled` : `${name} disabled for new turns`);
  }
  const sw = (key: string, def: boolean) => settings[key] !== undefined ? settings[key] === true : def;
  return (
    <>
      <PageCard>
        <Row label="Tool search" hint="Auto selects native or local search for the model. Local loads tools on demand. Off sends the full tool catalog. Applies to new sessions and sessions restored after an app restart; active sessions keep their settings. Experimental feature: using native mode with a model provider that does not fully support native ToolSearch may invalidate prompt caching and increase token usage.">
          <select className="settings-input" value={String(settings.tool_search ?? "off")} onChange={(e) => void save({ tool_search: e.target.value })} aria-label="Tool search">
            <option value="off">Off</option>
            <option value="auto">Auto</option>
            <option value="native">Native</option>
            <option value="local">Local</option>
          </select>
        </Row>
        <Row label="Enhanced Find and Grep" hint="Use enhanced Find and Grep in new sessions and sessions restored after an app restart. Active sessions keep their current setting; Find remains unchanged on Windows.">
          <SmallSwitch label="Enhanced Find and Grep" checked={sw("enhanced_find_grep", true)} onChange={(v) => void save({ enhanced_find_grep: v })} />
        </Row>
        <Row label="Token budget reminder" hint="Give the model a fixed token budget and the amount left each turn, in new sessions and sessions restored after an app restart. It is only a reminder and does not limit usage. Active sessions keep their current setting.">
          <SmallSwitch label="Token budget reminder" checked={sw("token_budget_reminder", false)} onChange={(v) => void save({ token_budget_reminder: v })} />
        </Row>
        <Row label="Always run subagents in the background" hint="Subagents always start in the background and their results arrive in a later turn, so you can keep working while they run. Turn this off to let the model choose: subagents then run in the foreground unless it asks for the background. Applies to new sessions and sessions restored after an app restart; active sessions keep their current setting.">
          <SmallSwitch label="Always run subagents in the background" checked={sw("subagents_background", true)} onChange={(v) => void save({ subagents_background: v })} />
        </Row>
      </PageCard>
      <PageCard>
        <Row label="Reply language" hint="The agent replies in this language. Leave empty to follow the conversation language.">
          <input className="settings-input" value={replyLang} onChange={(e) => setReplyLang(e.target.value)} onBlur={() => void save({ reply_language: replyLang })} placeholder="For example: English, 简体中文, 日本語" aria-label="Reply language" />
        </Row>
        <Row label="Interaction behavior" hint="While ZCode is running, add follow-up actions to the queue or guide them to run after the next tool call.">
          <select className="settings-input" value={String(settings.interaction_behavior ?? "queue")} onChange={(e) => { void save({ interaction_behavior: e.target.value }); props.pushToast(e.target.value === "queue" ? "Follow-ups queue after the current turn" : "Guide mode (queued after next tool call in this build)"); }} aria-label="Interaction behavior">
            <option value="queue">Queue</option>
            <option value="guide">Guide</option>
          </select>
        </Row>
        <Row label="Automatically continue questions" hint="When enabled, Agent questions automatically continue after 5 minutes without an answer. When disabled, current and future questions wait for your response.">
          <SmallSwitch label="Automatically continue questions" checked={sw("auto_continue_questions", true)} onChange={(v) => void save({ auto_continue_questions: v })} />
        </Row>
        <Row label="Automatic plugin recommendations" hint="Let the agent find and recommend plugins in conversations. When off, you can still install plugins in Settings. Applies from your next message. Installation requires your confirmation.">
          <SmallSwitch label="Automatic plugin recommendations" checked={sw("plugin_recommendations", false)} onChange={(v) => void save({ plugin_recommendations: v })} />
        </Row>
      </PageCard>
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
  const [memSettings, saveMem] = useSettings();
  return (
    <>
      <div className="scope-pill-row">
        <span className="scope-pill"><IconMonitor /> This computer · User</span>
      </div>
      <PageCard>
        <Row label="Workspace Memory" hint="Save and reuse long-term context in workspaces. Applies to new sessions and may increase model requests and token costs.">
          <SmallSwitch label="Workspace Memory" checked={memSettings.workspace_memory !== false} onChange={(v) => void saveMem({ workspace_memory: v })} />
        </Row>
      </PageCard>
    <PageCard>
      {props.onOpenPaneTab && (
        <div className="settings-actions"><Button size="sm" variant="outline" onClick={() => props.onOpenPaneTab?.("files")}>Open in Files pane</Button></div>
      )}
      {note && <p className="muted">{note}</p>}
      {files.map((f) => (
        <div key={f.path} className="memory-file">
          <div className="mono">{f.path}</div>
          <pre className="tool-out">{f.content}</pre>
        </div>
      ))}
    </PageCard>
    </>
  );
}

const BUILTIN_SUBAGENTS = [
  {
    id: "general-purpose",
    name: "general-purpose",
    badge: "All tools",
    description: "General-purpose agent for researching complex questions, searching for code, and executing multi-step tasks.",
    instructions: "",
    allowWrite: true,
    iconClass: "builtin-general",
  },
  {
    id: "explore",
    name: "Explore",
    badge: "7 tools",
    description: "Read-only search agent for broad fan-out searches.",
    instructions: "You are Explore, a read-only search agent. Search broadly (list/read/grep/glob) and report findings with file references. Do not modify anything.",
    allowWrite: false,
    iconClass: "builtin-explore",
  },
];
function SubagentsPage(props: Props) {
  const [settings, save] = useSettings();
  const [q, setQ] = useState("");
  const [profile, setProfile] = useState("custom");
  const [prompt, setPrompt] = useState("");
  const [allowWrite, setAllowWrite] = useState(false);
  const [out, setOut] = useState("");
  const [busy, setBusy] = useState(false);
  const [showNew, setShowNew] = useState(false);
  const [newName, setNewName] = useState("");
  const [newInstructions, setNewInstructions] = useState("");
  const [newAllowWrite, setNewAllowWrite] = useState(false);
  const customProfiles: any[] = Array.isArray(settings.subagent_profiles) ? settings.subagent_profiles : [];
  const builtinModel = (id: string) => String(settings[`subagent_model_${id}`] ?? "");
  async function createProfile() {
    if (!newName.trim()) return;
    const next = [...customProfiles, { name: newName.trim(), instructions: newInstructions, allow_write: newAllowWrite }];
    await save({ subagent_profiles: next });
    setNewName(""); setNewInstructions(""); setNewAllowWrite(false); setShowNew(false);
    props.pushToast("Subagent saved");
  }
  async function deleteProfile(i: number) {
    await save({ subagent_profiles: customProfiles.filter((_, j) => j !== i) });
    if (profile === `custom:${i}`) setProfile("custom");
  }
  async function run() {
    if (!prompt.trim()) return;
    setBusy(true); setOut("");
    let instructions = "";
    let allow = allowWrite;
    let model: string | undefined;
    if (profile.startsWith("builtin:")) {
      const b = BUILTIN_SUBAGENTS.find((x) => x.id === profile.slice("builtin:".length));
      if (b) {
        instructions = b.instructions;
        allow = b.allowWrite;
        model = builtinModel(b.id) || undefined;
      }
    } else if (profile.startsWith("custom:")) {
      const c = customProfiles[Number(profile.slice("custom:".length))];
      if (c) { instructions = String(c.instructions ?? ""); allow = c.allow_write === true; }
    }
    const fullPrompt = instructions.trim() ? `${instructions.trim()}\n\nTask: ${prompt.trim()}` : prompt.trim();
    try {
      const r = await req("/api/subagents", { method: "POST", body: JSON.stringify({ prompt: fullPrompt, allow_write: allow, ...(model ? { model } : {}) }) });
      const o = r.outcome ?? r;
      setOut(`${String(o.summary ?? JSON.stringify(r)).slice(0, 4000)}${o.turns ? `\n\n(turns: ${o.turns})` : ""}`);
    } catch (e: any) { setOut(String(e?.message ?? e)); }
    setBusy(false);
  }
  const total = customProfiles.length + BUILTIN_SUBAGENTS.length;
  const matches = (s: string) => !q || s.toLowerCase().includes(q.toLowerCase());
  return (
    <>
      <div className="ext-head">
        <span className="scope-pill"><IconMonitor /> This computer · User</span>
        <span className="commands-count">Subagents <strong>{total}</strong></span>
        <span className="spacer" />
        <label className="settings-search ext-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search subagents…" aria-label="Search subagents" /></label>
      </div>
      <h2 className="settings-section-title">Installed <span className="muted">{customProfiles.length} items</span></h2>
      <div className="ext-actions-row">
        <span className="spacer" />
        <Button size="sm" className="provider-add-btn" onClick={() => setShowNew((v) => !v)}><IconPlus /> New</Button>
      </div>
      {showNew && (
        <PageCard>
          <Field label="Name"><input className="settings-input" value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="my-agent" /></Field>
          <Field label="System prompt instructions"><textarea className="settings-textarea" rows={4} value={newInstructions} onChange={(e) => setNewInstructions(e.target.value)} placeholder="You are a focused agent that…" /></Field>
          <label className="settings-inline-check"><input type="checkbox" checked={newAllowWrite} onChange={(e) => setNewAllowWrite(e.target.checked)} /> Allow writes (default subagents are read-only)</label>
          <div className="settings-actions"><Button disabled={!newName.trim()} onClick={() => void createProfile()}>Save subagent</Button></div>
        </PageCard>
      )}
      {customProfiles.length === 0 ? (
        <div className="settings-empty-box">
          <strong>No subagents found</strong>
          <p className="muted">Fill in the subagent name, tools, and system prompt, then save to return to the list.</p>
          <Button size="sm" className="provider-add-btn" onClick={() => setShowNew(true)}><IconPlus /> New</Button>
        </div>
      ) : (
        <PageCard>
          {customProfiles.map((c: any, i: number) => matches(`${c.name} ${c.instructions ?? ""}`) && (
            <div key={i} className="settings-row">
              <span><strong>{c.name}</strong> <Badge tone={c.allow_write ? "rust" : "ok"}>{c.allow_write ? "Writes allowed" : "Read-only"}</Badge> <span className="muted">{String(c.instructions ?? "").slice(0, 80)}</span></span>
              <span className="cu-inline">
                <Button size="sm" variant="outline" onClick={() => setProfile(`custom:${i}`)}>Run</Button>
                <Button size="sm" variant="ghost" onClick={() => void deleteProfile(i)}><IconTrash /></Button>
              </span>
            </div>
          ))}
        </PageCard>
      )}
      <h2 className="settings-section-title">Built-in subagents <span className="muted">{BUILTIN_SUBAGENTS.length} items</span></h2>
      <div className="ext-row-list">
        {BUILTIN_SUBAGENTS.filter((b) => matches(`${b.name} ${b.description}`)).map((b) => (
          <div key={b.id} className="ext-row-card">
            <span className={`ext-icon ${b.iconClass}`}><IconBot /></span>
            <span className="ext-row-text">
              <strong>{b.name} <span className="tool-badge">{b.badge}</span></strong>
              <small className="wrap-ok" title={b.description}>{b.description}</small>
            </span>
            <select
              className="settings-input subagent-model-select"
              value={builtinModel(b.id)}
              onChange={(e) => void save({ [`subagent_model_${b.id}`]: e.target.value })}
              aria-label={`Model for ${b.name}`}
              title="Model used when this subagent runs (Default = active provider model)"
            >
              <option value="">Default</option>
              <option value={props.model}>{props.model}</option>
              <option value="mock-1">mock-1</option>
            </select>
          </div>
        ))}
      </div>
      <PageCard>
        <h3 className="settings-card-title">Run a subagent</h3>
        <p className="muted">Subagents run an isolated agent task and return a summary. Built-in Explore is always read-only; custom agents use their saved write setting.</p>
        <Field label="Agent">
          <select className="settings-input" value={profile} onChange={(e) => setProfile(e.target.value)} aria-label="Subagent profile">
            <option value="custom">Custom prompt (no profile)</option>
            {BUILTIN_SUBAGENTS.map((b) => <option key={b.id} value={`builtin:${b.id}`}>{b.name}</option>)}
            {customProfiles.map((c: any, i: number) => <option key={i} value={`custom:${i}`}>{c.name}</option>)}
          </select>
        </Field>
        <Field label="Task prompt"><textarea className="settings-textarea" rows={4} value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="Investigate how X is implemented and summarize." /></Field>
        <label className="settings-inline-check"><input type="checkbox" checked={allowWrite} disabled={profile.startsWith("builtin:")} onChange={(e) => setAllowWrite(e.target.checked)} /> Allow writes</label>
        <div className="settings-actions"><Button disabled={busy || !prompt.trim()} onClick={() => void run()}>{busy ? "Running…" : "Run subagent"}</Button></div>
        {out && <pre className="tool-out settings-out">{out}</pre>}
      </PageCard>
    </>
  );
}

export { SLASH_COMMANDS } from "./slashCommands";
function CommandsPage(props: Props) {
  const [custom, setCustom] = useState<string[]>([]);
  const [q, setQ] = useState("");
  const load = useCallback(async () => {
    try {
      const r = await api.execTool("list_dir", { path: ".zcode/commands" });
      const entries: string[] = (r.result?.entries ?? []) as string[];
      setCustom(entries.filter((e) => e.endsWith(".md")).map((e) => e.replace(/\.md$/, "")));
    } catch { setCustom([]); }
  }, []);
  useEffect(() => { void load(); }, [load]);
  const [showCmdName, setShowCmdName] = useState(false);
  const [cmdName, setCmdName] = useState("");
  async function createCommand() {
    if (!cmdName.trim()) return;
    const slug = cmdName.trim().toLowerCase();
    if (!/^[a-z0-9][a-z0-9-]*$/.test(slug)) { props.pushToast("Invalid command name", "error"); return; }
    try {
      const cfg = ((await api.config()).config ?? {}) as Record<string, any>;
      const mode = String(cfg.permission_mode ?? "");
      if (mode !== "workspace_write" && mode !== "full") {
        props.pushToast("Creating a command file needs Auto-approve edits or Full access", "error");
        return;
      }
      await api.execTool("write_file", {
        path: `.zcode/commands/${slug}.md`,
        content: `# /${slug}\n\nDescribe what this command should do.\n\n$ARGUMENTS\n`,
      });
      props.pushToast(`Command /${slug} created`);
      setShowCmdName(false);
      setCmdName("");
      await load();
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "error"); }
  }
  const builtin = SLASH_COMMANDS.filter(([c, d]) => !q || c.toLowerCase().includes(q.toLowerCase()) || d.toLowerCase().includes(q.toLowerCase()));
  const customFiltered = custom.filter((c) => !q || c.toLowerCase().includes(q.toLowerCase()));
  const total = builtin.length + customFiltered.length;
  return (
    <>
      <div className="commands-head">
        <span className="scope-pill"><IconMonitor /> This computer · User</span>
        <span className="commands-count">Commands <strong>{total}</strong></span>
        <span className="spacer" />
        <label className="settings-search commands-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search commands…" aria-label="Search commands" /></label>
        <Button className="provider-add-btn" size="sm" onClick={() => setShowCmdName(true)}><IconPlus /> New</Button>
      </div>
      {showCmdName && (
        <form className="inline-form-row" onSubmit={(e) => { e.preventDefault(); void createCommand(); }}>
          <input autoFocus value={cmdName} onChange={(e) => setCmdName(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") setShowCmdName(false); }} placeholder="command-name (letters, digits, dashes)" aria-label="New command name" />
          <Button type="submit" size="sm" disabled={!cmdName.trim()}>Create command</Button>
          <Button type="button" size="sm" variant="ghost" onClick={() => setShowCmdName(false)}>Cancel</Button>
        </form>
      )}
      <h2 className="settings-section-title">Installed <span className="muted">{customFiltered.length}</span></h2>
      {customFiltered.length === 0 ? (
        <div className="commands-empty">
          <strong>No commands installed</strong>
          <p className="muted">Create a command or import one from an external agent.</p>
          <Button className="provider-add-btn" size="sm" onClick={() => setShowCmdName(true)}><IconPlus /> New</Button>
        </div>
      ) : (
        <PageCard>
          {customFiltered.map((c) => (
            <div key={c} className="settings-row"><span className="mono">/{c}</span><span className="muted mono">{`.zcode/commands/${c}.md`}</span></div>
          ))}
        </PageCard>
      )}
      <h2 className="settings-section-title">Built-in</h2>
      <PageCard>
        <p className="muted">Type a command in the composer and press Enter. Unknown <span className="mono">/commands</span> show help instead of being sent to the model.</p>
        {builtin.map(([cmd, desc]) => (
          <div key={cmd} className="settings-row"><span className="mono">{cmd}</span><span className="muted">{desc}</span></div>
        ))}
        {builtin.length === 0 && <p className="muted">No built-in commands match “{q}”.</p>}
      </PageCard>
    </>
  );
}

function HooksSettingsPage(props: PageProps) {
  const [settings, save] = useSettings();
  const [ext, setExt] = useState<any>(null);
  const [q, setQ] = useState("");
  const [out, setOut] = useState("");
  const [busyKey, setBusyKey] = useState("");
  const [showForm, setShowForm] = useState(false);
  const [event, setEvent] = useState("on_tool_call");
  const [commandText, setCommandText] = useState("");
  const load = useCallback(async () => {
    try { setExt((await req("/api/extensions")).extensions); } catch { /* offline */ }
  }, []);
  useEffect(() => { void load(); }, [load]);
  const userHooks: any[] = Array.isArray(settings.user_hooks) ? settings.user_hooks : [];
  const pluginHooks: { plugin: string; event: string; command: string[] }[] = [];
  for (const p of ext?.plugins ?? []) {
    for (const h of p.hooks ?? []) pluginHooks.push({ plugin: p.name, event: String(h.event ?? ""), command: (h.command ?? []).map(String) });
  }
  const total = userHooks.length + pluginHooks.length;
  const matches = (s: string) => !q || s.toLowerCase().includes(q.toLowerCase());
  async function runHook(plugin: string, ev: string) {
    const key = `${plugin}:${ev}`;
    setBusyKey(key); setOut("");
    try {
      const r = await req("/api/extensions/hooks/run", {
        method: "POST",
        body: JSON.stringify({ event: ev, plugin, input: { manual: true, source: "settings" } }),
      });
      setOut(JSON.stringify(r.results ?? r, null, 2));
    } catch (e: any) { setOut(String(e?.message ?? e)); }
    setBusyKey("");
  }
  async function addHook() {
    const command = commandText.trim().split(/\s+/).filter(Boolean);
    if (!command.length) return;
    const next = [...userHooks, { event, command }];
    await save({ user_hooks: next });
    setCommandText("");
    setShowForm(false);
    props.pushToast("Hook saved (runs in agent turns)");
  }
  async function deleteUserHook(i: number) {
    await save({ user_hooks: userHooks.filter((_, j) => j !== i) });
  }
  return (
    <>
      <div className="ext-head">
        <span className="scope-pill"><IconMonitor /> This computer · User</span>
        <span className="commands-count">Hooks <strong>{total}</strong></span>
        <span className="spacer" />
        <label className="settings-search ext-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search hooks…" aria-label="Search hooks" /></label>
      </div>
      <h2 className="settings-section-title">Installed <span className="muted">{total}</span></h2>
      <div className="ext-actions-row">
        <span className="spacer" />
        <Button variant="ghost" size="icon" title="Refresh" aria-label="Refresh hooks" onClick={() => void load()}><IconRefresh /></Button>
        <Button size="sm" className="provider-add-btn" onClick={() => setShowForm((v) => !v)}><IconPlus /> New</Button>
      </div>
      {showForm && (
        <PageCard>
          <p className="muted">User hooks run alongside plugin hooks. <span className="mono">on_tool_call</span> hooks fire before each tool execution (non-zero exit vetoes the call); <span className="mono">on_turn_start</span> fires at the start of every turn. Input arrives as JSON in <span className="mono">ZCODE_HOOK_INPUT</span>.</p>
          <Field label="Event">
            <select className="settings-input" value={event} onChange={(e) => setEvent(e.target.value)}>
              <option value="on_tool_call">on_tool_call</option>
              <option value="on_turn_start">on_turn_start</option>
            </select>
          </Field>
          <Field label="Command (argv, space separated — no shell)">
            <input className="settings-input" value={commandText} onChange={(e) => setCommandText(e.target.value)} placeholder="python hook.py" />
          </Field>
          <div className="settings-actions"><Button disabled={!commandText.trim()} onClick={() => void addHook()}>Add hook</Button></div>
        </PageCard>
      )}
      {total === 0 ? (
        <div className="settings-empty-box">
          <strong>No hooks installed</strong>
          <p className="muted">Create a hook to run commands during task lifecycle events.</p>
          <Button size="sm" className="provider-add-btn" onClick={() => setShowForm(true)}><IconPlus /> New hook</Button>
        </div>
      ) : (
        <PageCard>
          {userHooks.map((h: any, i: number) => matches(`settings ${h.event} ${(h.command ?? []).join(" ")}`) && (
            <div key={`u-${i}`} className="settings-row">
              <span><strong>settings</strong> <Badge tone="ok">{h.event}</Badge> <span className="mono muted">{(h.command ?? []).join(" ")}</span></span>
              <span className="cu-inline">
                <Button size="sm" variant="outline" disabled={busyKey === `settings:${h.event}`} onClick={() => void runHook("settings", h.event)}>{busyKey === `settings:${h.event}` ? "Running…" : "Run now"}</Button>
                <Button size="sm" variant="ghost" onClick={() => void deleteUserHook(i)}><IconTrash /></Button>
              </span>
            </div>
          ))}
          {pluginHooks.filter((h) => matches(`${h.plugin} ${h.event} ${h.command.join(" ")}`)).map((h) => (
            <div key={`${h.plugin}-${h.event}-${h.command.join(" ")}`} className="settings-row">
              <span><strong>{h.plugin}</strong> <Badge tone="ok">{h.event}</Badge> <span className="mono muted">{h.command.join(" ")}</span></span>
              <Button size="sm" variant="outline" disabled={busyKey === `${h.plugin}:${h.event}`} onClick={() => void runHook(h.plugin, h.event)}>{busyKey === `${h.plugin}:${h.event}` ? "Running…" : "Run now"}</Button>
            </div>
          ))}
        </PageCard>
      )}
      {(ext?.diagnostics ?? []).map((d: string, i: number) => <p key={i} className="muted">⚠ {d}</p>)}
      {out && <pre className="tool-out settings-out">{out}</pre>}
      {void props}
    </>
  );
}

type PageProps = Props & { goPage: (p: SettingsPage) => void };

function useExtCounts(): { plugins: number; mcp: number | null; skills: number | null } {
  const [counts, setCounts] = useState<{ plugins: number; mcp: number | null; skills: number | null }>({ plugins: 0, mcp: null, skills: null });
  useEffect(() => {
    void (async () => {
      try {
        const r = await req("/api/extensions");
        setCounts((c) => ({ ...c, plugins: (r.extensions?.plugins ?? []).length, skills: (r.extensions?.skills ?? []).length }));
      } catch { /* offline */ }
      try {
        const r = await req("/api/mcp/servers");
        setCounts((c) => ({ ...c, mcp: (r.servers ?? []).length }));
      } catch { /* offline */ }
    })();
  }, []);
  return counts;
}

function ScopeTabs({ active, counts, goPage }: { active: "plugins" | "mcp" | "skills" | "hooks" | "commands"; counts: { plugins: number; mcp: number | null; skills: number | null }; goPage: (p: SettingsPage) => void }) {
  const tab = (id: "plugins" | "mcp" | "skills", label: string, count: number | null) => (
    <button type="button" key={id} className={`seg-tab ${active === id ? "active" : ""}`} onClick={() => goPage(id)} aria-pressed={active === id}>
      {label} <span className="muted">{count ?? "—"}</span>
    </button>
  );
  return (
    <>
      <span className="scope-pill"><IconMonitor /> This computer · User</span>
      <span className="seg-tabs">
        {tab("plugins", "Plugins", counts.plugins)}
        {tab("mcp", "MCP", counts.mcp)}
        {tab("skills", "Skills", counts.skills)}
      </span>
    </>
  );
}

function PluginsSettingsPage(props: PageProps) {
  const counts = useExtCounts();
  const [q, setQ] = useState("");
  const [refreshKey, setRefreshKey] = useState(0);
  return (
    <>
      <div className="ext-head">
        <ScopeTabs active="plugins" counts={counts} goPage={props.goPage} />
        <span className="spacer" />
        <label className="settings-search ext-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search plugins…" aria-label="Search plugins" /></label>
      </div>
      <h2 className="settings-section-title">Installed <span className="muted">{counts.plugins}</span></h2>
      <div className="ext-actions-row">
        <span className="spacer" />
        <Button variant="ghost" size="icon" title="Refresh" aria-label="Refresh plugins" onClick={() => setRefreshKey((k) => k + 1)}><IconRefresh /></Button>
        <Button variant="outline" size="sm" onClick={() => document.getElementById("plugin-install-source")?.focus()}>Browse plugin marketplace</Button>
        <DropdownMenu>
          <DropdownMenuTrigger asChild><Button size="sm" variant="primary" className="provider-add-btn">Add <IconChevronDown /></Button></DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem onSelect={() => document.getElementById("plugin-install-source")?.focus()}>Install from local folder…</DropdownMenuItem>
            <DropdownMenuItem onSelect={() => setRefreshKey((k) => k + 1)}>Reload extensions</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <ExtensionsPanel key={refreshKey} section="plugins" query={q} variant="settings" />
    </>
  );
}

function SkillsSettingsPage(props: PageProps) {
  const counts = useExtCounts();
  const [q, setQ] = useState("");
  const [refreshKey, setRefreshKey] = useState(0);
  const [source, setSource] = useState("");
  const [msg, setMsg] = useState("");
  async function install() {
    if (!source.trim()) return;
    try {
      const r = await req("/api/extensions/install-skill", { method: "POST", body: JSON.stringify({ source: source.trim() }) });
      setMsg(`installed skill ${r.installed} -> ${r.path}`);
      setSource("");
      setRefreshKey((k) => k + 1);
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  return (
    <>
      <div className="ext-head">
        <ScopeTabs active="skills" counts={counts} goPage={props.goPage} />
        <span className="spacer" />
        <label className="settings-search ext-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search skills…" aria-label="Search skills" /></label>
      </div>
      <h2 className="settings-section-title">Installed <span className="muted">{counts.skills ?? "—"}</span></h2>
      <div className="ext-actions-row">
        <span className="spacer" />
        <DropdownMenu>
          <DropdownMenuTrigger asChild><button type="button" className="icon-btn" aria-label="More actions"><IconMore /></button></DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem onSelect={() => setRefreshKey((k) => k + 1)}>Reload extensions</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <Button variant="ghost" size="icon" title="Refresh" aria-label="Refresh skills" onClick={() => setRefreshKey((k) => k + 1)}><IconRefresh /></Button>
        <Button size="sm" className="provider-add-btn" onClick={() => document.getElementById("skill-install-source")?.focus()}><IconPlus /> New</Button>
      </div>
      <ExtensionsPanel key={refreshKey} section="skills" query={q} variant="settings" />
      <PageCard>
        <Field label="Install a skill from a local folder (must contain SKILL.md)">
          <span className="cu-inline">
            <input id="skill-install-source" className="settings-input" value={source} onChange={(e) => setSource(e.target.value)} placeholder="C:\path\to\skill or ./my-skill" />
            <Button size="sm" disabled={!source.trim()} onClick={() => void install()}>Install skill</Button>
          </span>
        </Field>
        {msg && <p className="muted wrap-any">{msg}</p>}
      </PageCard>
      {void props}
    </>
  );
}

function McpSettingsPage(props: PageProps) {
  const counts = useExtCounts();
  const [q, setQ] = useState("");
  const [servers, setServers] = useState<any[]>([]);
  const [showForm, setShowForm] = useState(false);
  const [name, setName] = useState("");
  const [command, setCommand] = useState("");
  const [argsText, setArgsText] = useState("");
  const [url, setUrl] = useState("");
  const [msg, setMsg] = useState("");
  const fileRef = useRef<HTMLInputElement>(null);
  const load = useCallback(async () => {
    try { setServers((await req("/api/mcp/servers")).servers ?? []); } catch { /* offline */ }
  }, []);
  useEffect(() => { void load(); }, [load]);
  async function add() {
    try {
      const body: any = url.trim()
        ? { name, transport: "http", url: url.trim(), enabled: true }
        : { name, command, args: argsText.split(/\s+/).filter(Boolean), env: {}, enabled: true };
      await req("/api/mcp/servers", { method: "POST", body: JSON.stringify(body) });
      setName(""); setCommand(""); setArgsText(""); setUrl(""); setShowForm(false);
      setMsg("MCP server saved");
      await load();
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  async function toggle(s: any) {
    await req(`/api/mcp/servers/${encodeURIComponent(s.name)}/enabled`, { method: "POST", body: JSON.stringify({ enabled: !s.enabled }) }).catch(() => {});
    await load();
  }
  async function remove(s: any) {
    await req(`/api/mcp/servers/${encodeURIComponent(s.name)}`, { method: "DELETE" }).catch(() => {});
    await load();
  }
  async function discover() {
    try {
      const r = await req("/api/mcp/discover");
      setMsg(`discovered ${r.tools?.length ?? 0} tools` + (r.diagnostics?.length ? ` · ${r.diagnostics.join("; ")}` : ""));
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  async function importFile(file: File) {
    try {
      const parsed = JSON.parse(await file.text());
      const entries: [string, any][] = Array.isArray(parsed)
        ? parsed.map((c: any) => [String(c.name ?? "server"), c])
        : Object.entries(parsed.mcpServers ?? parsed ?? {});
      let ok = 0;
      for (const [n, cfg] of entries) {
        try {
          await req("/api/mcp/servers", {
            method: "POST",
            body: JSON.stringify({
              name: n,
              command: String(cfg.command ?? ""),
              transport: cfg.url ? "http" : "stdio",
              url: cfg.url ?? undefined,
              headers: cfg.headers ?? {},
              args: Array.isArray(cfg.args) ? cfg.args : [],
              env: cfg.env ?? {},
              enabled: cfg.enabled !== false,
            }),
          });
          ok += 1;
        } catch { /* skip bad entries */ }
      }
      setMsg(`Imported ${ok} MCP server(s)`);
      await load();
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  const filtered = servers.filter((s) => !q || String(s.name).toLowerCase().includes(q.toLowerCase()));
  return (
    <>
      <div className="ext-head">
        <ScopeTabs active="mcp" counts={counts} goPage={props.goPage} />
        <span className="spacer" />
        <label className="settings-search ext-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search MCP servers…" aria-label="Search MCP servers" /></label>
      </div>
      <h2 className="settings-section-title">Installed <span className="muted">{filtered.length}</span></h2>
      <div className="ext-actions-row">
        <span className="spacer" />
        <DropdownMenu>
          <DropdownMenuTrigger asChild><button type="button" className="icon-btn" aria-label="More actions"><IconMore /></button></DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuItem onSelect={() => void discover()}>Discover tools</DropdownMenuItem>
            <DropdownMenuItem onSelect={() => void load()}>Refresh</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <Button variant="ghost" size="icon" title="Refresh" aria-label="Refresh MCP servers" onClick={() => void load()}><IconRefresh /></Button>
        <Button size="sm" className="provider-add-btn" onClick={() => setShowForm((v) => !v)}><IconPlus /> New</Button>
      </div>
      {showForm && (
        <PageCard>
          <Field label="Name"><input className="settings-input" value={name} onChange={(e) => setName(e.target.value)} placeholder="filesystem" /></Field>
          <Field label="Command (stdio)"><input className="settings-input" value={command} onChange={(e) => setCommand(e.target.value)} placeholder="npx" /></Field>
          <Field label="Args (space separated)"><input className="settings-input" value={argsText} onChange={(e) => setArgsText(e.target.value)} placeholder="-y @modelcontextprotocol/server-filesystem ." /></Field>
          <Field label="Or HTTP URL (Streamable HTTP)"><input className="settings-input" value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://example.com/mcp" /></Field>
          <div className="settings-actions"><Button disabled={!name.trim() || (!command.trim() && !url.trim())} onClick={() => void add()}>Add server</Button></div>
        </PageCard>
      )}
      {filtered.length === 0 ? (
        <div className="settings-empty-box">
          <strong>No MCP servers installed</strong>
          <p className="muted">Add a server manually or import an existing configuration.</p>
          <span className="cu-inline">
            <Button size="sm" className="provider-add-btn" onClick={() => setShowForm(true)}><IconPlus /> New MCP server</Button>
            <Button size="sm" variant="outline" onClick={() => fileRef.current?.click()}>Import</Button>
          </span>
          <input ref={fileRef} type="file" accept="application/json,.json" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f) void importFile(f); e.target.value = ""; }} />
        </div>
      ) : (
        filtered.map((s) => (
          <div key={s.name} className="mcp-row-card">
            <span className="mcp-row-icon"><IconWrench />{s.connected ? <span className="mcp-dot on" /> : <span className={`mcp-dot ${s.enabled ? "err" : ""}`} />}</span>
            <span className="mcp-row-text">
              <strong>{s.name}</strong>
              <small>{s.connected ? "Connected and available." : s.enabled ? `${s.transport === "http" ? s.url ?? "http" : s.command ?? ""} — not connected yet (tools discover on first agent turn).` : "Disabled."}</small>
            </span>
            <span className="cu-inline">
              <Button size="sm" variant="outline" onClick={() => void toggle(s)}>{s.enabled ? "disable" : "enable"}</Button>
              <Button size="sm" variant="ghost" onClick={() => void remove(s)}><IconTrash /></Button>
            </span>
          </div>
        ))
      )}
      {msg && <p className="muted">{msg}</p>}
      {void props}
    </>
  );
}

function SyncPage(props: Props) {
  const { confirm, dialog: confirmDialog } = useConfirmDialog();
  const [dataDir, setDataDir] = useState("");
  const [hosts, setHosts] = useState<any[]>([]);
  const [backups, setBackups] = useState<any[]>([]);
  const fileRef = useRef<HTMLInputElement>(null);
  const loadHosts = useCallback(async () => {
    try { setHosts((await req("/api/remote/hosts")).hosts ?? []); } catch { /* offline */ }
  }, []);
  useEffect(() => {
    void loadHosts();
    void (async () => {
      try { setBackups((await req("/api/backups")).backups ?? []); } catch { /* offline */ }
    })();
    void (async () => {
      try {
        const cfg = (await api.config()).config ?? {};
        setDataDir(String(cfg.data_dir ?? ""));
      } catch { /* ignore */ }
    })();
  }, [loadHosts]);
  // Migration bundles must never carry secrets: API keys live in the OS
  // keyring (never exported), and secret-looking settings fields plus MCP
  // server env values are stripped before writing the file.
  function sanitizeSettings(v: any): any {
    if (Array.isArray(v)) return v.map(sanitizeSettings);
    if (v && typeof v === "object") {
      const out: Record<string, any> = {};
      for (const [k, val] of Object.entries(v)) {
        if (/key|token|secret|password|credential/i.test(k)) continue;
        out[k] = val;
      }
      if (Array.isArray(out.mcp_servers)) {
        out.mcp_servers = out.mcp_servers.map((s: any) => (s && typeof s === "object" ? { ...s, env: Object.fromEntries(Object.keys(s.env ?? {}).map((ek) => [ek, ""])) } : s));
      }
      return out;
    }
    return v;
  }
  async function exportAll() {
    try {
      const list = (await api.sessions()).sessions ?? [];
      const full: any[] = [];
      for (const s of list.slice(0, 100)) {
        try { full.push((await api.getSession(s.id)).session); } catch { /* skip */ }
      }
      let settings: any = null;
      let profiles: any[] = [];
      try { settings = sanitizeSettings(((await api.settings()).settings ?? {}) as any); } catch { /* ignore */ }
      try {
        const pf = (await req("/api/profiles")).profiles ?? [];
        profiles = pf.map((p: any) => ({ name: p.name, kind: p.kind, model: p.model, base_url: p.base_url ?? "" }));
      } catch { /* ignore */ }
      let boards: any[] = [];
      try {
        const bl = (await req("/api/whiteboards")).boards ?? [];
        for (const b of bl.slice(0, 20)) {
          try { boards.push(await req(`/api/whiteboards/${encodeURIComponent(b.name)}`)); } catch { /* skip */ }
        }
      } catch { /* ignore */ }
      const bundle: Record<string, any> = { exported_at: new Date().toISOString(), format: 2, sessions: full };
      if (settings) bundle.settings = settings;
      if (profiles.length) bundle.profiles = profiles;
      if (boards.length) bundle.whiteboards = boards;
      const blob = new Blob([JSON.stringify(bundle, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url; a.download = "zcode-rust-data.json"; a.click();
      URL.revokeObjectURL(url);
      props.pushToast(`Exported ${full.length} conversations${settings ? " + settings" : ""}${profiles.length ? ` + ${profiles.length} profiles` : ""}${boards.length ? ` + ${boards.length} whiteboards` : ""} (secrets excluded)`);
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "error"); }
  }
  async function importFile(file: File) {
    try {
      const parsed = JSON.parse(await file.text());
      const parts: string[] = [];
      if (parsed && typeof parsed === "object" && parsed.settings && typeof parsed.settings === "object") {
        await api.saveSettings(sanitizeSettings(parsed.settings));
        parts.push("settings applied");
      }
      if (Array.isArray(parsed?.profiles)) {
        let added = 0;
        for (const p of parsed.profiles) {
          if (!p?.name) continue;
          try { await req("/api/profiles", { method: "POST", body: JSON.stringify({ name: String(p.name), kind: String(p.kind ?? "openai"), model: String(p.model ?? ""), base_url: String(p.base_url ?? "") }) }); added++; } catch { /* duplicate or invalid: skip */ }
        }
        if (added) parts.push(`${added} profiles`);
      }
      if (Array.isArray(parsed?.whiteboards)) {
        let added = 0;
        for (const b of parsed.whiteboards) {
          if (!b?.name) continue;
          try { await req("/api/whiteboards", { method: "POST", body: JSON.stringify({ name: String(b.name), strokes: Array.isArray(b.strokes) ? b.strokes : [] }) }); added++; } catch { /* skip */ }
        }
        if (added) parts.push(`${added} whiteboards`);
      }
      const sessions = (parsed as any).sessions ?? parsed;
      if (Array.isArray(sessions) && sessions.length) {
        const r = await req("/api/sessions/import", { method: "POST", body: JSON.stringify({ sessions }) });
        parts.push(`imported ${r.imported} conversations${r.skipped ? ` (${r.skipped} skipped)` : ""}`);
      }
      props.pushToast(parts.length ? `Imported: ${parts.join(", ")}` : "Nothing importable in that file", parts.length ? undefined : "error");
      props.onAfterDataChange?.();
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "error"); }
  }
  const [showConnect, setShowConnect] = useState(false);
  const [connectName, setConnectName] = useState("This PC");
  async function connectDevice() {
    if (!connectName.trim()) return;
    try {
      await req("/api/remote/hosts", { method: "POST", body: JSON.stringify({ name: connectName.trim(), workspace: props.workspacePath }) });
      props.pushToast("Remote device connected");
      setShowConnect(false);
      await loadHosts();
    } catch (e: any) { props.pushToast(String(e?.message ?? e), "error"); }
  }
  return (
    <>
      <div className="ext-actions-row">
        <span className="spacer" />
        <Button variant="ghost" size="sm" onClick={() => void exportAll()}><IconMigrate /> Migrate data</Button>
      </div>
      {hosts.length === 0 ? (
        <div className="settings-empty-box">
          <IconDevice className="empty-box-icon" />
          <strong>No connected devices</strong>
          <p className="muted">Connect an SSH, WSL, or Docker device to push this device's configuration to its ~/.zcode directory.</p>
          {showConnect ? (
            <form className="inline-form-row" onSubmit={(e) => { e.preventDefault(); void connectDevice(); }}>
              <input autoFocus value={connectName} onChange={(e) => setConnectName(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") setShowConnect(false); }} placeholder="Remote device name (host running Zcode-Rust)" aria-label="Remote device name" />
              <Button type="submit" size="sm" disabled={!connectName.trim()}>Connect</Button>
              <Button type="button" size="sm" variant="ghost" onClick={() => setShowConnect(false)}>Cancel</Button>
            </form>
          ) : (
            <Button size="sm" className="provider-add-btn" onClick={() => setShowConnect(true)}>Connect remote device</Button>
          )}
        </div>
      ) : (
        <PageCard>
          {hosts.map((h) => (
            <div key={h.id} className="settings-row">
              <span><strong>{h.name}</strong> <span className="muted mono">{cleanPath(h.workspace ?? "")}</span> · active {h.last_heartbeat ? relTime(h.last_heartbeat) : "never"}</span>
            </div>
          ))}
        </PageCard>
      )}
      <PageCard>
        <div className="honest-card">
          <IconDatabase />
          <div>
            <strong>Local-first storage</strong>
            <p className="muted">Sessions, settings, profiles, and approvals live in a local SQLite database{dataDir ? <> at <span className="mono wrap-any">{cleanPath(dataDir)}</span></> : ""}. There is no cloud sync account in the Rust build; Migrate data (top right) exports conversations + settings + profiles as one bundle (secrets and MCP env values are stripped — API keys stay in your OS keyring) for backup or moving between machines.</p>
          </div>
        </div>
        <div className="settings-actions">
          <Button variant="outline" onClick={() => fileRef.current?.click()}>Import data…</Button>
          <input ref={fileRef} type="file" accept="application/json,.json" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f) void importFile(f); e.target.value = ""; }} />
        </div>
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">Database backups</h3>
        <p className="muted">Automatic snapshots are taken before schema migrations (kept alongside the database). Restoring parks the current database first and applies on next launch.</p>
        {backups.length === 0 ? (
          <p className="muted">No snapshots yet.</p>
        ) : backups.map((b: any) => (
          <div key={b.name} className="settings-row">
            <span className="mono wrap-any">{b.name} <span className="muted">· {Math.round((b.size ?? 0) / 1024)} KB · {relTime((b.modified_at ?? 0) * 1000)}</span></span>
            <Button size="sm" variant="outline" onClick={async () => {
              if (!(await confirm({ title: "Restore database backup?", description: `Restore ${b.name}? The current database is parked first; restart Zcode-Rust to apply.`, confirmLabel: "Restore backup", destructive: true }))) return;
              try {
                await req(`/api/backups/${encodeURIComponent(b.name)}/restore`, { method: "POST" });
                props.pushToast("Restore queued — restart Zcode-Rust to apply");
              } catch (e: any) { props.pushToast(String(e?.message ?? e), "error"); }
            }}>Restore</Button>
          </div>
        ))}
      </PageCard>
      {confirmDialog}
    </>
  );
}

function fmtCompact(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1).replace(/\.0$/, "")}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1).replace(/\.0$/, "")}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1).replace(/\.0$/, "")}K`;
  return String(Math.round(n));
}
function Segmented<T extends string>({ options, value, onChange }: { options: [T, string][]; value: T; onChange: (v: T) => void }) {
  return (
    <span className="segmented">
      {options.map(([v, label]) => (
        <button key={v} type="button" className={value === v ? "active" : ""} aria-pressed={value === v} onClick={() => onChange(v)}>{label}</button>
      ))}
    </span>
  );
}
const MODEL_COLORS = ["#4099ff", "#46bf72", "#ff8a30", "#a888f2", "#42c8c8", "#e5e5e5"];
function dayKey(ts: number): string { return new Date(ts).toISOString().slice(0, 10); }
function fmtDurationMs(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  return `${Math.floor(m / 60)} h ${m % 60} m`;
}

function UsagePage() {
  type Mode = "daily" | "weekly" | "cumulative";
  const [agg, setAgg] = useState<any>(null);
  const [error, setError] = useState("");
  const [mode, setMode] = useState<Mode>("daily");
  const [trendRange, setTrendRange] = useState<"7" | "30">("7");
  useEffect(() => {
    void (async () => {
      try {
        const list = (await api.sessions()).sessions ?? [];
        let prompt = 0, completion = 0, total = 0, messages = 0, longestMs = 0;
        const byModel = new Map<string, number>();
        const byDay = new Map<string, number>();
        const byDayModel = new Map<string, Map<string, number>>();
        for (const s of list.slice(0, 100)) {
          try {
            const full: any = (await api.getSession(s.id)).session;
            const u = full.total_usage ?? { prompt_tokens: 0, completion_tokens: 0, total_tokens: 0 };
            const msgs: any[] = full.messages ?? [];
            messages += msgs.length;
            // Fall back to per-message usage when the session aggregate is unset.
            let mPrompt = 0, mCompletion = 0, mTotal = 0;
            for (const m of msgs) {
              const mu = m.usage;
              if (mu) {
                mPrompt += Number(mu.prompt_tokens ?? 0);
                mCompletion += Number(mu.completion_tokens ?? 0);
                mTotal += Number(mu.total_tokens ?? (Number(mu.prompt_tokens ?? 0) + Number(mu.completion_tokens ?? 0)));
              }
            }
            const tt = Math.max(Number(u.total_tokens ?? 0), mTotal);
            prompt += Math.max(Number(u.prompt_tokens ?? 0), mPrompt);
            completion += Math.max(Number(u.completion_tokens ?? 0), mCompletion);
            total += tt;
            const stamps = msgs.map((m) => Number(m.created_at ?? 0)).filter((x) => x > 0);
            if (stamps.length > 1) longestMs = Math.max(longestMs, Math.max(...stamps) - Math.min(...stamps));
            const model = String(full.model ?? "unknown");
            byModel.set(model, (byModel.get(model) ?? 0) + tt);
            const day = dayKey(s.updated_at);
            byDay.set(day, (byDay.get(day) ?? 0) + tt);
            if (!byDayModel.has(day)) byDayModel.set(day, new Map());
            const dm = byDayModel.get(day)!;
            dm.set(model, (dm.get(model) ?? 0) + tt);
          } catch { /* skip */ }
        }
        const dayEntries = [...byDay.entries()].sort((a, b) => a[0].localeCompare(b[0])) as [string, number][];
        const peak = dayEntries.reduce((mx, d) => Math.max(mx, d[1]), 0);
        const activeDays = dayEntries.filter((d) => d[1] > 0).map((d) => d[0]);
        let longestStreak = 0;
        {
          let run = 0; let prev = "";
          for (const d of activeDays) {
            run = prev && (Date.parse(d) - Date.parse(prev)) === 86_400_000 ? run + 1 : 1;
            longestStreak = Math.max(longestStreak, run);
            prev = d;
          }
        }
        let currentStreak = 0;
        {
          const set = new Set(activeDays);
          let cursor = new Date();
          if (!set.has(dayKey(cursor.getTime()))) cursor = new Date(cursor.getTime() - 86_400_000);
          while (set.has(dayKey(cursor.getTime()))) { currentStreak++; cursor = new Date(cursor.getTime() - 86_400_000); }
        }
        setAgg({
          tasks: list.length, prompt, completion, total, messages, peak, longestMs, currentStreak, longestStreak,
          byModel: [...byModel.entries()].sort((a, b) => b[1] - a[1]),
          byDay: dayEntries,
          byDayModel,
        });
      } catch (e: any) { setError(String(e?.message ?? e)); }
    })();
  }, []);
  if (error) return <PageCard><p className="error-text">{error}</p></PageCard>;
  if (!agg) return <PageCard><p className="muted">Computing usage…</p></PageCard>;

  // Heatmap: 26 weeks ending today (Sunday-start columns).
  const today = new Date(); today.setHours(0, 0, 0, 0);
  const startSunday = new Date(today.getTime() - (51 * 7 + today.getDay()) * 86_400_000);
  const weeks: { day: string; v: number }[][] = [];
  for (let w = 0; w < 52; w++) {
    const col: { day: string; v: number }[] = [];
    for (let d = 0; d < 7; d++) {
      const dt = new Date(startSunday.getTime() + (w * 7 + d) * 86_400_000);
      const key = dayKey(dt.getTime());
      let v = agg.byDay.find((x: any) => x[0] === key)?.[1] ?? 0;
      if (mode === "weekly") {
        v = 0;
        for (let k = 0; k < 7; k++) {
          const dk = dayKey(new Date(dt.getTime() + (k - d) * 86_400_000).getTime());
          v += agg.byDay.find((x: any) => x[0] === dk)?.[1] ?? 0;
        }
      }
      col.push({ day: key, v });
    }
    weeks.push(col);
  }
  const hmMax = Math.max(1, ...weeks.flat().map((c) => c.v));
  const hmColor = (v: number) => {
    if (v <= 0) return "var(--hm0)";
    const r = v / hmMax;
    return r < 0.2 ? "rgba(64,153,255,.3)" : r < 0.45 ? "rgba(64,153,255,.55)" : r < 0.75 ? "rgba(64,153,255,.8)" : "#4099ff";
  };
  const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

  // Trend (cumulative per model over the selected range).
  const rangeDays = trendRange === "7" ? 7 : 30;
  const trendDays: string[] = [];
  for (let i = rangeDays - 1; i >= 0; i--) trendDays.push(dayKey(today.getTime() - i * 86_400_000));
  const topModels: string[] = agg.byModel.slice(0, 3).map((m: any) => m[0]);
  const cumulative = (model: string) => {
    let acc = 0;
    const base = [...agg.byDayModel.entries()].filter(([d]: any) => d < trendDays[0]).reduce((sum: number, [d, m]: any) => sum + Number(m.get(model) ?? 0), 0);
    acc = base;
    return trendDays.map((d) => { acc += Number(agg.byDayModel.get(d)?.get(model) ?? 0); return acc; });
  };
  const series = topModels.map((m, i) => ({ model: m, color: MODEL_COLORS[i % MODEL_COLORS.length], pts: cumulative(m) }));
  const maxY = Math.max(1, ...series.flatMap((s: any) => s.pts));
  const W = 640, H = 190, padL = 10, padR = 10, padT = 12, padB = 26;
  const xy = (idx: number, val: number): [number, number] => [
    padL + (idx / Math.max(1, trendDays.length - 1)) * (W - padL - padR),
    padT + (1 - val / maxY) * (H - padT - padB),
  ];
  const fmtDay = (key: string) => new Date(`${key}T00:00:00`).toLocaleDateString([], { month: "short", day: "numeric" });

  // Donut.
  const donutTotal = Math.max(1, agg.total);
  const R = 54, CIRC = 2 * Math.PI * R;
  let donutAcc = 0;
  const donutSegs = agg.byModel.map((m: any, i: number) => {
    const frac = Number(m[1]) / donutTotal;
    const seg = { model: m[0], value: Number(m[1]), frac, color: MODEL_COLORS[i % MODEL_COLORS.length], dash: frac * CIRC, offset: -donutAcc * CIRC };
    donutAcc += frac;
    return seg;
  });

  return (
    <>
      <div className="usage-strip">
        {[
          [fmtCompact(agg.total), "Total tokens"],
          [fmtCompact(agg.peak), "Peak tokens"],
          [agg.longestMs > 0 ? fmtDurationMs(agg.longestMs) : "—", "Longest session"],
          [`${agg.currentStreak} d`, "Current streak"],
          [`${agg.longestStreak} d`, "Longest streak"],
        ].map(([v, label]) => (
          <div key={label} className="usage-strip-stat"><span>{v}</span><small>{label}</small></div>
        ))}
      </div>
      <PageCard>
        <div className="settings-card-head">
          <h3 className="settings-card-title">Token activity</h3>
          <Segmented options={[["daily", "Daily"], ["weekly", "Weekly"], ["cumulative", "Cumulative"]]} value={mode} onChange={setMode} />
        </div>
        {mode === "cumulative" ? (
          <svg viewBox={`0 0 ${W} 150`} className="trend-svg" role="img" aria-label="Cumulative tokens">
            {(() => {
              let acc = 0;
              const days = weeks.flat().map((c) => c.day);
              const vals = days.map((d) => { acc += Number(agg.byDay.find((x: any) => x[0] === d)?.[1] ?? 0); return { d, acc }; });
              const mx = Math.max(1, vals[vals.length - 1]?.acc ?? 1);
              const pts = vals.map((v, i) => `${padL + (i / Math.max(1, vals.length - 1)) * (W - padL - padR)},${10 + (1 - v.acc / mx) * 110}`).join(" ");
              return <polyline points={pts} fill="none" stroke="#4099ff" strokeWidth="2" />;
            })()}
          </svg>
        ) : (
          <>
            <div className="heatmap" role="img" aria-label="Token activity heatmap">
              {weeks.map((col, wi) => (
                <div key={wi} className="hm-col">
                  {col.map((c) => <span key={c.day} className="hm-cell" title={`${c.day}: ${c.v.toLocaleString()} tokens`} style={{ background: hmColor(c.v) }} />)}
                </div>
              ))}
            </div>
            <div className="hm-months">{months.map((m) => <span key={m}>{m}</span>)}</div>
          </>
        )}
      </PageCard>
      <div className="settings-card-head">
        <h3 className="settings-section-title">Time range</h3>
        <Segmented options={[["7", "Last 7 days"], ["30", "Last 30 days"]]} value={trendRange} onChange={setTrendRange} />
      </div>
      <PageCard>
        <h3 className="settings-card-title">Daily token trend chart</h3>
        <div className="trend-legend">
          {series.map((s: any) => (
            <span key={s.model}><span className="legend-dot" style={{ background: s.color }} /> {s.model}</span>
          ))}
        </div>
        {series.length === 0 && <p className="muted">No usage in this range yet.</p>}
        {series.length > 0 && (
          <svg viewBox={`0 0 ${W} ${H}`} className="trend-svg" role="img" aria-label="Daily token trend">
            {[0.25, 0.5, 0.75, 1].map((f) => (
              <line key={f} x1={padL} x2={W - padR} y1={padT + (1 - f) * (H - padT - padB)} y2={padT + (1 - f) * (H - padT - padB)} stroke="var(--border)" strokeDasharray="2 4" />
            ))}
            {series.map((s: any) => (
              <polyline key={s.model} points={s.pts.map((v: number, i: number) => xy(i, v).join(",")).join(" ")} fill="none" stroke={s.color} strokeWidth="2" />
            ))}
            <text x={padL} y={H - 6} className="trend-label">{fmtDay(trendDays[0])}</text>
            <text x={W / 2} y={H - 6} textAnchor="middle" className="trend-label">{fmtDay(trendDays[Math.floor(trendDays.length / 2)])}</text>
            <text x={W - padR} y={H - 6} textAnchor="end" className="trend-label">{fmtDay(trendDays[trendDays.length - 1])}</text>
          </svg>
        )}
      </PageCard>
      <PageCard>
        <h3 className="settings-card-title">Model usage</h3>
        {donutSegs.length === 0 && <p className="muted">No model usage recorded yet.</p>}
        {donutSegs.length > 0 && (
          <div className="donut-wrap">
            <svg width="150" height="150" viewBox="0 0 150 150" role="img" aria-label="Model usage donut">
              <circle cx="75" cy="75" r={R} fill="none" stroke="var(--surface-hover)" strokeWidth="24" />
              <g transform="rotate(-90 75 75)">
                {donutSegs.map((seg: any) => (
                  <circle key={seg.model} cx="75" cy="75" r={R} fill="none" stroke={seg.color} strokeWidth="24"
                    strokeDasharray={`${Math.max(0, seg.dash - 2)} ${CIRC}`} strokeDashoffset={seg.offset} />
                ))}
              </g>
              <text x="75" y="80" textAnchor="middle" className="donut-center">{fmtCompact(agg.total)}</text>
            </svg>
            <div className="donut-legend">
              {donutSegs.map((seg: any) => (
                <div key={seg.model} className="donut-legend-row">
                  <span className="legend-dot" style={{ background: seg.color }} />
                  <span className="mono">{seg.model}</span>
                  <span className="muted">{fmtCompact(seg.value)}</span>
                  <span className="spacer" />
                  <span className="muted">{Math.round(seg.frac * 100)}%</span>
                </div>
              ))}
            </div>
          </div>
        )}
        <p className="muted">Prompt tokens {agg.prompt.toLocaleString()} · Completion tokens {agg.completion.toLocaleString()} · {agg.tasks} tasks · {agg.messages} messages (local sessions)</p>
      </PageCard>
    </>
  );
}

function ProjectsPage(props: Props) {
  const { confirm, dialog: confirmDialog } = useConfirmDialog();
  const [settings, save] = useSettings();
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [q, setQ] = useState("");
  const [deviceFilter, setDeviceFilter] = useState("all");
  const [sort, setSort] = useState<"active" | "name" | "sessions">("active");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [removedOpen, setRemovedOpen] = useState(false);
  const load = useCallback(async () => {
    try { setSessions((await api.sessions()).sessions ?? []); } catch { /* ignore */ }
  }, []);
  useEffect(() => { void load(); }, [load]);
  const removed: string[] = Array.isArray(settings.removed_workspaces) ? settings.removed_workspaces.map(String) : [];
  const removedLower = new Set(removed.map((w) => normWs(w).toLowerCase()));
  const byWs = useMemo(() => {
    const map = new Map<string, { name: string; path: string; count: number; last: number }>();
    for (const s of sessions) {
      const key = normWs(s.workspace);
      const lower = key.toLowerCase();
      const cur = map.get(lower) ?? { name: baseName(key), path: key, count: 0, last: 0 };
      cur.count += 1;
      cur.last = Math.max(cur.last, s.updated_at);
      map.set(lower, cur);
    }
    return map;
  }, [sessions]);
  const knownOnly = useMemo(() => {
    try {
      const v = JSON.parse(localStorage.getItem("zcode-explicit-workspaces") ?? "[]") as string[];
      return (Array.isArray(v) ? v : []).map(normWs).filter((w) => !byWs.has(w.toLowerCase()));
    } catch { return [] as string[]; }
  }, [byWs]);
  const allProjects = useMemo(() => {
    const list = [...byWs.values()].map((p) => ({ ...p, removed: false }));
    for (const w of knownOnly) {
      if (!removedLower.has(w.toLowerCase())) list.push({ name: baseName(w), path: w, count: 0, last: 0, removed: false });
    }
    const filtered = list.filter((p) =>
      (!q || p.name.toLowerCase().includes(q.toLowerCase()) || p.path.toLowerCase().includes(q.toLowerCase())) &&
      (deviceFilter === "all" || deviceFilter === "this")
    );
    return filtered.sort((a, b) =>
      sort === "name" ? a.name.localeCompare(b.name) :
      sort === "sessions" ? b.count - a.count :
      b.last - a.last
    );
  }, [byWs, knownOnly, q, deviceFilter, sort, removedLower]);
  const removedProjects = useMemo(() => {
    const counts = new Map<string, { count: number; last: number }>();
    for (const s of sessions) {
      const k = normWs(s.workspace).toLowerCase();
      const cur = counts.get(k) ?? { count: 0, last: 0 };
      cur.count += 1; cur.last = Math.max(cur.last, s.updated_at);
      counts.set(k, cur);
    }
    return removed.map((w) => {
      const key = normWs(w);
      const c = counts.get(key.toLowerCase());
      return { name: baseName(key), path: key, count: c?.count ?? 0, last: c?.last ?? 0 };
    });
  }, [removed, sessions]);
  async function setRemoved(next: string[]) {
    await save({ removed_workspaces: next });
    localStorage.setItem("zcode-removed-workspaces", JSON.stringify(next));
    window.dispatchEvent(new Event("zcode-removed-workspaces"));
  }
  async function removeSelected() {
    if (!(await confirm({ title: "Remove projects?", description: `Remove ${selected.size} project(s) from the sidebar and project picker? Sessions stay in search and nothing on disk is touched.`, confirmLabel: "Remove projects", destructive: true }))) return;
    const seen = new Set<string>();
    const next: string[] = [];
    for (const w of [...removed.map(normWs), ...[...selected].map(normWs)]) {
      const k = w.toLowerCase();
      if (!seen.has(k)) { seen.add(k); next.push(w); }
    }
    await setRemoved(next);
    setSelected(new Set());
    props.pushToast("Projects removed (sessions are kept)");
    props.onAfterDataChange?.();
  }
  async function restoreProject(path: string) {
    const next = removed.filter((w) => normWs(w).toLowerCase() !== path.toLowerCase());
    await setRemoved(next);
    props.pushToast("Project restored");
    props.onAfterDataChange?.();
  }
  const allChecked = allProjects.length > 0 && allProjects.every((p) => selected.has(p.path));
  return (
    <>
      <div className="archive-controls">
        <label className="settings-search archive-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search projects, folders or devices" aria-label="Search projects" /></label>
        <select className="settings-input" value={deviceFilter} onChange={(e) => setDeviceFilter(e.target.value)} aria-label="Filter by device">
          <option value="all">All projects</option>
          <option value="this">This computer</option>
        </select>
        <span className="muted">Sort by</span>
        <select className="settings-input" value={sort} onChange={(e) => setSort(e.target.value as "active" | "name" | "sessions")} aria-label="Sort projects">
          <option value="active">Last active</option>
          <option value="name">Name</option>
          <option value="sessions">Sessions</option>
        </select>
      </div>
      {selected.size > 0 && (
        <div className="ext-actions-row">
          <span className="muted">{selected.size} selected</span>
          <span className="spacer" />
          <Button size="sm" variant="danger" onClick={() => void removeSelected()}><IconTrash /> Remove projects</Button>
        </div>
      )}
      <div className="settings-card projects-card">
        <div className="proj-head">
          <input type="checkbox" className="settings-check" checked={allChecked} aria-label="Select all projects" onChange={(e) => setSelected(e.target.checked ? new Set(allProjects.map((p) => p.path)) : new Set())} />
          <span>Project</span><span>Device</span><span>Sessions</span><span>Last active</span>
        </div>
        {allProjects.map((p) => (
          <div key={p.path} className="proj-row" onClick={() => { props.onWorkspaceChange(p.path); props.onBack(); }} role="button" tabIndex={0} onKeyDown={(e) => { if (e.key === "Enter") { props.onWorkspaceChange(p.path); props.onBack(); } }}>
            <input type="checkbox" className="settings-check" checked={selected.has(p.path)} aria-label={`Select ${p.name}`} onClick={(e) => e.stopPropagation()} onChange={(e) => setSelected((prev) => { const n = new Set(prev); if (e.target.checked) n.add(p.path); else n.delete(p.path); return n; })} />
            <span className="proj-name"><IconFolder /> <span><strong>{p.name}</strong><small className="mono">{p.path}</small></span></span>
            <span className="muted">This computer</span>
            <span>{p.count}</span>
            <span className="muted">{p.last ? relTime(p.last) : "Never"}</span>
          </div>
        ))}
        {allProjects.length === 0 && <p className="muted sc-empty">No projects match.</p>}
      </div>
      <button type="button" className="removed-toggle" onClick={() => setRemovedOpen((v) => !v)} aria-expanded={removedOpen}>
        <IconFolder /> Removed projects <IconChevronRight className={removedOpen ? "rotate-90" : ""} />
        <span className="spacer" />
        <span className="muted">{removedProjects.length} project{removedProjects.length === 1 ? "" : "s"}</span>
      </button>
      {removedOpen && (
        <PageCard>
          {removedProjects.length === 0 && <p className="muted">No removed projects.</p>}
          {removedProjects.map((p) => (
            <div key={p.path} className="settings-row">
              <span><strong>{p.name}</strong> <span className="muted mono">{p.path}</span></span>
              <Button size="sm" variant="outline" onClick={() => void restoreProject(p.path)}>Restore project</Button>
            </div>
          ))}
        </PageCard>
      )}
      {confirmDialog}
    </>
  );
}

function WorktreesPage(props: Props) {
  const [entries, setEntries] = useState<{ path: string; head: string; branch: string }[]>([]);
  const [path, setPath] = useState("");
  const [branch, setBranch] = useState("");
  const [msg, setMsg] = useState("");
  const load = useCallback(async () => {
    try {
      const r = await api.execTool("git", { op: "worktree_list" });
      const v: any = r.result ?? r;
      const text = String(v.stdout ?? v.output ?? "");
      const parsed: { path: string; head: string; branch: string }[] = [];
      let cur: any = null;
      for (const line of text.split("\n")) {
        if (line.startsWith("worktree ")) { cur = { path: line.slice(9).trim(), head: "", branch: "" }; parsed.push(cur); }
        else if (cur && line.startsWith("HEAD ")) cur.head = line.slice(5).trim();
        else if (cur && line.startsWith("branch ")) cur.branch = line.slice(7).replace("refs/heads/", "").trim();
        else if (cur && line.trim() === "detached") cur.branch = "detached";
      }
      // The main worktree is the workspace itself; the original lists only additional worktrees.
      const main = normWs(props.workspacePath).toLowerCase();
      setEntries(parsed.filter((e) => e.path && normWs(e.path).toLowerCase() !== main));
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }, [props.workspacePath]);
  useEffect(() => { void load(); }, [load]);
  async function create() {
    try {
      const cfg = ((await api.config()).config ?? {}) as Record<string, any>;
      const mode = String(cfg.permission_mode ?? "");
      if (mode !== "workspace_write" && mode !== "full") {
        props.pushToast("Worktree creation needs Auto-approve edits or Full access mode (switch in the composer permission menu or General settings)", "error");
        return;
      }
      const r = await api.execTool("git", { op: "worktree_create", path, ...(branch ? { branch } : {}) });
      props.pushToast("Worktree created");
      void r;
      await load();
    } catch (e: any) { setMsg(String(e?.message ?? e)); }
  }
  return (
    <>
      <div className="ext-head">
        <span className="scope-pill"><IconMonitor /> This computer · User</span>
        <span className="muted">{entries.length} worktree{entries.length === 1 ? "" : "s"}{entries.length === 0 ? " · about 0 B" : ""}</span>
        <span className="spacer" />
        <Button variant="ghost" size="icon" title="Refresh" aria-label="Refresh worktrees" onClick={() => void load()}><IconRefresh /></Button>
      </div>
      {entries.length === 0 ? (
        <div className="settings-empty-box wt-empty"><span>No worktrees yet</span></div>
      ) : (
        <PageCard>
          {entries.map((e) => (
            <div key={e.path} className="settings-row">
              <span className="mono wrap-any">{e.path}</span>
              <span className="muted">{e.branch ? `branch ${e.branch}` : "detached"}{e.head ? ` · ${e.head.slice(0, 7)}` : ""}</span>
            </div>
          ))}
        </PageCard>
      )}
      {msg && <p className="muted">{msg}</p>}
      <PageCard>
        <h3 className="settings-card-title">New worktree</h3>
        <Field label="Path (relative to workspace parent)"><input className="settings-input" value={path} onChange={(e) => setPath(e.target.value)} placeholder="../my-worktree" /></Field>
        <Field label="Branch (optional)"><input className="settings-input" value={branch} onChange={(e) => setBranch(e.target.value)} placeholder="feature/xyz" /></Field>
        <div className="settings-actions"><Button disabled={!path.trim()} onClick={() => void create()}>Create worktree</Button></div>
      </PageCard>
    </>
  );
}

function ArchivePage(props: Props) {
  const { confirm, dialog: confirmDialog } = useConfirmDialog();
  const [settings, save] = useSettings();
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<"updated" | "title">("updated");
  const [projectFilter, setProjectFilter] = useState("all");
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const load = useCallback(async () => {
    try { setSessions((await api.sessions()).sessions ?? []); } catch { /* ignore */ }
  }, []);
  useEffect(() => { void load(); }, [load]);
  const archived = sessions.filter((s) => s.archived);
  const active = sessions.filter((s) => !s.archived);
  const retentionDays = Number(settings.archive_retention_days ?? 30);
  const projects = useMemo(() => [...new Set(archived.map((s) => cleanPath(s.workspace)))], [archived]);
  const groups = useMemo(() => {
    const filtered = archived.filter((s) =>
      (!q || s.title.toLowerCase().includes(q.toLowerCase())) &&
      (projectFilter === "all" || cleanPath(s.workspace) === projectFilter)
    );
    const sorted = [...filtered].sort((a, b) => sort === "title" ? a.title.localeCompare(b.title) : b.updated_at - a.updated_at);
    const map = new Map<string, SessionSummary[]>();
    for (const s of sorted) {
      const key = cleanPath(s.workspace) || "Unclassified";
      if (!map.has(key)) map.set(key, []);
      map.get(key)!.push(s);
    }
    return [...map.entries()];
  }, [archived, q, sort, projectFilter]);
  async function setArchived(id: string, archivedFlag: boolean) {
    await api.archiveSession(id, archivedFlag).catch(() => {});
    props.pushToast(archivedFlag ? "Task archived" : "Task restored");
    props.onAfterDataChange?.();
    await load();
  }
  async function remove(id: string) {
    const title = sessions.find((s) => s.id === id)?.title ?? "this conversation";
    if (!(await confirm({ title: "Delete conversation permanently?", description: `Delete "${title}" permanently? This cannot be undone.`, confirmLabel: "Delete permanently", destructive: true }))) return;
    await api.deleteSession(id).catch(() => {});
    props.pushToast("Conversation deleted");
    props.onAfterDataChange?.();
    await load();
  }
  async function deleteAll(list: SessionSummary[]) {
    if (!(await confirm({ title: "Permanently delete archived conversations?", description: `Permanently delete ${list.length} archived conversation(s)? This cannot be undone.`, confirmLabel: "Delete all", destructive: true }))) return;
    for (const s of list) await api.deleteSession(s.id).catch(() => {});
    props.pushToast("Archived conversations deleted");
    props.onAfterDataChange?.();
    await load();
  }
  function toggleGroup(key: string) {
    setCollapsed((prev) => { const n = new Set(prev); if (n.has(key)) n.delete(key); else n.add(key); return n; });
  }
  return (
    <>
      <PageCard>
        <Row label="Auto-archive old sessions" hint="Periodically archive sessions whose last activity is older than the retention window; pinned and running sessions are never affected.">
          <SmallSwitch label="Auto-archive old sessions" checked={settings.archive_auto === true} onChange={(v) => void save({ archive_auto: v })} />
        </Row>
        <Row label="Archive retention" hint="A session becomes eligible for auto-archive only after its last update is older than this window.">
          <select className="settings-input" value={String(retentionDays)} onChange={(e) => void save({ archive_retention_days: Number(e.target.value) })} aria-label="Archive retention">
            <option value={7}>Archive after 7 days</option>
            <option value={30}>Archive after 30 days</option>
            <option value={60}>Archive after 60 days</option>
            <option value={90}>Archive after 90 days</option>
            <option value={180}>Archive after 180 days</option>
          </select>
        </Row>
      </PageCard>
      <div className="settings-card-head">
        <h2 className="settings-section-title">Archived sessions</h2>
        {archived.length > 0 && (
          <Button size="sm" variant="danger" onClick={() => void deleteAll(archived)}><IconTrash /> Permanently delete all</Button>
        )}
      </div>
      <div className="archive-controls">
        <label className="settings-search archive-search"><IconSearch /><input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search archived sessions" aria-label="Search archived sessions" /></label>
        <span className="muted">Sort by</span>
        <select className="settings-input" value={sort} onChange={(e) => setSort(e.target.value as "updated" | "title")} aria-label="Sort archived sessions">
          <option value="updated">Updated time</option>
          <option value="title">Title</option>
        </select>
        <select className="settings-input" value={projectFilter} onChange={(e) => setProjectFilter(e.target.value)} aria-label="Filter by project">
          <option value="all">All projects</option>
          {projects.map((w) => <option key={w} value={w}>{baseName(w) || w}</option>)}
        </select>
      </div>
      {archived.length === 0 && <p className="muted">No archived sessions. Archive a task from its row menu or the list below.</p>}
      {groups.map(([ws, list]) => {
        const key = ws || "Unclassified";
        const isCollapsed = collapsed.has(key);
        return (
          <div key={key} className="archive-group">
            <div className="archive-group-head">
              <button type="button" className="archive-group-toggle" onClick={() => toggleGroup(key)} aria-expanded={!isCollapsed}>
                <IconFolder /> <strong>{ws ? baseName(ws) : "Unclassified"}</strong> <IconChevronRight className={isCollapsed ? "" : "rotate-90"} />
              </button>
              <span className="spacer" />
              <span className="muted">{list.length} session{list.length === 1 ? "" : "s"}</span>
              <DropdownMenu>
                <DropdownMenuTrigger asChild><button type="button" className="icon-btn" aria-label="Group actions"><IconMore /></button></DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onSelect={() => void (async () => { for (const s of list) await api.archiveSession(s.id, false).catch(() => {}); props.onAfterDataChange?.(); await load(); })()}>Restore all</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => void deleteAll(list)}>Permanently delete all</DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
            {!isCollapsed && list.map((s) => (
              <div key={s.id} className="settings-row archive-row">
                <span>{s.title} <span className="muted">{relTime(s.updated_at)}</span></span>
                <span>
                  <Button size="sm" variant="outline" onClick={() => void setArchived(s.id, false)}>Restore</Button>{" "}
                  <Button size="sm" variant="danger" onClick={() => void remove(s.id)}><IconTrash /> Delete</Button>
                </span>
              </div>
            ))}
          </div>
        );
      })}
      <h2 className="settings-section-title">Active tasks</h2>
      <PageCard>
        {active.map((s) => (
          <div key={s.id} className="settings-row">
            <span>{s.title} <span className="muted">{relTime(s.updated_at)}</span></span>
            <Button size="sm" variant="outline" onClick={() => void setArchived(s.id, true)}>Archive</Button>
          </div>
        ))}
        {active.length === 0 && <p className="muted">No active tasks.</p>}
      </PageCard>
      {confirmDialog}
    </>
  );
}

