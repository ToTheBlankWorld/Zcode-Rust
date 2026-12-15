import { CheckCircle2, Info, X } from "lucide-react";

export interface ToastItem { id: number; msg: string; kind: "ok" | "info" | "error"; }

export function Toaster({ toasts, dismiss }: { toasts: ToastItem[]; dismiss: (id: number) => void }) {
  return (
    <div className="pointer-events-none fixed bottom-6 left-1/2 z-[60] flex w-[min(420px,90vw)] -translate-x-1/2 flex-col items-center gap-2" role="status" aria-live="polite">
      {toasts.map((t) => (
        <div
          key={t.id}
          className="toast-in pointer-events-auto flex items-start gap-2.5 rounded-2xl border border-[var(--border)] bg-[var(--surface-hover)] px-3.5 py-3 text-[13px] text-[var(--text)] shadow-[0_14px_40px_rgba(0,0,0,.45)]"
        >
          {t.kind === "error" ? <Info className="mt-0.5 size-4 shrink-0 text-[#f08a8a]" /> : <CheckCircle2 className="mt-0.5 size-4 shrink-0 text-[var(--accent)]" />}
          <span className="flex-1 leading-snug">{t.msg}</span>
          <button className="rounded p-0.5 text-[var(--dim)] hover:text-[var(--text)]" onClick={() => dismiss(t.id)} aria-label="Dismiss notification">
            <X className="size-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}
