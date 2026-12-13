# owned-start.ps1 — 「所持チェック.bat」から呼ばれます（git で入れた人のための起動）。
# ・cargo（Rust）があれば、Rust 版のサーバー（server\）を組み立てて、このフォルダの「所持チェック.exe」に置く
#   （変わっていなければ組み立てはすぐ終わる。git pull で server\ が変わったときだけ組み立て直す）
# ・「所持チェック.exe」を起動する。exe は窓を持たないので、ターミナルの窓は残らない
# ・exe がないとき、前の起動役（C# の 所持チェック.exe。もう消した PowerShell 版を起動するもの）のままのときは、
#   起動せずに、Release から exe を取るよう知らせる
# Release の ZIP で入れた人は「所持チェック.exe」（かデスクトップのショートカット）から直接開けるので、これは使わない。
# .bat に日本語の名前を書くと、日本語でない Windows で化けるので、名前はここで扱う
param(
  [string]$Dir = $PSScriptRoot,                                                    # 所持チェックの置き場
  [string]$Cargo = $(try { (Get-Command cargo -ErrorAction Stop).Source } catch { '' }),  # cargo の場所（空なら組み立てない）
  [switch]$NoStart,                                                                # 起動しない（テスト用）
  [switch]$Quiet                                                                   # 知らせの窓を出さない（テスト用）
)
$ErrorActionPreference = 'Stop'
$LauncherName = '所持チェック'
$ReleaseUrl = 'https://github.com/Hoyomaru/game-patch-tools/releases/latest'
$script:LastNotice = ''

function Get-StartPaths([string]$Dir) {
  [pscustomobject]@{
    Exe      = Join-Path $Dir "$LauncherName.exe"
    Manifest = Join-Path $Dir 'server\Cargo.toml'
    Built    = Join-Path $Dir 'server\target\release\owned-web.exe'
  }
}

# 組み立てた exe を「所持チェック.exe」に置く。同じ中身なら置かない。
# 戻り値：copied（置いた）・same（同じ）・missing（組み立てた物がない）・locked（動いていて置き換えられない）
function Update-LauncherExe([string]$Built, [string]$Exe) {
  if (-not (Test-Path -LiteralPath $Built -PathType Leaf)) { return 'missing' }
  if (Test-Path -LiteralPath $Exe -PathType Leaf) {
    $a = Get-Item -LiteralPath $Built; $b = Get-Item -LiteralPath $Exe
    if ($a.Length -eq $b.Length -and (Get-FileHash -LiteralPath $Built).Hash -eq (Get-FileHash -LiteralPath $Exe).Hash) { return 'same' }
  }
  try {
    Copy-Item -LiteralPath $Built -Destination $Exe -Force
    'copied'
  } catch {
    # 所持チェックが動いている間は exe を置き換えられない。動いているほうの画面を開けばよいので、前の exe のまま進める
    Write-Warning "$LauncherName.exe を置き換えられませんでした（動いている途中かもしれません）：$($_.Exception.Message)"
    'locked'
  }
}

# cargo で組み立てる。失敗しても止まらない（前の exe があればそれで起動する）
function Invoke-ServerBuild([string]$Cargo, [string]$Manifest) {
  if (-not $Cargo -or -not (Test-Path -LiteralPath $Manifest -PathType Leaf)) { return $false }
  Write-Host "Rust 版を組み立てています（初めてと、更新のあとは数分かかります）…"
  # cargo は進み具合を stderr に書く。止まらないように、ここだけ Continue にする。出力は戻り値に混ぜず画面に出す
  $ErrorActionPreference = 'Continue'
  & $Cargo build --release --manifest-path $Manifest | Out-Host
  if ($LASTEXITCODE -ne 0) {
    Write-Warning "組み立てに失敗しました（cargo の終わりのコード $LASTEXITCODE）"
    return $false
  }
  $true
}

# .NET の exe か（前の起動役は C# で作った .NET の exe。Rust 版はちがう）。
# PE の見出しのデータの表の 15 番目（CLR の見出し）があれば .NET
function Test-DotNetExe([string]$Path) {
  try {
    $b = [IO.File]::ReadAllBytes($Path)
    if ($b.Length -lt 0x40 -or $b[0] -ne 0x4D -or $b[1] -ne 0x5A) { return $false }
    $opt = [BitConverter]::ToInt32($b, 0x3c) + 24
    if ($opt -lt 24 -or $b.Length -lt $opt + 2) { return $false }
    $magic = [BitConverter]::ToUInt16($b, $opt)
    if ($magic -eq 0x10b) { $dirs = $opt + 96 } elseif ($magic -eq 0x20b) { $dirs = $opt + 112 } else { return $false }
    if ($b.Length -lt $dirs + 15 * 8) { return $false }
    if ([BitConverter]::ToUInt32($b, $dirs - 4) -lt 15) { return $false }
    [BitConverter]::ToUInt32($b, $dirs + 14 * 8) -ne 0
  } catch { $false }
}

function Show-StartNotice([string]$Text) {
  $script:LastNotice = $Text
  if ($Quiet) { return }
  try {
    Add-Type -AssemblyName System.Windows.Forms
    # 手前に出す（ほかの窓の後ろに隠れると気づかれない）
    $owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
    try { [void][System.Windows.Forms.MessageBox]::Show($owner, $Text, $LauncherName, 'OK', 'Warning') } finally { $owner.Dispose() }
  } catch { }
}

# 組み立て（cargo があれば）→ 起動。戻り値：exe（起動した）・missing（exe がない）・old（前の起動役のまま）
function Start-Owned([string]$Dir, [string]$Cargo, [switch]$NoStart) {
  $p = Get-StartPaths $Dir
  if (Invoke-ServerBuild $Cargo $p.Manifest) { [void](Update-LauncherExe $p.Built $p.Exe) }
  $get = "$ReleaseUrl から ZIP を取り、中の $LauncherName.exe をこのフォルダに置いてください（Rust を入れていれば、自動で組み立てます）。"
  if (-not (Test-Path -LiteralPath $p.Exe -PathType Leaf)) {
    Show-StartNotice "$LauncherName.exe がありません。`n`n$get"
    return 'missing'
  }
  if (Test-DotNetExe $p.Exe) {
    Show-StartNotice "$LauncherName.exe が前の版（PowerShell 版を起動するもの）のままです。PowerShell 版はなくなったので、この exe では開けません。`n`n$get"
    return 'old'
  }
  if (-not $NoStart) {
    $psi = New-Object Diagnostics.ProcessStartInfo $p.Exe
    $psi.UseShellExecute = $false
    $psi.WorkingDirectory = $Dir
    [Diagnostics.Process]::Start($psi).Dispose()
  }
  'exe'
}

if ($MyInvocation.InvocationName -ne '.') { [void](Start-Owned $Dir $Cargo -NoStart:$NoStart) }
