import { useEffect, useState } from "react";
import { Button } from "./components/ui/button";
import { IconBlocks, IconGear, IconKey, IconShield, IconSparkle } from "./icons";

const STEPS = [
  {
    icon: <IconSparkle />,
    title: "Welcome to Zcode-Rust",
    body: "A Rust-native rebuild of the ZCode workspace — same interface, layout, and workflows, powered by a local Rust engine. This short tour covers the essentials.",
  },
  {
    icon: <IconBlocks />,
    title: "Tasks and workspaces",
    body: "Start a task from the composer, switch projects from the sidebar, and open Files, Terminal, Git, MCP, or Plugins from the side pane (Ctrl+Alt+B). The bottom terminal toggles with Ctrl+J.",
  },
  {
    icon: <IconKey />,
    title: "Models and providers",
    body: "Open Settings → Model settings to add a provider (Z.ai subscription, OpenAI-compatible, Anthropic, or mock), paste an API key, and pick a live-discovered model. Keys stay in your OS keyring — never in the database.",
  },
  {
    icon: <IconGear />,
    title: "Keyboard-first",
    body: "Ctrl+K opens the Command Center, Ctrl+, opens Settings, Ctrl+F searches the current task. Every shortcut can be rebound or cleared in Settings → Keyboard Shortcuts.",
  },
  {
    icon: <IconShield />,
    title: "Permissions stay in your hands",
    body: "Ask, read-only, auto-approve edits, and full access modes control what the agent may do. Writes and commands can require approval, and Computer Use input is gated the same way. Press Esc or the buttons below to finish.",
  },
];

export default function OnboardingTour({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [idx, setIdx] = useState(0);
  useEffect(() => { if (open) setIdx(0); }, [open]);
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      if (e.key === "ArrowRight") setIdx((i) => Math.min(STEPS.length - 1, i + 1));
      if (e.key === "ArrowLeft") setIdx((i) => Math.max(0, i - 1));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);
  if (!open) return null;
  const step = STEPS[idx];
  const last = idx === STEPS.length - 1;
  return (
    <div className="tour-overlay" role="dialog" aria-modal="true" aria-label="Welcome tour" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="tour-card">
        <div className="tour-icon">{step.icon}</div>
        <h2>{step.title}</h2>
        <p>{step.body}</p>
        <div className="tour-dots" aria-hidden>
          {STEPS.map((_, i) => <span key={i} className={`tour-dot ${i === idx ? "on" : ""}`} />)}
        </div>
        <div className="tour-actions">
          <Button variant="ghost" size="sm" onClick={onClose}>{last ? "Close" : "Skip tour"}</Button>
          <span className="spacer" />
          <Button variant="outline" size="sm" disabled={idx === 0} onClick={() => setIdx((i) => Math.max(0, i - 1))}>Back</Button>
          {last ? (
            <Button size="sm" onClick={onClose}>Done</Button>
          ) : (
            <Button size="sm" onClick={() => setIdx((i) => Math.min(STEPS.length - 1, i + 1))}>Next</Button>
          )}
        </div>
      </div>
    </div>
  );
}
