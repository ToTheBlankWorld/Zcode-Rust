import { useState } from "react";
import { API_BASE } from "./api";

/**
 * Secure update check (Tauri updater plugin). The plugin verifies the
 * Ed25519 signature of every update package against the configured
 * pubkey before install — unsigned or tampered packages are rejected by
 * the native side; this panel only drives check/download/install.
 * Inert in the browser build and when the shipped config has no pubkey.
 */
export default function UpdatePanel() {
  const [msg, setMsg] = useState("updates: not checked");
  const [busy, setBusy] = useState(false);

  async function checkUpdates() {
    setBusy(true);
    setMsg("updates: checking…");
    try {
      const { check } = await import("@tauri-apps/plugin-updater");
      const update = await Promise.race([
        check(),
        new Promise<never>((_, rej) => window.setTimeout(() => rej(new Error("timed out after 45s — network unreachable?")), 45_000)),
      ]);
      if (!update) {
        setMsg("updates: you are up to date");
        return;
      }
      setMsg(`updates: v${update.version} available — downloading…`);
      let downloaded = 0;
      let total = 0;
      await update.downloadAndInstall((event: any) => {
        if (event.event === "Started") {
          total = event.data.contentLength ?? 0;
          setMsg(`updates: downloading v${update.version}…`);
        } else if (event.event === "Progress") {
          downloaded += event.data.chunkLength;
          setMsg(`updates: downloaded ${downloaded} / ${total || "?"} bytes`);
        } else if (event.event === "Finished") {
          setMsg("updates: installed — restarting…");
        }
      });
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } catch (e: any) {
      const text = String(e?.message ?? e);
      // Backend reachability hint (API_BASE unused here; keeps imports honest in non-Tauri builds)
      void API_BASE;
      setMsg(`updates: check failed (${text.slice(0, 160)}) — download manually from the GitHub Releases page`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="panel">
      <h2>Updates</h2>
      <button disabled={busy} onClick={() => void checkUpdates()}>{busy ? "Checking…" : "Check for updates"}</button>
      <p className="muted">{msg}</p>
    </section>
  );
}
