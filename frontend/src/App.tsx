import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, API_BASE, ensureDesktopBackend, streamChat, type AgentEvent, type SessionSummary, type ToolSpec } from "./api";
// Heavy panels (xterm terminal, full Settings) load on demand so first
// paint of the chat shell stays light.
const TerminalPanel = lazy(() => import("./TerminalPanel"));
const SettingsView = lazy(() => import("./SettingsView"));
const McpPanel = lazy(() => import("./McpPanel"));
const ExtensionsPanel = lazy(() => import("./ExtensionsPanel"));
const CredentialPanel = lazy(() => import("./CredentialPanel"));
const FileExplorer = lazy(() => import("./FileExplorer"));
const GitPanel = lazy(() => import("./GitPanel"));
const BrowserPanel = lazy(() => import("./BrowserPanel"));
const AutomationsPanel = lazy(() => import("./AutomationsPanel"));
const WhiteboardPanel = lazy(() => import("./WhiteboardPanel"));
import UpdatePanel from "./UpdatePanel";
import OnboardingTour from "./OnboardingTour";
import { useConfirmDialog } from "./ConfirmDialog";
import {
  IconBlocks, IconChevronLeft, IconChevronRight, IconFolder, IconGear, IconKey, IconDevice,
  IconMoon, IconPanel, IconPencil, IconPlus, IconRefresh, IconSearch, IconSend, IconInfo,
  IconSparkle, IconSun, IconTerminal, IconTrash, IconWrench, IconX, IconLoader, IconChevronDown, IconCopy, IconCheck, IconCommand, IconPanelLeft, IconGit, IconPlan, IconGlobe, IconFileDiff, IconSliders, IconMore, IconShare2, IconShare, IconHelp, IconMinus, IconSquare, IconTimer, IconMic, IconShield, IconThumbsUp, IconThumbsDown, IconBug, IconPresentation, IconCalendarCheck, IconBrush,
} from "./icons";
import WindowControls, { headerDragStart, headerDragDoubleClick } from "./WindowControls";
import type { SettingsPage } from "./SettingsView";
import { SLASH_COMMANDS } from "./slashCommands";
import { codeLineNumbersEnabled, renderCodeLines } from "./codeHighlight";
import { Button } from "./components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./components/ui/tabs";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "./components/ui/dropdown-menu";
import { TooltipProvider, Tip } from "./components/ui/tooltip";
import { Dialog, DialogContent, DialogTitle } from "./components/ui/dialog";
import { Toaster, type ToastItem } from "./components/ui/toaster";
import { Badge } from "./components/ui/badge";
import { Skeleton } from "./components/ui/skeleton";

interface UiMsg { role: string; content: string; toolName?: string; success?: boolean; toolId?: string; }
interface SlashItem { name: string; desc: string; section: string; insert?: string; prompt?: { server: string; name: string; args: { name: string; required: boolean }[] } }
const SLASH_AGENTS: SlashItem[] = [
  { name: "general-purpose", desc: "General-purpose agent for researching complex questions, searching for code, and executing multi-step tasks.", section: "Agents" },
  { name: "explore", desc: "Read-only search agent for broad fan-out searches.", section: "Agents" },
];
const SLASH_SECTION_EMPTY: Record<string, string> = {
  Commands: "No matching slash commands",
  Skills: "No matching skills",
  Agents: "No matching agents",
};
type MentionCat = "Files" | "Skills" | "Agents" | "Plugins" | "Whiteboards" | "Sessions";
const MENTION_CATS: { id: MentionCat; desc: string; empty: string }[] = [
  { id: "Files", desc: "Search workspace files and insert a reference", empty: "No matching files" },
  { id: "Skills", desc: "Insert a skill's instructions into the prompt", empty: "No matching skills" },
  { id: "Agents", desc: "Prompt as a built-in subagent", empty: "No matching agents" },
  { id: "Plugins", desc: "Reference a plugin and its tools", empty: "No plugins available to reference" },
  { id: "Whiteboards", desc: "Insert a whiteboard sketch reference", empty: "No matching whiteboards" },
  { id: "Sessions", desc: "Type to search recent sessions", empty: "No recent sessions match" },
];
const AGENT_INSTRUCTIONS: Record<string, string> = {
  "general-purpose": "You are operating as the general-purpose agent: research complex questions, search for code, and execute multi-step tasks end to end.",
  explore: "You are Explore, a read-only search agent. Search broadly and report findings with file references. Do not modify anything.",
};

/** Minimal safe Markdown for assistant text: fenced code blocks, **bold**,
 *  `inline code`, and #-headings. Renders React nodes only (no raw HTML),
 *  so model output cannot inject markup. */
function renderInline(text: string, keyPrefix: string): React.ReactNode[] {
  const parts: React.ReactNode[] = [];
  const re = /(https?:\/\/[^\s)]+|\*\*[^*]+\*\*|`[^`]+`)/g;
  let last = 0;
  let m: RegExpExecArray | null;
  let i = 0;
  while ((m = re.exec(text)) !== null) {
    if (m.index > last) parts.push(text.slice(last, m.index));
    const tok = m[0];
    if (tok.startsWith("http")) parts.push(<a key={`${keyPrefix}-${i++}`} className="chat-link" href={tok} target="_blank" rel="noreferrer">{tok}</a>);
    else if (tok.startsWith("**")) parts.push(<strong key={`${keyPrefix}-${i++}`}>{tok.slice(2, -2)}</strong>);
    else parts.push(<code key={`${keyPrefix}-${i++}`} className="inline-code">{tok.slice(1, -1)}</code>);
    last = m.index + tok.length;
  }
  if (last < text.length) parts.push(text.slice(last));
  return parts;
}
function renderRich(text: string): React.ReactNode {
  const blocks: React.ReactNode[] = [];
  const segments = text.split("```");
  segments.forEach((seg, si) => {
    if (si % 2 === 1) {
      const langMatch = seg.match(/^([a-zA-Z0-9_-]+)\n/);
      const lang = langMatch ? langMatch[1] : "";
      const body = (langMatch ? seg.slice(langMatch[0].length) : seg).replace(/\n$/, "");
      blocks.push(
        <pre key={`c${si}`} className="code-block">
          {renderCodeLines(body, lang, codeLineNumbersEnabled(), `c${si}`)}
        </pre>
      );
    } else {
      seg.split("\n").forEach((line, li) => {
        const hm = line.match(/^(#{1,6})\s+(.*)$/);
        const bullet = line.match(/^\s*[-*+]\s+(.*)$/);
        const numbered = line.match(/^\s*(\d+)\.\s+(.*)$/);
        if (hm) {
          blocks.push(<p key={`h${si}-${li}`} className={`md-h md-h${Math.min(hm[1].length, 3)}`}>{renderInline(hm[2], `h${si}-${li}`)}</p>);
        } else if (bullet) {
          blocks.push(<p key={`p${si}-${li}`} className="md-line md-li">{renderInline(bullet[1], `p${si}-${li}`)}</p>);
        } else if (numbered) {
          blocks.push(<p key={`p${si}-${li}`} className="md-line md-li md-num" data-num={`${numbered[1]}.`}>{renderInline(numbered[2], `p${si}-${li}`)}</p>);
        } else if (line.trim() === "") {
          blocks.push(<div key={`b${si}-${li}`} className="md-gap" />);
        } else {
          blocks.push(<p key={`p${si}-${li}`} className="md-line">{renderInline(line, `p${si}-${li}`)}</p>);
        }
      });
    }
  });
  return <div className="rich">{blocks}</div>;
}
type PaneTab = "files" | "terminal" | "settings" | "tools" | "mcp" | "plugins" | "updates" | "git" | "browser" | "automations" | "whiteboard" | null;

function relTime(ts: number): string {
  const d = Date.now() - ts;
  if (d < 60_000) return "now";
  if (d < 3_600_000) return `${Math.floor(d / 60_000)}m`;
  if (d < 86_400_000) return `${Math.floor(d / 3_600_000)}h`;
  return `${Math.floor(d / 86_400_000)}d`;
}
const CODE_TO_KEY: Record<string, string> = {
  BracketLeft: "[", BracketRight: "]", Equal: "=", Minus: "-", Comma: ",", Period: ".",
  Slash: "/", Semicolon: ";", Quote: "'", Backquote: "`", Backslash: "\\",
};
function comboMatches(e: { key: string; code: string; ctrlKey: boolean; shiftKey: boolean; altKey: boolean; metaKey: boolean }, combo: string): boolean {
  if (!combo) return false;
  const parts = combo.toLowerCase().split("+").filter(Boolean);
  const key = parts.filter((p) => !["ctrl", "shift", "alt", "meta", "cmd", "control"].includes(p)).join("+");
  const keyHit = e.key.toLowerCase() === key || CODE_TO_KEY[e.code] === key;
  if (!key || !keyHit) return false;
  if ((parts.includes("ctrl") || parts.includes("control")) !== e.ctrlKey) return false;
  if (parts.includes("shift") !== e.shiftKey) return false;
  if (parts.includes("alt") !== e.altKey) return false;
  if (parts.includes("meta") !== e.metaKey) return false;
  return true;
}
function currentBindings(): Record<string, string> {
  try { return JSON.parse(localStorage.getItem("zcode-shortcuts") ?? "{}") as Record<string, string>; } catch { return {}; }
}
function cleanPath(p: string): string {
  return typeof p === "string" ? p.split("\\\\?\\").join("") : p;
}
/** Normalize a workspace path for grouping: forward slashes, no trailing separator. */
function normWs(p: string): string {
  return cleanPath(p).replace(/\\/g, "/").trim().replace(/\/+$/, "").replace(/\/\.+$/, "");
}
function baseName(p: string): string {
  const parts = p.replace(/\\\\\?\\/g, "").split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? p;
}
function greeting(): string {
  const h = new Date().getHours();
  if (h >= 5 && h < 9) return "Morning, ready when you are";
  if (h >= 9 && h < 12) return "Morning, how can I help?";
  if (h >= 12 && h < 14) return "Noon break?";
  if (h >= 14 && h < 18) return "Good afternoon! Leave the rest to me.";
  if (h >= 18 && h < 23) return "Evening, nice work today";
  return "It's late-remember to take care of yourself.";
}


function toolSummary(name: string | undefined, output: string, argsJson: string): string {
  let args: any = {};
  try { args = JSON.parse(argsJson || "{}"); } catch { /* ignore */ }
  let out: any = null;
  try { out = JSON.parse(output); } catch { /* plain text */ }
  const path = cleanPath(args?.path ?? out?.path ?? "");
  switch (name) {
    case "read_file": return `Read ${path ?? "file"}${out?.bytes ? ` · ${out.bytes} bytes` : ""}`;
    case "write_file": return `Wrote ${path ?? "file"}${out?.bytes_written ? ` · ${out.bytes_written} bytes` : ""}`;
    case "edit_file": return `Edited ${path ?? "file"}`;
    case "list_dir": return `${out?.entries?.length ?? 0} entries${path ? ` in ${path}` : ""}`;
    case "grep": return `${out?.hits?.length ?? 0} matches for “${args?.query ?? ""}”`;
    case "glob": return `${out?.matches?.length ?? 0} files`;
    case "bash": return `$ ${args?.command ?? ""}${out?.exit_code != null ? ` · exit ${out.exit_code}` : ""}`;
    case "git": return `git ${args?.op ?? ""}${out?.exit_code != null ? ` · exit ${out.exit_code}` : ""}`;
    default: {
      const first = String(out?.output ?? output ?? "").split("\n").find((l: string) => l.trim().length > 2) ?? "";
      return first.slice(0, 110);
    }
  }
}
function toolCallLabel(name: string | undefined, argsJson: string): string {
  let args: any = {};
  try { args = JSON.parse(argsJson || "{}"); } catch { /* ignore */ }
  if (name === "bash") return `$ ${args.command ?? ""}`;
  if (args.path) return `${name} ${cleanPath(args.path)}`;
  if (args.query) return `grep “${args.query}”`;
  if (args.op) return `git ${args.op}`;
  if (args.pattern) return `glob ${args.pattern}`;
  return name ?? "tool";
}
function extractUrls(text: string): string[] {
  const found = [...new Set(text.match(/https?:\/\/[^\s)]+/g) ?? [])];
  return found.slice(0, 3);
}
function fmtDuration(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  return `${Math.floor(s / 60)}m ${s % 60}s`;
}


