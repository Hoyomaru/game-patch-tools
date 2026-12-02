# owned-restore.ps1 — Edge のブックマークを、Edge が全部終わるのを待ってからバックアップで戻す（窓なしの別プロセス）。
# 所持チェックの画面も Edge で開いているので、画面のサーバーではなく、この別プロセスが待つ。
# 状態は -StatusPath の JSON に書く：waiting（待っている）→ done・timeout・failed（サーバーが cancelled にすることもある）
param(
  [Parameter(Mandatory)][string]$Source,      # 戻すバックアップ
  [Parameter(Mandatory)][string]$Target,      # 戻し先の Bookmarks
  [Parameter(Mandatory)][string]$BackupDir,   # 戻す前の分を置く場所
  [Parameter(Mandatory)][string]$StatusPath,
  [string]$WaitProcess = 'msedge',            # このプロセスが全部終わるのを待つ（'' なら待たない）
  [int]$TimeoutSeconds = 600,
  [switch]$NoUI                               # 知らせの窓を出さない（テスト用）
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'owned-core.ps1')

function Write-Status([string]$State, [string]$Message = '', [string]$Before = '') {
  $o = [ordered]@{ state = $State; pid = $PID; source = (Split-Path -Leaf $Source); target = $Target; before = $Before; at = (Get-Date).ToString('s'); message = $Message }
  Write-TextFileSafely $StatusPath (ConvertTo-Json -InputObject $o -Compress)
}

function Show-Note([string]$Text, [string]$Icon) {
  if ($NoUI) { return }
  Add-Type -AssemblyName System.Windows.Forms
  [void][System.Windows.Forms.MessageBox]::Show($Text, '所持チェック', 'OK', $Icon)
}

function Test-Waiting {
  $WaitProcess -and @(Get-Process -Name $WaitProcess -ErrorAction SilentlyContinue).Count
}

try {
  Write-Status 'waiting'
  if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) { throw "戻すバックアップが見つかりません（$(Split-Path -Leaf $Source)）。" }
  $until = (Get-Date).AddSeconds($TimeoutSeconds)
  while ($true) {
    if (-not (Test-Waiting)) {
      # 閉じた直後にまた起動することがあるので、少しおいてもう一度確かめる
      if (-not $WaitProcess) { break }
      Start-Sleep -Seconds 2
      if (-not (Test-Waiting)) { break }
    }
    if ((Get-Date) -ge $until) {
      $min = [math]::Max(1, [math]::Round($TimeoutSeconds / 60))
      Write-Status 'timeout' "$min 分たっても Edge が終わらなかったので、戻していません。"
      Show-Note "$min 分たっても Edge が終わらなかったので、ブックマークは戻していません。`n`nEdge は、窓を全部閉じても裏で動き続けることがあります（タスクトレイのアイコンや、設定の「スタートアップ ブースト」「Microsoft Edge が終了してもバックグラウンドの拡張機能とアプリの実行を続行する」）。それも終わらせてから、もう一度戻してください。" 'Warning'
      exit 0
    }
    Start-Sleep -Seconds 1
  }
  $before = Backup-BookmarksFile $Target $BackupDir 'before-restore'
  Copy-Item -LiteralPath $Source -Destination $Target -Force
  Write-Status 'done' '' (Split-Path -Leaf $before)
  Show-Note "Edge のブックマークを戻しました。Edge を起動して確かめてください。`n`n戻す前の分は $(Split-Path -Leaf $before) に残してあります。" 'Information'
} catch {
  $msg = $_.Exception.Message
  try { Write-Status 'failed' $msg } catch { }
  Show-Note "Edge のブックマークを戻せませんでした。`n`n$msg" 'Error'
  exit 1
}
