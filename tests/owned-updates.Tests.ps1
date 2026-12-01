# 所持チェックの「更新がある作品…」処理（画面を触らない部分）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-updates.Tests.ps1 -EnableExit"
# 作品名はすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-identify.ps1')
. (Join-Path $root 'owned-stores.ps1')
. (Join-Path $root 'owned-rename.ps1')
. (Join-Path $root 'owned-updates.ps1')

$TsvHead = "作品コード`t種類`t見つけ方`t最新`tバージョン`tパッチ/翻訳`t新着/更新`tURL`tタイトル`t印`tリスト`t手元の版`t手元と比べて"
function New-TsvLine([string]$code, [string]$ver, [string]$local, [string]$cmp) {
  "$code`tスレッド`tコード`t★`t$ver`t`t`thttps://example.invalid/$code`tタイトル $code`t`t持っている`t$local`t$cmp"
}
function Write-Tsv([string]$path, [string[]]$lines) {
  [IO.File]::WriteAllText($path, (@($TsvHead) + $lines) -join "`r`n", (New-Object Text.UTF8Encoding $true))
}
function New-ASInfo([string]$ver, [string]$local, [string]$cmp) {
  [pscustomobject]@{ Found = $true; Kind = '見つかった'; Version = $ver; Url = 'https://example.invalid/t'; Title = 'スレッド'; Mark = ''; Cmp = $cmp; LocalVer = $local; Patch = $false; Count = 1 }
}

Describe 'Read-ASResults の手元の版' {
  It '最新の行の「手元の版」を LocalVer に入れる' {
    $p = Join-Path $TestDrive 'as.tsv'
    Write-Tsv $p @((New-TsvLine 'RJ01234567' 'v1.10' 'v1.02' '新しい版あり'))
    $r = Read-ASResults $p
    $r['RJ01234567'].LocalVer | Should Be 'v1.02'
    $r['RJ01234567'].Cmp | Should Be '新しい版あり'
  }
}

Describe 'ConvertTo-FolderVersionText' {
  It '頭に v を付ける' {
    ConvertTo-FolderVersionText '1.10' | Should BeExactly 'v1.10'
    ConvertTo-FolderVersionText 'v1.10' | Should BeExactly 'v1.10'
    ConvertTo-FolderVersionText ' 2023-11-13 ' | Should BeExactly 'v2023-11-13'
  }
  It '使えない文字を残さない・空は空' {
    ConvertTo-FolderVersionText '1.0/2' | Should Not Match '/'
    ConvertTo-FolderVersionText '' | Should BeExactly ''
  }
}

Describe 'New-VersionedName' {
  It '版の部分だけを変え、作品名の数字は変えない' {
    New-VersionedName 'RJ01234567 Game2 v1.02' 'v1.10' | Should BeExactly 'RJ01234567 Game2 v1.10'
  }
  It 'ver. の書き方を残す' {
    New-VersionedName 'RJ01234567 作品 ver.1.02' 'v1.10' | Should BeExactly 'RJ01234567 作品 ver.1.10'
  }
  It '版がなければ最後に足す' {
    New-VersionedName 'RJ01234567 作品 2nd' 'v1.10' | Should BeExactly 'RJ01234567 作品 2nd v1.10'
  }
  It 'アーカイブは拡張子を残す' {
    New-VersionedName 'RJ01234567 作品 v1.02' 'v1.10' '.zip' | Should BeExactly 'RJ01234567 作品 v1.10.zip'
  }
  It '日付の版も次に読める' {
    $n = New-VersionedName 'RJ01234567 作品 v23.11.13' 'v2023-11-13'
    $n | Should BeExactly 'RJ01234567 作品 v2023-11-13'
    Get-FolderVersion $n | Should BeExactly '2023-11-13'
  }
}

