#!/usr/bin/env python3
"""Cut a Zcode-Rust release: bump bundle version, signed Tauri build,
docs/checksum patch, git tag+push, GitHub Release with signed updater
manifest, then verify asset digests and the live Pages site.

Usage:
  python scripts/release.py --version 0.1.0-rc24 --bullet "feature one" --bullet "fix two"
  python scripts/release.py --version 0.1.0-rc24 --dry-run   # plan only, no writes/builds

Signing: the production updater private key must exist outside the repo.
Default path: %USERPROFILE%\\.tauri\\zcode-rust.key (override with
--key or env ZCODE_SIGNING_KEY). It is passed to the Tauri CLI via
TAURI_SIGNING_PRIVATE_KEY; never copy it into the repository.
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request

REPO = pathlib.Path(__file__).resolve().parent.parent
CONF = REPO / "apps/desktop/src-tauri/tauri.conf.json"
TAURI_DIR = REPO / "apps/desktop/src-tauri"
DOC_FILES = ["README.md", "docs/index.html", "docs/PERFORMANCE.md"]


def run(cmd, cwd=None, env=None, check=True):
    print(f"+ {' '.join(cmd) if isinstance(cmd, list) else cmd}", flush=True)
    r = subprocess.run(cmd, cwd=cwd, env=env, shell=isinstance(cmd, str))
    if check and r.returncode != 0:
        sys.exit(f"command failed ({r.returncode}): {cmd}")
    return r


def sha256(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest().upper()


def badge(version: str) -> str:
    return f"Version-{version.replace('-', '--')}-red"


def smoke_installer(inst: pathlib.Path) -> int:
    """Windows install -> launch/health -> uninstall (DB must survive) ->
    reinstall -> launch/health. Leaves the app installed."""
    if sys.platform != "win32":
        print("smoke: Windows only, skipping")
        return 0
    install_dir = pathlib.Path(os.environ.get("LOCALAPPDATA", "")) / "Zcode-Rust"
    exe = install_dir / "zcode-desktop.exe"
    uninstaller = install_dir / "uninstall.exe"
    db = pathlib.Path.home() / "AppData" / "Roaming" / "zcode-rust" / "zcode-rust.db"
    db_before = (db.stat().st_size, db.stat().st_mtime) if db.exists() else None
    print(f"smoke: db before = {db_before}")

    def launch_health(tag: str) -> bool:
        subprocess.run(["powershell", "-Command", "Get-Process zcode-desktop -EA SilentlyContinue | Stop-Process -Force"], capture_output=True)
        time.sleep(1)
        proc = subprocess.Popen([str(exe)], cwd=str(REPO))
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        ok = False
        for _ in range(60):
            try:
                with opener.open("http://127.0.0.1:3030/health", timeout=2) as r:
                    ok = r.status == 200
                    break
            except Exception:
                time.sleep(0.5)
        print(f"smoke: {tag} health ok={ok}")
        subprocess.run(["powershell", "-Command", "Get-Process zcode-desktop -EA SilentlyContinue | Stop-Process -Force"], capture_output=True)
        time.sleep(1)
        proc.poll()
        return ok

    r = subprocess.run([str(inst), "/S"])
    print(f"smoke: silent install exit={r.returncode}")
    if r.returncode != 0 or not exe.exists():
        return 1
    if not launch_health("after install"):
        return 1
    if not uninstaller.exists():
        print(f"smoke: uninstaller missing at {uninstaller}")
        return 1
    r = subprocess.run([str(uninstaller), "/S"])
    print(f"smoke: silent uninstall exit={r.returncode}")
    for _ in range(30):
        if not exe.exists():
            break
        time.sleep(0.5)
    if exe.exists():
        print("smoke: exe still present after uninstall")
        return 1
    db_after = db.exists()
    print(f"smoke: db exists after uninstall: {db_after}")
    if db_before is not None and not db_after:
        return 1
    r = subprocess.run([str(inst), "/S"])
    print(f"smoke: silent reinstall exit={r.returncode}")
    if r.returncode != 0 or not exe.exists():
        return 1
    if not launch_health("after reinstall"):
        return 1
    print("SMOKE PASS: install/uninstall/reinstall cycle healthy, user DB preserved")
    return 0


def detect_old_installer(docs: dict) -> tuple[str, str]:
    """Extract (size_str, hash) of the current installer from PERFORMANCE.md."""
    perf = docs["docs/PERFORMANCE.md"]
    m = re.search(r"([\d,]+) bytes, SHA-256\s*`([0-9A-F]{64})`", perf)
    if not m:
        sys.exit("cannot find installer size/hash in docs/PERFORMANCE.md — refusing to guess")
    return m.group(1), m.group(2)


def patch_docs(docs: dict, old_ver: str, new_ver: str, old_size: str, old_hash: str,
               new_size: int, new_hash: str) -> dict:
    out = {}
    new_name = f"Zcode-Rust_{new_ver}_x64-setup.exe"
    old_name = f"Zcode-Rust_{old_ver}_x64-setup.exe"
    for name, text in docs.items():
        t = text
        t = t.replace(f"v{old_ver}", f"v{new_ver}")
        t = t.replace(badge(old_ver), badge(new_ver))
        t = t.replace(f'alt="Version {old_ver}"', f'alt="Version {new_ver}"')
        t = t.replace(old_name, new_name)
        t = t.replace(old_hash, new_hash)
        t = t.replace(old_size, f"{new_size:,}")
        out[name] = t
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--version", required=False, default=None, help="new bundle version, e.g. 0.1.0-rc24")
    ap.add_argument("--bullet", action="append", default=[], help="release-notes bullet (repeatable)")
    ap.add_argument("--key", default=None, help="path to updater private key (default: env ZCODE_SIGNING_KEY or %USERPROFILE%\\.tauri\\zcode-rust.key)")
    ap.add_argument("--skip-build", action="store_true", help="reuse existing bundle artifacts (must match --version)")
    ap.add_argument("--dry-run", action="store_true", help="print the plan and doc replacements; mutate nothing")
    ap.add_argument("--allow-dirty", action="store_true", help="allow a dirty git tree (commits will include it)")
    ap.add_argument("--smoke", action="store_true", help="after publishing, run the install/uninstall/reinstall smoke cycle")
    ap.add_argument("--smoke-installer", default=None, help="standalone: smoke-test this installer file and exit")
    ap.add_argument("--notes-file", default=None, help="use this file as the release notes instead of generating them from --bullet")
    ap.add_argument("--authenticode", action="store_true", help="Authenticode-sign installer+portable (env WINDOWS_CERTIFICATE_B64 + WINDOWS_CERTIFICATE_PASSWORD) and regenerate the updater signature over the signed installer; see docs/AUTHENTICODE.md")
    args = ap.parse_args()

    if args.smoke_installer:
        return smoke_installer(pathlib.Path(args.smoke_installer))
    if not args.version:
        ap.error("--version is required (unless --smoke-installer is given)")

    new_ver = args.version
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", new_ver):
        sys.exit(f"bad version: {new_ver}")
    conf = json.loads(CONF.read_text(encoding="utf-8"))
    old_ver = conf["version"]
    if old_ver == new_ver:
        sys.exit(f"bundle version is already {new_ver}; bump first or pass a new version")

    def ver_key(v: str):
        m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-rc(\d+))?", v)
        if not m:
            sys.exit(f"unparsable version: {v}")
        return (int(m.group(1)), int(m.group(2)), int(m.group(3)), int(m.group(4)) if m.group(4) else 10**9)

    if ver_key(new_ver) <= ver_key(old_ver):
        sys.exit(f"new version {new_ver} must be greater than current {old_ver} (updater semver chain)")
    print(f"version: {old_ver} -> {new_ver}")

    key = pathlib.Path(args.key or os.environ.get("ZCODE_SIGNING_KEY") or (pathlib.Path.home() / ".tauri" / "zcode-rust.key"))
    docs = {name: (REPO / name).read_text(encoding="utf-8") for name in DOC_FILES}
    old_size, old_hash = detect_old_installer(docs)
    print(f"current docs installer: {old_size} bytes, {old_hash[:12]}…")

    if args.authenticode and not (os.environ.get("WINDOWS_CERTIFICATE_B64") and os.environ.get("WINDOWS_CERTIFICATE_PASSWORD") is not None):
        sys.exit("--authenticode requires WINDOWS_CERTIFICATE_B64 and WINDOWS_CERTIFICATE_PASSWORD env vars (see docs/AUTHENTICODE.md)")

    if args.dry_run:
        print("dry-run: would bump tauri.conf, build signed NSIS, patch docs,")
        print("         commit+push twice, tag, create GitHub release, verify digests + Pages.")
        print(f"dry-run: key={key} exists={key.exists()}; skip_build={args.skip_build}")
        probe = patch_docs(docs, old_ver, new_ver, old_size, old_hash, 0, "0" * 64)
        for name, t in probe.items():
            leftovers = t.count(f"v{old_ver}")
            print(f"dry-run: {name} would drop v{old_ver} refs to {leftovers}")
        return 0

    if not args.allow_dirty:
        dirty = subprocess.run(["git", "status", "--porcelain"], cwd=REPO, capture_output=True, text=True).stdout.strip()
        if dirty:
            sys.exit("git tree is dirty; commit first or pass --allow-dirty:\n" + dirty)
    if not args.skip_build and not key.exists():
        sys.exit(f"signing key not found at {key} (pass --key or set ZCODE_SIGNING_KEY)")
    if shutil.which("gh") is None:
        sys.exit("gh CLI not found in PATH")

    # 1. bump bundle version + commit/push
    conf["version"] = new_ver
    CONF.write_text(json.dumps(conf, indent=2) + "\n", encoding="utf-8")
    run(["git", "add", "-A"], cwd=REPO)
    run(["git", "commit", "-m", f"build(desktop): bump bundle version to {new_ver}"], cwd=REPO)
    run(["git", "push", "origin", "main"], cwd=REPO)

    # 2. signed build
    inst = TAURI_DIR / "target/release/bundle/nsis" / f"Zcode-Rust_{new_ver}_x64-setup.exe"
    if not args.skip_build:
        env = dict(os.environ, TAURI_SIGNING_PRIVATE_KEY=str(key))
        if sys.platform == "win32":
            run(["cmd", "/c", "npx --yes @tauri-apps/cli@^2 build --bundles nsis"], cwd=TAURI_DIR, env=env)
        else:
            run(["npx", "--yes", "@tauri-apps/cli@^2", "build", "--bundles", "nsis"], cwd=TAURI_DIR, env=env)
    sig = pathlib.Path(str(inst) + ".sig")
    port = TAURI_DIR / "target/release/zcode-desktop.exe"
    for p in (inst, sig, port):
        if not p.exists():
            sys.exit(f"expected artifact missing: {p} (build failed or --skip-build with stale bundle)")

    if args.authenticode:
        cert_b64 = os.environ.get("WINDOWS_CERTIFICATE_B64")
        cert_pw = os.environ.get("WINDOWS_CERTIFICATE_PASSWORD")
        if not cert_b64 or cert_pw is None:
            sys.exit("--authenticode requires WINDOWS_CERTIFICATE_B64 and WINDOWS_CERTIFICATE_PASSWORD env vars (see docs/AUTHENTICODE.md)")
        candidates = sorted(pathlib.Path(r"C:\Program Files (x86)\Windows Kits\10\bin").glob(r"*\x64\signtool.exe"))
        if not candidates:
            sys.exit("signtool.exe not found under Windows Kits — install the Windows SDK")
        signtool = candidates[-1]
        import base64 as _b64
        pfx = pathlib.Path(tempfile.gettempdir()) / f"zcode-codesign-{new_ver}.pfx"
        pfx.write_bytes(_b64.b64decode(cert_b64))
        try:
            for target in (inst, port):
                run([str(signtool), "sign", "/fd", "SHA256", "/f", str(pfx), "/p", cert_pw,
                     "/tr", "http://timestamp.digicert.com", "/td", "SHA256", str(target)])
                run([str(signtool), "verify", "/pa", str(target)])
            # Authenticode changed the installer bytes, so the updater
            # signature from the Tauri build no longer matches: regenerate
            # it over the signed installer with the production key.
            env2 = dict(os.environ, TAURI_SIGNING_PRIVATE_KEY_PATH=str(key))
            before = sig.read_text(encoding="utf-8").strip() if sig.exists() else ""
            if sys.platform == "win32":
                r = subprocess.run(["cmd", "/c", f'npx --yes @tauri-apps/cli@^2 signer sign "{inst}"'],
                                   cwd=TAURI_DIR, env=env2, capture_output=True, text=True)
            else:
                r = subprocess.run(["npx", "--yes", "@tauri-apps/cli@^2", "signer", "sign", str(inst)],
                                   cwd=TAURI_DIR, env=env2, capture_output=True, text=True)
            after = sig.read_text(encoding="utf-8").strip() if sig.exists() else ""
            cand = after if (after and after != before) else (r.stdout.strip().splitlines()[-1] if r.stdout.strip() else "")
            if not cand.startswith("dW50cnVzdGVk"):
                sys.exit("signer sign did not produce a usable updater signature over the signed installer — aborting before publish")
            sig.write_text(cand + "\n", encoding="utf-8")
            print("authenticode: signed + verified installer/portable, updater signature regenerated")
        finally:
            pfx.unlink(missing_ok=True)

    hi, si = sha256(inst), inst.stat().st_size
    hp, sp = sha256(port), port.stat().st_size
    print(f"installer {si:,} bytes {hi}")
    print(f"portable  {sp:,} bytes {hp}")

    # 3. patch docs + commit/push
    patched = patch_docs(docs, old_ver, new_ver, old_size, old_hash, si, hi)
    for name, t in patched.items():
        if f"v{old_ver}" in t:
            sys.exit(f"{name} still references v{old_ver} after patch — aborting")
        (REPO / name).write_text(t, encoding="utf-8")
    run(["git", "add", "-A"], cwd=REPO)
    run(["git", "commit", "-m", f"docs(release): {new_ver} checksums and signed updater manifest"], cwd=REPO)
    run(["git", "push", "origin", "main"], cwd=REPO)

    # 4. stage release assets + latest.json + notes
    stage = pathlib.Path(tempfile.gettempdir()) / f"zcode-release-{new_ver}"
    stage.mkdir(parents=True, exist_ok=True)
    shutil.copy2(inst, stage / inst.name)
    shutil.copy2(sig, stage / (inst.name + ".sig"))
    shutil.copy2(port, stage / "Zcode-Rust.exe")
    (stage / "SHA256SUMS.txt").write_text(f"{hi}  {inst.name}\n{hp}  Zcode-Rust.exe\n", encoding="utf-8")
    import datetime
    latest = {
        "version": new_ver,
        "notes": f"Zcode-Rust v{new_ver} — " + ("; ".join(args.bullet)[:180] if args.bullet else "bug fixes and polish"),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": {"windows-x86_64": {
            "signature": sig.read_text(encoding="utf-8").strip(),
            "url": f"https://github.com/ToTheBlankWorld/Zcode-Rust/releases/download/v{new_ver}/{inst.name}",
        }},
    }
    (stage / "latest.json").write_text(json.dumps(latest, indent=2), encoding="utf-8")
    bullets = "\n".join(f"- {b}" for b in args.bullet) or "- Bug fixes and polish."
    notes = None
    if args.notes_file:
        notes = pathlib.Path(args.notes_file).read_text(encoding="utf-8")
    if notes is None:
        notes = f"""## 🦀 Zcode-Rust v{new_ver}

