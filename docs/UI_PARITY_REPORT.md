# UI Parity Report

Screenshots compared at the **same 1936×1096 window size** (original
capture vs Zcode-Rust installed build resized to 1936×1096;
`screenshots/01-main-window.png`). Original capture kept outside the repo
(shows the user's own project names); measurements below are from it plus
`DESIGN.md`/`styles.css` tokens, re-measured after the Rust-accent pass.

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

## Measured comparison at 1936×1096 (after Rust-accent pass)

| Element | Original | Zcode-Rust | Verdict |
|---|---|---|---|
| Page bg / sidebar / panel | neutral-900 `#171717` / neutral-950 `#0a0a0a` | identical tokens | ✅ exact |
| Borders | neutral-50 @10% | `rgba(250,250,250,.10)` | ✅ exact |
| Sidebar width | ~280px panel | 280px panel | ✅ |
| Shell inset/gap | ~10px page inset, rounded panels | 10px padding/gap, 12px radius | ✅ |
| Base font | `--ui-font-size: 14px` (text-ui-base) | 14px (`--ui-font-size`) | ✅ |
| Composer width | ~680px centered | 680px max-width centered | ✅ |
| Greeting | ~30px semibold centered | 30px/650 centered | ✅ |
| Logo | white Z glyph | **white Z on black** (user-requested variant) | intentional deviation |
| Send button | white circle, black arrow | **Rust orange `#F74C00` circle, white arrow** (user-requested) | intentional deviation |
| Accents/selection/focus | sky brand | Rust orange `#F74C00` (selection, focus ring, active indicators) | intentional deviation |

## Remaining differences (honest)
- No Automations/Plugin-Marketplace nav entries (Plugins tab instead);
  no account chip (local-first), no custom window controls (native),
  no Zai theme variants, no KaTeX/diff highlighting, no attachments/voice,
  no command palette, fonts are system stack (no Inter bundling).
- Sidebar proportion differs at small window widths (fixed 288px).
- Pixel-perfect parity is **not** claimed; layout structure, palette, and
  interaction model now match closely (see screenshots 01–04/08 vs the
  original capture described in ORIGINAL_ZCODE_PARITY_AUDIT.md).