Describe 'Get-UpdateRows' {
  $base = Join-Path $TestDrive 'games'
  New-Item -ItemType Directory -Force -Path (Join-Path $base 'RJ01000001 作品A v1.02') | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $base 'RJ01000002 作品B v1.10') | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $base 'RJ01000003 作品C v1.00') | Out-Null
  New-Item -ItemType Directory -Force -Path (Join-Path $base 'RJ01000004 作品D v1.00') | Out-Null
  [IO.File]::WriteAllText((Join-Path $base 'RJ01000005 作品E v2.0.zip'), 'x')
  $owned = @(
    [pscustomobject]@{ Code = 'RJ01000001'; Path = (Join-Path $base 'RJ01000001 作品A v1.02'); Name = 'RJ01000001 作品A v1.02'; Version = '1.02' },
    [pscustomobject]@{ Code = 'RJ01000002'; Path = (Join-Path $base 'RJ01000002 作品B v1.10'); Name = 'RJ01000002 作品B v1.10'; Version = '1.10' },
    [pscustomobject]@{ Code = 'RJ01000003'; Path = (Join-Path $base 'RJ01000003 作品C v1.00'); Name = 'RJ01000003 作品C v1.00'; Version = '1.00' },
    [pscustomobject]@{ Code = 'RJ01000004'; Path = (Join-Path $base 'RJ01000004 作品D v1.00'); Name = 'RJ01000004 作品D v1.00'; Version = '1.00' },
    [pscustomobject]@{ Code = 'RJ01000005'; Path = (Join-Path $base 'RJ01000005 作品E v2.0.zip'); Name = 'RJ01000005 作品E v2.0'; Version = '2.0' }
  )
  $info = @{
    'RJ01000001' = (New-ASInfo 'v1.10' 'v1.02' '新しい版あり')
    'RJ01000002' = (New-ASInfo 'v1.10' 'v1.02' '新しい版あり')
    'RJ01000003' = (New-ASInfo 'v1.00' 'v1.00' '手元と同じ版')
    'RJ01000005' = (New-ASInfo 'v2.1' 'v2.0' '新しい版あり')
  }
  $rows = @(Get-UpdateRows $owned $info)

  It '新しい版ありだけを出す（同じ版・TSV にないものは出ない）' {
    @($rows | ForEach-Object Code) -join ',' | Should Be 'RJ01000001,RJ01000005,RJ01000002'
  }
  It 'アーカイブは拡張子を持つ' {
    $z = $rows | Where-Object Code -eq 'RJ01000005'
    $z.IsArchive | Should Be $true
    $z.Extension | Should Be '.zip'
    ($rows | Where-Object Code -eq 'RJ01000001').Extension | Should Be ''
  }
  It 'フォルダ名の版が変わったものは直したにして後ろへ' {
    ($rows | Where-Object Code -eq 'RJ01000002').Fixed | Should Be $true
    ($rows | Where-Object Code -eq 'RJ01000001').Fixed | Should Be $false
    $rows[-1].Code | Should Be 'RJ01000002'
  }
  It '最新・手元の版・URL を持つ' {
    $a = $rows | Where-Object Code -eq 'RJ01000001'
    $a.Latest | Should Be 'v1.10'
    $a.LocalVer | Should Be 'v1.02'
    $a.FolderVer | Should Be '1.02'
    $a.Url | Should Be 'https://example.invalid/t'
  }
  It 'AS の結果がなければ空' {
    @(Get-UpdateRows $owned $null).Count | Should Be 0
  }
}

