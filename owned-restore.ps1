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
  [int]$EndBackgroundAfterSeconds = 20,       # 窓のない Edge がこの秒数残っていたら、終わらせてよいか聞く
  [switch]$NoUI,                              # 知らせの窓を出さない（テスト用）
  [switch]$YesToEndBackground                 # -NoUI のとき、終わらせてよいかに「はい」と答える（テスト用）
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'owned-core.ps1')

function Write-Status([string]$State, [string]$Message = '', [string]$Before = '') {
  $o = [ordered]@{ state = $State; pid = $PID; source = (Split-Path -Leaf $Source); target = $Target; before = $Before; at = (Get-Date).ToString('s'); message = $Message }
  Write-TextFileSafely $StatusPath (ConvertTo-Json -InputObject $o -Compress)
}

# 窓なしのプロセスから出すので、ほかの窓の後ろに隠れないよう、いちばん前の見えない窓を親にする
function Show-Box([string]$Text, [string]$Buttons, [string]$Icon) {
  Add-Type -AssemblyName System.Windows.Forms
  $owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true; ShowInTaskbar = $false; Opacity = 0; StartPosition = 'CenterScreen' }
  $owner.Show(); $owner.Activate()
  try { [System.Windows.Forms.MessageBox]::Show($owner, $Text, '所持チェック', $Buttons, $Icon) } finally { $owner.Close() }
}

function Show-Note([string]$Text, [string]$Icon) {
  if ($NoUI) { return }
  [void](Show-Box $Text 'OK' $Icon)
}

# 待つプロセス（この Windows のサインインの分だけ。ほかのユーザーの Edge は見ない）
$MySession = (Get-Process -Id $PID).SessionId
function Get-WaitingProcess {
  if (-not $WaitProcess) { return @() }
  @(Get-Process -Name $WaitProcess -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $MySession })
}
function Test-Waiting { [bool](Get-WaitingProcess).Count }

# 画面のサーバーが「やめる」を押されたら真。サーバーは状態を cancelled にするほか、横に <状態>.cancel の印を置く。
# 状態はこのプロセスも書くので上書きしてしまうことがあるが、印はこのプロセスが書かないので、消えない
$CancelPath = "$StatusPath.cancel"
function Test-Cancelled {
  if (Test-Path -LiteralPath $CancelPath) { return $true }
  try { (Get-Content -LiteralPath $StatusPath -Raw -Encoding UTF8 | ConvertFrom-Json).state -eq 'cancelled' } catch { $false }
}

# やめたことを状態に書いて終わる（戻さない）
function Exit-Cancelled {
  try { Write-Status 'cancelled' 'やめたので、戻していません。' } catch { }
  exit 0
}

# 窓が全部閉じているのに裏で動き続けている Edge（スタートアップ ブーストなど）を、聞いてから終わらせる。終わらせたら真
function Stop-BackgroundIfAllowed {
  $procs = @(Get-WaitingProcess)
  if (-not $procs.Count -or @($procs | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero }).Count) { return $false }
  $yes = if ($NoUI) { [bool]$YesToEndBackground } else {
    (Show-Box "Edge の窓は全部閉じましたが、Edge が裏で動き続けています（スタートアップ ブーストや、閉じても拡張機能を動かし続ける設定のため）。`n`n裏の Edge を終わらせて、ブックマークを戻しますか？`n（「いいえ」なら、Edge が終わるのをそのまま待ちます）" 'YesNo' 'Question') -eq 'Yes'
  }
  if (-not $yes) { return $false }
  # 聞いている間に画面で「やめる」が押されていたら、Edge を終わらせない
  if (Test-Cancelled) { Exit-Cancelled }
  # 聞いている間に窓を開いていたら、終わらせない
  $procs = @(Get-WaitingProcess)
  if (@($procs | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero }).Count) { return $false }
  $procs | Stop-Process -Force -ErrorAction SilentlyContinue
  Start-Sleep -Seconds 1
  return $true
}

# 起動する前に画面で「やめる」が押されていたら、何もしない
if (Test-Cancelled) { Exit-Cancelled }

try {
  Write-Status 'waiting'
  # waiting を書く直前に「やめる」が押されていると、サーバーの書いた cancelled を上書きしているので、印で確かめ直す
  if (Test-Cancelled) { Exit-Cancelled }
  if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) { throw "戻すバックアップが見つかりません（$(Split-Path -Leaf $Source)）。" }
  $start = Get-Date
  $until = $start.AddSeconds($TimeoutSeconds)
  $asked = $false
  while ($true) {
    if (Test-Cancelled) { Exit-Cancelled }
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
    if (-not $asked -and ((Get-Date) - $start).TotalSeconds -ge $EndBackgroundAfterSeconds -and @(Get-WaitingProcess).Count) {
      # 窓のある Edge が残っているうちは聞かない（聞くのは、窓が全部閉じたあと 1 回だけ）
      if (-not @(Get-WaitingProcess | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero }).Count) {
        $asked = $true
        if (Stop-BackgroundIfAllowed) { continue }
      }
    }
    Start-Sleep -Seconds 1
  }
  # 戻す直前にもう一度（Edge が終わるのを待つ最後の 2 秒の間に押されたとき）
  if (Test-Cancelled) { Exit-Cancelled }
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
