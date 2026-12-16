import { useCallback, useEffect, useRef, useState } from "react";
import { API_BASE } from "./api";
import { Button } from "./components/ui/button";
import { IconBrush, IconTrash } from "./icons";

interface BoardSummary { name: string; strokes: number; points: number }
type Pt = [number, number];
interface Stroke { c: string; p: Pt[] }
const STROKE_COLORS: { value: string; label: string }[] = [
  { value: "#e8e8e8", label: "White" },
  { value: "#f74c00", label: "Rust orange" },
  { value: "#4099ff", label: "Blue" },
  { value: "#46bf72", label: "Green" },
  { value: "#ff5c5c", label: "Red" },
  { value: "#ffd166", label: "Yellow" },
];
function normalizeStroke(s: any): Stroke {
  if (Array.isArray(s)) return { c: "#e8e8e8", p: s as Pt[] };
  return { c: typeof s?.c === "string" ? s.c : "#e8e8e8", p: Array.isArray(s?.p) ? (s.p as Pt[]) : [] };
}

export default function WhiteboardPanel() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [boards, setBoards] = useState<BoardSummary[]>([]);
  const [name, setName] = useState("sketch-1");
  const [strokes, setStrokes] = useState<Stroke[]>([]);
  const [color, setColor] = useState("#e8e8e8");
  const [msg, setMsg] = useState("");
  const [cursor, setCursor] = useState<Pt>([0.5, 0.5]);
  const [penDown, setPenDown] = useState(false);
  const drawingRef = useRef(false);

  const loadList = useCallback(async () => {
    try {
      const r = await (await fetch(`${API_BASE}/api/whiteboards`)).json();
      setBoards(Array.isArray(r.boards) ? r.boards : []);
    } catch { /* offline */ }
  }, []);
  useEffect(() => { void loadList(); }, [loadList]);

  const draw = useCallback(() => {
    const cv = canvasRef.current;
    if (!cv) return;
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    const W = cv.width, H = cv.height;
    ctx.clearRect(0, 0, W, H);
    ctx.lineWidth = Math.max(1.5, W / 450);
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    for (const s of strokes) {
      const pts = normalizeStroke(s).p;
      if (!pts.length) continue;
      ctx.strokeStyle = normalizeStroke(s).c;
      ctx.beginPath();
      ctx.moveTo(pts[0][0] * W, pts[0][1] * H);
      for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i][0] * W, pts[i][1] * H);
      if (pts.length === 1) ctx.lineTo(pts[0][0] * W + 0.1, pts[0][1] * H);
      ctx.stroke();
    }
    // keyboard cursor
    ctx.fillStyle = "#f74c00";
    ctx.beginPath();
    ctx.arc(cursor[0] * W, cursor[1] * H, Math.max(2.5, W / 220), 0, Math.PI * 2);
    ctx.fill();
  }, [strokes, cursor]);

  useEffect(() => { draw(); }, [draw]);

  function toNorm(e: React.PointerEvent): Pt {
    const cv = canvasRef.current!;
    const r = cv.getBoundingClientRect();
    return [
      Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)),
      Math.min(1, Math.max(0, (e.clientY - r.top) / r.height)),
    ];
  }

  function onPointerDown(e: React.PointerEvent) {
    const p = toNorm(e);
    drawingRef.current = true;
    (e.target as HTMLElement).setPointerCapture?.(e.pointerId);
    setStrokes((s) => [...s, { c: color, p: [p] }]);
    setCursor(p);
  }
  function onPointerMove(e: React.PointerEvent) {
    const p = toNorm(e);
    setCursor(p);
    if (!drawingRef.current) return;
    setStrokes((s) => {
      if (!s.length) return s;
      const last = s[s.length - 1];
      const prev = last.p[last.p.length - 1];
      if (prev && Math.hypot(p[0] - prev[0], p[1] - prev[1]) < 0.002) return s;
      const next = [...s];
      next[next.length - 1] = { ...last, p: [...last.p, p] };
      return next;
    });
  }
  function endStroke() { drawingRef.current = false; }

  function undoStroke() {
    setStrokes((s) => s.slice(0, -1));
    setPenDown(false);
  }

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.ctrlKey && (e.key === "z" || e.key === "Z")) {
      e.preventDefault();
      undoStroke();
      return;
    }
    const step = e.shiftKey ? 0.005 : 0.02;
    let dx = 0, dy = 0;
    if (e.key === "ArrowLeft") dx = -step;
    else if (e.key === "ArrowRight") dx = step;
    else if (e.key === "ArrowUp") dy = -step;
    else if (e.key === "ArrowDown") dy = step;
    else if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      if (penDown) { setPenDown(false); }
      else { setPenDown(true); setStrokes((s) => [...s, { c: color, p: [cursor] }]); }
      return;
    } else return;
    e.preventDefault();
    const next: Pt = [Math.min(1, Math.max(0, cursor[0] + dx)), Math.min(1, Math.max(0, cursor[1] + dy))];
    setCursor(next);
    if (penDown) {
      setStrokes((s) => {
        if (!s.length) return s;
        const nextStrokes = [...s];
        const last = s[s.length - 1];
        nextStrokes[nextStrokes.length - 1] = { ...last, p: [...last.p, next] };
        return nextStrokes;
      });
    }
  }

  async function save() {
    const n = name.trim();
    if (!n) return;
    try {
      const r = await fetch(`${API_BASE}/api/whiteboards`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ name: n, strokes }),
      });
      const j = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(j.error ?? `${r.status}`);
      setMsg(`saved ${n} (${strokes.length} strokes)`);
      await loadList();
    } catch (err: any) { setMsg(String(err?.message ?? err)); }
  }

  async function openBoard(n: string) {
    try {
      const r = await fetch(`${API_BASE}/api/whiteboards/${encodeURIComponent(n)}`);
      if (!r.ok) throw new Error(`${r.status}`);
      const doc = await r.json();
      setName(n);
      setStrokes(Array.isArray(doc.strokes) ? doc.strokes.map(normalizeStroke) : []);
      setMsg(`opened ${n}`);
    } catch (err: any) { setMsg(String(err?.message ?? err)); }
  }

  async function removeBoard(n: string) {
    try {
      const r = await fetch(`${API_BASE}/api/whiteboards/${encodeURIComponent(n)}`, { method: "DELETE" });
      if (!r.ok) throw new Error(`${r.status}`);
      setMsg(`deleted ${n}`);
      if (name === n) setStrokes([]);
      await loadList();
    } catch (err: any) { setMsg(String(err?.message ?? err)); }
  }

  function exportPng() {
    const cv = document.createElement("canvas");
    cv.width = 900; cv.height = 560;
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    ctx.fillStyle = "#2b2b2b";
    ctx.fillRect(0, 0, cv.width, cv.height);
    ctx.lineWidth = 3;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    for (const s of strokes) {
      const st = normalizeStroke(s);
      if (!st.p.length) continue;
      ctx.strokeStyle = st.c;
      ctx.beginPath();
      ctx.moveTo(st.p[0][0] * cv.width, st.p[0][1] * cv.height);
      for (let i = 1; i < st.p.length; i++) ctx.lineTo(st.p[i][0] * cv.width, st.p[i][1] * cv.height);
      if (st.p.length === 1) ctx.lineTo(st.p[0][0] * cv.width + 0.1, st.p[0][1] * cv.height);
      ctx.stroke();
    }
    const a = document.createElement("a");
    a.href = cv.toDataURL("image/png");
    a.download = `${name.trim() || "whiteboard"}.png`;
    a.click();
    setMsg(`exported ${a.download}`);
  }

  function fresh() {
    setStrokes([]);
    setPenDown(false);
    setName(`sketch-${boards.length + 1}`);
    setMsg("");
  }

  return (
    <section className="panel whiteboard-panel">
      <h2><IconBrush /> Whiteboard</h2>
      <div className="wb-toolbar">
        <input className="wb-name" value={name} onChange={(e) => setName(e.target.value)} aria-label="Whiteboard name" placeholder="sketch-1" />
        <Button size="sm" onClick={() => void save()}>Save</Button>
        <Button size="sm" variant="outline" onClick={fresh}>New</Button>
        <Button size="sm" variant="outline" onClick={exportPng}>Export PNG</Button>
        <Button size="sm" variant="outline" disabled={strokes.length === 0} onClick={undoStroke} title="Remove last stroke (Ctrl+Z on canvas)">Undo</Button>
        <Button size="sm" variant="ghost" aria-label={`Delete whiteboard ${name}`} title="Delete board" onClick={() => void removeBoard(name.trim())}><IconTrash /></Button>
      </div>
      <div className="wb-colors" role="group" aria-label="Stroke color">
        {STROKE_COLORS.map((c) => (
          <button key={c.value} type="button" className={`wb-swatch ${color === c.value ? "active" : ""}`} style={{ background: c.value }} aria-label={`Stroke color ${c.label}`} aria-pressed={color === c.value} title={c.label} onClick={() => setColor(c.value)} />
        ))}
      </div>
      <canvas
        ref={canvasRef}
        className="wb-canvas"
        width={900}
        height={560}
        tabIndex={0}
        role="img"
        aria-label="Whiteboard canvas. Draw with the mouse, or use arrow keys with Space to lift the pen."
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={endStroke}
        onPointerLeave={endStroke}
        onKeyDown={onKeyDown}
      />
      <p className="muted wb-hint">Draw with the mouse, or focus the canvas and use arrow keys (Space lifts/lowers the pen). Mention a saved board with @ → Whiteboards to attach it as context.</p>
      {msg && <p className="muted">{msg}</p>}
      <div className="wb-list">
        {boards.length === 0 ? <span className="muted">No saved whiteboards yet.</span> : boards.map((b) => (
          <span key={b.name} className="wb-chip">
            <button type="button" className="wb-open" onClick={() => void openBoard(b.name)} title={`${b.strokes} strokes, ${b.points} points`}>{b.name} <span className="muted">· {b.strokes} strokes</span></button>
            <button type="button" className="icon-btn" aria-label={`Delete whiteboard ${b.name}`} title="Delete board" onClick={() => void removeBoard(b.name)}><IconTrash /></button>
          </span>
        ))}
      </div>
    </section>
  );
}
