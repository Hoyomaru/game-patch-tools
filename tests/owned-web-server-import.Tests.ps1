# Web の画面のサーバー（owned-web.ps1）のテスト：「更新」の新しい版を取り込む。サーバーを別の PowerShell で起動して、HTTP で確かめます。
# 共通の関数は owned-web-server.helpers.ps1。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server-import.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

. (Join-Path $PSScriptRoot 'owned-web-server.helpers.ps1')
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

function New-ImportTree([string]$Dir, [hashtable]$Files) {
  foreach ($k in $Files.Keys) {
    $p = Join-Path $Dir $k
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $p) | Out-Null
    [IO.File]::WriteAllText($p, [string]$Files[$k])
  }
}
function New-ImportZip([string]$Path, [hashtable]$Files) {
  $src = Join-Path $TestDrive ('zipsrc-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
  New-ImportTree $src $Files
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Path) | Out-Null
  [IO.Compression.ZipFile]::CreateFromDirectory($src, $Path, [IO.Compression.CompressionLevel]::Fastest, $false, [Text.Encoding]::GetEncoding(932))
  $Path
}

# 持っている作品 1 つ（セーブあり）・AS の結果（新しい版あり）まで用意したサーバー。-Library でライブラリ（印とメモ）も
function Start-ImportServer([string]$Name, [int]$Port, [string[]]$ExtraArgs = @(), [switch]$Library) {
  $base = Join-Path $TestDrive $Name
  $data = Join-Path $base 'data'
  $games = Join-Path $base 'Games'
  $old = Join-Path $games 'RJ01000080 かくうのげーむ v1.00'
  New-ImportTree $old @{ 'Game.exe' = 'old'; 'www\save\file1.rpgsave' = 'old-save' }
  New-UpdatesData $data @($games)
  $srv = Start-TestServer $data $Port -ExtraArgs (@('-NoRecycle') + $ExtraArgs)
  if ($Library) {
    [void](Invoke-JobWait $srv '/api/library/collect')
    [void](Invoke-Api $srv 'PUT' '/api/library/note' @{ key = 'RJ01000080'; mark = 'playing'; memo = '二章まで' })
  }
  [void](Invoke-JobWait $srv '/api/updates/check')
  [void](Invoke-Api $srv 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000080' 'v1.10' 'v1.00' '新しい版あり'); done = $true })
  [pscustomobject]@{ Srv = $srv; Base = $base; Games = $games; Old = $old; New = (Join-Path $games 'RJ01000080 かくうのげーむ v1.10') }
}

Describe '新しい版を取り込む：アーカイブ・古い版をごみ箱へ' -Tag 'rust' {
  $c = Start-ImportServer 'a' 18801
  $srv = $c.Srv
  $zip = New-ImportZip (Join-Path $c.Base 'dl\RJ01000080 v1.10.zip') @{ 'かくうのげーむ\Game.exe' = 'new'; 'かくうのげーむ\www\img.png' = 'p' }

  It '下見で、新しい名前・古い版のセーブ・ごみ箱が使えるかがわかる' {
    $p = Invoke-Api $srv 'POST' '/api/updates/new-version/preview' @{ code = 'RJ01000080'; source = $zip; version = 'v1.10' }
    $p.oldName | Should Be 'RJ01000080 かくうのげーむ v1.00'
    $p.newName | Should Be 'RJ01000080 かくうのげーむ v1.10'
    $p.sourceIsArchive | Should Be $true
    $p.sourceName | Should Be 'RJ01000080 v1.10.zip'
    $p.oldSaves.count | Should Be 1
    $p.oldCanRecycle | Should Be $true
  }
  It '下見：読めない版・知らない作品・ないファイルは 400 で理由' {
    $r = Send-Http $srv 'POST' '/api/updates/new-version/preview' @{ code = 'RJ01000080'; source = $zip; version = 'あ' }
    $r.Status | Should Be 400
    $r.Body.error | Should Match '読めない'
    (Send-Http $srv 'POST' '/api/updates/new-version/preview' @{ code = 'RJ09999999'; source = $zip; version = '1.1' }).Status | Should Be 400
    (Send-Http $srv 'POST' '/api/updates/new-version/preview' @{ code = 'RJ01000080'; source = (Join-Path $c.Base 'nai.zip'); version = '1.1' }).Body.error | Should Match '見つかりません'
  }
  It '取り込むと、新しい版を置いてセーブを写し、古い版を消す' {
    $j = Invoke-JobWait $srv '/api/updates/new-version' @{ code = 'RJ01000080'; source = $zip; version = 'v1.10'; old = 'recycle'; archive = 'keep' }
    $j.state | Should Be 'done'
    $j.result.newName | Should Be 'RJ01000080 かくうのげーむ v1.10'
    $j.result.oldRemoved | Should Be $true
    $j.result.savesCopied | Should Be 1
    $j.result.savesBackedUp | Should Be 1
    $j.result.saveBackupDir | Should Not BeNullOrEmpty
    [IO.File]::ReadAllText((Join-Path $c.New 'Game.exe')) | Should Be 'new'
    [IO.File]::ReadAllText((Join-Path $c.New 'www\save\file1.rpgsave')) | Should Be 'old-save'
    Test-Path -LiteralPath $c.Old | Should Be $false
    Test-Path -LiteralPath $zip | Should Be $true
  }
  It '「更新」の行は新しい版の場所で「直した」になる' {
    $u = Invoke-Api $srv 'GET' '/api/updates'
    $row = @($u.rows | Where-Object { $_.code -eq 'RJ01000080' })[0]
    $row.path | Should Be $c.New
    $row.fixed | Should Be $true
  }
  It '取り込んだあとは新しい版が「今の版」になり、同じ版ではもう取り込めない' {
    $r = Send-Http $srv 'POST' '/api/updates/new-version/preview' @{ code = 'RJ01000080'; source = $zip; version = 'v1.10' }
    $r.Status | Should Be 400
    $r.Body.error | Should Match '古い版と同じ名前'
    (Invoke-Api $srv 'POST' '/api/updates/new-version/preview' @{ code = 'RJ01000080'; source = $zip; version = 'v1.20' }).oldName | Should Be 'RJ01000080 かくうのげーむ v1.10'
  }
  Stop-TestServer $srv
}

# ライブラリ（Rust 版は段 5）を使うもの
Describe '新しい版を取り込む：ライブラリの行も移す' -Tag 'rust' {
  $c = Start-ImportServer 'd' 18804 -Library
  $srv = $c.Srv
  $zip = New-ImportZip (Join-Path $c.Base 'dl\RJ01000080 v1.10.zip') @{ 'かくうのげーむ\Game.exe' = 'new' }

  It 'ライブラリの行は新しい版へ移り、印とメモが付いてきて、セーブを数え直す' {
    (Invoke-JobWait $srv '/api/updates/new-version' @{ code = 'RJ01000080'; source = $zip; version = 'v1.10'; old = 'recycle'; archive = 'keep' }).state | Should Be 'done'
    $items = @((Invoke-Api $srv 'GET' '/api/library').items | Where-Object { $_.code -eq 'RJ01000080' })
    $items.Count | Should Be 1
    $items[0].path | Should Be $c.New
    $items[0].exists | Should Be $true
    $items[0].version | Should Be '1.10'
    $items[0].mark | Should Be 'playing'
    $items[0].memo | Should Be '二章まで'
    $items[0].saves.count | Should Be 1
  }
  Stop-TestServer $srv
}

Describe '新しい版を取り込む：展開したフォルダ・古い版を残す' -Tag 'rust' {
  $c = Start-ImportServer 'b' 18802
  $srv = $c.Srv
  $folder = Join-Path $c.Base 'dl\展開した'
  New-ImportTree $folder @{ 'Game.exe' = 'new' }

  It '古い版を残して取り込むと、セーブを写すだけで古い版はそのまま' {
    $j = Invoke-JobWait $srv '/api/updates/new-version' @{ code = 'RJ01000080'; source = $folder; version = '1.10'; old = 'keep'; archive = 'keep' }
    $j.state | Should Be 'done'
    $j.result.oldRemoved | Should Be $false
    $j.result.oldMode | Should Be 'keep'
    $j.result.savesCopied | Should Be 1
    Test-Path -LiteralPath $c.Old | Should Be $true
    Test-Path -LiteralPath $folder | Should Be $false
    [IO.File]::ReadAllText((Join-Path $c.New 'www\save\file1.rpgsave')) | Should Be 'old-save'
  }
  It 'ゲームのないアーカイブは failed で理由、古い版はそのまま' {
    $zip = New-ImportZip (Join-Path $c.Base 'dl\patch.zip') @{ 'patch\readme.txt' = 'x' }
    # 古い版（残したもの）をもう一度、別の版で取り込もうとする
    [void](Invoke-JobWait $srv '/api/updates/check')
    $j = Invoke-JobWait $srv '/api/updates/new-version' @{ code = 'RJ01000080'; source = $zip; version = '1.20'; old = 'recycle'; archive = 'keep' }
    $j.state | Should Be 'failed'
    $j.error | Should Match 'ゲームが見つかりません'
    @(Get-ChildItem -LiteralPath $c.Games -Force | Where-Object { $_.Name -like '.gpt-import-*' }).Count | Should Be 0
  }
  It '取り込むものを選ばなければ 400' {
    (Send-Http $srv 'POST' '/api/updates/new-version' @{ code = 'RJ01000080'; source = ''; version = '1.2'; old = 'recycle'; archive = 'keep' }).Status | Should Be 400
  }
  It '古い版・アーカイブの扱いの値が違えば 400' {
    $zip = New-ImportZip (Join-Path $c.Base 'dl\x.zip') @{ 'a\Game.exe' = 'x' }
    (Send-Http $srv 'POST' '/api/updates/new-version' @{ code = 'RJ01000080'; source = $zip; version = '1.3'; old = 'delete'; archive = 'keep' }).Status | Should Be 400
    (Send-Http $srv 'POST' '/api/updates/new-version' @{ code = 'RJ01000080'; source = $zip; version = '1.3'; old = 'keep'; archive = 'nuke' }).Status | Should Be 400
  }
  Stop-TestServer $srv
}

Describe '新しい版を取り込む：古い版を遊んでいる途中' -Tag 'rust' {
  $c = Start-ImportServer 'c' 18803 @('-FakeLaunch', '-FakePlaySeconds', '30', '-PlayPollSeconds', '1') -Library
  $srv = $c.Srv
  $zip = New-ImportZip (Join-Path $c.Base 'dl\new.zip') @{ 'a\Game.exe' = 'new' }

  It '遊んでいる間は、下見も取り込みも 400 で理由' {
    (Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $c.Old }).launched | Should Be $true
    $r = Send-Http $srv 'POST' '/api/updates/new-version/preview' @{ code = 'RJ01000080'; source = $zip; version = '1.10' }
    $r.Status | Should Be 400
    $r.Body.error | Should Match '遊んでいる途中'
    (Send-Http $srv 'POST' '/api/updates/new-version' @{ code = 'RJ01000080'; source = $zip; version = '1.10'; old = 'recycle'; archive = 'keep' }).Status | Should Be 400
    Test-Path -LiteralPath $c.New | Should Be $false
  }
  Stop-TestServer $srv
}
