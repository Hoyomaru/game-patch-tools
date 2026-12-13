# Web の画面のサーバー（Rust 版の exe。tests/server-exe.helpers.ps1）のテスト：Edge のブックマークを別プロセス（-Restore）で戻す。サーバーを別のプロセスで起動して、HTTP で確かめます。
# ほかのブックマークの API のテストは Rust に移した（server/crates/app/tests/bookmark_api.rs）。これは exe そのものを動かすので、次に crates/bin のテストへ移す。共通の関数は owned-web-server.helpers.ps1。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server-bookmarks.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

. (Join-Path $PSScriptRoot 'owned-web-server.helpers.ps1')
. (Join-Path $PSScriptRoot 'fake-process.helpers.ps1')

Describe 'バックアップから戻す：Edge（別プロセスで待って戻す）' {
  $data = Join-Path $TestDrive 'rsE'
  $edge = Join-Path $data 'Microsoft\Edge\User Data\Default\Bookmarks'
  New-TestBookmarks $edge
  New-CheckData $data $edge @((Join-Path $TestDrive 'ゲーム9'))
  $bkDir = Join-Path $data 'bookmark-backups'
  New-Item -ItemType Directory -Force $bkDir | Out-Null
  $name = 'Bookmarks-Edge-20260101-000000'
  Copy-Item -LiteralPath $edge -Destination (Join-Path $bkDir $name)
  $status = Join-Path $data 'restore-status.json'
  $fake = New-FakeWaitExe $TestDrive  # Edge の代わり
  $srv = Start-TestServer $data 18750 -ExtraArgs @('-SkipBrowserCheck')

  function Set-EdgeChanged { [IO.File]::WriteAllText($edge, ([IO.File]::ReadAllText($edge) -replace 'RJ01000001', 'RJ01999999'), (New-Object Text.UTF8Encoding $false)) }
  function Wait-RestoreState([string]$Want) {
    $until = (Get-Date).AddSeconds(20)
    while ((Get-Date) -lt $until) {
      $r = (Invoke-Api $srv 'GET' '/api/backups').restore
      if ($r -and $r.state -eq $Want) { return $r }
      Start-Sleep -Milliseconds 300
    }
    return (Invoke-Api $srv 'GET' '/api/backups').restore
  }
  # 別プロセスのプロセス名（サーバーと同じ exe を -Restore 付きで動かす）
  $helperName = [IO.Path]::GetFileName($script:ServerExe)
  # 本物の別プロセスを起動する（サーバーの代わりに）。$RestoreArgs は -Restore のあとの引数
  function Start-HelperProcess([string[]]$RestoreArgs) {
    Start-Process $script:ServerExe -PassThru -WindowStyle Hidden -ArgumentList (@('-Restore') + $RestoreArgs)
  }
  # 本物の別プロセスを、Edge の代わり（$fake）が終わるまで待つ形で起動する
  function Start-WaitingHelper {
    $p = Start-HelperProcess @(
      '-Source', "`"$(Join-Path $bkDir $name)`"", '-Target', "`"$edge`"", '-BackupDir', "`"$bkDir`"",
      '-StatusPath', "`"$status`"", '-WaitProcess', $fake.Name, '-TimeoutSeconds', '60', '-NoUI')
    [void](Wait-RestoreState 'waiting')
    $p
  }

  It 'Edge のブックマークは別プロセスで戻し、状態が done になる' {
    Set-EdgeChanged
    $r = Invoke-Api $srv 'POST' '/api/backups/restore' @{ name = $name }
    $r.kind | Should Be 'edgeWaiting'
    $r.timeoutMinutes | Should Be 10
    (Wait-RestoreState 'done').state | Should Be 'done'
    [IO.File]::ReadAllText($edge) | Should Match 'RJ01000001'
    # テスト（-NoBrowser）では知らせの窓を出さないので、別プロセスはすぐ終わる
    $until = (Get-Date).AddSeconds(8); $left = 1
    while ((Get-Date) -lt $until -and $left) {
      $left = @(Get-CimInstance Win32_Process -Filter "Name='$helperName'" | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($status) }).Count
      if ($left) { Start-Sleep -Milliseconds 300 }
    }
    $left | Should Be 0
  }
  It '待っている途中なら、2 つ目は断る' {
    $ping = Start-FakeWait $fake 60
    $h = Start-WaitingHelper
    try {
      $r = Send-Http $srv 'POST' '/api/backups/restore' @{ name = $name }
      $r.Status | Should Be 400
      $r.Body.error | Should Match '準備'
    } finally { $script:Helper = $h; $script:Ping = $ping }
  }
  It 'やめると、待っている別プロセスを止めて cancelled になり、ファイルは変えない' {
    Set-EdgeChanged
    (Invoke-Api $srv 'POST' '/api/backups/restore-cancel').ok | Should Be $true
    $script:Helper.WaitForExit(10000) | Should Be $true
    Stop-Process -Id $script:Ping.Id -ErrorAction SilentlyContinue
    (Invoke-Api $srv 'GET' '/api/backups').restore.state | Should Be 'cancelled'
    [IO.File]::ReadAllText($edge) | Should Match 'RJ01999999'
  }
  It '状態の pid が後から起動した同じ名前のプロセスなら（使い回し）、待っているとみなさず、やめても止めない' {
    # 別プロセスと同じ名前のプロセス（別の状態ファイルで待つ別プロセス）を、状態の時刻より後に起動しておく
    $ping2 = Start-FakeWait $fake 60
    $d2 = Join-Path $TestDrive 'reuse'
    New-Item -ItemType Directory -Force $d2 | Out-Null
    $other = Start-HelperProcess @(
      '-Source', "`"$(Join-Path $bkDir $name)`"", '-Target', "`"$(Join-Path $d2 'Bookmarks')`"", '-BackupDir', "`"$d2`"",
      '-StatusPath', "`"$(Join-Path $d2 'status.json')`"", '-WaitProcess', $fake.Name, '-TimeoutSeconds', '60', '-NoUI')
    try {
      $at = (Get-Date).AddHours(-1).ToString('s')
      [IO.File]::WriteAllText($status, "{`"state`":`"waiting`",`"pid`":$($other.Id),`"source`":`"x`",`"target`":`"x`",`"before`":`"`",`"at`":`"$at`",`"message`":`"`"}", (New-Object Text.UTF8Encoding $false))
      (Invoke-Api $srv 'GET' '/api/backups').restore.state | Should Be 'failed'
      [void](Invoke-Api $srv 'POST' '/api/backups/restore-cancel')
      Start-Sleep -Milliseconds 500
      $other.HasExited | Should Be $false
    } finally { Stop-Process -Id $other.Id -ErrorAction SilentlyContinue; Stop-Process -Id $ping2.Id -ErrorAction SilentlyContinue }
  }
  It '起動した直後（starting）に「やめる」を押しても、やめたことになる' {
    [IO.File]::WriteAllText($status, "{`"state`":`"starting`",`"pid`":0,`"source`":`"x`",`"target`":`"x`",`"before`":`"`",`"at`":`"$((Get-Date).ToString('s'))`",`"message`":`"`"}", (New-Object Text.UTF8Encoding $false))
    [void](Invoke-Api $srv 'POST' '/api/backups/restore-cancel')
    (Invoke-Api $srv 'GET' '/api/backups').restore.state | Should Be 'cancelled'
  }
  It '別プロセスがいなくなっていたら failed と出し、次の「戻す」は受ける' {
    [IO.File]::WriteAllText($status, '{"state":"waiting","pid":999999,"source":"x","target":"x","before":"","at":"2026-01-01T00:00:00","message":""}', (New-Object Text.UTF8Encoding $false))
    $r = (Invoke-Api $srv 'GET' '/api/backups').restore
    $r.state | Should Be 'failed'
    $r.message | Should Match '止まりました'
    (Invoke-Api $srv 'POST' '/api/backups/restore' @{ name = $name }).kind | Should Be 'edgeWaiting'
    (Wait-RestoreState 'done').state | Should Be 'done'
  }
  Stop-TestServer $srv
}
