# owned-web-routes.ps1 — 所持チェック（Web の画面）の道順のうち、設定と更新。owned-web.ps1 から読み込まれます。
# owned-web.ps1 の Register-Route・New-HttpResult・$JobHost・$SettingsPath などを使います。

# ---------- 設定（owned-gui-settings.json。WinForms 版と共用） ----------

$script:DepthRange = @(1, 6)          # WinForms 版の「見る深さ」と同じ範囲
$script:ThresholdRange = @(0.3, 0.95) # WinForms 版の「判定の厳しさ」と同じ範囲

# ファイルの中身（知らない項目も残すため、読んだままの形）。ないときは初回の形（見つかったブラウザのブックマークを 1 つ）
function Read-OwnedSettingsRaw {
  if (Test-Path -LiteralPath $SettingsPath) {
    try { return (Get-Content -LiteralPath $SettingsPath -Raw -Encoding UTF8 | ConvertFrom-Json) }
    catch { throw "設定ファイルを読めません（$SettingsPath）: $($_.Exception.Message)" }
  }
  $first = @(Find-BrowserBookmarks | Select-Object -First 1 | ForEach-Object { $_.Path })
  return [pscustomobject]@{ Sources = $first; GameDirs = @(); Depth = 2; Threshold = 0.6; BookmarkFolder = ''; ExtensionReady = $false }
}

function ConvertTo-SettingsDto($o) {
  [ordered]@{
    sources = @($o.Sources | Where-Object { $_ } | ForEach-Object { [string]$_ })
    gameDirs = @($o.GameDirs | Where-Object { $_ } | ForEach-Object { [string]$_ })
    depth = $(if ($o.Depth) { [int]$o.Depth } else { 2 })
    threshold = $(if ($o.Threshold) { [double]$o.Threshold } else { 0.6 })
    bookmarkFolder = [string]$o.BookmarkFolder
    extensionReady = [bool]$o.ExtensionReady
  }
}

function Set-RawProperty($o, [string]$Name, $Value) {
  if ($o.PSObject.Properties[$Name]) { $o.$Name = $Value } else { $o | Add-Member -NotePropertyName $Name -NotePropertyValue $Value }
}

# 文字の一覧から、空と重複（大文字小文字を区別しない）を外す
function Get-CleanList($Items) {
  $seen = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
  @($Items | ForEach-Object { ([string]$_).Trim() } | Where-Object { $_ -and $seen.Add($_) })
}

# 今の設定（ハンドラーと job の両方から使う）
function Get-OwnedSettings { ConvertTo-SettingsDto (Read-OwnedSettingsRaw) }

Register-Route 'GET' '/api/settings' { param($Req) Get-OwnedSettings }

Register-Route 'PUT' '/api/settings' {
  param($Req)
  $b = $Req.Body
  if (-not $b) { throw '変える設定がありません' }
  $o = Read-OwnedSettingsRaw
  if ($b.PSObject.Properties['depth']) {
    $d = 0
    if (-not [int]::TryParse([string]$b.depth, [ref]$d) -or $d -lt $script:DepthRange[0] -or $d -gt $script:DepthRange[1]) { throw "見る深さは $($script:DepthRange[0])〜$($script:DepthRange[1]) で入れてください" }
    Set-RawProperty $o 'Depth' $d
  }
  if ($b.PSObject.Properties['threshold']) {
    $t = 0.0
    if (-not [double]::TryParse([string]$b.threshold, [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$t) -or
        $t -lt $script:ThresholdRange[0] -or $t -gt $script:ThresholdRange[1]) { throw "判定の厳しさは $($script:ThresholdRange[0])〜$($script:ThresholdRange[1]) で入れてください" }
    Set-RawProperty $o 'Threshold' ([Math]::Round($t, 2))
  }
  if ($b.PSObject.Properties['sources']) { Set-RawProperty $o 'Sources' @(Get-CleanList $b.sources) }
  if ($b.PSObject.Properties['gameDirs']) { Set-RawProperty $o 'GameDirs' @(Get-CleanList $b.gameDirs) }
  if ($b.PSObject.Properties['bookmarkFolder']) { Set-RawProperty $o 'BookmarkFolder' ([string]$b.bookmarkFolder) }
  Write-TextFileSafely $SettingsPath (ConvertTo-Json -InputObject $o -Depth 5)
  ConvertTo-SettingsDto $o
}

Register-Route 'GET' '/api/browser-bookmarks' {
  param($Req)
  @{ items = @(Find-BrowserBookmarks | ForEach-Object { [ordered]@{ label = $_.Label; path = $_.Path } }) }
}

Register-Route 'GET' '/api/bookmark-folders' {
  param($Req)
  $src = [string]$Req.Query['source']
  if (-not $src -or -not (Test-Path -LiteralPath $src -PathType Leaf)) { throw 'そのブックマークのファイルが見つかりません' }
  if (-not (Test-BookmarksFile $src)) { return @{ folders = @() } }
  @{ folders = @(Get-BookmarkFolderPaths $src) }
}

# サーバー側でフォルダ・ファイルを選ぶ窓を出す（ブラウザからはパスを知れないため）。いちばん前に出す
function Show-PickDialog($Dialog) {
  Add-Type -AssemblyName System.Windows.Forms
  $owner = New-Object System.Windows.Forms.Form
  $owner.TopMost = $true; $owner.ShowInTaskbar = $false; $owner.Opacity = 0
  $owner.StartPosition = 'CenterScreen'; $owner.Size = New-Object System.Drawing.Size(1, 1)
  $owner.Show(); $owner.Activate()
  try { return ($Dialog.ShowDialog($owner) -eq 'OK') } finally { $owner.Close(); $owner.Dispose() }
}

Register-Route 'POST' '/api/pick-folder' {
  param($Req)
  Add-Type -AssemblyName System.Windows.Forms
  $d = New-Object System.Windows.Forms.FolderBrowserDialog
  $d.Description = $(if ($Req.Body -and $Req.Body.title) { [string]$Req.Body.title } else { 'フォルダを選ぶ' })
  try { @{ path = $(if (Show-PickDialog $d) { $d.SelectedPath } else { $null }) } } finally { $d.Dispose() }
}

Register-Route 'POST' '/api/pick-file' {
  param($Req)
  Add-Type -AssemblyName System.Windows.Forms
  $d = New-Object System.Windows.Forms.OpenFileDialog
  $d.Title = $(if ($Req.Body -and $Req.Body.title) { [string]$Req.Body.title } else { 'ファイルを選ぶ' })
  $d.Filter = 'すべてのファイル|*.*'
  try { @{ path = $(if (Show-PickDialog $d) { $d.FileName } else { $null }) } } finally { $d.Dispose() }
}
