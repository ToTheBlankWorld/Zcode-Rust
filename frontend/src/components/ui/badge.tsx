import * as React from "react";
import { cn } from "../../lib/utils";

export function Badge({ className, tone = "neutral", ...props }: React.HTMLAttributes<HTMLSpanElement> & { tone?: "neutral" | "rust" | "danger" | "ok" }) {
  const tones = {
    neutral: "border-[var(--border)] text-[var(--dim)]",
    rust: "border-[rgba(247,76,0,.45)] text-[var(--accent)] bg-[rgba(247,76,0,.10)]",
    danger: "border-[#5b1d22] text-[#f3b8b8] bg-[#2a1215]",
    ok: "border-[rgba(63,182,139,.4)] text-[#7fd6ae] bg-[rgba(63,182,139,.10)]",
  } as const;
  return <span className={cn("inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-medium leading-4", tones[tone], className)} {...props} />;
}
