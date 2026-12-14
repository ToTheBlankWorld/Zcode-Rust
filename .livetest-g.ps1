$ErrorActionPreference = "SilentlyContinue"
New-Item -ItemType Directory -Force .livetest-g | Out-Null
$env:ZCODE_DATA_DIR = "E:\Projects\ZCode-Rust\.livetest-g-data"
$env:ZCODE_PROVIDER = "openai"
$env:ZCODE_BASE_URL = "https://openrouter.ai/api/v1"
$env:ZCODE_MODEL = "meta/muse-ember-1.1:free"
$srv = Start-Process -FilePath "E:\Projects\ZCode-Rust\target\debug\zcode-rust.exe" -ArgumentList "--workspace E:\Projects\ZCode-Rust\.livetest-g serve --port 3032" -WorkingDirectory "E:\Projects\ZCode-Rust" -PassThru -NoNewWindow
Start-Sleep -Seconds 4
$health = curl.exe -s http://127.0.0.1:3032/health
Write-Host "health: $health"
if (-not $health) { Write-Host "SERVER FAILED TO START"; Stop-Process -Id $srv.Id -Force -ErrorAction SilentlyContinue; exit 1 }
function Decide-Next($decision) {
  for ($i=0; $i -lt 120; $i++) {
    $p = Invoke-RestMethod -Uri "http://127.0.0.1:3032/api/approvals/pending" -TimeoutSec 5
    if ($p.pending.Count -gt 0) {
      $id = $p.pending[0].id
      Write-Host "approval seen: tool=$($p.pending[0].tool) risk=$($p.pending[0].risk) -> $decision"
      $r = Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:3032/api/approvals/$id/decide" -ContentType "application/json" -Body (@{decision=$decision} | ConvertTo-Json)
      Write-Host "decide result: decided=$($r.decided)"
      return $true
    }
    Start-Sleep -Milliseconds 500
  }
  return $false
}
# --- ALLOW ONCE ---
$bodyFile = ".livetest-g-body.json"
Set-Content $bodyFile -Value '{"text":"Use the write_file tool exactly once to create hello.txt containing the text: approved-hello. Do not use any other tool."}' -Encoding ascii
$sidJson = curl.exe -s -X POST -H "content-type: application/json" -d '{}' http://127.0.0.1:3032/api/sessions
$sid = ($sidJson | ConvertFrom-Json).session.id
$curl1 = Start-Process -FilePath "curl.exe" -ArgumentList ('-s -X POST -H "content-type: application/json" --data "@E:\Projects\ZCode-Rust\.livetest-g-body.json" http://127.0.0.1:3032/api/sessions/' + $sid + '/chat') -RedirectStandardOutput ".livetest-g-sse1.txt" -PassThru -NoNewWindow
$seen1 = Decide-Next "allow_once"
$curl1.WaitForExit(120000) | Out-Null
Write-Host "allow-once: approvalSeen=$seen1 fileExists=$(Test-Path .livetest-g\hello.txt) content=$(Get-Content .livetest-g\hello.txt -Raw -ErrorAction SilentlyContinue)"
# --- DENY ---
Set-Content $bodyFile -Value '{"text":"Use the write_file tool exactly once to create denied.txt containing the text: should-not-exist. Do not use any other tool."}' -Encoding ascii
$sid2Json = curl.exe -s -X POST -H "content-type: application/json" -d '{}' http://127.0.0.1:3032/api/sessions
$sid2 = ($sid2Json | ConvertFrom-Json).session.id
$curl2 = Start-Process -FilePath "curl.exe" -ArgumentList ('-s -X POST -H "content-type: application/json" --data "@E:\Projects\ZCode-Rust\.livetest-g-body.json" http://127.0.0.1:3032/api/sessions/' + $sid2 + '/chat') -RedirectStandardOutput ".livetest-g-sse2.txt" -PassThru -NoNewWindow
$seen2 = Decide-Next "deny"
$curl2.WaitForExit(120000) | Out-Null
Write-Host "deny: approvalSeen=$seen2 fileExists=$(Test-Path .livetest-g\denied.txt)"
Write-Host "sse1 has approval_requested: $((Get-Content .livetest-g-sse1.txt -Raw) -match 'approval_requested')"
Stop-Process -Id $srv.Id -Force -ErrorAction SilentlyContinue
Write-Host "G-DONE"
