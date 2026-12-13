# Edge のブックマークを戻す別プロセスのテスト。
# 環境変数 OWNED_WEB_EXE に Rust 版の exe のパスがあれば「exe -Restore …」を、なければ owned-restore.ps1 を動かす（引数はどちらも同じ）。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-restore.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'fake-process.helpers.ps1')
$script:RestoreScript = Join-Path $root 'owned-restore.ps1'
$script:RestoreExe = $env:OWNED_WEB_EXE

# 別プロセスを起動する。$RestoreArgs は owned-restore.ps1 の引数（-Source など）
function Start-RestoreProcess([string[]]$RestoreArgs, [switch]$Wait) {
  if ($script:RestoreExe) { $file = $script:RestoreExe; $list = @('-Restore') + $RestoreArgs }
  else { $file = 'powershell.exe'; $list = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$script:RestoreScript`"") + $RestoreArgs }
  Start-Process $file -PassThru -Wait:$Wait -WindowStyle Hidden -ArgumentList $list
}

# 別プロセスを最後まで動かし、状態ファイルの中身を返す
function Invoke-Restore([string]$Dir, [string]$Source, [string]$WaitProcess = '', [int]$TimeoutSeconds = 20, [string[]]$Extra = @()) {
  $status = Join-Path $Dir 'restore-status.json'
  $p = Start-RestoreProcess -Wait (@(
    '-Source', "`"$Source`"", '-Target', "`"$(Join-Path $Dir 'Bookmarks')`"", '-BackupDir', "`"$(Join-Path $Dir 'bk')`"",
    '-StatusPath', "`"$status`"", '-WaitProcess', "`"$WaitProcess`"", '-TimeoutSeconds', $TimeoutSeconds, '-NoUI') + $Extra)
  if (-not (Test-Path -LiteralPath $status)) { return $null }
  Get-Content -LiteralPath $status -Raw -Encoding UTF8 | ConvertFrom-Json
}

function New-RestoreDir([string]$Name) {
  $d = Join-Path $TestDrive $Name
  New-Item -ItemType Directory -Force (Join-Path $d 'bk') | Out-Null
  Set-Content -LiteralPath (Join-Path $d 'Bookmarks') '今の中身' -Encoding UTF8
  $src = Join-Path $d 'bk\Bookmarks-Edge-20260101-000000'
  Set-Content -LiteralPath $src '戻す中身' -Encoding UTF8
  @{ Dir = $d; Source = $src; Target = (Join-Path $d 'Bookmarks') }
}

