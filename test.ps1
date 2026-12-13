<#
  test.ps1  —  テストをまとめて回す（手元用）

  node --test のあと、サーバーの exe（Rust。server\）を組み立ててから、Pester のテストをファイルごとに別の Windows PowerShell で同時に回します。
  サーバーのテストは server\target\release\owned-web.exe を起動します（tests/server-exe.helpers.ps1。cargo がないときは、組み立て済みの物を使う）。
  1 本ずつだと約 3 分かかるところが、8 本同時で約 40 秒になります。
  サーバーを起動するテストは、ファイルごとに別の port を使っているので、同時に回しても取り合いません
  （新しいテストでサーバーを起動するときも、ほかのファイルと重ならない port にしてください）。

  使い方:
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File test.ps1
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File test.ps1 -Filter owned-web*   # 名前で絞る（Pester だけ回す）
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File test.ps1 -Parallel 4          # 同時に回す数
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File test.ps1 -NoBuild             # exe を組み立て直さない

  CI（.github/workflows/ci.yml）はこれを使わず、Pester を 4 つのジョブに分けて回します。
#>
[CmdletBinding()]
param(
  [int]$Parallel = [Math]::Min(8, [Environment]::ProcessorCount),
  [string]$Filter = '',
  [switch]$NoBuild
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$sw = [Diagnostics.Stopwatch]::StartNew()
$bad = 0

if (-not $Filter) {
  Write-Host '== node --test' -ForegroundColor Cyan
  & node --test 'tests/*.test.js' 2>&1 | Select-String -Pattern '^\S+ (tests|pass|fail) \d+$' | ForEach-Object { Write-Host "   $($_.Line)" }
  if ($LASTEXITCODE -ne 0) {
    Write-Host 'node のテストが通りません（node --test "tests/*.test.js" で詳しく見られます）' -ForegroundColor Red
    $bad++
  }
}

$cargo = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $NoBuild -and $cargo) {
  Write-Host '== cargo build --release（サーバーの exe）' -ForegroundColor Cyan
  # cargo は進み具合を stderr に書くので、ここだけ止まらないようにする
  $ErrorActionPreference = 'Continue'
  & $cargo.Source build --release --manifest-path server\Cargo.toml 2>&1 | Select-Object -Last 1 | ForEach-Object { Write-Host "   $_" }
  $built = $LASTEXITCODE
  $ErrorActionPreference = 'Stop'
  if ($built -ne 0) { Write-Host 'サーバーの exe を組み立てられません' -ForegroundColor Red; exit 1 }
} elseif (-not (Test-Path -LiteralPath 'server\target\release\owned-web.exe')) {
  Write-Host 'サーバーの exe（server\target\release\owned-web.exe）がありません。サーバーのテストは落ちます（Rust を入れると組み立てます）' -ForegroundColor Yellow
}

$pattern = if ($Filter) { "$Filter.Tests.ps1" } else { '*.Tests.ps1' }
# 時間のかかるファイルを先に始める（最後に長いものが残って待つのを避ける）。別プロセス（サーバー・Edge の代わり）を
# 動かして待つテストがいちばん長いので先に、ほかは大きいファイルから
$slow = { [bool](Select-String -LiteralPath $_.FullName -Pattern 'Start-TestServer|New-FakeWaitExe' -Quiet) }
$files = @(Get-ChildItem -LiteralPath tests -Filter $pattern -File | Sort-Object @{ Expression = $slow; Descending = $true }, @{ Expression = 'Length'; Descending = $true })
if ($files.Count -eq 0) { Write-Host "テストのファイルがありません（$pattern）" -ForegroundColor Red; exit 1 }
$Parallel = [Math]::Max(1, $Parallel)
Write-Host "== Pester（$($files.Count) ファイル、$Parallel 本ずつ同時に）" -ForegroundColor Cyan

$logDir = Join-Path ([IO.Path]::GetTempPath()) ('game-patch-tools-tests-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $logDir | Out-Null
$queue = New-Object Collections.Queue
foreach ($f in $files) { $queue.Enqueue($f) }
$running = @{}
$passed = 0
$failedFiles = @()

while ($queue.Count -gt 0 -or $running.Count -gt 0) {
  while ($queue.Count -gt 0 -and $running.Count -lt $Parallel) {
    $f = $queue.Dequeue()
    $log = Join-Path $logDir "$($f.BaseName).log"
    $cmd = "Import-Module Pester -RequiredVersion 3.4.0; Invoke-Pester -Script 'tests\$($f.Name)' -EnableExit"
    $p = Start-Process -FilePath powershell.exe -PassThru -NoNewWindow `
      -ArgumentList "-NoProfile -ExecutionPolicy Bypass -Command `"$cmd`"" `
      -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $null = $p.Handle  # これを読んでおかないと、終わったあとに ExitCode が取れない
    $running[$f.Name] = @{ Process = $p; Log = $log; Watch = [Diagnostics.Stopwatch]::StartNew() }
  }
  Start-Sleep -Milliseconds 200
  foreach ($name in @($running.Keys)) {
    $r = $running[$name]
    if (-not $r.Process.HasExited) { continue }
    $running.Remove($name)
    $text = (Get-Content -LiteralPath $r.Log -Raw -ErrorAction SilentlyContinue) + (Get-Content -LiteralPath "$($r.Log).err" -Raw -ErrorAction SilentlyContinue)
    $m = [regex]::Match([string]$text, 'Passed: (\d+) Failed: (\d+)')
    $ok = $r.Process.ExitCode -eq 0 -and $m.Success
    $count = if ($m.Success) { "$($m.Groups[1].Value) 件" } else { '結果なし' }
    $line = '   {0} {1,-45} {2,8} {3,6:N1} 秒' -f $(if ($ok) { 'OK' } else { 'NG' }), $name, $count, $r.Watch.Elapsed.TotalSeconds
    if ($ok) { Write-Host $line; $passed += [int]$m.Groups[1].Value }
    else { Write-Host $line -ForegroundColor Red; $failedFiles += $r.Log }
  }
}

foreach ($log in $failedFiles) {
  Write-Host ''
  Write-Host "---- $([IO.Path]::GetFileName($log))" -ForegroundColor Red
  Get-Content -LiteralPath $log -ErrorAction SilentlyContinue | Where-Object { $_ -match '\[-\]|^\s+(Expected|at |Exception)|Failed:' } | ForEach-Object { Write-Host $_ }
}
if ($failedFiles.Count -gt 0) {
  $bad++
  Write-Host ''
  Write-Host "Pester のテストが $($failedFiles.Count) ファイルで通りません。記録: $logDir" -ForegroundColor Red
} else {
  Remove-Item -LiteralPath $logDir -Recurse -Force -ErrorAction SilentlyContinue
}

if ($bad) { exit 1 }
Write-Host ("== 全部通りました（Pester {0} 件、{1:N0} 秒）" -f $passed, $sw.Elapsed.TotalSeconds) -ForegroundColor Green
exit 0
