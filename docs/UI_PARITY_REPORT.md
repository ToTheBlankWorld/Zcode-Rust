# UI Parity Report

Screenshots compared at matched window sizes (original 1936×1096 capture vs
Zcode-Rust installed build 1296×839; browser capture 1600×1000). Original
capture kept outside the repo (shows the user's own project names);
measurements below are from it plus `DESIGN.md`/`styles.css` tokens.

## What was changed in this pass (largest discrepancies first)
1. **Layout**: was a 340px sidebar stacking every panel. Now: 288px nav
   sidebar (logo/back/forward, nav items, grouped task list with search +
   relative times + hover rename/delete, status/theme/gear footer), inset
   rounded main panel, and a 372px right pane with tabs
   (Files/Terminal/Tools/MCP/Plugins/Settings/Updates) — mirroring the
   original's sidebar + side-pane architecture.
2. **Composer**: centered card in empty state with workspace-project row,
   permission selector ("Ask before changes" default, wired to the real
   permission engine via settings), model input (profile datalist),
   circular send/cancel button, suggestion chips that fill the composer.
3. **Color/type**: blue accent buttons replaced by the original's
   near-black/zinc monochrome system (CSS variables; white send button on
   dark, black on light). Dark `#0a0a0a` page / `#171717` sidebar /
   `#101010` main panel measured from the original capture.
4. **Icons**: unicode glyphs replaced by an inline SVG icon set
   (plus/search/folder/gear/sun/moon/send/terminal/blocks/key/wrench/refresh/chevrons/panel/trash/pencil/sparkle).
5. **Chat**: minimal safe Markdown rendering (fenced code blocks, bold,
   inline code, headings) via React nodes only; thinking indicator;
   usage chip.
6. **Files tab**: real workspace browser (list/read via the tool engine)
   with preview — the original's file explorer equivalent at basic level.
7. **States**: connection dot reflects real `/health`; empty state
   ("No tasks yet", greeting, chips); search no-results state; approval
   cards with risk + arguments + Allow once/session/Deny.

All controls verified working in the installed app (navigation opens the
real panes, session select/rename/delete hit the API, permission select
persists and changes engine behavior, model input drives the session
model, terminal pane starts a real cmd.exe session, theme toggle persists
across restarts via localStorage).

## Remaining differences (honest)
- No Automations/Plugin-Marketplace nav entries (Plugins tab instead);
  no account chip (local-first), no custom window controls (native),
  no Zai theme variants, no KaTeX/diff highlighting, no attachments/voice,
  no command palette, fonts are system stack (no Inter bundling).
- Sidebar proportion differs at small window widths (fixed 288px).
- Pixel-perfect parity is **not** claimed; layout structure, palette, and
  interaction model now match closely (see screenshots 01–04/08 vs the
  original capture described in ORIGINAL_ZCODE_PARITY_AUDIT.md).
