# AS Patch Finder の結果を「行の並び」から作る処理（ConvertFrom-ASRows）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-asresults.Tests.ps1 -EnableExit"
# 作品名はすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')

$TsvHead = "作品コード`t種類`t見つけ方`t最新`tバージョン`tパッチ/翻訳`t新着/更新`tURL`tタイトル`t印`tリスト`t手元の版`t手元と比べて"
function New-TsvLine([string]$code, [string]$ver, [string]$local, [string]$cmp) {
  "$code`tスレッド`tコード`t★`t$ver`t`t`thttps://example.invalid/$code`tタイトル $code`t`t持っている`t$local`t$cmp"
}
function Write-Tsv([string]$path, [string[]]$lines) {
  [IO.File]::WriteAllText($path, (@($TsvHead) + $lines) -join "`r`n", (New-Object Text.UTF8Encoding $true))
}

Describe 'ConvertFrom-ASRows' {
  It 'TSV ファイルから読んだものと同じ結果になる' {
    $lines = @((New-TsvLine 'RJ01234567' 'v1.10' 'v1.02' '新しい版あり'), "RJ07654321`tなし`t`t`t`t`t`t`t`t`t持っている`t`t")
    $p = Join-Path $TestDrive 'as.tsv'
    Write-Tsv $p $lines
    $rows = @($lines | ForEach-Object { , @($_ -split "`t") })
    $a = Read-ASResults $p
    $b = ConvertFrom-ASRows ($TsvHead -split "`t") $rows
    $b.Count | Should Be 2
    ($b['RJ01234567'] | ConvertTo-Json -Compress) | Should Be ($a['RJ01234567'] | ConvertTo-Json -Compress)
    ($b['RJ07654321'] | ConvertTo-Json -Compress) | Should Be ($a['RJ07654321'] | ConvertTo-Json -Compress)
  }
  It '必要な列がなければ止まる' {
    { ConvertFrom-ASRows @('作品コード') @() } | Should Throw '「種類」の列がありません'
  }
  It '見出しの BOM を外す' {
    $head = @($TsvHead -split "`t")
    $head[0] = [string][char]0xFEFF + $head[0]
    $r = ConvertFrom-ASRows $head @(, @((New-TsvLine 'RJ01234567' 'v1.10' 'v1.02' '新しい版あり') -split "`t"))
    $r['RJ01234567'].Version | Should Be 'v1.10'
  }
  It '行が 1 つでも配列のまま扱う' {
    $r = ConvertFrom-ASRows ($TsvHead -split "`t") @(, @((New-TsvLine 'RJ01234567' 'v1.10' 'v1.02' '新しい版あり') -split "`t"))
    $r.Count | Should Be 1
  }
}
