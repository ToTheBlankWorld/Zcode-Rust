$env:ZCODE_DATA_DIR = "E:\Projects\ZCode-Rust\.livetest-h-data"
$env:ZCODE_PROVIDER = "openai"
$env:ZCODE_BASE_URL = "https://openrouter.ai/api/v1"
$env:ZCODE_MODEL = "meta/muse-ember-1.1:free"
$srv = Start-Process -FilePath "E:\Projects\ZCode-Rust\target\debug\zcode-rust.exe" -ArgumentList "--workspace E:\Projects\ZCode-Rust\.livetest-g serve --port 3033" -WorkingDirectory "E:\Projects\ZCode-Rust" -PassThru -NoNewWindow
Start-Sleep -Seconds 4
$sidJson = curl.exe -s -X POST -H "content-type: application/json" -d '{}' http://127.0.0.1:3033/api/sessions
$sid = ($sidJson | ConvertFrom-Json).session.id
Set-Content ".livetest-h-body.json" -Value '{"text":"Write a very long detailed essay of at least 1200 words about the entire history of computing, from abacus to modern AI. Do not use any tools."}' -Encoding ascii
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$curl = Start-Process -FilePath "curl.exe" -ArgumentList ('-s -X POST -H "content-type: application/json" --data "@E:\Projects\ZCode-Rust\.livetest-h-body.json" http://127.0.0.1:3033/api/sessions/' + $sid + '/chat') -RedirectStandardOutput ".livetest-h-sse.txt" -PassThru -NoNewWindow
# wait for first chunk then cancel
$firstAt = $null
for ($i=0; $i -lt 60; $i++) {
  Start-Sleep -Milliseconds 250
  if ((Test-Path ".livetest-h-sse.txt") -and (Get-Item ".livetest-h-sse.txt").Length -gt 200) { $firstAt = $sw.ElapsedMilliseconds; break }
}
Write-Host "first chunk approx ms: $firstAt"
$cancel = curl.exe -s -X POST http://127.0.0.1:3033/api/sessions/$sid/cancel
Write-Host "cancel resp: $cancel at ms $($sw.ElapsedMilliseconds)"
$finished = $curl.WaitForExit(90000)
$sw.Stop()
Write-Host "curl finished=$finished totalMs=$($sw.ElapsedMilliseconds) sseBytes=$((Get-Item .livetest-h-sse.txt -ErrorAction SilentlyContinue).Length)"
$hasDone = (Get-Content ".livetest-h-sse.txt" -Raw -ErrorAction SilentlyContinue) -match '"done"'
$hasError = (Get-Content ".livetest-h-sse.txt" -Raw -ErrorAction SilentlyContinue) -match 'cancelled'
Write-Host "sse has done=$hasDone hasCancelledError=$hasError"
Stop-Process -Id $srv.Id -Force -ErrorAction SilentlyContinue
Write-Host "H-DONE"
