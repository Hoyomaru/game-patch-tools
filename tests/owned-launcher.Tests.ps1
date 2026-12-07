# 起動用の exe（所持チェック.exe）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-launcher.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。
# 本物の owned-web.ps1 は起動しない：TestDrive に、起動されたら印を書くだけの owned-web.ps1 を置く。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-launcher.ps1') -Quiet -Desktop ''

# 起動されたら、コンソールの窓（なければ 0）・見えているか・今のフォルダを ran.txt に書く
$FakeServer = @'
Add-Type -Namespace LauncherTest -Name K -MemberDefinition '[DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow(); [DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr h);'
$h = [LauncherTest.K]::GetConsoleWindow()
Set-Content -LiteralPath (Join-Path $PSScriptRoot 'ran.txt') -Encoding UTF8 -Value ("visible=" + [LauncherTest.K]::IsWindowVisible($h) + "`ncwd=" + (Get-Location).Path)
'@

function New-LauncherDir([string]$Name, [string]$Source = (Join-Path $root 'owned-launcher.cs')) {
  $d = Join-Path $TestDrive $Name
  New-Item -ItemType Directory -Force $d | Out-Null
  Copy-Item -LiteralPath $Source -Destination (Join-Path $d 'owned-launcher.cs')
  Set-Content -LiteralPath (Join-Path $d 'owned-web.ps1') -Value $FakeServer -Encoding UTF8
  $d
}

function Wait-Ran([string]$Dir) {
  $f = Join-Path $Dir 'ran.txt'
  for ($i = 0; $i -lt 150 -and -not (Test-Path -LiteralPath $f); $i++) { Start-Sleep -Milliseconds 100 }
  Start-Sleep -Milliseconds 200
  if (Test-Path -LiteralPath $f) { Get-Content -LiteralPath $f -Raw -Encoding UTF8 } else { '' }
}

Describe 'Build-Launcher' {
  $d = New-LauncherDir 'build'
  $p = Get-LauncherPaths $d
  Build-Launcher $p.Source $p.Exe

  It '窓を持たない exe（サブシステムが Windows GUI）になる' {
    $b = [IO.File]::ReadAllBytes($p.Exe)
    $pe = [BitConverter]::ToInt32($b, 0x3c)
    [BitConverter]::ToUInt16($b, $pe + 0x5c) | Should Be 2
  }
  It '知らせの窓の日本語が崩れずに入る' {
    $b = [IO.File]::ReadAllBytes($p.Exe)
    $found = @(0, 1 | Where-Object { [Text.Encoding]::Unicode.GetString($b, $_, $b.Length - $_).Contains('owned-web.ps1 が見つかりません') })
    $found.Count | Should Be 1
  }
}

Describe 'Test-LauncherStale' {
  $d = New-LauncherDir 'stale'
  $p = Get-LauncherPaths $d

  It 'exe がなければ組み立て直す' {
    Test-LauncherStale $p.Source $p.Exe | Should Be $true
  }
  It 'exe が元より新しければそのまま、元のほうが新しければ組み立て直す' {
    Set-Content -LiteralPath $p.Exe -Value 'x'
    (Get-Item -LiteralPath $p.Source).LastWriteTimeUtc = (Get-Date).ToUniversalTime().AddMinutes(-5)
    Test-LauncherStale $p.Source $p.Exe | Should Be $false
    (Get-Item -LiteralPath $p.Source).LastWriteTimeUtc = (Get-Date).ToUniversalTime().AddMinutes(5)
    Test-LauncherStale $p.Source $p.Exe | Should Be $true
  }
}

Describe 'New-LauncherShortcut' {
  # WScript.Shell はパスを地域設定の文字コードに変換するので、日本語でない Windows では「所持チェック」が化けて作れなかった。
  # 日本語の Windows でも表せない é を名前と行き先に入れて、どの PC でも同じことを確かめる
  It '地域設定の文字コードで表せない名前でも、そのままの名前と行き先で作る' {
    $d = Join-Path $TestDrive 'café 所持チェック'
    New-Item -ItemType Directory -Force $d | Out-Null
    $exe = Join-Path $d 'café 所持チェック.exe'
    $lnk = Join-Path $d 'café 所持チェック.lnk'

    New-LauncherShortcut $exe $lnk

    Test-Path -LiteralPath $lnk | Should Be $true
    Get-LauncherShortcutTarget $lnk | Should Be $exe
  }
}

Describe 'Start-OwnedLauncher' {
  It '初回は exe を組み立て、デスクトップにショートカットを置き、owned-web.ps1 を窓なしで起動する' {
    $d = New-LauncherDir 'first'
    $desk = Join-Path $TestDrive 'desktop'
    New-Item -ItemType Directory -Force $desk | Out-Null

    Start-OwnedLauncher $d $desk | Should Be 'exe'

    $p = Get-LauncherPaths $d
    Test-Path -LiteralPath $p.Exe | Should Be $true
    $ran = Wait-Ran $d
    $ran | Should Match 'visible=False'
    $ran | Should Match ([regex]::Escape("cwd=$d"))

    $lnk = Join-Path $desk '所持チェック.lnk'
    Test-Path -LiteralPath $lnk | Should Be $true
    Get-LauncherShortcutTarget $lnk | Should Be $p.Exe
  }

  It '2 回目からは組み立て直さず、消されたショートカットも置き直さない' {
    $d = New-LauncherDir 'second'
    $desk = Join-Path $TestDrive 'desktop2'
    New-Item -ItemType Directory -Force $desk | Out-Null
    $p = Get-LauncherPaths $d
    Build-Launcher $p.Source $p.Exe
    $before = (Get-Item -LiteralPath $p.Exe).LastWriteTimeUtc

    Start-OwnedLauncher $d $desk | Should Be 'exe'

    (Wait-Ran $d) | Should Match 'visible=False'
    (Get-Item -LiteralPath $p.Exe).LastWriteTimeUtc | Should Be $before
    Test-Path -LiteralPath (Join-Path $desk '所持チェック.lnk') | Should Be $false
  }

  It 'exe を組み立てられないときは、ここから窓なしで起動する' {
    $bad = Join-Path $TestDrive 'broken.cs'
    Set-Content -LiteralPath $bad -Value 'this is not C#' -Encoding UTF8
    $d = New-LauncherDir 'fallback' $bad

    Start-OwnedLauncher $d '' 3>$null | Should Be 'fallback'

    Test-Path -LiteralPath (Get-LauncherPaths $d).Exe | Should Be $false
    (Wait-Ran $d) | Should Match 'visible=False'
  }
}