export default function App() {
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [activeId, setActiveId] = useState("");
  const [messages, setMessages] = useState<UiMsg[]>([]);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("connecting…");
  const [online, setOnline] = useState(false);
  const [tools, setTools] = useState<ToolSpec[]>([]);
  const [providerKind, setProviderKind] = useState("mock");
  const [model, setModel] = useState("mock-1");
  const [baseUrl, setBaseUrl] = useState("");
  const [permissionMode, setPermissionMode] = useState("ask");
  const [planMode, setPlanMode] = useState(false);
  const [workspacePath, setWorkspacePath] = useState("");
  const [usage, setUsage] = useState({ prompt_tokens: 0, completion_tokens: 0, total_tokens: 0 });
  const [toolArg, setToolArg] = useState("{}");
  const [toolOut, setToolOut] = useState("");
  const [pendingApprovals, setPendingApprovals] = useState<any[]>([]);
  // Screen-reader announcements for completed replies and approval requests.
  const [announce, setAnnounce] = useState("");
  const prevBusyRef = useRef(false);
  const prevApprovalsRef = useRef(0);
  useEffect(() => {
    if (prevBusyRef.current && !busy) {
      const last = [...messages].reverse().find((m) => m.role === "assistant");
      if (last?.content) setAnnounce(`Assistant replied: ${last.content.slice(0, 200)}`);
    }
    prevBusyRef.current = busy;
  }, [busy, messages]);
  useEffect(() => {
    if (pendingApprovals.length > prevApprovalsRef.current && pendingApprovals.length > 0) {
      const a = pendingApprovals[pendingApprovals.length - 1];
      setAnnounce(`Approval needed: ${String(a.tool_name ?? a.name ?? a.tool ?? "tool call")}`);
    }
    prevApprovalsRef.current = pendingApprovals.length;
  }, [pendingApprovals]);
  const [paneTab, setPaneTab] = useState<PaneTab>(null);
  const [paneWidth, setPaneWidth] = useState(() => Number(localStorage.getItem("zcode-pane-width") ?? 372));
  const [searchQ, setSearchQ] = useState("");
  const [contentHits, setContentHits] = useState<any[]>([]);
  useEffect(() => {
    const q = searchQ.trim();
    if (q.length < 2) { setContentHits([]); return; }
    let cancelled = false;
    const t = window.setTimeout(async () => {
      try {
        const r = await (await fetch(`${API_BASE}/api/sessions/search?q=${encodeURIComponent(q)}`)).json();
        if (!cancelled) setContentHits(Array.isArray(r.results) ? r.results : []);
      } catch { if (!cancelled) setContentHits([]); }
    }, 350);
    return () => { cancelled = true; window.clearTimeout(t); };
  }, [searchQ]);
  const [searchOpen, setSearchOpen] = useState(false);
  const [timeFilter, setTimeFilter] = useState<"all" | "today" | "week">("all");
  const [booted, setBooted] = useState(false);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(() => localStorage.getItem("zcode-sidebar") === "collapsed");
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [tourOpen, setTourOpen] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState("");
  const [paletteHits, setPaletteHits] = useState<any[]>([]);
  useEffect(() => {
    if (!paletteOpen || paletteQuery.trim().length < 2) { setPaletteHits([]); return; }
    let cancelled = false;
    const t = window.setTimeout(async () => {
      try {
        const r = await (await fetch(`${API_BASE}/api/sessions/search?q=${encodeURIComponent(paletteQuery.trim())}`)).json();
        if (!cancelled) setPaletteHits(Array.isArray(r.results) ? r.results : []);
      } catch { if (!cancelled) setPaletteHits([]); }
    }, 300);
    return () => { cancelled = true; window.clearTimeout(t); };
  }, [paletteOpen, paletteQuery]);
  const [paletteIdx, setPaletteIdx] = useState(0);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const pushToast = useCallback((msg: string, kind: ToastItem["kind"] = "ok") => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t.slice(-3), { id, msg, kind }]);
    window.setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), 3600);
  }, []);
  const [profiles, setProfiles] = useState<any[]>([]);
  const [liveModels, setLiveModels] = useState<string[]>([]);
  const [modelFilter, setModelFilter] = useState("");
  const [theme, setTheme] = useState(() => localStorage.getItem("zcode-theme") ?? "dark");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [splashPhase, setSplashPhase] = useState<"show" | "leaving" | "gone">("show");
  const [settingsPage, setSettingsPage] = useState<SettingsPage>("models");
  const openSettings = useCallback((page: SettingsPage) => { setSettingsPage(page); setSettingsOpen(true); }, []);
  const [hist, setHist] = useState<string[]>([]);
  const [histIdx, setHistIdx] = useState(-1);
  const abortRef = useRef<AbortController | null>(null);
  const [expandedTools, setExpandedTools] = useState<Set<number>>(new Set());
  const [expandedWorked, setExpandedWorked] = useState<Set<number>>(new Set());
  const [votes, setVotes] = useState<Set<string>>(new Set());
  const [mention, setMention] = useState<{ q: string; cat: MentionCat | null; idx: number } | null>(null);
  const [mentionFiles, setMentionFiles] = useState<string[]>([]);
  const [slashMenu, setSlashMenu] = useState<{ items: SlashItem[]; idx: number; query: string } | null>(null);
  const [slashSkills, setSlashSkills] = useState<{ name: string; desc: string }[]>([]);
  const [slashPlugins, setSlashPlugins] = useState<{ name: string; desc: string; tools: string[]; hooks: string[]; caps: string[] }[]>([]);
  const [mentionBoards, setMentionBoards] = useState<{ name: string; strokes: number; points: number }[]>([]);
  const [slashMcpPrompts, setSlashMcpPrompts] = useState<{ name: string; desc: string; server: string; args: { name: string; required: boolean }[] }[]>([]);
  const [slashMcpResources, setSlashMcpResources] = useState<{ uri: string; name: string; desc: string; server: string }[]>([]);
  const [customCommands, setCustomCommands] = useState<string[]>([]);
  const [queue, setQueue] = useState<string[]>([]);
  const [pendingImages, setPendingImages] = useState<string[]>([]);
  const [showPathInput, setShowPathInput] = useState(false);
  const [pathDraft, setPathDraft] = useState("");
  const [attachedTexts, setAttachedTexts] = useState<{ name: string; content: string }[]>([]);
  const imageInputRef = useRef<HTMLInputElement>(null);
  const textInputRef = useRef<HTMLInputElement>(null);
  const [officeMode, setOfficeMode] = useState(() => localStorage.getItem("zcode-interface-mode") === "office");
  const [cuEnabled, setCuEnabled] = useState(() => localStorage.getItem("zcode-cu-enabled") === "1");
  const [termOpen, setTermOpen] = useState(() => localStorage.getItem("zcode-term-open") === "1");
  useEffect(() => { localStorage.setItem("zcode-term-open", termOpen ? "1" : "0"); }, [termOpen]);
  // OS file drag-and-drop onto the window inserts @mentions (Tauri events
  // carry real filesystem paths, unlike HTML5 drops in a webview).
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      try {
        if (!(window as any).__TAURI__) return;
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const un = await getCurrentWindow().onDragDropEvent((e) => {
          if (e.payload.type !== "drop") return;
          const paths = (e.payload.paths ?? []) as string[];
          if (!paths.length) return;
          const wsNorm = workspacePath.replace(/\\/g, "/").replace(/\/+$/, "");
          for (const p of paths) {
            const pNorm = String(p).replace(/\\/g, "/");
            const rel = wsNorm && pNorm.startsWith(wsNorm + "/") ? pNorm.slice(wsNorm.length + 1) : pNorm;
            setInput((cur) => `${cur}${cur && !/\s$/.test(cur) ? " " : ""}@${rel} `);
          }
          pushToast(`Dropped ${paths.length} file(s) as @mentions`);
          inputRef.current?.focus();
        });
        if (cancelled) un();
        else unlisten = un;
      } catch { /* drag-drop unavailable (browser build): ignore */ }
    })();
    return () => { cancelled = true; unlisten?.(); };
  }, [workspacePath, pushToast]);
  const [fullView, setFullView] = useState(false);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const [findOpen, setFindOpen] = useState(false);
  const [findQ, setFindQ] = useState("");
  const [findIdx, setFindIdx] = useState(0);
  const findInputRef = useRef<HTMLInputElement>(null);
  const [termHeight, setTermHeight] = useState(() => Number(localStorage.getItem("zcode-term-height") ?? 240));
  const [knownWorkspaces, setKnownWorkspaces] = useState<string[]>(() => { try { const v = JSON.parse(localStorage.getItem("zcode-explicit-workspaces") ?? "[]"); return Array.isArray(v) ? v.map(String) : []; } catch { return []; } });
  const [removedWorkspaces, setRemovedWorkspaces] = useState<string[]>(() => { try { const v = JSON.parse(localStorage.getItem("zcode-removed-workspaces") ?? "[]"); return Array.isArray(v) ? v.map(String) : []; } catch { return []; } });
  const [collapsedProjects, setCollapsedProjects] = useState<Set<string>>(new Set());
  const [lastTurn, setLastTurn] = useState<{ ok: number; total: number; files: number; adds: number; dels: number } | null>(null);
  const turnStatsRef = useRef({ ok: 0, total: 0, files: new Map<string, { add: number; del: number }>(), argsById: new Map<string, any>() });
  const turnStartRef = useRef<number>(0);
  const bottomRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const apply = () => {
      document.documentElement.dataset.theme = theme === "system" ? (mq.matches ? "light" : "dark") : theme;
    };
    apply();
    localStorage.setItem("zcode-theme", theme);
    mq.addEventListener?.("change", apply);
    return () => mq.removeEventListener?.("change", apply);
  }, [theme]);
  useEffect(() => {
    if (!booted) return;
    const t1 = window.setTimeout(() => setSplashPhase("leaving"), 420);
    const t2 = window.setTimeout(() => setSplashPhase("gone"), 900);
    return () => { window.clearTimeout(t1); window.clearTimeout(t2); };
  }, [booted]);
  useEffect(() => {
    const fs = localStorage.getItem("zcode-ui-font-size");
    if (fs) document.documentElement.style.setProperty("--ui-font-size", `${fs}px`);
    const cfs = localStorage.getItem("zcode-code-font-size");
    if (cfs) document.documentElement.style.setProperty("--code-font-size", `${cfs}px`);
    document.documentElement.dataset.codeWrap = localStorage.getItem("zcode-code-wrap") ?? "nowrap";
  }, []);
  useEffect(() => { bottomRef.current?.scrollIntoView({ behavior: "smooth" }); }, [messages]);
  // Live settings changes made from the Settings overlay.
  useEffect(() => {
    const onRemoved = () => { try { const v = JSON.parse(localStorage.getItem("zcode-removed-workspaces") ?? "[]"); if (Array.isArray(v)) setRemovedWorkspaces(v.map(String)); } catch { /* ignore */ } };
    const onIface = () => setOfficeMode(localStorage.getItem("zcode-interface-mode") === "office");
    const onCu = () => setCuEnabled(localStorage.getItem("zcode-cu-enabled") === "1");
    window.addEventListener("zcode-removed-workspaces", onRemoved);
    window.addEventListener("zcode-iface-mode", onIface);
    window.addEventListener("zcode-cu-changed", onCu);
    const onAttachPath = (ev: Event) => {
      const path = String((ev as CustomEvent).detail?.path ?? "");
      if (!path) return;
      const el = inputRef.current;
      const caret = el?.selectionStart ?? null;
      setInput((cur) => {
        if (caret === null) return `${cur}${cur && !/\s$/.test(cur) ? " " : ""}@${path} `;
        return `${cur.slice(0, caret)}@${path} ${cur.slice(caret)}`;
      });
      setMention(null); setSlashMenu(null);
      pushToast(`Attached @${path}`);
      window.setTimeout(() => inputRef.current?.focus(), 0);
    };
    window.addEventListener("zcode-attach-path", onAttachPath);
    return () => { window.removeEventListener("zcode-removed-workspaces", onRemoved); window.removeEventListener("zcode-iface-mode", onIface); window.removeEventListener("zcode-cu-changed", onCu); window.removeEventListener("zcode-attach-path", onAttachPath); };
  }, []);
  const findMatches = useMemo(() => {
    const q = findQ.trim().toLowerCase();
    if (!findOpen || !q) return [] as number[];
    const out: number[] = [];
    messages.forEach((m, i) => { if (m.content.toLowerCase().includes(q)) out.push(i); });
    return out;
  }, [findOpen, findQ, messages]);
  useEffect(() => { setFindIdx(0); }, [findQ]);
  useEffect(() => {
    if (slashMenu) document.querySelector(".mention-item.slash-item.active")?.scrollIntoView({ block: "nearest" });
  }, [slashMenu]);
  // Populate the @ file-mention menu from a live workspace glob search.
  useEffect(() => {
    if (!mention) return;
    const q = mention.q;
    let cancelled = false;
    const t = window.setTimeout(async () => {
      try {
        const r = await api.execTool("glob", { pattern: q ? `*${q}*` : "*" });
        const matches: string[] = ((r.result?.matches ?? r.matches ?? []) as unknown[]).map(String);
        if (!cancelled) setMentionFiles(matches.slice(0, 8));
      } catch { /* leave the menu empty */ }
    }, 120);
    return () => { cancelled = true; window.clearTimeout(t); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mention?.q, workspacePath]);
  useEffect(() => {
    if (!findOpen || findMatches.length === 0) return;
    const target = findMatches[Math.min(findIdx, findMatches.length - 1)];
    document.querySelector(`[data-msgidx="${target}"]`)?.scrollIntoView({ behavior: "smooth", block: "center" });
  }, [findOpen, findIdx, findMatches]);

  // Keyboard shortcuts (defaults mirror the original's SHORTCUT_COMMANDS;
  // per-command overrides live in localStorage "zcode-shortcuts").
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat || e.isComposing) return;
      const bindings = currentBindings();
      const hit = (id: string, def: string) => {
        const b = bindings[id];
        const combo = b === undefined ? def : b;
        return combo !== "" && comboMatches(e, combo);
      };
      const paletteCleared = bindings.palette === "";
      if (!paletteCleared && (hit("palette", "ctrl+k") || comboMatches(e, "ctrl+shift+p") || (e.ctrlKey && e.key.toLowerCase() === "p"))) {
        e.preventDefault(); setPaletteOpen((o) => !o); setPaletteQuery(""); setPaletteIdx(0);
      } else if (hit("settings", "ctrl+,")) {
        e.preventDefault(); setSettingsPage("general"); setSettingsOpen(true);
      } else if (hit("findInTask", "ctrl+f")) {
        e.preventDefault(); setFindOpen(true); window.setTimeout(() => findInputRef.current?.focus(), 30);
      } else if (hit("toggleSidebar", "ctrl+b")) {
        e.preventDefault();
        setSidebarCollapsed((v) => { const nv = !v; localStorage.setItem("zcode-sidebar", nv ? "collapsed" : "expanded"); return nv; });
      } else if (hit("switchTheme", "ctrl+shift+l")) {
        e.preventDefault();
        setTheme(document.documentElement.dataset.theme === "dark" ? "light" : "dark");
      } else if (hit("toggleTerminal", "ctrl+j")) {
        e.preventDefault(); setTermOpen((v) => !v);
      } else if (hit("toggleSidePane", "ctrl+alt+b")) {
        e.preventDefault(); setPaneTab((cur) => (cur ? null : "files"));
      } else if (hit("toggleSidePaneFullView", "ctrl+shift+f")) {
        e.preventDefault();
        setFullView((v) => { if (!v) setPaneTab((cur) => cur ?? "files"); return !v; });
      } else if (hit("previousConversation", "ctrl+shift+[")) {
        e.preventDefault(); stepTask(-1);
      } else if (hit("nextConversation", "ctrl+shift+]")) {
        e.preventDefault(); stepTask(1);
      } else if (hit("navigateBack", "ctrl+[")) {
        e.preventDefault(); goBack();
      } else if (hit("navigateForward", "ctrl+]")) {
        e.preventDefault(); goForward();
      } else if (hit("openModelMenu", "ctrl+m")) {
        e.preventDefault(); setModelMenuOpen((o) => !o);
      } else if (hit("cycleSessionMode", "ctrl+shift+m")) {
        e.preventDefault();
        const order = ["ask", "read_only", "workspace_write", "full"];
        const next = order[(order.indexOf(permissionMode) + 1) % order.length] ?? "ask";
        void changePermission(next);
      } else if (hit("cycleThoughtLevel", "ctrl+t")) {
        e.preventDefault();
        const levels = ["low", "medium", "high"];
        const cur = localStorage.getItem("zcode-thought-level") ?? "medium";
        const next = levels[(levels.indexOf(cur) + 1) % levels.length];
        localStorage.setItem("zcode-thought-level", next);
        void api.saveSettings({ thought_level: next }).catch(() => {});
        pushToast(`Thought level: ${next}`);
      } else if (hit("newTask", "ctrl+n")) {
        e.preventDefault(); void newSession();
      } else if (hit("openWorkspace", "ctrl+o")) {
        e.preventDefault(); void changeWorkspace("__custom__");
      } else if (hit("closeActiveContext", "ctrl+w")) {
        e.preventDefault();
        if (paneTab) setPaneTab(null);
        else if (termOpen) setTermOpen(false);
        else if (fullView) setFullView(false);
      } else if (hit("zoomIn", "ctrl+=")) {
        e.preventDefault(); zoomFont(1);
      } else if (hit("zoomOut", "ctrl+-")) {
        e.preventDefault(); zoomFont(-1);
      } else if (hit("resetZoom", "ctrl+0")) {
        e.preventDefault(); zoomFont(0);
      } else if (hit("toggleInterfaceMode", "ctrl+shift+u")) {
        e.preventDefault(); toggleInterfaceMode();
      } else if (hit("openOnboarding", "ctrl+shift+o")) {
        e.preventDefault(); setTourOpen(true);
      } else if (hit("toggleVoiceInput", "ctrl+shift+d")) {
        e.preventDefault(); startVoice();
      }
      if (e.ctrlKey && e.key === "`") { e.preventDefault(); setTermOpen((v) => !v); }
      if (e.key === "Escape") {
        if (document.querySelector(".find-bar")) { setFindOpen(false); }
        else if (abortRef.current) { void cancel(); }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeId, model, sessions, paneTab, termOpen, fullView, permissionMode, officeMode]);

  function zoomFont(delta: number) {
    const cur = Number(localStorage.getItem("zcode-ui-font-size") ?? 14);
    const next = delta === 0 ? 14 : Math.max(12, Math.min(18, cur + delta));
    document.documentElement.style.setProperty("--ui-font-size", `${next}px`);
    localStorage.setItem("zcode-ui-font-size", String(next));
    pushToast(`Interface font size: ${next}px`);
  }
  function toggleInterfaceMode() {
    const next = !officeMode;
    setOfficeMode(next);
    localStorage.setItem("zcode-interface-mode", next ? "office" : "coding");
    void api.saveSettings({ interface_mode: next ? "office" : "coding" }).catch(() => {});
    pushToast(next ? "Office mode: tool-call lines hidden" : "Coding mode: tool activity shown");
  }
  function stepTask(dir: 1 | -1) {
    const list = sessions.filter((s) => !s.archived);
    const idx = list.findIndex((s) => s.id === activeId);
    if (idx < 0 || list.length === 0) return;
    const target = list[Math.max(0, Math.min(list.length - 1, idx + dir))];
    if (target && target.id !== activeId) void loadSession(target.id);
  }

  const refreshSessions = useCallback(async () => {
    try { setSessions((await api.sessions()).sessions); } catch { /* offline */ }
  }, []);

  const loadSession = useCallback(async (id: string, record = true) => {
    setActiveId(id);
    if (record) {
      setHist((h) => {
        const cur = h.slice(0, histIdx + 1);
        if (cur[cur.length - 1] !== id) cur.push(id);
        return cur;
      });
      setHistIdx((i) => i + 1);
    }
    try {
      const { session } = await api.getSession(id);
      setWorkspacePath(session.workspace);
      // Expand persisted tool_calls/tool messages into compact activity rows, and
      // rebuild the "Worked for ..." line per turn from message timestamps.
      const expanded: UiMsg[] = [];
      let turnStart: number | null = null;
      let turnUserIdx = -1;
      let lastTs = 0;
      const closeTurn = (endTs: number) => {
        if (turnStart !== null && turnUserIdx >= 0 && endTs > turnStart) {
          // Original layout: the "Worked for ..." header sits right after the
          // user message, collapsing the turn's tool steps beneath it.
          expanded.splice(turnUserIdx + 1, 0, { role: "worked", content: fmtDuration(endTs - turnStart) });
        }
        turnStart = null; turnUserIdx = -1;
      };
      for (const m of session.messages as any[]) {
        if (m.role === "system") continue;
        const ts = typeof m.created_at === "number" ? m.created_at : 0;
        if (ts > 0) lastTs = ts;
        if (m.role === "user") {
          closeTurn(ts);
          turnStart = ts > 0 ? ts : null;
          expanded.push({ role: m.role, content: m.content, toolName: m.name });
          turnUserIdx = expanded.length - 1;
        } else if (m.role === "assistant" && Array.isArray(m.tool_calls)) {
          for (const tc of m.tool_calls) expanded.push({ role: "tool_call", content: JSON.stringify(tc.arguments ?? {}), toolName: tc.name, toolId: tc.id });
          if (m.content) expanded.push({ role: "assistant", content: m.content });
        } else if (m.role === "tool") {
          expanded.push({ role: "tool_result", content: m.content, toolName: m.name, toolId: m.tool_call_id, success: !String(m.content).startsWith("Error:") });
        } else {
          expanded.push({ role: m.role, content: m.content, toolName: m.name });
        }
      }
      closeTurn(lastTs);
      setMessages(expanded);
    } catch { setMessages([]); }
  }, [histIdx]);

  useEffect(() => {
    (async () => {
      try {
        await ensureDesktopBackend();
        let h: any = null;
        for (let attempt = 0; attempt < 12; attempt++) {
          try { h = await api.health(); break; } catch { await new Promise((r) => setTimeout(r, 500)); }
        }
        if (!h) throw new Error("server unreachable");
        setOnline(true);
        setStatus(`server ${h.status} · v${h.version}`);
        const cfg = await api.config();
        setProviderKind(String(cfg.config?.provider ?? "mock").replace("open_ai", "openai"));
        setModel(String(cfg.config?.model ?? "mock-1"));
        setBaseUrl(String(cfg.config?.base_url ?? ""));
        setPermissionMode(String(cfg.config?.permission_mode ?? "ask"));
        try { const st0 = ((await api.settings()).settings ?? {}) as Record<string, any>; if (st0.default_plan_mode === true) setPlanMode(true); if (st0.interface_mode === "office") { setOfficeMode(true); localStorage.setItem("zcode-interface-mode", "office"); } if (st0.computer_use_enabled === true) { localStorage.setItem("zcode-cu-enabled", "1"); setCuEnabled(true); } if (Array.isArray(st0.removed_workspaces)) { const rw = st0.removed_workspaces.map(String); setRemovedWorkspaces(rw); localStorage.setItem("zcode-removed-workspaces", JSON.stringify(rw)); } if (st0.shortcuts && typeof st0.shortcuts === "object") { try { const cur = JSON.parse(localStorage.getItem("zcode-shortcuts") ?? "{}"); if (!cur || Object.keys(cur).length === 0) localStorage.setItem("zcode-shortcuts", JSON.stringify(st0.shortcuts)); } catch { localStorage.setItem("zcode-shortcuts", JSON.stringify(st0.shortcuts)); } } } catch { /* ignore */ }
        setWorkspacePath(String(cfg.config?.workspace ?? ""));
        setTools((await api.tools()).tools);
        try {
          const pf = await (await fetch("/api/profiles")).json();
          if (Array.isArray(pf.profiles)) setProfiles(pf.profiles);
        } catch { /* ignore */ }
        try {
          const ex = await (await fetch(`${API_BASE}/api/extensions`)).json();
          const sk: any[] = Array.isArray(ex.extensions?.skills) ? ex.extensions.skills : [];
          setSlashSkills(sk.filter((s: any) => s.enabled !== false).map((s: any) => ({ name: String(s.name), desc: String(s.description || "Installed skill") })));
          const pl: any[] = Array.isArray(ex.extensions?.plugins) ? ex.extensions.plugins : [];
          setSlashPlugins(pl.filter((p: any) => p.enabled !== false).map((p: any) => ({
            name: String(p.name),
            desc: String(p.description || (Array.isArray(p.tools) && p.tools.length ? `Tools: ${p.tools.map((t: any) => t.name).join(", ")}` : "Plugin")),
            tools: (Array.isArray(p.tools) ? p.tools : []).map((t: any) => String(t.name ?? t)),
            hooks: (Array.isArray(p.hooks) ? p.hooks : []).map((h: any) => String(h.event ?? h.name ?? h)),
            caps: (Array.isArray(p.permissions) ? p.permissions : []).map(String),
          })));
        } catch { /* ignore */ }
        try {
          const wb = await (await fetch(`${API_BASE}/api/whiteboards`)).json();
          if (Array.isArray(wb.boards)) setMentionBoards(wb.boards.map((b: any) => ({ name: String(b.name), strokes: Number(b.strokes ?? 0), points: Number(b.points ?? 0) })));
        } catch { /* ignore */ }
        try {
          const mp = await (await fetch(`${API_BASE}/api/mcp/prompts`)).json();
          if (Array.isArray(mp.prompts)) setSlashMcpPrompts(mp.prompts.map((p: any) => ({ name: String(p.name), desc: String(p.description || `MCP prompt from ${p.server}`), server: String(p.server), args: (Array.isArray(p.arguments) ? p.arguments : []).map((a: any) => ({ name: String(a?.name ?? ""), required: a?.required === true })).filter((a: any) => a.name) })));
        } catch { /* ignore */ }
        try {
          const mr = await (await fetch(`${API_BASE}/api/mcp/resources`)).json();
          if (Array.isArray(mr.resources)) setSlashMcpResources(mr.resources.map((r: any) => ({ uri: String(r.uri), name: String(r.name || r.uri), desc: String(r.description || `MCP resource from ${r.server}`), server: String(r.server) })));
        } catch { /* ignore */ }
        await refreshSessions();
        const list = (await api.sessions()).sessions;
        if (list[0]) await loadSession(list[0].id);
        else {
          // Brand-new profile (no sessions yet): welcome with the tour once.
          // Server settings are authoritative; localStorage is only an
          // offline fallback (onClose persists both).
          try {
            const st = ((await api.settings()).settings ?? {}) as Record<string, any>;
            if (st.onboarding_done !== true) setTourOpen(true);
          } catch {
            if (localStorage.getItem("zcode-onboarded") !== "1") setTourOpen(true);
          }
        }
        // Silent background update check (desktop only, at most daily):
        // toast when a newer signed release exists; never auto-installs.
        try {
          const lastCheck = Number(localStorage.getItem("zcode-last-update-check") ?? 0);
          if ((window as any).__TAURI__ && Date.now() - lastCheck > 86_400_000) {
            localStorage.setItem("zcode-last-update-check", String(Date.now()));
            const { check } = await import("@tauri-apps/plugin-updater");
            const upd = await check();
            if (upd) pushToast(`Update available: v${upd.version} — open the Updates pane to install`);
          }
        } catch { /* offline or browser build: stay silent */ }
      } catch { setStatus("offline — start the Rust server (zcode-rust serve)"); } finally { setBooted(true); }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function newSession(workspaceOverride?: string) {
    try {
      const { session } = await api.createSession(model, workspaceOverride);
      setActiveId(session.id); setMessages([]); setWorkspacePath(session.workspace);
      setHist((h) => [...h.slice(0, histIdx + 1), session.id]); setHistIdx((i) => i + 1);
      await refreshSessions();
    } catch (e: any) { setStatus(`error: ${e?.message ?? e}`); }
  }
  function goBack() { if (histIdx > 0) { const id = hist[histIdx - 1]; setHistIdx(histIdx - 1); void loadSession(id, false); } }
  function goForward() { if (histIdx < hist.length - 1) { const id = hist[histIdx + 1]; setHistIdx(histIdx + 1); void loadSession(id, false); } }

  const { confirm, dialog: confirmDialog } = useConfirmDialog();
  async function deleteSession(id: string, ev: React.MouseEvent) {
    ev.stopPropagation();
    const title = sessions.find((s) => s.id === id)?.title ?? "this conversation";
    if (!(await confirm({ title: "Delete conversation?", description: `Delete "${title}"? This cannot be undone.`, confirmLabel: "Delete", destructive: true }))) return;
    await api.deleteSession(id).catch(() => {});
    pushToast("Conversation deleted");
    if (id === activeId) { setActiveId(""); setMessages([]); }
    await refreshSessions();
  }
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  function startRename(id: string) {
    setRenamingId(id);
    setRenameDraft(sessions.find((s) => s.id === id)?.title ?? "");
  }
  async function commitRename() {
    const id = renamingId;
    setRenamingId(null);
    if (!id || !renameDraft.trim()) return;
    await api.renameSession(id, renameDraft.trim()).catch(() => {});
    await refreshSessions();
    pushToast("Conversation renamed");
  }

  const [promptPick, setPromptPick] = useState<{ server: string; name: string; args: { name: string; required: boolean }[]; values: Record<string, string> } | null>(null);
  useEffect(() => { if (!slashMenu) setPromptPick(null); }, [slashMenu]);
  function pickSlashItem(it: SlashItem) {
    if (it.prompt && it.prompt.args.length > 0) {
      setPromptPick({ server: it.prompt.server, name: it.prompt.name, args: it.prompt.args, values: {} });
      return;
    }
    if (it.prompt) {
      setInput(`@mcp-prompt:${it.prompt.server}:${it.prompt.name} `);
    } else {
      setInput(`${it.insert ?? `/${it.name}`} `);
    }
    setSlashMenu(null);
    inputRef.current?.focus();
  }
  function submitPromptPick() {
    if (!promptPick) return;
    const obj: Record<string, string> = {};
    for (const a of promptPick.args) {
      const v = (promptPick.values[a.name] ?? "").trim();
      if (v) obj[a.name] = v;
      else if (a.required) { pushToast(`Argument ${a.name} is required for ${promptPick.name}`, "error"); return; }
    }
    const token = `@mcp-prompt:${promptPick.server}:${promptPick.name}` + (Object.keys(obj).length ? `:${encodeURIComponent(JSON.stringify(obj))}` : "");
    setInput(`${token} `);
    setPromptPick(null);
    setSlashMenu(null);
    inputRef.current?.focus();
  }

  function pickMention(insert: string) {
    const el = inputRef.current;
    const caret = el?.selectionStart ?? input.length;
    const upto = input.slice(0, caret);
    const rest = input.slice(caret);
    const next = upto.replace(/(?:^|\s)@([^\s@]*)$/, (m) => (m.startsWith("@") ? `${insert} ` : ` ${insert} `));
    setInput(next + rest);
    setMention(null);
    window.setTimeout(() => inputRef.current?.focus(), 0);
  }

  async function attachScreenshot() {
    try {
      const r = await api.execTool("computer_use", { op: "screenshot" });
      const path = String(r.result?.path ?? "");
      if (path) {
        setInput((cur) => (cur.trim() ? `${cur} @${path} ` : `@${path} `));
        pushToast(`Screenshot attached: ${path}`);
        inputRef.current?.focus();
      }
    } catch (e: any) { pushToast(String(e?.message ?? e), "error"); }
  }

  function startVoice() {
    const SR = (window as any).SpeechRecognition || (window as any).webkitSpeechRecognition;
    if (!SR) { pushToast("Voice input is not available in this webview — type your message instead", "error"); return; }
    try {
      const rec = new SR();
      rec.lang = navigator.language;
      rec.interimResults = false;
      rec.onresult = (ev: any) => {
        const text = [...ev.results[0]].map((r: any) => r.transcript).join("");
        if (text) setInput((cur) => (cur ? `${cur} ${text}` : text));
      };
      rec.onerror = () => pushToast("Voice input stopped (no speech recognized)", "error");
      rec.start();
      pushToast("Listening… speak now");
    } catch { pushToast("Voice input unavailable in this webview", "error"); }
  }

  async function send(textOverride?: string) {
    let text = (textOverride ?? input).trim(); if (!text) return;
    let displayText = text;
    if (text.startsWith("/")) {
      const [rawCmd, ...rest] = text.slice(1).split(/\s+/);
      const arg = rest.join(" ");
      const cmd = (rawCmd ?? "").toLowerCase();
      const local = (m: string) => setMessages((cur) => [...cur, { role: "assistant", content: m }]);
      setInput("");
      if (cmd === "help" || cmd === "") { local("Slash commands:\n" + SLASH_COMMANDS.map(([c, d]) => `- ${c} — ${d}`).join("\n")); return; }
      if (cmd === "new") { void newSession(); return; }
      if (cmd === "plan") { const on = arg === "off" ? false : arg === "on" ? true : !planMode; setPlanMode(on); pushToast(on ? "Plan mode on — read-only, plan only" : "Plan mode off"); return; }
      if (cmd === "settings") { openSettings("models"); return; }
      if (cmd === "files" || cmd === "terminal" || cmd === "git" || cmd === "tools" || cmd === "mcp" || cmd === "plugins") { setPaneTab(cmd); return; }
      if (cmd === "theme") { if (arg === "dark" || arg === "light" || arg === "system") setTheme(arg); else setTheme(theme === "dark" ? "light" : "dark"); return; }
      if (cmd === "model") { if (arg) { setModel(arg); pushToast(`Model: ${arg}`); } else pushToast(model); return; }
      if (cmd === "clear") { setMessages([]); return; }
      try {
        const r = await api.execTool("read_file", { path: `.zcode/commands/${cmd}.md` });
        const content = String(r.result?.content ?? "");
        if (!content.trim()) throw new Error("empty");
        text = content.includes("$ARGUMENTS")
          ? content.replace(/\$ARGUMENTS/g, arg)
          : content + (arg ? `\n\n${arg}` : "");
        void displayText;
      } catch {
        local(`Unknown command /${cmd}. Type /help for available commands.`);
        return;
      }
    }
    if (busy) {
      setQueue((q) => [...q, displayText]);
      setInput("");
      pushToast("Queued — will run after the current turn");
      return;
    }
    setInput(""); setBusy(true);
    let sid = activeId;
    if (!sid) { const { session } = await api.createSession(model); sid = session.id; setActiveId(sid); }
    turnStatsRef.current = { ok: 0, total: 0, files: new Map(), argsById: new Map() };
    turnStartRef.current = Date.now();
    setLastTurn(null);
    let sentText = text;
    const imagePaths: string[] = [];
    {
      // Structured mention tokens from the @ panel: skills, agents, sessions.
      for (const m of text.matchAll(/@skill:([A-Za-z0-9._-]+)/g)) {
        try {
          const r = await (await fetch(`${API_BASE}/api/extensions/skills/${encodeURIComponent(m[1])}`)).json();
          if (r?.content) sentText += `\n\n--- Skill ${m[1]} ---\n${String(r.content).slice(0, 8000)}`;
        } catch { /* unknown skill: ignore */ }
      }
      for (const m of text.matchAll(/@agent:([a-z-]+)/g)) {
        const ins = AGENT_INSTRUCTIONS[m[1]];
        if (ins) sentText += `\n\n[Agent instruction — ${m[1]}]\n${ins}`;
      }
      for (const m of text.matchAll(/@plugin:([A-Za-z0-9._-]+)/g)) {
        const p = slashPlugins.find((x) => x.name === m[1]);
        if (p) {
          const bits = [`Plugin: ${p.name}`, p.desc];
          if (p.tools.length) bits.push(`Tools: ${p.tools.join(", ")}`);
          if (p.hooks.length) bits.push(`Hooks: ${p.hooks.join(", ")}`);
          if (p.caps.length) bits.push(`Capabilities: ${p.caps.join(", ")}`);
          sentText += `\n\n--- ${bits.join("\n")} ---`;
        }
      }
      for (const m of text.matchAll(/@mcp-prompt:([A-Za-z0-9._-]+):([A-Za-z0-9._-]+)(?::([^\s]+))?/g)) {
        try {
          let argsQs = "";
          if (m[3]) {
            try { argsQs = `&arguments=${encodeURIComponent(decodeURIComponent(m[3]))}`; } catch { /* malformed args: ignore */ }
          }
          const r = await (await fetch(`${API_BASE}/api/mcp/prompts/get?server=${encodeURIComponent(m[1])}&name=${encodeURIComponent(m[2])}${argsQs}`)).json();
          const msgs: any[] = Array.isArray(r.result?.messages) ? r.result.messages : [];
          const lines = msgs.map((x: any) => {
            const c = x?.content;
            if (typeof c === "string") return `${x.role ?? "user"}: ${c}`;
            if (c && typeof c === "object") return `${x.role ?? "user"}: ${String(c.text ?? JSON.stringify(c))}`;
            return "";
          }).filter(Boolean);
          if (lines.length) sentText += `\n\n--- MCP prompt ${m[2]} (from ${m[1]}) ---\n${lines.join("\n").slice(0, 8000)}`;
        } catch { /* unknown prompt: ignore */ }
      }
      for (const m of text.matchAll(/@mcp-resource:([A-Za-z0-9._-]+):([^\s]+)/g)) {
        try {
          const uri = decodeURIComponent(m[2]);
          const r = await (await fetch(`${API_BASE}/api/mcp/resources/read?server=${encodeURIComponent(m[1])}&uri=${encodeURIComponent(uri)}`)).json();
          const contents: any[] = Array.isArray(r.result?.contents) ? r.result.contents : [];
          const lines = contents.map((c: any) => {
            if (typeof c?.text === "string") return c.text;
            if (c?.blob) return `[binary resource: ${c.mimeType ?? "application/octet-stream"}, ${String(c.blob).length} base64 chars]`;
            return JSON.stringify(c);
          }).filter(Boolean);
          if (lines.length) sentText += `\n\n--- MCP resource ${uri} (from ${m[1]}) ---\n${lines.join("\n").slice(0, 8000)}`;
        } catch { /* unknown resource: ignore */ }
      }
      for (const m of text.matchAll(/@whiteboard:([A-Za-z0-9._-]+)/g)) {
        try {
          const r = await fetch(`${API_BASE}/api/whiteboards/${encodeURIComponent(m[1])}`);
          if (r.ok) {
            const doc = await r.json();
            const strokes: unknown[] = Array.isArray(doc.strokes) ? doc.strokes : [];
            let points = 0;
            let minX = 1, minY = 1, maxX = 0, maxY = 0;
            for (const s of strokes) {
              const pts: unknown[] = Array.isArray(s) ? s : (Array.isArray((s as any)?.p) ? (s as any).p : []);
              for (const p of pts) {
                if (Array.isArray(p) && typeof p[0] === "number" && typeof p[1] === "number") {
                  points++;
                  minX = Math.min(minX, p[0]); maxX = Math.max(maxX, p[0]);
                  minY = Math.min(minY, p[1]); maxY = Math.max(maxY, p[1]);
                }
              }
            }
            sentText += `\n\n--- Whiteboard ${m[1]} ---\n${strokes.length} strokes, ${points} points, bounds x:[${minX.toFixed(2)}..${maxX.toFixed(2)}] y:[${minY.toFixed(2)}..${maxY.toFixed(2)}] (normalized 0..1). The sketch itself is attached as an image.`;
            // Render the sketch to a PNG data URL so vision-capable models see it.
            try {
              const cv = document.createElement("canvas");
              cv.width = 900; cv.height = 560;
              const ctx = cv.getContext("2d");
              if (ctx) {
                ctx.fillStyle = "#2b2b2b";
                ctx.fillRect(0, 0, cv.width, cv.height);
                ctx.lineWidth = 3;
                ctx.lineCap = "round";
                ctx.lineJoin = "round";
                for (const s of strokes) {
                  const pts: any[] = Array.isArray(s) ? s : (Array.isArray((s as any)?.p) ? (s as any).p : []);
                  if (pts.length === 0) continue;
                  ctx.strokeStyle = Array.isArray(s) ? "#e8e8e8" : String((s as any)?.c ?? "#e8e8e8");
                  ctx.beginPath();
                  const first = pts[0] as any;
                  ctx.moveTo(Number(first?.[0] ?? 0) * cv.width, Number(first?.[1] ?? 0) * cv.height);
                  for (let i = 1; i < pts.length; i++) {
                    const pt = pts[i] as any;
                    ctx.lineTo(Number(pt?.[0] ?? 0) * cv.width, Number(pt?.[1] ?? 0) * cv.height);
                  }
                  if (pts.length === 1) ctx.lineTo(Number(first?.[0] ?? 0) * cv.width + 0.1, Number(first?.[1] ?? 0) * cv.height);
                  ctx.stroke();
                }
                imagePaths.push(cv.toDataURL("image/png"));
              }
            } catch { /* canvas unavailable: stats text above still applies */ }
          }
        } catch { /* unknown board: ignore */ }
      }
      for (const m of text.matchAll(/@session:([0-9a-fA-F-]{8,})/g)) {
        try {
          const { session } = await api.getSession(m[1]);
          const lines = (session.messages as any[])
            .filter((x) => x.role === "user" || x.role === "assistant")
            .map((x) => `${x.role}: ${String(x.content ?? "").slice(0, 2000)}`);
          if (lines.length) sentText += `\n\n--- Context from session "${session.title}" ---\n${lines.join("\n").slice(0, 8000)}`;
        } catch { /* unknown session: ignore */ }
      }
      const paths = [...new Set([...text.matchAll(/@([^\s@]+)/g)].map((m) => m[1]).filter((p) => (p.includes("/") || p.includes(".")) && !/^(skill|agent|plugin|whiteboard|mcp-prompt|mcp-resource|session):/.test(p)))];
      for (const p of paths) {
        if (/\.(png|jpe?g|gif|webp)$/i.test(p)) {
          sentText += `\n\n[Attached image: @${p}]`;
          imagePaths.push(p);
          continue;
        }
        try {
          const r = await api.execTool("read_file", { path: p });
          const c = String(r.result?.content ?? "");
          if (c) sentText += `\n\n--- Context from @${p} ---\n${c.slice(0, 8000)}`;
        } catch { /* missing mention: ignore */ }
      }
    }
    setMessages((m) => [...m, { role: "user", content: displayText }]);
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
        turnStatsRef.current.argsById.set(e.id, e.arguments);
        setMessages((m) => [...m, { role: "tool_call", content: JSON.stringify(e.arguments), toolName: e.name, toolId: e.id }]);
      } else if (e.type === "tool_result") {
        const st = turnStatsRef.current;
        st.total += 1;
        if (e.success) st.ok += 1;
        const a = st.argsById.get(e.id) ?? {};
        const countLines = (s: string) => (s ? s.split("\n").length : 0);
        if (e.name === "write_file" && a.path) {
          const cur = st.files.get(a.path) ?? { add: 0, del: 0 };
          cur.add += countLines(a.content ?? ""); st.files.set(a.path, cur);
        } else if (e.name === "edit_file" && a.path) {
          const cur = st.files.get(a.path) ?? { add: 0, del: 0 };
          cur.add += countLines(a.new ?? ""); cur.del += countLines(a.old ?? ""); st.files.set(a.path, cur);
        }
        setMessages((m) => [...m, { role: "tool_result", content: e.output, toolName: e.name, success: e.success, toolId: e.id }]);
      } else if (e.type === "approval_requested") {
        setPendingApprovals((p) => [...p.filter((x) => x.id !== e.id), e]);
      } else if (e.type === "done") {
        const st = turnStatsRef.current;
        let adds = 0, dels = 0;
        st.files.forEach((v) => { adds += v.add; dels += v.del; });
        setLastTurn({ ok: st.ok, total: st.total, files: st.files.size, adds, dels });
        const worked = fmtDuration(Date.now() - turnStartRef.current);
        setMessages((m) => {
          let userIdx = -1;
          for (let j = m.length - 1; j >= 0; j--) { if (m[j].role === "user") { userIdx = j; break; } }
          if (userIdx < 0) return [...m, { role: "worked" as const, content: worked }];
          const c = [...m];
          c.splice(userIdx + 1, 0, { role: "worked", content: worked });
          return c;
        });
      } else if (e.type === "usage") setUsage(e.usage);
      else if (e.type === "error") setMessages((m) => [...m, { role: "error", content: e.message }]);
    };
    for (const t of attachedTexts) {
      sentText += `\n\n--- Context from @${t.name} ---\n${t.content.slice(0, 8000)}`;
    }
    if (attachedTexts.length) setAttachedTexts([]);
    const sendImages = [...imagePaths, ...pendingImages];
    if (pendingImages.length) setPendingImages([]);
    if (sendImages.length) pushToast(`Attaching ${sendImages.length} image(s) as multimodal content`);
    try { await streamChat(sid, sentText, onEvent, ac.signal, model, planMode, sendImages); }
    catch (err: any) { if (err?.name !== "AbortError") setMessages((m) => [...m, { role: "error", content: String(err?.message ?? err) }]); }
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
  async function changePermission(v: string) {
    setPermissionMode(v);
    await api.saveSettings({ permission_mode: v }).catch(() => {});
    setStatus(`permission mode: ${v} (applies to new runs)`);
    pushToast(`Permission mode: ${v}`);
  }
  const [wsDialogOpen, setWsDialogOpen] = useState(false);
  const [wsDraft, setWsDraft] = useState("");
  async function changeWorkspace(v: string) {
    if (v === "__custom__") {
      setWsDraft(workspacePath);
      setWsDialogOpen(true);
      return;
    }
    await applyWorkspace(v);
  }
  async function applyWorkspace(v: string) {
    const norm = normWs(v);
    if (norm && !knownWorkspaces.some((x) => x.toLowerCase() === norm.toLowerCase())) {
      const next = [...knownWorkspaces.map(normWs), norm];
      setKnownWorkspaces(next);
      try { localStorage.setItem("zcode-explicit-workspaces", JSON.stringify(next)); } catch { /* ignore */ }
    }
    setWorkspacePath(v);
    await api.saveSettings({ workspace_override: v }).catch(() => {});
    setStatus(`workspace: ${v} (new sessions use it)`);
  }
  async function saveSettingsProfile() {
    try {
      const r = await fetch("/api/profiles", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ name: "Custom", kind: providerKind, model, base_url: baseUrl }) });
      const j = await r.json();
      if (j.profile?.id) {
        await fetch(`/api/profiles/${j.profile.id}/activate`, { method: "POST" });
        setStatus(`provider saved & activated: ${providerKind} · ${model}`);
        const pf = await (await fetch("/api/profiles")).json();
        if (Array.isArray(pf.profiles)) setProfiles(pf.profiles);
      } else setStatus(`error: ${j.error ?? "save failed"}`);
    } catch (e: any) { setStatus(`error: ${e?.message ?? e}`); }
  }
  async function activateProfile(id: string) {
    await fetch(`/api/profiles/${id}/activate`, { method: "POST" }).catch(() => {});
    const pf = await (await fetch("/api/profiles")).json().catch(() => ({ profiles: [] }));
    if (Array.isArray(pf.profiles)) setProfiles(pf.profiles);
    const cfg = await api.config().catch(() => null);
    if (cfg) { setModel(String(cfg.config?.model ?? model)); setProviderKind(String(cfg.config?.provider ?? providerKind).replace("open_ai", "openai")); }
    setStatus("profile activated");
  }

  const paletteItems = useMemo(() => {
    const q = paletteQuery.trim().toLowerCase();
    const all: { id: string; label: string; hint?: string; icon: React.ReactNode; run: () => void }[] = [
      { id: "new", label: "New task", hint: "Ctrl+N", icon: <IconSparkle />, run: () => void newSession() },
      { id: "files", label: "Open Files", icon: <IconFolder />, run: () => setPaneTab("files") },
      { id: "terminal", label: "Open Terminal", icon: <IconTerminal />, run: () => setPaneTab("terminal") },
      { id: "tools", label: "Open Tools", icon: <IconWrench />, run: () => setPaneTab("tools") },
      { id: "mcp", label: "Open MCP servers", icon: <IconBlocks />, run: () => setPaneTab("mcp") },
      { id: "plugins", label: "Open Plugins & skills", icon: <IconKey />, run: () => setPaneTab("plugins") },
      { id: "git", label: "Open Git changes", icon: <IconGit />, run: () => setPaneTab("git") },
      { id: "browser", label: "Open Browser", icon: <IconGlobe />, run: () => setPaneTab("browser") },
      { id: "whiteboard", label: "Open Whiteboard", icon: <IconBrush />, run: () => setPaneTab("whiteboard") },
      { id: "automations", label: "Open Automations", icon: <IconTimer />, run: () => setPaneTab("automations") },
      { id: "settings", label: "Open Settings", icon: <IconGear />, run: () => openSettings("general") },
      { id: "tour", label: "Welcome tour", hint: "Ctrl+Shift+O", icon: <IconSparkle />, run: () => setTourOpen(true) },
      { id: "updates", label: "Check for updates", icon: <IconRefresh />, run: () => setPaneTab("updates") },
      { id: "theme", label: theme === "dark" ? "Switch to light theme" : "Switch to dark theme", icon: theme === "dark" ? <IconSun /> : <IconMoon />, run: () => setTheme(theme === "dark" ? "light" : "dark") },
      ...sessions.map((s) => ({ id: `sess-${s.id}`, label: s.title, hint: baseName(s.workspace), icon: <IconFolder />, run: () => void loadSession(s.id) })),
      ...paletteHits.filter((h: any) => !sessions.some((s) => s.id === h.id && (!q || s.title.toLowerCase().includes(q)))).map((h: any) => ({ id: `hit-${h.id}`, label: h.title, hint: String(h.snippet ?? "").slice(0, 48), icon: <IconSearch />, run: () => void loadSession(h.id) })),
      ...profiles.map((pr: any) => ({ id: `prof-${pr.id}`, label: `Activate profile: ${pr.name}`, hint: pr.model || pr.kind, icon: <IconKey />, run: () => void activateProfile(pr.id) })),
    ];
    return q ? all.filter((a) => a.id.startsWith("hit-") || a.label.toLowerCase().includes(q) || (a.hint ?? "").toLowerCase().includes(q)) : all;
  }, [paletteQuery, sessions, profiles, theme, loadSession, histIdx, paletteHits]);

  useEffect(() => {
    if (!booted) return;
    let live = true;
    const timer = window.setTimeout(() => {
      const qs = new URLSearchParams({ kind: providerKind, base_url: baseUrl });
      fetch(`${API_BASE}/api/models?${qs.toString()}`)
        .then((r) => r.json())
        .then((j) => { if (live && Array.isArray(j.models)) setLiveModels(j.models); })
        .catch(() => {});
    }, 600);
    return () => { live = false; window.clearTimeout(timer); };
  }, [booted, providerKind, baseUrl]);

  function downloadBlob(content: BlobPart, type: string, filename: string) {
    const blob = new Blob([content], { type });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    a.click();
    URL.revokeObjectURL(url);
  }

  function exportSession() {
    const title = sessions.find((s) => s.id === activeId)?.title ?? "conversation";
    const md = [`# ${title}`, "", ...messages.map((m) => `## ${m.role}${m.toolName ? ` · ${m.toolName}` : ""}\n\n${m.content}`)].join("\n");
    downloadBlob(md, "text/markdown", "zcode-conversation.md");
    pushToast("Conversation exported as Markdown");
  }

  async function exportSessionJson() {
    if (!activeId) return;
    try {
      const { session } = await api.getSession(activeId);
      downloadBlob(JSON.stringify(session, null, 2), "application/json", "zcode-conversation.json");
      pushToast("Conversation exported as JSON");
    } catch (e: any) { pushToast(`Export failed: ${e?.message ?? e}`, "error"); }
  }

  const grouped = useMemo(() => {
    const q = searchQ.trim().toLowerCase();
    const now = Date.now();
    const list = sessions.filter((s) => (!s.archived && (!q || s.title.toLowerCase().includes(q) || s.workspace.toLowerCase().includes(q))
      && (timeFilter === "all" || (timeFilter === "today" ? now - s.updated_at < 86_400_000 : now - s.updated_at < 7 * 86_400_000))));
    const map = new Map<string, SessionSummary[]>();
    const displayByLower = new Map<string, string>();
    for (const s of list) {
      const cleaned = normWs(s.workspace) || "—";
      const lower = cleaned.toLowerCase();
      if (!displayByLower.has(lower)) displayByLower.set(lower, cleaned);
      const key = displayByLower.get(lower)!;
      if (!map.has(key)) map.set(key, []);
      map.get(key)!.push(s);
    }
    return [...map.entries()];
  }, [sessions, searchQ, timeFilter]);
  const projectRows = useMemo(() => {
    const byLower = new Map<string, SessionSummary[]>();
    grouped.forEach(([ws, list]) => byLower.set(ws.toLowerCase(), list));
    const ordered: string[] = [];
    for (const [ws] of grouped) ordered.push(ws);
    if (!searchQ) for (const raw of knownWorkspaces) {
      const ws = normWs(raw);
      if (!byLower.has(ws.toLowerCase()) && !ordered.some((o) => o.toLowerCase() === ws.toLowerCase())) ordered.push(ws);
    }
    const removedLower = new Set(removedWorkspaces.map((w) => normWs(w).toLowerCase()));
    return ordered
      .filter((ws) => !removedLower.has(normWs(ws).toLowerCase()))
      .map((ws) => [ws, byLower.get(ws.toLowerCase()) ?? []] as const);
  }, [grouped, knownWorkspaces, searchQ, removedWorkspaces]);
  const allProjectsCollapsed = projectRows.length > 0 && projectRows.every(([ws]) => collapsedProjects.has(ws));
  function toggleProject(ws: string) {
    setCollapsedProjects((prev) => { const n = new Set(prev); if (n.has(ws)) n.delete(ws); else n.add(ws); return n; });
  }
  function toggleAllProjects() {
    setCollapsedProjects(allProjectsCollapsed ? new Set<string>() : new Set(projectRows.map(([ws]) => ws)));
  }
  const workspaces = useMemo(() => [...new Set([workspacePath, ...sessions.map((s) => s.workspace)].filter(Boolean))], [sessions, workspacePath]);
  const empty = messages.length === 0 && pendingApprovals.length === 0;
  // @-mention rows for the active category (root shows category rows instead).
  const mentionRows: { label: string; insert: string; desc?: string }[] = !mention || !mention.cat ? [] :
    mention.cat === "Files" ? mentionFiles.map((f) => ({ label: f, insert: `@${f}` })) :
    mention.cat === "Skills" ? slashSkills.filter((s) => !mention.q || s.name.toLowerCase().includes(mention.q.toLowerCase()) || s.desc.toLowerCase().includes(mention.q.toLowerCase())).map((s) => ({ label: s.name, insert: `@skill:${s.name}`, desc: s.desc })) :
    mention.cat === "Agents" ? SLASH_AGENTS.filter((a) => !mention.q || a.name.toLowerCase().includes(mention.q.toLowerCase())).map((a) => ({ label: a.name, insert: `@agent:${a.name}`, desc: a.desc })) :
    mention.cat === "Plugins" ? slashPlugins.filter((p) => !mention.q || p.name.toLowerCase().includes(mention.q.toLowerCase()) || p.desc.toLowerCase().includes(mention.q.toLowerCase())).map((p) => ({ label: p.name, insert: `@plugin:${p.name}`, desc: p.desc })) :
    mention.cat === "Whiteboards" ? mentionBoards.filter((b) => !mention.q || b.name.toLowerCase().includes(mention.q.toLowerCase())).map((b) => ({ label: b.name, insert: `@whiteboard:${b.name}`, desc: `${b.strokes} strokes` })) :
    sessions.filter((s) => !s.archived && (!mention.q || s.title.toLowerCase().includes(mention.q.toLowerCase()) || s.workspace.toLowerCase().includes(mention.q.toLowerCase()))).slice(0, 8).map((s) => ({ label: s.title, insert: `@session:${s.id}`, desc: `${baseName(s.workspace)} · ${relTime(s.updated_at)}` }));

  const openPane = (tab: Exclude<PaneTab, null>) => setPaneTab((cur) => (cur === tab ? null : tab));

  let lastAssistantIdx = -1;
  messages.forEach((m, idx) => { if (m.role === "assistant") lastAssistantIdx = idx; });

  const workspaceDropdown = (trigger: React.ReactNode) => (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>{trigger}</DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {workspaces.map((w) => (
          <DropdownMenuItem key={w} checked={workspacePath === w} onSelect={() => void changeWorkspace(w)}>{cleanPath(w)}</DropdownMenuItem>
        ))}
        <DropdownMenuItem onSelect={() => void changeWorkspace("__custom__")}>Custom path…</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );

  const splash = splashPhase !== "gone" ? (
    <div className={`boot-splash ${splashPhase === "leaving" ? "leaving" : ""}`} aria-hidden>
      <img className="boot-logo" src="icon.png" alt="" />
      <div className="boot-name">Zcode-Rust</div>
      <div className="boot-bar"><span /></div>
    </div>
  ) : null;

  if (settingsOpen) {
    return (
      <TooltipProvider>
        {splash}
        <Suspense fallback={<div className="settings-loading">Loading settings…</div>}>
        <SettingsView
          initialPage={settingsPage}
          onBack={() => setSettingsOpen(false)}
          theme={theme}
          onThemeChange={setTheme}
          workspacePath={workspacePath}
          onWorkspaceChange={(path) => void changeWorkspace(path)}
          model={model}
          onModelChange={setModel}
          pushToast={pushToast}
          onAfterDataChange={() => void refreshSessions()}
          onOpenPaneTab={(tab) => { setSettingsOpen(false); setPaneTab(tab as PaneTab); }}
        />
        </Suspense>
        <OnboardingTour open={tourOpen} onClose={() => { setTourOpen(false); localStorage.setItem("zcode-onboarded", "1"); void api.saveSettings({ onboarding_done: true }).catch(() => {}); }} />
      </TooltipProvider>
    );
  }

  return (
    <TooltipProvider>
    {splash}
    <div
      className={`shell ${paneTab ? "pane-open" : ""} ${sidebarCollapsed ? "sidebar-collapsed" : ""} ${fullView ? "full-view" : ""}`}
      style={fullView ? { gridTemplateColumns: "1fr" } : paneTab ? { gridTemplateColumns: `${sidebarCollapsed ? 60 : 252}px 1fr ${paneWidth}px` } : undefined}
    >
      <aside className="sidebar">
        <div className="brand-row" onMouseDown={headerDragStart} onDoubleClick={headerDragDoubleClick}>
          <img className="logo-img" src="icon.png" alt="Zcode-Rust" />
          <button className="icon-btn" onClick={goBack} disabled={histIdx <= 0} title="Back" aria-label="Back"><IconChevronLeft /></button>
          <button className="icon-btn" onClick={goForward} disabled={histIdx >= hist.length - 1} title="Forward" aria-label="Forward"><IconChevronRight /></button>
          <Tip label={sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar"}><button className="icon-btn" aria-label="Toggle sidebar" onClick={() => { const v = !sidebarCollapsed; setSidebarCollapsed(v); localStorage.setItem("zcode-sidebar", v ? "collapsed" : "expanded"); }}><IconPanelLeft /></button></Tip>
        </div>
        <nav className="nav">
          <button className="nav-item" onClick={() => void newSession()}><IconSparkle /> <span className="nav-label">New task</span> <kbd>Ctrl+N</kbd></button>
          <button className={`nav-item ${paneTab === "automations" ? "active" : ""}`} onClick={() => openPane("automations")}><IconTimer /> <span className="nav-label">Automations</span></button>
          <button className={`nav-item ${paneTab === "plugins" ? "active" : ""}`} onClick={() => openPane("plugins")}><IconBlocks /> <span className="nav-label">Plugin Marketplace</span></button>
        </nav>
        <div className="task-head">
          <span>Task list</span>
          <span className="task-head-actions">
            <Tip label="Search tasks"><button className="icon-btn" aria-label="Search tasks" onClick={() => setSearchOpen((v) => !v)}><IconSearch /></button></Tip>
            <DropdownMenu>
              <DropdownMenuTrigger asChild><button className="icon-btn" aria-label="Filter tasks"><IconSliders /></button></DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem checked={timeFilter === "all"} onSelect={() => setTimeFilter("all")}>All tasks</DropdownMenuItem>
                <DropdownMenuItem checked={timeFilter === "today"} onSelect={() => setTimeFilter("today")}>Today</DropdownMenuItem>
                <DropdownMenuItem checked={timeFilter === "week"} onSelect={() => setTimeFilter("week")}>This week</DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </span>
        </div>
        {searchOpen && (
          <div className="search-row">
            <IconSearch />
            <input autoFocus value={searchQ} onChange={(e) => setSearchQ(e.target.value)} placeholder="Search tasks…" aria-label="Search tasks" />
          </div>
        )}
        <div className="session-list">
          {contentHits.length > 0 && (
            <>
              <div className="task-section-label">Content matches</div>
              {contentHits.map((h: any) => (
                <button key={h.id} type="button" className="content-hit" onClick={() => void loadSession(h.id)}>
                  <span className="content-hit-title">{h.title}</span>
                  <span className="content-hit-snippet">…{h.snippet}…</span>
                </button>
              ))}
            </>
          )}
          {projectRows.length > 0 && (
            <div className="task-section-head">
              <button type="button" className="task-section-toggle" onClick={toggleAllProjects} aria-expanded={!allProjectsCollapsed}>
                <IconChevronDown className={allProjectsCollapsed ? "rotate-[-90deg]" : ""} /> Projects
              </button>
              <span className="spacer" />
              <Tip label={allProjectsCollapsed ? "Expand all projects" : "Collapse all projects"}><button type="button" className="icon-btn project-collapse-all" aria-label="Collapse all projects" onClick={toggleAllProjects}><IconChevronDown className={allProjectsCollapsed ? "rotate-[-90deg]" : ""} /></button></Tip>
            </div>
          )}
          {projectRows.map(([ws, list]) => (
            <div key={ws} className="project-group">
              <div className="project-title">
                <button type="button" className="project-toggle" onClick={() => toggleProject(ws)} aria-expanded={!collapsedProjects.has(ws)} title={cleanPath(ws)}><IconFolder /> <span>{baseName(ws)}</span></button>
                <span className="spacer" />
                <button type="button" className="icon-btn project-new" title="New task in this workspace" aria-label="New task" onClick={() => void newSession(ws)}><IconPlus /></button>
              </div>
              {!collapsedProjects.has(ws) && list.map((s) => (
                <div key={s.id} className={`session-row ${s.id === activeId ? "active" : ""}`} onClick={() => void loadSession(s.id)}>
                  {renamingId === s.id ? (
                    <input
                      autoFocus
                      className="session-rename-input"
                      value={renameDraft}
                      aria-label="Rename conversation"
                      onClick={(e) => e.stopPropagation()}
                      onChange={(e) => setRenameDraft(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") { e.preventDefault(); void commitRename(); }
                        if (e.key === "Escape") { e.preventDefault(); setRenamingId(null); }
                      }}
                      onBlur={() => void commitRename()}
                    />
                  ) : (
                    <>
                      <span className="session-title">{s.title}</span>
                      <span className="session-time">{relTime(s.updated_at)}</span>
                      <span className="session-actions">
                        <button title="Rename" aria-label="Rename conversation" onClick={(e) => { e.stopPropagation(); startRename(s.id); }}><IconPencil /></button>
                        <button title="Delete" aria-label="Delete conversation" onClick={(e) => void deleteSession(s.id, e)}><IconTrash /></button>
                      </span>
                    </>
                  )}
                </div>
              ))}
              {!collapsedProjects.has(ws) && list.length === 0 && <p className="project-empty">No tasks yet.</p>}
            </div>
          ))}
          {!booted && (
            <div className="pad" aria-label="Loading conversations">
              <Skeleton className="mb-2 h-8 w-full" />
              <Skeleton className="mb-2 h-8 w-4/5" />
              <Skeleton className="h-8 w-3/5" />
            </div>
          )}
          {sessions.some((s) => !s.archived && !s.workspace) && <div className="task-section-label">Tasks</div>}
          {booted && sessions.length === 0 && projectRows.length === 0 && <p className="muted pad">No tasks yet.</p>}
          {sessions.length > 0 && grouped.length === 0 && <p className="muted pad">No tasks match “{searchQ}”.</p>}
        </div>
        <button className="sidebar-account" onClick={() => openSettings("general")} title={status} aria-label="Account and settings">
          <span className="account-avatar">Z</span>
          <span className="account-name">{online ? "Local workspace" : "Offline"}</span>
          <span className="spacer" />
          <IconDevice className="account-device" />
          <IconGear />
        </button>
      </aside>

      <main className={`main ${empty ? "is-empty" : ""}`}>
        <header className="app-header" onMouseDown={headerDragStart} onDoubleClick={headerDragDoubleClick}>
          {!empty && (
            <>
              {workspaceDropdown(
                <button type="button" className="icon-btn" aria-label="Workspace" title={cleanPath(workspacePath)}><IconFolder /></button>
              )}
              <span className="header-title">{sessions.find((s) => s.id === activeId)?.title ?? "New task"}</span>
              <DropdownMenu>
                <DropdownMenuTrigger asChild><button className="icon-btn" aria-label="Conversation actions"><IconMore /></button></DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuItem onSelect={() => { setPaletteOpen(true); setPaletteQuery(""); setPaletteIdx(0); }}>Command palette<span className="menu-hint">Ctrl+K</span></DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => { if (activeId) startRename(activeId); }}>Rename conversation</DropdownMenuItem>
                  <DropdownMenuItem onSelect={exportSession}>Export as Markdown</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => void exportSessionJson()}>Export as JSON</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => { if (activeId) void deleteSession(activeId, { stopPropagation: () => {} } as React.MouseEvent); }}>Delete conversation</DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </>
          )}
          <span className="spacer" />
          {!empty && workspaceDropdown(
            <button type="button" className="header-ws-btn" aria-label="Workspace" title={cleanPath(workspacePath)}>
              <IconFolder className="folder-amber" /> <IconChevronDown className="chev" />
            </button>
          )}
          {!empty && <Tip label="Export conversation (Markdown)"><button className="icon-btn" aria-label="Export conversation" onClick={exportSession}><IconShare /></button></Tip>}
          <Tip label="Documentation"><a className="icon-btn" href="https://github.com/ToTheBlankWorld/Zcode-Rust" target="_blank" rel="noreferrer" aria-label="Documentation"><IconHelp /></a></Tip>
          <Tip label="Toggle terminal"><button className={`icon-btn ${termOpen ? "active" : ""}`} aria-label="Toggle terminal" aria-pressed={termOpen} onClick={() => setTermOpen((v) => !v)}><IconTerminal /></button></Tip>
          <Tip label="Toggle side panel"><button className="icon-btn" aria-label="Toggle side panel" onClick={() => setPaneTab((cur) => (cur ? null : "files"))}><IconPanel /></button></Tip>
          {!paneTab && <WindowControls />}
        </header>
        {findOpen && !empty && (
          <div className="find-bar" role="search">
            <IconSearch />
            <input
              ref={findInputRef}
              value={findQ}
              onChange={(e) => setFindQ(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  if (findMatches.length) setFindIdx((i) => e.shiftKey ? (i - 1 + findMatches.length) % findMatches.length : (i + 1) % findMatches.length);
                }
              }}
              placeholder="Find in task…"
              aria-label="Find in task"
            />
            <span className="muted">{findQ ? `${findMatches.length ? Math.min(findIdx + 1, findMatches.length) : 0}/${findMatches.length}` : ""}</span>
            <button type="button" className="icon-btn" aria-label="Previous match" onClick={() => findMatches.length && setFindIdx((i) => (i - 1 + findMatches.length) % findMatches.length)}><IconChevronLeft /></button>
            <button type="button" className="icon-btn" aria-label="Next match" onClick={() => findMatches.length && setFindIdx((i) => (i + 1) % findMatches.length)}><IconChevronRight /></button>
            <button type="button" className="icon-btn" aria-label="Close find" onClick={() => setFindOpen(false)}><IconX /></button>
          </div>
        )}
        <div className="messages" key={activeId}>
          {empty && (
            <div className="empty-hero">
              <img className="empty-watermark" src="z-watermark.svg" alt="" aria-hidden />
              <h2>{greeting()}</h2>
            </div>
          )}
          {pendingApprovals.map((a) => (
            <article key={a.id} className="msg approval-card">
              <header className="flex items-center gap-2">Approval required · {a.tool} <Badge tone={a.risk === "critical" || a.risk === "high" ? "danger" : a.risk === "medium" ? "rust" : "ok"}>{a.risk} risk</Badge></header>
              <p>{a.reason}</p>
              <pre>{JSON.stringify(a.arguments, null, 2)}</pre>
              <div className="approval-actions">
                <Button onClick={() => void decide(a.id, "allow_once")}>Allow once</Button>
                <Button variant="outline" onClick={() => void decide(a.id, "allow_session")}>Allow for session</Button>
                <Button variant="danger" onClick={() => void decide(a.id, "deny")}>Deny</Button>
              </div>
            </article>
          ))}
          {messages.map((m, i) => {
            const msgTime = new Date(sessions.find((s) => s.id === activeId)?.updated_at ?? Date.now()).toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
            const callArgs = m.toolId ? (messages.find((x) => x.toolId === m.toolId && x.role === "tool_call")?.content ?? "{}") : "{}";
            // Tool rows belong to the nearest preceding "worked" header (turn
            // start, original layout); collapsed headers hide their steps.
            // Rows of the in-progress turn have no header yet and stay visible.
            let govWorked = -1;
            for (let j = i - 1; j >= 0; j--) {
              if (messages[j].role === "worked") { govWorked = j; break; }
              if (messages[j].role === "user") break;
            }
            const turnCollapsed = govWorked >= 0 && !expandedWorked.has(govWorked);
            if (m.role === "worked") {
              const open = expandedWorked.has(i);
              let hasSteps = false;
              for (let j = i + 1; j < messages.length && messages[j].role !== "user" && messages[j].role !== "worked"; j++) {
                if (messages[j].role === "tool_call" || messages[j].role === "tool_result") { hasSteps = true; break; }
              }
              return (
                <div key={i} className="worked-wrap">
                  <button className="worked-line" aria-expanded={open} aria-label={`Worked for ${m.content}`} onClick={() => setExpandedWorked((prev) => { const n = new Set(prev); if (n.has(i)) n.delete(i); else n.add(i); return n; })}>Worked for {m.content} <span className="worked-chev">{open ? "⌄" : "›"}</span></button>
                  {open && !hasSteps && <p className="worked-detail">No tool calls in this turn</p>}
                </div>
              );
            }
            if (m.role === "tool_call") {
              if (officeMode || turnCollapsed) return null;
              return <p key={i} className="tool-call-line" data-msgidx={i}><IconWrench /> {toolCallLabel(m.toolName, m.content)}</p>;
            }
            if (m.role === "tool_result") {
              if (turnCollapsed) return null;
              const expanded = expandedTools.has(i);
              return (
                <div key={i} className="tool-result-line" data-msgidx={i}>
                  <button className="tool-result-head" onClick={() => setExpandedTools((prev) => { const n = new Set(prev); if (n.has(i)) n.delete(i); else n.add(i); return n; })} aria-expanded={expanded}>
                    {m.success ? <span className="tool-ok">✓</span> : <span className="tool-fail">✗</span>}
                    <span className="tool-summary">{toolSummary(m.toolName, m.content, callArgs)}</span>
                    <span className="tool-chev">{expanded ? "▾" : "▸"}</span>
                  </button>
                  {expanded && <pre className="tool-raw">{cleanPath(m.content)}</pre>}
                </div>
              );
            }
            return (
              <article key={i} className={`msg group relative ${m.role} ${findOpen && findMatches.includes(i) ? "find-hit" : ""}`} data-msgidx={i}>
                {!(m.role === "assistant" && i === lastAssistantIdx) && <button className="msg-copy" title="Copy message" aria-label="Copy message" onClick={() => { void navigator.clipboard?.writeText(m.content).then(() => pushToast("Message copied")); }}><IconCopy /></button>}
                {m.role !== "assistant" && m.role !== "user" && <header>{m.role}{m.toolName ? ` · ${m.toolName}` : ""}{m.success === false ? " · failed" : ""}</header>}
                {m.role === "assistant" ? (<>
                  {renderRich(cleanPath(m.content))}{busy && i === messages.length - 1 && <span className="stream-caret" aria-hidden />}
                  {extractUrls(m.content).map((u) => {
                    let host = u;
                    try { host = new URL(u).host; } catch { /* keep raw */ }
                    return (
                      <div key={u} className="link-card">
                        <span className="link-card-icon"><IconGlobe /></span>
                        <span className="link-card-text"><strong>{host}</strong><small>Website</small></span>
                        <a className="link-card-open" href={u} target="_blank" rel="noreferrer">Open <IconChevronDown className="rotate-[-90deg]" /></a>
                      </div>
                    );
                  })}
                  {i === lastAssistantIdx && (
                    <div className="msg-actions">
                      <button aria-label="Copy message" title="Copy message" onClick={() => { void navigator.clipboard?.writeText(m.content).then(() => pushToast("Message copied")); }}><IconCopy /></button>
                      <button aria-label="Good response" title="Good response" className={votes.has(`${i}:up`) ? "voted" : ""} onClick={() => setVotes((prev) => { const n = new Set(prev); const k = `${i}:up`; if (n.has(k)) n.delete(k); else { n.add(k); n.delete(`${i}:down`); } return n; })}><IconThumbsUp /></button>
                      <button aria-label="Bad response" title="Bad response" className={votes.has(`${i}:down`) ? "voted" : ""} onClick={() => setVotes((prev) => { const n = new Set(prev); const k = `${i}:down`; if (n.has(k)) n.delete(k); else { n.add(k); n.delete(`${i}:up`); } return n; })}><IconThumbsDown /></button>
                      <button aria-label="Share" title="Share" onClick={exportSession}><IconShare /></button>
                      <span className="msg-time">{msgTime}</span>
                    </div>
                  )}
                </>) : (<>
                  <pre>{cleanPath(m.content)}</pre>
                  {m.role === "user" && (
                    <div className="msg-actions user-actions">
                      <button aria-label="Copy message" title="Copy message" onClick={() => { void navigator.clipboard?.writeText(m.content).then(() => pushToast("Message copied")); }}><IconCopy /></button>
                      <button aria-label="Edit message" title="Edit (load into composer)" onClick={() => { setInput(m.content); inputRef.current?.focus(); }}><IconPencil /></button>
                    </div>
                  )}
                </>)}
              </article>
            );
          })}
          {busy && <p className="thinking flex items-center gap-2"><IconLoader className="animate-spin" /> Thinking…</p>}
          <div ref={bottomRef} />
        </div>

        <div className="composer-wrap">
          {lastTurn && !busy && (
            <div className="status-pills">
              <span className="status-pill"><span className="pill-ok">✓</span> Completed {lastTurn.total > 0 ? `${lastTurn.ok}/${lastTurn.total}` : ""}</span>
              {lastTurn.files > 0 && (
                <span className="status-pill"><IconFileDiff /> {lastTurn.files} file{lastTurn.files === 1 ? "" : "s"} changed <span className="pill-add">+{lastTurn.adds}</span> <span className="pill-del">−{lastTurn.dels}</span></span>
              )}
            </div>
          )}
          {queue.length > 0 && (
            <div className="queue-row">
              <span>Queued {queue.length} message{queue.length === 1 ? "" : "s"} — runs after the current turn</span>
              <button type="button" onClick={() => setQueue([])}>Clear queue</button>
            </div>
          )}
          <form className="composer-card" onSubmit={(e) => { e.preventDefault(); void send(); }}>
            {empty && (
              <div className="composer-context">
                {workspaceDropdown(
                  <Button type="button" variant="ghost" size="sm" className="composer-ws" aria-label="Workspace"><IconFolder /> {baseName(workspacePath) || "Workspace"} <IconChevronDown /></Button>
                )}
                <button type="button" className="icon-btn" title="Add workspace folder" aria-label="Add workspace folder" onClick={() => void changeWorkspace("__custom__")}><IconPlus /></button>
              </div>
            )}
            <textarea ref={inputRef} value={input} onChange={(e) => {
              const v = e.target.value;
              setInput(v);
              const caret = e.target.selectionStart ?? v.length;
              const m = v.slice(0, caret).match(/(?:^|\s)@([^\s@]*)$/);
              setMention(m ? { q: m[1], cat: null, idx: 0 } : null);
              const sm = v.match(/^\/([^\s]*)$/);
              if (sm) {
                const q = sm[1].toLowerCase();
                const byQuery = (it: SlashItem) => !q || it.name.toLowerCase().includes(q) || it.desc.toLowerCase().includes(q);
                const commands: SlashItem[] = [
                  ...SLASH_COMMANDS.map(([c, d]) => ({ name: c.slice(1), desc: d, section: "Commands" })),
                  ...customCommands.map((c) => ({ name: c, desc: "Custom command", section: "Commands" })),
                  ...slashMcpPrompts.map((p) => ({ name: p.name, desc: p.desc, section: "Commands", prompt: { server: p.server, name: p.name, args: p.args } })),
                  ...slashMcpResources.map((r) => ({ name: r.name, desc: r.desc, section: "Commands", insert: `@mcp-resource:${r.server}:${encodeURIComponent(r.uri)}` })),
                ].filter(byQuery);
                const skills: SlashItem[] = slashSkills.map((s) => ({ name: s.name, desc: s.desc, section: "Skills" })).filter(byQuery);
                const agents: SlashItem[] = SLASH_AGENTS.filter(byQuery);
                setSlashMenu({ items: [...commands, ...skills, ...agents], idx: 0, query: q });
              } else {
                setSlashMenu(null);
              }
            }} rows={2}
              onPaste={(e) => {
                const files = [...e.clipboardData.files].filter((f) => f.type.startsWith("image/"));
                if (!files.length) return;
                e.preventDefault();
                for (const f of files.slice(0, 4)) {
                  const reader = new FileReader();
                  reader.onload = () => {
                    const url = String(reader.result ?? "");
                    if (url) setPendingImages((prev) => (prev.length >= 4 ? prev : [...prev, url]));
                  };
                  reader.readAsDataURL(f);
                }
                pushToast("Image pasted — will attach on send");
              }}
              placeholder={messages.length ? "Ask for follow-up changes" : "Ask ZCode anything, @ to add context, / for commands or capabilities"}
              onKeyDown={(e) => {
                if (slashMenu && slashMenu.items.length > 0) {
                  if (e.key === "ArrowDown") { e.preventDefault(); setSlashMenu((m) => (m ? { ...m, idx: (m.idx + 1) % m.items.length } : m)); return; }
                  if (e.key === "ArrowUp") { e.preventDefault(); setSlashMenu((m) => (m ? { ...m, idx: (m.idx - 1 + m.items.length) % m.items.length } : m)); return; }
                  if ((e.key === "Enter" || e.key === "Tab") && slashMenu.items[slashMenu.idx]) { e.preventDefault(); pickSlashItem(slashMenu.items[slashMenu.idx]); return; }
                  if (e.key === "Escape") { setSlashMenu(null); return; }
                }
                if (mention) {
                  const rowCount = mention.cat === null ? MENTION_CATS.length : mentionRows.length;
                  if (e.key === "ArrowDown") { e.preventDefault(); setMention((m) => (m ? { ...m, idx: Math.min(m.idx + 1, Math.max(0, rowCount - 1)) } : m)); return; }
                  if (e.key === "ArrowUp") { e.preventDefault(); setMention((m) => (m ? { ...m, idx: Math.max(m.idx - 1, 0) } : m)); return; }
                  if (e.key === "Escape") { e.preventDefault(); setMention((m) => (m ? (m.cat ? { ...m, cat: null, idx: 0 } : null) : m)); return; }
                  if (e.key === "Enter" || e.key === "Tab") {
                    e.preventDefault();
                    if (mention.cat === null) {
                      const c = MENTION_CATS[mention.idx];
                      if (c) setMention((m) => (m ? { ...m, cat: c.id, idx: 0 } : m));
                    } else if (mentionRows[mention.idx]) {
                      pickMention(mentionRows[mention.idx].insert);
                    }
                    return;
                  }
                }
                { // Composer-scope shortcuts (rebindable in Settings → Keyboard Shortcuts)
                  const b = currentBindings();
                  const sendCombo = b.composerSend === undefined ? "enter" : b.composerSend;
                  const nlCombo = b.composerInsertNewline === undefined ? "shift+enter" : b.composerInsertNewline;
                  if (sendCombo && comboMatches(e, sendCombo)) { e.preventDefault(); void send(); return; }
                  if (nlCombo && comboMatches(e, nlCombo)) {
                    e.preventDefault();
                    const ta = inputRef.current;
                    if (ta) {
                      const s = ta.selectionStart ?? input.length;
                      const en = ta.selectionEnd ?? s;
                      const next = input.slice(0, s) + "\n" + input.slice(en);
                      setInput(next);
                      requestAnimationFrame(() => { ta.focus(); ta.setSelectionRange(s + 1, s + 1); });
                    }
                    return;
                  }
                }
              }} />
            {slashMenu && (
              <div className="mention-menu slash" role="listbox" aria-label="Commands and capabilities">
                {promptPick && (
                  <div className="prompt-args-form">
                    <div className="prompt-args-title">MCP prompt <strong>{promptPick.name}</strong> <span className="muted">from {promptPick.server}</span></div>
                    {promptPick.args.map((a, i) => (
                      <label key={a.name} className="prompt-args-field">
                        <span>{a.name}{a.required ? " (required)" : " (optional)"}</span>
                        <input
                          autoFocus={i === 0}
                          value={promptPick.values[a.name] ?? ""}
                          onChange={(e) => setPromptPick((p) => (p ? { ...p, values: { ...p.values, [a.name]: e.target.value } } : p))}
                          onKeyDown={(e) => {
                            if (e.key === "Escape") { e.preventDefault(); setPromptPick(null); }
                            if (e.key === "Enter") { e.preventDefault(); submitPromptPick(); }
                          }}
                          aria-label={`Prompt argument ${a.name}`}
                          placeholder={a.name}
                        />
                      </label>
                    ))}
                    <div className="prompt-args-actions">
                      <Button type="button" size="sm" variant="ghost" onClick={() => setPromptPick(null)}>Cancel</Button>
                      <span className="spacer" />
                      <Button type="button" size="sm" onClick={submitPromptPick}>Use prompt</Button>
                    </div>
                  </div>
                )}
                <div className="slash-list">
                  {(() => {
                    let flat = -1;
                    return ["Commands", "Skills", "Agents"].map((section) => {
                      const rows = slashMenu.items.filter((it) => it.section === section);
                      return (
                        <div key={section}>
                          <div className="slash-section">{section}</div>
                          {rows.length === 0 ? (
                            <div className="slash-empty">{SLASH_SECTION_EMPTY[section]}</div>
                          ) : rows.map((it) => {
                            flat += 1;
                            const ii = flat;
                            return (
                              <button type="button" key={`${section}-${it.name}`} role="option" aria-selected={ii === slashMenu.idx} className={`mention-item slash-item ${ii === slashMenu.idx ? "active" : ""}`} onMouseDown={(e) => { e.preventDefault(); pickSlashItem(it); }}>
                                <span className="slash-label">{it.prompt || it.insert ? `@${it.name}` : `/${it.name}`}</span>
                                <span className="mention-desc">{it.desc}</span>
                              </button>
                            );
                          })}
                        </div>
                      );
                    });
                  })()}
                </div>
                {!slashMenu.query && (
                  <div className="slash-foot"><IconInfo /> <span>Type to search commands, skills, or agents</span></div>
                )}
              </div>
            )}
            {mention && (
              <div className="mention-menu slash" role="listbox" aria-label="Mention">
                {mention.cat === null ? (
                  <>
                    <div className="slash-list">
                      {MENTION_CATS.map((c, ii) => (
                        <button type="button" key={c.id} role="option" aria-selected={ii === mention.idx} className={`mention-item slash-item ${ii === mention.idx ? "active" : ""}`} onMouseDown={(e) => { e.preventDefault(); setMention((m) => (m ? { ...m, cat: c.id, idx: 0 } : m)); inputRef.current?.focus(); }}>
                          <span className="slash-label">{c.id}</span>
                          <span className="mention-desc">{c.desc}</span>
                        </button>
                      ))}
                    </div>
                    <div className="slash-foot"><IconInfo /> <span>Type to search files, skills, agents, plugins, or conversations</span></div>
                  </>
                ) : (
                  <>
                    <div className="mention-cat-head">
                      <button type="button" className="mention-back" onMouseDown={(e) => { e.preventDefault(); setMention((m) => (m ? { ...m, cat: null, idx: 0 } : m)); inputRef.current?.focus(); }}><IconChevronLeft /> Back to categories</button>
                      <span className="mention-cat-title">{mention.cat}</span>
                    </div>
                    <div className="slash-list">
                      {mentionRows.length === 0 ? (
                        <div className="slash-empty">{MENTION_CATS.find((c) => c.id === mention.cat)?.empty ?? "No matching mention results"}</div>
                      ) : mentionRows.map((row, ii) => (
                        <button type="button" key={`${mention.cat}-${row.insert}`} role="option" aria-selected={ii === mention.idx} className={`mention-item slash-item mono ${ii === mention.idx ? "active" : ""}`} onMouseDown={(e) => { e.preventDefault(); pickMention(row.insert); }}>
                          <span className="slash-label">{row.label}</span>
                          {row.desc && <span className="mention-desc">{row.desc}</span>}
                        </button>
                      ))}
                    </div>
                  </>
                )}
              </div>
            )}
            <input ref={imageInputRef} type="file" accept="image/*" multiple hidden aria-label="Attach image files" onChange={(e) => {
              const files = [...(e.target.files ?? [])].filter((f) => f.type.startsWith("image/"));
              for (const f of files.slice(0, 4)) {
                const reader = new FileReader();
                reader.onload = () => {
                  const url = String(reader.result ?? "");
                  if (url) setPendingImages((prev) => (prev.length >= 4 ? prev : [...prev, url]));
                };
                reader.readAsDataURL(f);
              }
              if (files.length) pushToast("Image selected — will attach on send");
              e.target.value = "";
            }} />
            <input ref={textInputRef} type="file" multiple hidden aria-label="Attach text files" onChange={(e) => {
              for (const f of [...(e.target.files ?? [])]) {
                if (f.size > 512 * 1024) { pushToast(`Skipped ${f.name}: over 512 KB`, "error"); continue; }
                const reader = new FileReader();
                reader.onload = () => {
                  const text = String(reader.result ?? "");
                  if (text) setAttachedTexts((prev) => [...prev, { name: f.name, content: text }]);
                };
                reader.readAsText(f);
              }
              e.target.value = "";
            }} />
            {showPathInput && (
              <div className="path-input-row">
                <input autoFocus value={pathDraft} onChange={(e) => setPathDraft(e.target.value)} placeholder="screenshots/image.png" aria-label="Image path to attach"
                  onKeyDown={(e) => {
                    if (e.key === "Escape") { setShowPathInput(false); setPathDraft(""); }
                    if (e.key === "Enter" && pathDraft.trim()) {
                      e.preventDefault();
                      const p = pathDraft.trim();
                      setInput((cur) => `${cur}${cur && !/\s$/.test(cur) ? " " : ""}@${p} `);
                      setPathDraft(""); setShowPathInput(false);
                      inputRef.current?.focus();
                    }
                  }} />
                <Button type="button" size="sm" disabled={!pathDraft.trim()} onClick={() => { const p = pathDraft.trim(); setInput((cur) => `${cur}${cur && !/\s$/.test(cur) ? " " : ""}@${p} `); setPathDraft(""); setShowPathInput(false); inputRef.current?.focus(); }}>Attach</Button>
                <Button type="button" size="sm" variant="ghost" onClick={() => { setShowPathInput(false); setPathDraft(""); }}>Cancel</Button>
              </div>
            )}
            {(pendingImages.length > 0 || attachedTexts.length > 0) && (
              <div className="pending-images" aria-label="Attached images">
                {pendingImages.map((src, i) => (
                  <span key={i} className="pending-img">
                    <img src={src} alt={`Attached image ${i + 1}`} />
                    <button type="button" aria-label={`Remove attached image ${i + 1}`} onClick={() => setPendingImages((prev) => prev.filter((_, j) => j !== i))}><IconX /></button>
                  </span>
                ))}
                {attachedTexts.map((t, i) => (
                  <span key={`t-${i}`} className="pending-text-chip" title={t.name}>
                    <span className="pending-text-name">@{t.name}</span>
                    <button type="button" aria-label={`Remove attached file ${t.name}`} onClick={() => setAttachedTexts((prev) => prev.filter((_, j) => j !== i))}><IconX /></button>
                  </span>
                ))}
              </div>
            )}
            <div className="composer-row">
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <button type="button" className="icon-btn" title="Attach" aria-label="Attach"><IconPlus /></button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuItem onSelect={() => openPane("files")}>Add files…</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => imageInputRef.current?.click()}>Add image…</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => textInputRef.current?.click()}>Add file as context…</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => setShowPathInput(true)}>Add image by path…</DropdownMenuItem>
                  {cuEnabled && <DropdownMenuItem onSelect={() => void attachScreenshot()}>Take screenshot</DropdownMenuItem>}
                  <DropdownMenuItem onSelect={() => openPane("terminal")}>Open terminal</DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="ghost" size="sm" className="perm-trigger" data-mode={permissionMode} aria-label="Permission mode">
                    <IconShield /> {permissionMode === "ask" ? "Ask before changes" : permissionMode === "read_only" ? "Read-only" : permissionMode === "workspace_write" ? "Auto-approve edits" : "Full access"}
                    <IconChevronDown />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuItem checked={planMode} onSelect={() => { setPlanMode((v) => !v); pushToast(planMode ? "Plan mode off" : "Plan mode on — read-only, plan only"); }}>Plan mode</DropdownMenuItem>
                  {([["ask", "Ask before changes"], ["read_only", "Read-only"], ["workspace_write", "Auto-approve edits"], ["full", "Full access"]] as const).map(([v, label]) => (
                    <DropdownMenuItem key={v} checked={permissionMode === v} onSelect={() => void changePermission(v)}>{label}</DropdownMenuItem>
                  ))}
                </DropdownMenuContent>
              </DropdownMenu>
              <span className="spacer" />
              <DropdownMenu open={modelMenuOpen} onOpenChange={setModelMenuOpen}>
                <DropdownMenuTrigger asChild>
                  <Button variant="ghost" size="sm" className="model-trigger" aria-label="Select model" title={model}>
                    <span className="model-trigger-text">{model}{providerKind === "openai" ? <span className="model-on"> On</span> : null}</span>
                    <IconChevronDown />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end" className="min-w-[260px]">
                  <div className="px-1 pb-1">
                    <input
                      autoFocus
                      className="model-search"
                      value={modelFilter}
                      onChange={(e) => setModelFilter(e.target.value)}
                      onKeyDown={(e) => e.stopPropagation()}
                      placeholder={`Search ${liveModels.length || ""} models…`}
                      aria-label="Filter models"
                    />
                  </div>
                  <div className="model-menu-items">
                    {[...new Set([model, ...profiles.map((pr: any) => pr.model).filter(Boolean), ...liveModels])]
                      .filter((m: string) => !modelFilter || m.toLowerCase().includes(modelFilter.toLowerCase()))
                      .slice(0, 120)
                      .map((m: string) => (
                        <DropdownMenuItem key={m} checked={model === m} onSelect={() => setModel(m)}>{m}</DropdownMenuItem>
                      ))}
                  </div>
                  <DropdownMenuItem onSelect={() => openSettings("models")}>Manage in Settings…</DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
              {usage.total_tokens > 0 && <span className="usage-ring" title={`${usage.total_tokens.toLocaleString()} tokens used`}><IconRefresh /></span>}
              <Tip label="Voice input"><button type="button" className="icon-btn" aria-label="Voice input" onClick={startVoice}><IconMic /></button></Tip>
              {busy
                ? <Button type="button" variant="primary" size="icon" className="rounded-full send-btn" onClick={() => void cancel()} title="Cancel" aria-label="Cancel"><IconX /></Button>
                : <Button type="submit" variant="primary" size="icon" className={`rounded-full send-btn ${input.trim() ? "" : "dormant"}`} title="Send" aria-label="Send"><IconSend /></Button>}
            </div>
          </form>
          {empty && (
            <div className="chips">
              <button onClick={() => { setInput("Summarize this week's progress in this workspace: recent commits, changed files, and open issues."); inputRef.current?.focus(); }}><IconCalendarCheck /> Weekly Summary</button>
              <button onClick={() => { setInput("Find a bug, fix it, and run the tests."); inputRef.current?.focus(); }}><IconBug /> Error Fix</button>
              <button onClick={() => { setInput("Create a presentation outline (title + bullets per slide) about this project."); inputRef.current?.focus(); }}><IconPresentation /> PPT Creation</button>
              <button onClick={() => { setInput("While idle, scan the project for small safe improvements and list them with file references; do not change anything yet."); inputRef.current?.focus(); }}><IconMoon /> Idle-time task</button>
            </div>
          )}
        </div>
        {termOpen && (
          <div className="bottom-terminal" style={{ height: termHeight }}>
            <div
              className="term-resize"
              role="separator"
              aria-label="Resize terminal"
              onMouseDown={(e) => {
                e.preventDefault();
                const startY = e.clientY;
                const startH = termHeight;
                let lastH = startH;
                const move = (ev: MouseEvent) => { lastH = Math.min(520, Math.max(140, startH + (startY - ev.clientY))); setTermHeight(lastH); };
                const up = () => { window.removeEventListener("mousemove", move); window.removeEventListener("mouseup", up); localStorage.setItem("zcode-term-height", String(lastH)); };
                window.addEventListener("mousemove", move);
                window.addEventListener("mouseup", up);
              }}
            />
            <div className="term-head">
              <IconTerminal /> <span>Terminal</span>
              <span className="spacer" />
              <button type="button" className="icon-btn" aria-label="Close terminal" onClick={() => setTermOpen(false)}><IconX /></button>
            </div>
            <div className="term-body"><Suspense fallback={null}><TerminalPanel embedded /></Suspense></div>
          </div>
        )}
      </main>

      {paneTab && (
        <aside className="pane" style={{ width: paneWidth }}>
          <div
            className="pane-resize"
            title="Drag to resize"
            onMouseDown={(e) => {
              e.preventDefault();
              const startX = e.clientX;
              const startW = paneWidth;
              let lastW = startW;
              const move = (ev: MouseEvent) => { lastW = Math.min(560, Math.max(300, startW + (startX - ev.clientX))); setPaneWidth(lastW); };
              const up = () => {
                window.removeEventListener("mousemove", move);
                window.removeEventListener("mouseup", up);
                localStorage.setItem("zcode-pane-width", String(lastW));
              };
              window.addEventListener("mousemove", move);
              window.addEventListener("mouseup", up);
            }}
          />
          <Tabs value={paneTab} onValueChange={(v) => setPaneTab(v as PaneTab)} className="flex min-h-0 flex-1 flex-col">
            <div className="pane-head" onMouseDown={headerDragStart} onDoubleClick={headerDragDoubleClick}>
              <TabsList>
                <TabsTrigger value="files"><IconFolder />Files</TabsTrigger>
                <TabsTrigger value="terminal"><IconTerminal />Terminal</TabsTrigger>
                <TabsTrigger value="tools"><IconWrench />Tools</TabsTrigger>
                <TabsTrigger value="mcp"><IconBlocks />MCP</TabsTrigger>
                <TabsTrigger value="plugins"><IconKey />Plugins</TabsTrigger>
                <TabsTrigger value="settings"><IconGear />Settings</TabsTrigger>
                <TabsTrigger value="updates"><IconRefresh />Updates</TabsTrigger>
                <TabsTrigger value="git"><IconGit />Git</TabsTrigger>
                <TabsTrigger value="browser"><IconGlobe />Browser</TabsTrigger>
                <TabsTrigger value="whiteboard"><IconBrush />Board</TabsTrigger>
                <TabsTrigger value="automations"><IconTimer />Automations</TabsTrigger>
              </TabsList>
              <Tip label="Close panel"><button className="icon-btn" onClick={() => setPaneTab(null)} aria-label="Close panel"><IconX /></button></Tip>
              <WindowControls />
            </div>
            <div className="pane-body">
              <TabsContent value="files"><Suspense fallback={null}><FileExplorer /></Suspense></TabsContent>
              <TabsContent value="terminal"><Suspense fallback={null}><TerminalPanel /></Suspense></TabsContent>
              <TabsContent value="mcp"><Suspense fallback={null}><McpPanel /></Suspense></TabsContent>
              <TabsContent value="plugins"><Suspense fallback={null}><ExtensionsPanel /></Suspense></TabsContent>
              <TabsContent value="updates"><UpdatePanel /></TabsContent>
              <TabsContent value="git"><Suspense fallback={null}><GitPanel /></Suspense></TabsContent>
              <TabsContent value="browser"><Suspense fallback={null}><BrowserPanel /></Suspense></TabsContent>
              <TabsContent value="automations"><Suspense fallback={null}><AutomationsPanel /></Suspense></TabsContent>
              <TabsContent value="whiteboard"><Suspense fallback={null}><WhiteboardPanel /></Suspense></TabsContent>
              <TabsContent value="tools">
                <section>
                  <h3>Tools</h3>
                  <p className="muted">Direct execution (permission-checked). Agent calls appear in the conversation.</p>
                  {tools.map((t) => (
                    <div key={t.name} className="tool-row"><span>{t.name}</span><button onClick={() => void runTool(t.name)}>run</button></div>
                  ))}
                  <textarea value={toolArg} onChange={(e) => setToolArg(e.target.value)} rows={3} aria-label="tool arguments JSON" />
                  {toolOut && <pre className="tool-out">{toolOut}</pre>}
                </section>
              </TabsContent>
              <TabsContent value="settings">
                <section>
                  <h3>Provider &amp; model</h3>
                  <p className="muted">{status}</p>
                  <div className="tool-row"><span>Theme</span><button onClick={() => setTheme(theme === "dark" ? "light" : "dark")}>{theme === "dark" ? "Dark" : "Light"} — switch</button></div>
                  <label>Kind
                    <select value={providerKind} onChange={(e) => setProviderKind(e.target.value)}>
                      <option value="mock">mock (offline)</option>
                      <option value="openai">openai-compatible</option>
                      <option value="anthropic">anthropic</option>
                    </select>
                  </label>
                  <label>Model<input value={model} onChange={(e) => setModel(e.target.value)} /></label>
                  <label>Base URL<input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://openrouter.ai/api/v1" /></label>
                  <Button onClick={() => void saveSettingsProfile()}>Save as profile &amp; activate</Button>
                  {profiles.length > 0 && (
                    <div className="profile-list">
                      <h4>Profiles</h4>
                      {profiles.map((p: any) => (
                        <div key={p.id} className="tool-row">
                          <span>{p.name} · {p.model || p.kind}</span>
                          <button onClick={() => void activateProfile(p.id)}>activate</button>
                        </div>
                      ))}
                    </div>
                  )}
                  <Suspense fallback={null}><CredentialPanel /></Suspense>
                </section>
              </TabsContent>
            </div>
          </Tabs>
        </aside>
      )}
    </div>
    <OnboardingTour open={tourOpen} onClose={() => { setTourOpen(false); localStorage.setItem("zcode-onboarded", "1"); void api.saveSettings({ onboarding_done: true }).catch(() => {}); }} />
    <Dialog open={wsDialogOpen} onOpenChange={setWsDialogOpen}>
      <DialogContent>
        <DialogTitle>Open workspace</DialogTitle>
        <input
          autoFocus
          className="ws-path-input"
          value={wsDraft}
          onChange={(e) => setWsDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && wsDraft.trim()) { setWsDialogOpen(false); void applyWorkspace(wsDraft.trim()); }
          }}
          placeholder="C:\\path\\to\\workspace"
          aria-label="Workspace path"
        />
        <div className="ws-path-actions">
          <Button type="button" variant="ghost" size="sm" onClick={() => setWsDialogOpen(false)}>Cancel</Button>
          <span className="spacer" />
          <Button type="button" size="sm" disabled={!wsDraft.trim()} onClick={() => { setWsDialogOpen(false); void applyWorkspace(wsDraft.trim()); }}>Open workspace</Button>
        </div>
      </DialogContent>
    </Dialog>
    <div className="sr-only" aria-live="polite">{announce}</div>
    {confirmDialog}
    <Toaster toasts={toasts} dismiss={(id) => setToasts((t) => t.filter((x) => x.id !== id))} />
    <Dialog open={paletteOpen} onOpenChange={setPaletteOpen}>
      <DialogContent className="p-0 overflow-hidden" aria-describedby={undefined}>
        <DialogTitle className="sr-only">Command palette</DialogTitle>
        <div className="flex items-center gap-2 border-b border-[var(--border)] px-4">
          <IconCommand className="size-4 text-[var(--faint)]" />
          <input
            autoFocus
            value={paletteQuery}
            onChange={(e) => { setPaletteQuery(e.target.value); setPaletteIdx(0); }}
            onKeyDown={(e) => {
              const items = paletteItems;
              if (e.key === "ArrowDown") { e.preventDefault(); setPaletteIdx((i) => Math.min(i + 1, Math.max(0, items.length - 1))); }
              if (e.key === "ArrowUp") { e.preventDefault(); setPaletteIdx((i) => Math.max(i - 1, 0)); }
              if (e.key === "Enter") { e.preventDefault(); const it = items[paletteIdx]; if (it) { setPaletteOpen(false); it.run(); } }
            }}
            placeholder="Type a command or search tasks…"
            className="h-12 w-full bg-transparent text-sm outline-none placeholder:text-[var(--faint)]"
            aria-label="Command palette search"
          />
        </div>
        <div className="max-h-[320px] overflow-y-auto p-1.5" role="listbox" aria-label="Commands">
          {paletteItems.map((it, i) => (
            <button
              key={it.id}
              role="option"
              aria-selected={i === paletteIdx}
              className={`flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-[13px] ${i === paletteIdx ? "bg-[var(--surface-hover)]" : ""}`}
              onMouseEnter={() => setPaletteIdx(i)}
              onClick={() => { setPaletteOpen(false); it.run(); }}
            >
              <span className="text-[var(--dim)]">{it.icon}</span>
              <span className="flex-1">{it.label}</span>
              {it.hint && <span className="text-[11px] text-[var(--faint)]">{it.hint}</span>}
            </button>
          ))}
          {paletteItems.length === 0 && <p className="px-3 py-4 text-sm text-[var(--faint)]">No matching commands.</p>}
        </div>
        <div className="flex gap-4 border-t border-[var(--border)] px-4 py-2 text-[11px] text-[var(--faint)]">
          <span>↑↓ navigate</span><span>↵ run</span><span>esc close</span>
        </div>
      </DialogContent>
    </Dialog>
    </TooltipProvider>
  );
}
