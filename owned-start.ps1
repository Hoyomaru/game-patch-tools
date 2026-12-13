# owned-start.ps1 — 「所持チェック.bat」から呼ばれます（git で入れた人のための起動）。
# ・cargo（Rust）があれば、Rust 版のサーバー（server\）を組み立てて、このフォルダの「所持チェック.exe」に置く
#   （変わっていなければ組み立てはすぐ終わる。git pull で server\ が変わったときだけ組み立て直す）
# ・「所持チェック.exe」を起動する。exe は窓を持たないので、ターミナルの窓は残らない
# ・exe がなく、作ることもできないときは、PowerShell 版（owned-web.ps1）を窓なしで起動し、Release から exe を取るよう知らせる
#   （PowerShell 版を残している間だけ。段 8 後半でなくす）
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

function Get-StartPaths([string]$Dir) {
  [pscustomobject]@{
    Exe      = Join-Path $Dir "$LauncherName.exe"
    Manifest = Join-Path $Dir 'server\Cargo.toml'
    Built    = Join-Path $Dir 'server\target\release\owned-web.exe'
    Script   = Join-Path $Dir 'owned-web.ps1'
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

# owned-web.ps1 を窓なしの PowerShell で起動する（exe がないときだけ）
function Start-HiddenServer([string]$Script, [string]$Dir) {
  $ps = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
  $psi = New-Object Diagnostics.ProcessStartInfo $ps, "-NoProfile -ExecutionPolicy Bypass -STA -File `"$Script`""
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  $psi.WorkingDirectory = $Dir
  [Diagnostics.Process]::Start($psi).Dispose()
}

function Show-StartNotice([string]$Text) {
  if ($Quiet) { return }
  try {
    Add-Type -AssemblyName System.Windows.Forms
    # 手前に出す（ほかの窓の後ろに隠れると気づかれない）
    $owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
    try { [void][System.Windows.Forms.MessageBox]::Show($owner, $Text, $LauncherName, 'OK', 'Information') } finally { $owner.Dispose() }
  } catch { }
}

# 組み立て（cargo があれば）→ 起動。戻り値は起動のしかた（exe / fallback）
function Start-Owned([string]$Dir, [string]$Cargo, [switch]$NoStart) {
  $p = Get-StartPaths $Dir
  if (Invoke-ServerBuild $Cargo $p.Manifest) { [void](Update-LauncherExe $p.Built $p.Exe) }
  if (Test-Path -LiteralPath $p.Exe -PathType Leaf) {
    if (-not $NoStart) {
      $psi = New-Object Diagnostics.ProcessStartInfo $p.Exe
      $psi.UseShellExecute = $false
      $psi.WorkingDirectory = $Dir
      [Diagnostics.Process]::Start($psi).Dispose()
    }
    return 'exe'
  }
  if (-not $NoStart) { Start-HiddenServer $p.Script $Dir }
  # 知らせは起動のあと（閉じるのを待たずに開く）
  Show-StartNotice "$LauncherName.exe がありません。`n`n$ReleaseUrl から ZIP を取り、中の $LauncherName.exe をこのフォルダに置いてください（Rust を入れていれば、自動で組み立てます）。`n`n今回は前の版（PowerShell）で開きます。"
  'fallback'
}

if ($MyInvocation.InvocationName -ne '.') { [void](Start-Owned $Dir $Cargo -NoStart:$NoStart) }
