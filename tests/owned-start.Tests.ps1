# 起動（所持チェック.bat → owned-start.ps1）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-start.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。
# 本物の cargo・exe・owned-web.ps1 は使わない：TestDrive に、作り物の cargo（.cmd）と、起動されたら印を書くだけの owned-web.ps1 を置く。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-start.ps1') -Quiet -Cargo ''

# 起動されたら、コンソールの窓が見えているか・今のフォルダを ran.txt に書く
$FakeServer = @'
Add-Type -Namespace StartTest -Name K -MemberDefinition '[DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow(); [DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr h);'
$h = [StartTest.K]::GetConsoleWindow()
Set-Content -LiteralPath (Join-Path $PSScriptRoot 'ran.txt') -Encoding UTF8 -Value ("visible=" + [StartTest.K]::IsWindowVisible($h) + "`ncwd=" + (Get-Location).Path)
'@

function New-StartDir([string]$Name) {
  $d = Join-Path $TestDrive $Name
  New-Item -ItemType Directory -Force (Join-Path $d 'server') | Out-Null
  Set-Content -LiteralPath (Join-Path $d 'server\Cargo.toml') -Value '[package]' -Encoding ASCII
  Set-Content -LiteralPath (Join-Path $d 'owned-web.ps1') -Value $FakeServer -Encoding UTF8
  $d
}

# 作り物の cargo。build のときに、組み立てた物の場所へ $Content を書き、$Code で終わる。受け取った引数は args.txt に書く
function New-FakeCargo([string]$Dir, [string]$Content, [int]$Code = 0) {
  $built = (Get-StartPaths $Dir).Built
  $cmd = Join-Path $Dir 'fake-cargo.cmd'
  $lines = @(
    '@echo off',
    ('echo %* > "{0}"' -f (Join-Path $Dir 'args.txt')),
    ('if not exist "{0}" mkdir "{0}"' -f (Split-Path -Parent $built)),
    ('> "{0}" echo {1}' -f $built, $Content),
    ('exit /b {0}' -f $Code)
  )
  Set-Content -LiteralPath $cmd -Value $lines -Encoding ASCII
  $cmd
}

function Wait-Ran([string]$Dir) {
  $f = Join-Path $Dir 'ran.txt'
  for ($i = 0; $i -lt 150 -and -not (Test-Path -LiteralPath $f); $i++) { Start-Sleep -Milliseconds 100 }
  Start-Sleep -Milliseconds 200
  if (Test-Path -LiteralPath $f) { Get-Content -LiteralPath $f -Raw -Encoding UTF8 } else { '' }
}

Describe 'Update-LauncherExe' {
  $d = New-StartDir 'update'
  $p = Get-StartPaths $d

  It '組み立てた物がなければ置かない' {
    Update-LauncherExe $p.Built $p.Exe | Should Be 'missing'
    Test-Path -LiteralPath $p.Exe | Should Be $false
  }
  It '組み立てた物を「所持チェック.exe」に置き、同じ中身なら置き直さない' {
    New-Item -ItemType Directory -Force (Split-Path -Parent $p.Built) | Out-Null
    [IO.File]::WriteAllText($p.Built, 'v1')
    Update-LauncherExe $p.Built $p.Exe | Should Be 'copied'
    [IO.File]::ReadAllText($p.Exe) | Should Be 'v1'
    $before = (Get-Item -LiteralPath $p.Exe).LastWriteTimeUtc
    Start-Sleep -Milliseconds 50
    Update-LauncherExe $p.Built $p.Exe | Should Be 'same'
    (Get-Item -LiteralPath $p.Exe).LastWriteTimeUtc | Should Be $before
  }
  It '中身が変わったら置き直す' {
    [IO.File]::WriteAllText($p.Built, 'v2')
    Update-LauncherExe $p.Built $p.Exe | Should Be 'copied'
    [IO.File]::ReadAllText($p.Exe) | Should Be 'v2'
  }
  It '動いていて置き換えられないときは、前の exe のまま進める' {
    [IO.File]::WriteAllText($p.Built, 'v3')
    $held = [IO.File]::Open($p.Exe, 'Open', 'Read', 'Read')
    try {
      Update-LauncherExe $p.Built $p.Exe 3>$null | Should Be 'locked'
    } finally { $held.Dispose() }
    [IO.File]::ReadAllText($p.Exe) | Should Be 'v2'
  }
}

Describe 'Start-Owned' {
  It 'cargo があれば組み立てて「所持チェック.exe」に置き、exe で起動する' {
    $d = New-StartDir 'build'
    $cargo = New-FakeCargo $d 'built'
    Start-Owned $d $cargo -NoStart 6>$null | Should Be 'exe'
    (Get-Content -LiteralPath (Get-StartPaths $d).Exe -Raw).Trim() | Should Be 'built'
    $a = (Get-Content -LiteralPath (Join-Path $d 'args.txt') -Raw).Trim()
    $a | Should Match '^build --release --manifest-path '
    $a | Should Match ([regex]::Escape((Get-StartPaths $d).Manifest))
  }

  It '組み立てに失敗しても、前の exe があればそれで起動する（置き換えない）' {
    $d = New-StartDir 'buildfail'
    $p = Get-StartPaths $d
    [IO.File]::WriteAllText($p.Exe, 'old')
    $cargo = New-FakeCargo $d 'broken' 101
    Start-Owned $d $cargo -NoStart 6>$null 3>$null | Should Be 'exe'
    [IO.File]::ReadAllText($p.Exe) | Should Be 'old'
  }

  It 'cargo がなければ組み立てず、ある exe で起動する' {
    $d = New-StartDir 'nocargo'
    $p = Get-StartPaths $d
    [IO.File]::WriteAllText($p.Exe, 'release')
    Start-Owned $d '' -NoStart | Should Be 'exe'
    [IO.File]::ReadAllText($p.Exe) | Should Be 'release'
  }

  It 'exe がなく作れもしないときは、PowerShell 版（owned-web.ps1）を窓なしで起動する' {
    $d = New-StartDir 'fallback'
    Start-Owned $d '' | Should Be 'fallback'
    $ran = Wait-Ran $d
    $ran | Should Match 'visible=False'
    $ran | Should Match ([regex]::Escape("cwd=$d"))
  }
}
