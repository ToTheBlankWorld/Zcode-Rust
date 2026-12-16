<#
.SYNOPSIS
  Back up the Zcode-Rust updater signing keypair to a destination you control
  (preferably off this machine: encrypted external drive, password manager
  attachment, or similar).

.DESCRIPTION
  Copies %USERPROFILE%\.tauri\zcode-rust.key[.pub] to -Destination and
  verifies SHA-256 equality. Losing this key breaks all future signed
  updates for existing installs, so treat the copy like a production secret:
  encrypt the destination, never commit it to any repo, never sync it to a
  plaintext cloud folder.

.EXAMPLE
  .\scripts\backup-key.ps1 -Destination "E:\Backups\zcode-rust-keys"
#>
param(
  [Parameter(Mandatory = $true)]
  [string]$Destination
)

$ErrorActionPreference = "Stop"
$srcDir = Join-Path $env:USERPROFILE ".tauri"
$key = Join-Path $srcDir "zcode-rust.key"
$pub = Join-Path $srcDir "zcode-rust.key.pub"
if (-not (Test-Path $key)) { throw "signing key not found at $key" }

New-Item -ItemType Directory -Force $Destination | Out-Null
Copy-Item $key (Join-Path $Destination "zcode-rust.key") -Force
if (Test-Path $pub) { Copy-Item $pub (Join-Path $Destination "zcode-rust.key.pub") -Force }

$h1 = (Get-FileHash $key -Algorithm SHA256).Hash
$h2 = (Get-FileHash (Join-Path $Destination "zcode-rust.key") -Algorithm SHA256).Hash
Write-Host "backup destination : $Destination"
Write-Host "source  SHA-256    : $h1"
Write-Host "backup  SHA-256    : $h2"
if ($h1 -ne $h2) { throw "hash mismatch - backup NOT verified" }
Write-Host "BACKUP PASS: key copy verified identical."
Write-Host "Reminder: store this OFF this machine (encrypted drive / password manager)."
Write-Host "If this key is ever lost, existing installs can never be auto-updated again;"
Write-Host "recovery requires a manual reinstall carrying a new pubkey (see docs/RELEASE_PROCESS.md)."
