# owned-start.ps1 — 「Ludifolio.bat」から呼ばれます（git で入れた人のための起動）。
# ・cargo（Rust）があれば、Rust 版のサーバー（server\）を組み立てて、このフォルダの「Ludifolio.exe」に置く
#   （変わっていなければ組み立てはすぐ終わる。git pull で server\ が変わったときだけ組み立て直す）
# ・「Ludifolio.exe」を起動する。exe は窓を持たないので、ターミナルの窓は残らない
# ・exe がないときは、起動せずに、Release から exe を取るよう知らせる
# ・前の名前の exe（所持チェック.exe）が残っていれば消す（Ludifolio.exe がそろっているときだけ）
# Release の ZIP で入れた人は「Ludifolio.exe」（かデスクトップのショートカット）から直接開けるので、これは使わない。
# .bat に日本語の名前を書くと、日本語でない Windows で化けるので、名前はここで扱う
param(
  [string]$Dir = $PSScriptRoot,                                                    # Ludifolio の置き場
  [string]$Cargo = $(try { (Get-Command cargo -ErrorAction Stop).Source } catch { '' }),  # cargo の場所（空なら組み立てない）
  [switch]$NoStart,                                                                # 起動しない（テスト用）
  [switch]$Quiet                                                                   # 知らせの窓を出さない（テスト用）
)
$ErrorActionPreference = 'Stop'
$LauncherName = 'Ludifolio'
# 前の名前（2.2.0 まで）
$OldLauncherName = '所持チェック'
$ReleaseUrl = 'https://github.com/Hoyomaru/ludifolio/releases/latest'
$script:LastNotice = ''

function Get-StartPaths([string]$Dir) {
  [pscustomobject]@{
    Exe      = Join-Path $Dir "$LauncherName.exe"
    OldExe   = Join-Path $Dir "$OldLauncherName.exe"
    Manifest = Join-Path $Dir 'server\Cargo.toml'
    Built    = Join-Path $Dir 'server\target\release\owned-web.exe'
  }
}

# 組み立てた exe を「Ludifolio.exe」に置く。同じ中身なら置かない。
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
    # Ludifolio が動いている間は exe を置き換えられない。動いているほうの画面を開けばよいので、前の exe のまま進める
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

# 前の名前の exe（所持チェック.exe）を消す。新しい exe がないときは消さない（それしか開ける物がないので）。
# 戻り値：removed（消した）・none（ない・新しい exe がない）・locked（動いていて消せない。次に開いたときにまた試す）
function Remove-OldLauncher([string]$OldExe, [string]$Exe) {
  if (-not (Test-Path -LiteralPath $OldExe -PathType Leaf) -or -not (Test-Path -LiteralPath $Exe -PathType Leaf)) { return 'none' }
  try {
    Remove-Item -LiteralPath $OldExe -Force
    'removed'
  } catch {
    Write-Warning "前の名前の $OldLauncherName.exe を消せませんでした（動いている途中かもしれません）：$($_.Exception.Message)"
    'locked'
  }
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

# 組み立て（cargo があれば）→ 前の名前の exe を消す → 起動。戻り値：exe（起動した）・missing（exe がない）
function Start-Owned([string]$Dir, [string]$Cargo, [switch]$NoStart) {
  $p = Get-StartPaths $Dir
  if (Invoke-ServerBuild $Cargo $p.Manifest) { [void](Update-LauncherExe $p.Built $p.Exe) }
  $get = "$ReleaseUrl から ZIP を取り、中の $LauncherName.exe をこのフォルダに置いてください（Rust を入れていれば、自動で組み立てます）。"
  if (-not (Test-Path -LiteralPath $p.Exe -PathType Leaf)) {
    Show-StartNotice "$LauncherName.exe がありません。`n`n$get"
    return 'missing'
  }
  [void](Remove-OldLauncher $p.OldExe $p.Exe)
  if (-not $NoStart) {
    $psi = New-Object Diagnostics.ProcessStartInfo $p.Exe
    $psi.UseShellExecute = $false
    $psi.WorkingDirectory = $Dir
    [Diagnostics.Process]::Start($psi).Dispose()
  }
  'exe'
}

if ($MyInvocation.InvocationName -ne '.') { [void](Start-Owned $Dir $Cargo -NoStart:$NoStart) }
