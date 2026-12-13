# 起動（所持チェック.bat → owned-start.ps1）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-start.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。
# 本物の cargo・exe は使わない：TestDrive に、作り物の cargo（.cmd）と exe（中身はただの文字）を置く。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-start.ps1') -Quiet -Cargo ''

function New-StartDir([string]$Name) {
  $d = Join-Path $TestDrive $Name
  New-Item -ItemType Directory -Force (Join-Path $d 'server') | Out-Null
  Set-Content -LiteralPath (Join-Path $d 'server\Cargo.toml') -Value '[package]' -Encoding ASCII
  $d
}

# 前の起動役の代わり（C# で作った .NET の exe）
function New-DotNetExe([string]$Path) {
  Add-Type -TypeDefinition 'public static class OldLauncher { public static void Main() { } }' -OutputAssembly $Path -OutputType ConsoleApplication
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

  It 'exe がなく作れもしないときは、起動せずに Release から取るよう知らせる' {
    $d = New-StartDir 'missing'
    $script:LastNotice = ''
    Start-Owned $d '' | Should Be 'missing'
    $script:LastNotice | Should Match 'ありません'
    $script:LastNotice | Should Match ([regex]::Escape($ReleaseUrl))
  }

  It '前の起動役（C# の .NET の exe）のままなら、起動せずに Release から取るよう知らせる' {
    $d = New-StartDir 'old'
    New-DotNetExe (Get-StartPaths $d).Exe
    $script:LastNotice = ''
    Start-Owned $d '' -NoStart | Should Be 'old'
    $script:LastNotice | Should Match '前の版'
    $script:LastNotice | Should Match ([regex]::Escape($ReleaseUrl))
  }

  It '前の起動役のままでも、cargo があれば組み立てた exe に置き換えて起動する' {
    $d = New-StartDir 'oldbuild'
    New-DotNetExe (Get-StartPaths $d).Exe
    $cargo = New-FakeCargo $d 'built'
    Start-Owned $d $cargo -NoStart 6>$null | Should Be 'exe'
    (Get-Content -LiteralPath (Get-StartPaths $d).Exe -Raw).Trim() | Should Be 'built'
  }
}

Describe 'Test-DotNetExe' {
  It '.NET の exe だけを見分ける' {
    $net = Join-Path $TestDrive 'net.exe'
    New-DotNetExe $net
    Test-DotNetExe $net | Should Be $true
    Test-DotNetExe (Join-Path ([Environment]::SystemDirectory) 'where.exe') | Should Be $false
    $text = Join-Path $TestDrive 'text.exe'
    [IO.File]::WriteAllText($text, 'MZ')
    Test-DotNetExe $text | Should Be $false
    Test-DotNetExe (Join-Path $TestDrive 'ない.exe') | Should Be $false
  }
}
