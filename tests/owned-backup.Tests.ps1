# ブックマークのバックアップ（Backup-BookmarksFile）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-backup.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')

Describe 'Backup-BookmarksFile' {
  It '同じ秒に 2 つ取っても、前のバックアップを上書きしない' {
    $dir = Join-Path $TestDrive 'bk'
    $a = Join-Path $TestDrive 'a\Bookmarks'; $b = Join-Path $TestDrive 'b\Bookmarks'
    New-Item -ItemType Directory -Force (Split-Path $a), (Split-Path $b) | Out-Null
    Set-Content -LiteralPath $a 'A'; Set-Content -LiteralPath $b 'B'
    $x = Backup-BookmarksFile $a $dir 'Edge'
    $y = Backup-BookmarksFile $b $dir 'Edge'
    $x | Should Not Be $y
    (Get-Content -LiteralPath $x) | Should Be 'A'
    (Get-Content -LiteralPath $y) | Should Be 'B'
  }
  It '名前は Bookmarks-<ブラウザ>- で始まる（「バックアップから戻す」が探す形）' {
    $p = Join-Path $TestDrive 'c\Bookmarks'; New-Item -ItemType Directory -Force (Split-Path $p) | Out-Null; Set-Content -LiteralPath $p 'C'
    Split-Path -Leaf (Backup-BookmarksFile $p (Join-Path $TestDrive 'bk2')) | Should Match '^Bookmarks-Other-\d{8}-\d{6}'
  }
}
Describe 'バックアップと戻し先のブラウザ' {
  It '戻す前の分の名前にもブラウザが入る（Bookmarks-<ブラウザ>-before-restore-）' {
    $dir = Join-Path $TestDrive 'edge\Microsoft\Edge\User Data\Default'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $f = Join-Path $dir 'Bookmarks'; Set-Content -LiteralPath $f '{}'
    Split-Path -Leaf (Backup-BookmarksFile $f (Join-Path $TestDrive 'bk2') 'before-restore') | Should Match '^Bookmarks-Edge-before-restore-\d{8}-\d{6}'
  }
  It 'Chrome のバックアップは Edge に戻さない（逆も）。わからないものは戻してよい' {
    $edge = 'C:\Users\x\AppData\Local\Microsoft\Edge\User Data\Default\Bookmarks'
    $chrome = 'C:\Users\x\AppData\Local\Google\Chrome\User Data\Default\Bookmarks'
    Test-BackupFitsTarget 'Bookmarks-Chrome-20261201-101010' $edge | Should Be $false
    Test-BackupFitsTarget 'Bookmarks-Edge-before-restore-20261201-101010' $chrome | Should Be $false
    Test-BackupFitsTarget 'Bookmarks-Edge-20261201-101010' $edge | Should Be $true
    Test-BackupFitsTarget 'Bookmarks-before-restore-20261201-101010' $edge | Should Be $true
    Test-BackupFitsTarget 'Bookmarks-Chrome-20261201-101010' 'D:\export\Bookmarks' | Should Be $true
  }
}