Describe 'Edge のブックマークを戻す別プロセス' -Tag 'rust' {
  $fake = New-FakeWaitExe $TestDrive  # Edge の代わり
  It '待つものがなければすぐ戻し、戻す前の分も残す' {
    $t = New-RestoreDir 'r1'
    $s = Invoke-Restore $t.Dir $t.Source
    $s.state | Should Be 'done'
    (Get-Content -LiteralPath $t.Target -Encoding UTF8) | Should Be '戻す中身'
    $before = @(Get-ChildItem (Join-Path $t.Dir 'bk') -Filter 'Bookmarks-*before-restore-*')
    $before.Count | Should Be 1
    $s.before | Should Be $before[0].Name
    (Get-Content -LiteralPath $before[0].FullName -Encoding UTF8) | Should Be '今の中身'
  }
  It '待つプロセスが終わらなければ時間切れで、ファイルは変えない' {
    $t = New-RestoreDir 'r2'
    $ping = Start-FakeWait $fake 30
    try { $s = Invoke-Restore $t.Dir $t.Source $fake.Name 2 } finally { Stop-Process -Id $ping.Id -ErrorAction SilentlyContinue }
    $s.state | Should Be 'timeout'
    (Get-Content -LiteralPath $t.Target -Encoding UTF8) | Should Be '今の中身'
  }
  It '待つプロセスが終わったら戻す' {
    $t = New-RestoreDir 'r3'
    $ping = Start-FakeWait $fake 3
    $s = Invoke-Restore $t.Dir $t.Source $fake.Name 30
    $ping.HasExited | Should Be $true
    $s.state | Should Be 'done'
    (Get-Content -LiteralPath $t.Target -Encoding UTF8) | Should Be '戻す中身'
  }
  It 'バックアップがなければ failed で理由' {
    $t = New-RestoreDir 'r4'
    $s = Invoke-Restore $t.Dir (Join-Path $t.Dir 'bk\ない')
    $s.state | Should Be 'failed'
    $s.message | Should Match 'バックアップ'
    (Get-Content -LiteralPath $t.Target -Encoding UTF8) | Should Be '今の中身'
  }
  It '窓のないプロセスが裏で動き続けるなら、聞いて（はい）終わらせてから戻す' {
    $t = New-RestoreDir 'r5'
    $ping = Start-FakeWait $fake 60
    try { $s = Invoke-Restore $t.Dir $t.Source $fake.Name 30 @('-EndBackgroundAfterSeconds', '1', '-YesToEndBackground') }
    finally { Stop-Process -Id $ping.Id -ErrorAction SilentlyContinue }
    $s.state | Should Be 'done'
    $ping.HasExited | Should Be $true
    (Get-Content -LiteralPath $t.Target -Encoding UTF8) | Should Be '戻す中身'
  }
  It '「やめる」の印があれば、状態が上書きされていても戻さず、cancelled にする' {
    # サーバーが cancelled を書いた直後に、別プロセスが waiting で上書きすると、やめたのに戻していた
    $t = New-RestoreDir 'r7'
    [IO.File]::WriteAllText((Join-Path $t.Dir 'restore-status.json'), '{"state":"starting","pid":0}', (New-Object Text.UTF8Encoding $false))
    [IO.File]::WriteAllText((Join-Path $t.Dir 'restore-status.json.cancel'), 'cancel', (New-Object Text.UTF8Encoding $false))
    $s = Invoke-Restore $t.Dir $t.Source
    $s.state | Should Be 'cancelled'
    (Get-Content -LiteralPath $t.Target -Encoding UTF8) | Should Be '今の中身'
  }
  It '待っている間に「やめる」の印ができたら、止められなくても自分で終わり、戻さない' {
    $t = New-RestoreDir 'r8'
    $ping = Start-FakeWait $fake 60
    $status = Join-Path $t.Dir 'restore-status.json'
    try {
      $p = Start-RestoreProcess @(
        '-Source', "`"$($t.Source)`"", '-Target', "`"$($t.Target)`"", '-BackupDir', "`"$(Join-Path $t.Dir 'bk')`"",
        '-StatusPath', "`"$status`"", '-WaitProcess', $fake.Name, '-TimeoutSeconds', 60, '-NoUI')
      $until = (Get-Date).AddSeconds(20)
      while ((Get-Date) -lt $until -and -not ((Test-Path -LiteralPath $status) -and (Get-Content -LiteralPath $status -Raw) -match 'waiting')) { Start-Sleep -Milliseconds 200 }
      [IO.File]::WriteAllText("$status.cancel", 'cancel', (New-Object Text.UTF8Encoding $false))
      $p.WaitForExit(15000) | Should Be $true
    } finally { Stop-Process -Id $ping.Id -ErrorAction SilentlyContinue }
    (Get-Content -LiteralPath $status -Raw -Encoding UTF8 | ConvertFrom-Json).state | Should Be 'cancelled'
    (Get-Content -LiteralPath $t.Target -Encoding UTF8) | Should Be '今の中身'
  }
  It '起動する前に「やめる」が押されていたら（状態が cancelled）、何もしない' {
    $t = New-RestoreDir 'r6'
    [IO.File]::WriteAllText((Join-Path $t.Dir 'restore-status.json'), '{"state":"cancelled","pid":0}', (New-Object Text.UTF8Encoding $false))
    $s = Invoke-Restore $t.Dir $t.Source
    $s.state | Should Be 'cancelled'
    (Get-Content -LiteralPath $t.Target -Encoding UTF8) | Should Be '今の中身'
  }
}
