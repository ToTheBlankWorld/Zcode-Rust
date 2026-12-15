import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { IconCopy, IconMinus, IconSquare, IconX } from "./icons";

export const IN_TAURI =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in (window as any);

export function headerDragStart(e: React.MouseEvent) {
  if (!IN_TAURI || e.button !== 0) return;
  if ((e.target as HTMLElement).closest("button, a, input, textarea, select, [data-nodrag]")) return;
  void getCurrentWindow().startDragging().catch(() => {});
}

export function headerDragDoubleClick(e: React.MouseEvent) {
  if (!IN_TAURI) return;
  if ((e.target as HTMLElement).closest("button, a, input, textarea, select, [data-nodrag]")) return;
  void getCurrentWindow().toggleMaximize().catch(() => {});
}

/** Original-style inline window controls (28px buttons in the header, close hover = destructive). */
export default function WindowControls() {
  const [live, setLive] = useState(false);
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    if (!IN_TAURI) return;
    let alive = true;
    const update = () => {
      void getCurrentWindow()
        .isMaximized()
        .then((m) => { if (alive) { setMaximized(m); setLive(true); } })
        .catch(() => {});
    };
    update();
    window.addEventListener("resize", update);
    return () => { alive = false; window.removeEventListener("resize", update); };
  }, []);
  if (!live) return null;
  const win = () => getCurrentWindow();
  return (
    <span className="win-controls" data-nodrag onMouseDown={(e) => e.stopPropagation()}>
      <button className="win-btn" aria-label="Minimize" title="Minimize" onClick={() => void win().minimize().catch(() => {})}><IconMinus /></button>
      <button className="win-btn" aria-label={maximized ? "Restore" : "Maximize"} title={maximized ? "Restore" : "Maximize"} onClick={() => { void win().toggleMaximize().catch(() => {}); window.setTimeout(() => { void win().isMaximized().then(setMaximized).catch(() => {}); }, 80); }}>{maximized ? <IconCopy /> : <IconSquare />}</button>
      <button className="win-btn win-close" aria-label="Close" title="Close" onClick={() => void win().close().catch(() => {})}><IconX /></button>
    </span>
  );
}
