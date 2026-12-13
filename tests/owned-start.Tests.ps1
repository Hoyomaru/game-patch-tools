# 起動（Ludifolio.bat → owned-start.ps1）のテスト。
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
  It '組み立てた物を「Ludifolio.exe」に置き、同じ中身なら置き直さない' {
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
  It 'cargo があれば組み立てて「Ludifolio.exe」に置き、exe で起動する' {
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

  It '前の名前の exe（所持チェック.exe）は、組み立てた Ludifolio.exe を置いたら消す' {
    $d = New-StartDir 'rename'
    $p = Get-StartPaths $d
    [IO.File]::WriteAllText($p.OldExe, 'old')
    $cargo = New-FakeCargo $d 'built'
    Start-Owned $d $cargo -NoStart 6>$null | Should Be 'exe'
    Test-Path -LiteralPath $p.OldExe | Should Be $false
    (Get-Content -LiteralPath $p.Exe -Raw).Trim() | Should Be 'built'
  }

  It '前の名前の exe しかなく作れもしないときは、消さずに Release から取るよう知らせる' {
    $d = New-StartDir 'renamemissing'
    $p = Get-StartPaths $d
    [IO.File]::WriteAllText($p.OldExe, 'old')
    $script:LastNotice = ''
    Start-Owned $d '' | Should Be 'missing'
    Test-Path -LiteralPath $p.OldExe | Should Be $true
    $script:LastNotice | Should Match ([regex]::Escape($ReleaseUrl))
  }
}

Describe 'Remove-OldLauncher' {
  $d = New-StartDir 'oldexe'
  $p = Get-StartPaths $d

  It '前の名前の exe がなければ何もしない' {
    [IO.File]::WriteAllText($p.Exe, 'new')
    Remove-OldLauncher $p.OldExe $p.Exe | Should Be 'none'
  }
  It '動いていて消せないときは残し、次に開いたときにまた試す' {
    [IO.File]::WriteAllText($p.OldExe, 'old')
    $held = [IO.File]::Open($p.OldExe, 'Open', 'Read', 'Read')
    try {
      Remove-OldLauncher $p.OldExe $p.Exe 3>$null | Should Be 'locked'
    } finally { $held.Dispose() }
    Test-Path -LiteralPath $p.OldExe | Should Be $true
    Remove-OldLauncher $p.OldExe $p.Exe | Should Be 'removed'
    Test-Path -LiteralPath $p.OldExe | Should Be $false
  }
}
