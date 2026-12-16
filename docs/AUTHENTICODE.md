# Authenticode signing setup (removing the SmartScreen warning)

The NSIS installer and portable exe are currently **unsigned** (no code-signing
certificate exists in this environment — verified in both user and machine
cert stores). The in-app updater is fully signed (Ed25519, live since rc18);
Authenticode is the missing piece for Windows trust. This doc is the runbook
for when a certificate is procured. `scripts/release.py --authenticode`
implements the mechanical half.

## Option A (recommended): Azure Trusted Signing

- Microsoft-hosted signing (~low monthly cost; check current pricing) — no
  USB token/HSM to babysit, certificates are cloud-managed, and SignPath /
  `signtool` integration is first-class.
- You need: an Azure subscription, an identity-validation pass (organization
  or individual), a certificate profile, then download the endpoint +
  credential details from the Azure portal.
- Integration: install the `signtool` from the Windows SDK (already a
  release.py prerequisite), store the Trusted Signing endpoint/account/
  profile as environment variables (see `--authenticode` below adapted to
  `signtool sign /dlib ... /dmdf ...` for cloud signing), or use the
  SignPath GitHub Action if releases ever move off this machine.

## Option B: OV/EV code-signing certificate (.pfx)

- Buy an OV (or EV) code-signing certificate from a public CA (Sectigo,
  DigiCert, SSL.com…). Newer rules push private keys into cloud HSMs/tokens —
  ask for the cloud-key option so the key can be exported as `.pfx` for CI/
  local signing, or keep the token plugged into the release machine.
- Export the certificate + private key as PKCS#12 (`.pfx`), base64-encode it,
  and provide:

  ```powershell
  $env:WINDOWS_CERTIFICATE_B64 = [Convert]::ToBase64String([IO.File]::ReadAllBytes("codesign.pfx"))
  $env:WINDOWS_CERTIFICATE_PASSWORD = "…"
  python scripts/release.py --version 0.1.0-rcXX --smoke --authenticode
  ```

## What `--authenticode` does (and why the order matters)

1. Tauri builds the unsigned installer + updater `.sig`.
2. `signtool sign /fd SHA256 /tr <timestamp> /td SHA256` signs the installer
   **and** the portable exe; `signtool verify /pa` must pass for both.
3. Because Authenticode changes the installer bytes, the step-1 updater
   signature is invalid — release.py regenerates it over the signed
   installer via `tauri signer sign` with the production updater key.
4. Only then are SHA-256 sums computed (over the signed artifacts), the
   smoke cycle runs, and the release is tagged/published.

> Never sign after hashing, and never publish an installer whose `.sig` was
> generated before Authenticode signing — clients will reject the update.

## Verify a signed build

```powershell
Get-AuthenticodeSignature .\Zcode-Rust_0.1.0_x64-setup.exe | Format-List Status, SignerCertificate
signtool verify /pa /v .\Zcode-Rust_0.1.0_x64-setup.exe
```

Expect `Status: Valid`. Note SmartScreen reputation still builds with
download volume even for valid OV certs (EV/Trusted Signing historically
accrue trust faster) — the warning may fade rather than vanish on day one.

## Key custody reminder

Keep the updater key backup (`scripts/backup-key.ps1`) current after any
rotation, and store this `.pfx` (or its Azure profile access) with the same
care: whoever holds it can ship trusted malware in the app's name.