Describe 'Invoke-VersionRename' {
  function New-Row([string]$dir, [string]$name, [bool]$archive = $false) {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $p = Join-Path $dir $name
    if ($archive) { [IO.File]::WriteAllText($p, 'x') } else { New-Item -ItemType Directory -Force -Path $p | Out-Null }
    $owned = [pscustomobject]@{ Code = 'RJ01000001'; Path = $p; Name = $(if ($archive) { [IO.Path]::GetFileNameWithoutExtension($name) } else { $name }); Version = '' }
    $info = @{ 'RJ01000001' = (New-ASInfo 'v1.10' 'v1.02' '新しい版あり') }
    return (Get-UpdateRows @($owned) $info)[0]
  }
  $links = @{ Same = @{}; Diff = @{} }

  It 'フォルダの版を変え、記録から戻せる' {
    $dir = Join-Path $TestDrive 'a'; $log = Join-Path $TestDrive 'logs-a'
    $row = New-Row $dir 'RJ01000001 作品 v1.02'
    $r = Invoke-VersionRename $row 'RJ01000001 作品 v1.10' $log $links ''
    $r.Done | Should Be $true
    $r.NewPath | Should Be (Join-Path $dir 'RJ01000001 作品 v1.10')
    Test-Path -LiteralPath $r.NewPath | Should Be $true
    Test-Path -LiteralPath $row.Path | Should Be $false
    @(Get-ChildItem -LiteralPath $log -Filter 'rename-*.json').Count | Should Be 1
    (Undo-FolderRename $r.Log $links '').Done | Should Be 1
    Test-Path -LiteralPath $row.Path | Should Be $true
  }
  It 'アーカイブは拡張子を残す' {
    $dir = Join-Path $TestDrive 'b'
    $row = New-Row $dir 'RJ01000001 作品 v1.02.zip' $true
    $r = Invoke-VersionRename $row (New-VersionedName $row.Name 'v1.10' $row.Extension) (Join-Path $TestDrive 'logs-b') $links ''
    $r.Done | Should Be $true
    Test-Path -LiteralPath (Join-Path $dir 'RJ01000001 作品 v1.10.zip') | Should Be $true
  }
  It '同じ名前のものがもうあれば変えない' {
    $dir = Join-Path $TestDrive 'c'
    $row = New-Row $dir 'RJ01000001 作品 v1.02'
    New-Item -ItemType Directory -Force -Path (Join-Path $dir 'RJ01000001 作品 v1.10') | Out-Null
    $r = Invoke-VersionRename $row 'RJ01000001 作品 v1.10' (Join-Path $TestDrive 'logs-c') $links ''
    $r.Done | Should Be $false
    $r.Reason | Should Be '同じ名前のものがもうあります'
    Test-Path -LiteralPath $row.Path | Should Be $true
  }
  It '元がない・名前が同じなら変えない' {
    $dir = Join-Path $TestDrive 'd'
    $row = New-Row $dir 'RJ01000001 作品 v1.02'
    (Invoke-VersionRename $row 'RJ01000001 作品 v1.02' (Join-Path $TestDrive 'logs-d') $links '').Done | Should Be $false
    Remove-Item -LiteralPath $row.Path
    $r = Invoke-VersionRename $row 'RJ01000001 作品 v1.10' (Join-Path $TestDrive 'logs-d') $links ''
    $r.Done | Should Be $false
    $r.Reason | Should Be '元のフォルダが見つかりません'
  }
  It 'owned-links.json のパスも書き換える' {
    $dir = Join-Path $TestDrive 'e'
    $row = New-Row $dir 'RJ01000001 作品 v1.02'
    $lk = @{ Same = @{ 'RJ01000001' = $row.Path }; Diff = @{} }
    $lp = Join-Path $TestDrive 'links.json'
    Save-OwnedLinks $lp $lk
    $r = Invoke-VersionRename $row 'RJ01000001 作品 v1.10' (Join-Path $TestDrive 'logs-e') $lk $lp
    $lk.Same['RJ01000001'] | Should Be $r.NewPath
    (Read-OwnedLinks $lp).Same['RJ01000001'] | Should Be $r.NewPath
  }
}

Describe '見直しで見つかった点' {
  It '手で打った Ver. / Version / v のあとの空白・スラッシュの日付も v<数字> にそろえる' {
    ConvertTo-FolderVersionText 'Ver.1.10' | Should BeExactly 'v1.10'
    ConvertTo-FolderVersionText 'Version 1.10' | Should BeExactly 'v1.10'
    ConvertTo-FolderVersionText 'v 1.10' | Should BeExactly 'v1.10'
    ConvertTo-FolderVersionText '2023/11/13' | Should BeExactly 'v2023-11-13'
  }
  It 'Ver. の手元の版も比べられる' {
    ConvertTo-VersionKey 'Ver.1.02' | Should BeExactly '1.02'
  }
  It 'ver. のフォルダに Ver.1.10 と打っても名前が壊れない' {
    New-VersionedName 'RJ01234567 作品 ver.1.02' (ConvertTo-FolderVersionText 'Ver.1.10') | Should BeExactly 'RJ01234567 作品 ver.1.10'
  }
  It '読み戻せない版は Test-VersionReadBack が偽' {
    Test-VersionReadBack 'RJ01234567 作品 v1.10' 'v1.10' | Should Be $true
    Test-VersionReadBack 'RJ01234567 作品 v1.10.zip' 'v1.10' '.zip' | Should Be $true
    Test-VersionReadBack 'RJ01234567 作品 v1.10 [patch]' 'v1.10 [patch]' | Should Be $false
  }
  It '手元の版を手で入れていても、フォルダ名が AS の最新になっていなければ直したにしない' {
    $d = Join-Path $TestDrive 'h'
    New-Item -ItemType Directory -Force -Path (Join-Path $d 'RJ01000009 作品 v1.0') | Out-Null
    $o = [pscustomobject]@{ Code = 'RJ01000009'; Path = (Join-Path $d 'RJ01000009 作品 v1.0'); Name = 'RJ01000009 作品 v1.0'; Version = '1.0' }
    $row = @(Get-UpdateRows @($o) @{ 'RJ01000009' = (New-ASInfo 'v1.10' '1.02' '新しい版あり') })[0]
    $row.Fixed | Should Be $false
  }
}
