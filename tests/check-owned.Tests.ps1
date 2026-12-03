# コマンド版（check-owned.ps1）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/check-owned.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
$script:Cli = Join-Path $root 'check-owned.ps1'

Describe 'check-owned.ps1 の相対パス' {
  It '-Out・-Export・-GameDirs の相対パスは、今いるフォルダから読む（.NET の起動時のフォルダではなく）' {
    $work = Join-Path $TestDrive 'cli'
    New-Item -ItemType Directory -Force (Join-Path $work 'games\架空の冒険 [RJ01000001]') | Out-Null
    Set-Content -LiteralPath (Join-Path $work 'list.txt') 'https://www.dlsite.com/maniax/work/=/product_id/RJ01000001.html' -Encoding UTF8
    Push-Location $work
    try { & $script:Cli -Export 'list.txt' -GameDirs 'games' -Out 'report.html' -NoOpen *> $null }
    finally { Pop-Location }
    Test-Path -LiteralPath (Join-Path $work 'report.html') | Should Be $true
  }
}