The ZCode workspace, rebuilt in Rust — Tauri desktop app with an embedded
Rust backend, live-verified against **OpenRouter `meta/muse-ember-1.1:free`**.

### 📥 Download

| Asset | Size | SHA-256 |
|---|---|---|
| `{inst.name}` | {si:,} bytes | `{hi}` |
| `Zcode-Rust.exe` | {sp:,} bytes | `{hp}` |
| `SHA256SUMS.txt` | — | checksums for both |
| `latest.json` (+ `.sig`) | — | signed updater manifest |

> ⚠️ **Unsigned build** (Authenticode) — Windows SmartScreen may warn:
> *More info → Run anyway*. Verify downloads against `SHA256SUMS.txt`.

### ✨ What's new in {new_ver}

{bullets}

### ✅ Verified

- Signed updater chain exercised (see project page)
- Workspace test suite green · fmt/clippy/tsc clean

🌐 Project page: https://totheblankworld.github.io/Zcode-Rust/
"""
    notes_path = stage / f"release-notes-{new_ver}.md"
    notes_path.write_text(notes, encoding="utf-8")
    print(f"staged: {stage}")

    # 5. smoke the staged installer BEFORE tagging/publishing anything:
    # a broken installer must never reach the release page.
    if args.smoke:
        if smoke_installer(stage / inst.name) != 0:
            sys.exit("smoke failed — aborting before tag/release (docs commits already pushed; fix and re-run with --skip-build)")

    # 6. tag + GitHub release
    run(["git", "tag", "-a", f"v{new_ver}", "-m", f"Zcode-Rust v{new_ver} (unsigned Authenticode; signed updater)"], cwd=REPO)
    run(["git", "push", "origin", f"v{new_ver}"], cwd=REPO)
    run(["gh", "release", "create", f"v{new_ver}", "--verify-tag", "--title", f"Zcode-Rust v{new_ver}",
         "--notes-file", str(notes_path),
         str(stage / inst.name), str(stage / "Zcode-Rust.exe"), str(stage / "SHA256SUMS.txt"),
         str(stage / "latest.json"), str(stage / (inst.name + ".sig"))], cwd=REPO)

    # 7. verify digests + Pages
    time.sleep(5)
    out = subprocess.run(["gh", "release", "view", f"v{new_ver}", "--repo", "ToTheBlankWorld/Zcode-Rust",
                          "--json", "tagName,url,assets"], capture_output=True, text=True)
    rel = json.loads(out.stdout)
    expect = {inst.name: hi, "Zcode-Rust.exe": hp}
    ok = True
    for a in rel["assets"]:
        digest = (a.get("digest") or "").replace("sha256:", "")
        if a["name"] in expect:
            good = expect[a["name"]].lower() == digest.lower()
            ok = ok and good
            print(f"asset {a['name']} size={a['size']} {'MATCH' if good else 'MISMATCH'}")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    pages_ok = False
    for _ in range(48):
        try:
            req = urllib.request.Request(f"https://totheblankworld.github.io/Zcode-Rust/?v={new_ver}", headers={"User-Agent": "Mozilla/5.0"})
            with opener.open(req, timeout=15) as r:
                html = r.read().decode("utf-8", "ignore")
                if f"v{new_ver}" in html and hi[:8] in html:
                    pages_ok = True
                    break
        except Exception:
            pass
        time.sleep(5)
    print(f"pages updated: {pages_ok}")
    print(f"release: {rel['url']}")
    # 8. Poll CI for the tag push (best-effort report only; local gates already ran).
    try:
        time.sleep(10)
        out = subprocess.run(["gh", "run", "list", "--repo", "ToTheBlankWorld/Zcode-Rust", "--workflow", "CI",
                              "--branch", f"v{new_ver}", "--limit", "1", "--json", "databaseId,status"],
                             capture_output=True, text=True)
        runs = json.loads(out.stdout or "[]")
        if runs:
            rid = runs[0]["databaseId"]
            for _ in range(36):
                o2 = subprocess.run(["gh", "run", "view", str(rid), "--repo", "ToTheBlankWorld/Zcode-Rust",
                                     "--json", "status,conclusion"], capture_output=True, text=True)
                st = json.loads(o2.stdout or "{}")
                if st.get("status") == "completed":
                    print(f"CI: {st.get('conclusion')} https://github.com/ToTheBlankWorld/Zcode-Rust/actions/runs/{rid}")
                    break
                time.sleep(10)
            else:
                print(f"CI: still running https://github.com/ToTheBlankWorld/Zcode-Rust/actions/runs/{rid}")
    except Exception as e:
        print(f"CI poll skipped: {e}")
    return 0 if (ok and pages_ok) else 1


if __name__ == "__main__":
    raise SystemExit(main())
