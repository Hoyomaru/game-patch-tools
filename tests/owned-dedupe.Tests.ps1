# 所持チェックの「重なった作品を片付ける」処理（画面を触らない部分）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-dedupe.Tests.ps1 -EnableExit"
# 作品名はすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-identify.ps1')
. (Join-Path $root 'owned-stores.ps1')
. (Join-Path $root 'owned-rename.ps1')
. (Join-Path $root 'owned-dedupe.ps1')

# $TestDrive に作品を作って、その行を返す（名前が .zip で終われば アーカイブ）
function New-TestItem([string]$base, [string]$name) {
  $p = Join-Path $base $name
  $isArchive = $name -match '\.(zip|rar|7z|lzh)$'
  if ($isArchive) { New-Item -ItemType Directory -Force -Path $base | Out-Null; [IO.File]::WriteAllText($p, 'x') }
  else { New-Item -ItemType Directory -Force -Path $p | Out-Null }
  New-DedupeItem $p $isArchive
}
function Get-TestGroups([string]$base, [string[]]$names) {
  ,@(Get-DuplicateGroups @($names | ForEach-Object { New-TestItem $base $_ }))
}

Describe 'Get-WorkCode' {
  It 'RJ番号' { Get-WorkCode 'RJ01234567 かくう v1.02' | Should Be 'RJ01234567' }
  It 'Steam' { Get-WorkCode 'Steam 1234560 かくう' | Should Be 'Steam 1234560' }
  It 'FANZA は番号を小文字に' { Get-WorkCode 'FANZA D_123456 かくう' | Should Be 'FANZA d_123456' }
  It 'なければ空' { Get-WorkCode 'かくう' | Should Be '' }
}

Describe 'Get-WorkNameKey' {
  It '頭の番号を外して比べる' { Get-WorkNameKey 'RJ01234567 かくうのげーむ v1.02' | Should Be (Get-WorkNameKey 'かくうのげーむ') }
  It 'Steam の番号も外す' { Get-WorkNameKey 'Steam 1234560 かくうのげーむ' | Should Be (Get-WorkNameKey 'かくうのげーむ') }
  It '短い名前は空' { Get-WorkNameKey 'game' | Should Be '' }
}

Describe 'Test-PatchName' {
  It '翻訳パッチ' { Test-PatchName 'RJ01234567 かくう 翻訳パッチ' | Should Be $true }
  It 'English Patch' { Test-PatchName 'kakuu English Patch' | Should Be $true }
  It '日本語化' { Test-PatchName 'かくう 日本語化' | Should Be $true }
  It 'ふつうの名前' { Test-PatchName 'かくう' | Should Be $false }
}

Describe 'Get-DuplicateGroups' {
  It '番号と名前で1組にまとまる' {
    $g = Get-TestGroups (Join-Path $TestDrive 'a') @('RJ00000001 かくうのえー v1.00', 'RJ00000001 かくうのえー v1.02', 'かくうのえー.zip')
    $g.Count | Should Be 1
    $g[0].Items.Count | Should Be 3
    $g[0].How | Should Be 'code'
  }
  It '違う番号の両方に名前で当たるものはどこにも入れない' {
    (Get-TestGroups (Join-Path $TestDrive 'b') @('RJ00000001 かくうのえっくす', 'RJ00000002 かくうのえっくす', 'かくうのえっくす')).Count | Should Be 0
  }
  It 'パッチは組から外す' {
    (Get-TestGroups (Join-Path $TestDrive 'c') @('RJ00000001 かくうのわい', 'RJ00000001 かくうのわい 翻訳パッチ.zip')).Count | Should Be 0
  }
  It '番号がなくても名前が同じなら組（How = name）' {
    $g = Get-TestGroups (Join-Path $TestDrive 'd') @('かくうのぼうけん', 'かくうのぼうけん.zip')
    $g.Count | Should Be 1
    $g[0].How | Should Be 'name'
  }
  It 'Steam の番号と番号なしの名前' {
    (Get-TestGroups (Join-Path $TestDrive 'e') @('Steam 1234560 かくうのぜっと', 'かくうのぜっと')).Count | Should Be 1
  }
  It '短い名前は組にしない' {
    (Get-TestGroups (Join-Path $TestDrive 'f') @('game', 'game.zip')).Count | Should Be 0
  }
  It '違う番号どうしは名前が同じでも組にしない' {
    (Get-TestGroups (Join-Path $TestDrive 'g') @('RJ00000001 かくうのおなじ', 'RJ00000002 かくうのおなじ')).Count | Should Be 0
  }
}

Describe 'Compare-WorkVersion' {
  It '1.10 は 1.9 より新しい' { Compare-WorkVersion '1.10' '1.9' | Should Be 1 }
  It '1.0 と 1.0.0 は同じ' { Compare-WorkVersion '1.0' '1.0.0' | Should Be 0 }
  It '日付版どうしは日付で比べる' { Compare-WorkVersion '23.11.13' '2023-11-12' | Should Be 1 }
  It '番号と日付版は比べられない' { Compare-WorkVersion '1.02' '23.11.13' | Should Be $null }
  It '空は比べられない' { Compare-WorkVersion '' '1.0' | Should Be $null }
  It '数が同じなら末尾の英字で比べる' { Compare-WorkVersion '1.02a' '1.02' | Should Be 1 }
  It '古いほうは -1' { Compare-WorkVersion '1.00' '1.02' | Should Be -1 }
}

Describe 'Set-DefaultKeep' {
  function New-KeepGroup([string]$base, [object[]]$spec) {
    # $spec: @(名前, 更新日時) の並び
    $items = foreach ($s in $spec) {
      $it = New-TestItem $base $s[0]
      $it.Modified = [datetime]$s[1]
      $it
    }
    $g = [pscustomobject]@{ Key = 'k'; How = 'code'; Items = @($items) }
    Set-DefaultKeep $g
    $g
  }
  function Get-Kept($g) { ,@($g.Items | Where-Object { -not $_.Delete }) }

  It '版の新しいフォルダを残す' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k1') @(@('RJ00000001 かくう v1.02', '2024-01-01'), @('RJ00000001 かくう v1.00', '2025-01-01'))
    (Get-Kept $g).Count | Should Be 1
    (Get-Kept $g)[0].Name | Should Be 'RJ00000001 かくう v1.02'
  }
  It '版が先：新しい版の zip を残す' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k2') @(@('RJ00000001 かくう v1.02.zip', '2024-01-01'), @('RJ00000001 かくう v1.00', '2025-01-01'))
    (Get-Kept $g)[0].IsArchive | Should Be $true
  }
  It '片方にしか版がなければ版で比べず、フォルダを残す' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k3') @(@('RJ00000001 かくう', '2024-01-01'), @('RJ00000001 かくう v1.00.zip', '2025-01-01'))
    (Get-Kept $g)[0].Name | Should Be 'RJ00000001 かくう'
  }
  It '同じ版のフォルダなら更新日時の新しいほう' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k4') @(@('RJ00000001 かくう v1.00', '2024-01-01'), @('かくう v1.00', '2025-01-01'))
    (Get-Kept $g)[0].Name | Should Be 'かくう v1.00'
  }
  It '残すのは必ず1つ' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k5') @(@('RJ00000001 かくう v1.00', '2024-01-01'), @('RJ00000001 かくう v1.0', '2024-01-01'), @('RJ00000001 かくう.zip', '2024-01-01'))
    (Get-Kept $g).Count | Should Be 1
  }
}
