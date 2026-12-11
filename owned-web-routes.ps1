# owned-web-routes.ps1 — 所持チェック（Web の画面）の道順のうち、設定と更新。owned-web.ps1 から読み込まれます。
# owned-web.ps1 の Register-Route・New-HttpResult・$JobHost・$SettingsPath などを使います。

# ---------- 設定（owned-gui-settings.json。前の画面のときからの名前のまま） ----------

$script:DepthRange = @(1, 6)          # 「見る深さ」の範囲
$script:ThresholdRange = @(0.3, 0.95) # 「判定の厳しさ」の範囲

# ファイルの中身（知らない項目も残すため、読んだままの形）。ないときは初回の形（見つかったブラウザのブックマークを 1 つ）
function Read-OwnedSettingsRaw {
  if (Test-Path -LiteralPath $SettingsPath) {
    # 読めない（壊れている）ときは、横に写しを残して初回の形で続ける（画面から設定し直せるように。写しは帯で知らせる）
    try { return (Get-Content -LiteralPath $SettingsPath -Raw -Encoding UTF8 | ConvertFrom-Json) }
    catch { [void](Save-BrokenCopy $SettingsPath) }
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
  # パスは絶対パスだけ（相対パスは、.NET と PowerShell で読む場所がずれる）
  $rooted = { param($list, [string]$what)
    foreach ($p in $list) { if (-not [IO.Path]::IsPathRooted($p)) { throw "$what は「C:\…」のような絶対パスで入れてください（$p）" } }
    $list }
  if ($b.PSObject.Properties['sources']) { Set-RawProperty $o 'Sources' @(& $rooted @(Get-CleanList $b.sources) '気になるリストのファイル') }
  if ($b.PSObject.Properties['gameDirs']) { Set-RawProperty $o 'GameDirs' @(& $rooted @(Get-CleanList $b.gameDirs) 'ゲームフォルダ') }
  if ($b.PSObject.Properties['bookmarkFolder']) { Set-RawProperty $o 'BookmarkFolder' ([string]$b.bookmarkFolder) }
  if ($b.PSObject.Properties['extensionReady']) { Set-RawProperty $o 'ExtensionReady' (ConvertTo-StrictBool $b.extensionReady 'extensionReady') }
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
  if ($Req.Body -and [string]$Req.Body.kind -eq 'archive') {
    $d.Filter = 'アーカイブ（zip・7z・rar）|*.zip;*.7z;*.rar|すべてのファイル|*.*'
    $dl = Join-Path ([Environment]::GetFolderPath('UserProfile')) 'Downloads'
    if ([IO.Directory]::Exists($dl)) { $d.InitialDirectory = $dl }
  }
  try { @{ path = $(if (Show-PickDialog $d) { $d.FileName } else { $null }) } } finally { $d.Dispose() }
}

# ---------- 更新（持っている作品の新しい版） ----------
# 状態は as-results.json（Read-WebState / Save-WebState）。行は持っている作品（Owned）と AS の結果から毎回作る

function Get-UpdateDtos($State) {
  if (-not $State.ReceivedAt -or -not @($State.Owned).Count) { return @() }
  $info = Get-ASInfo $State
  @(Get-UpdateRows $State.Owned $info | ForEach-Object { ConvertTo-UpdateDto $_ ([string]$State.Logs[$_.Code]) })
}

# AS に渡してから 24 時間たつまでで、まだ調べ終わっていなければ「調べている途中」
function Test-Checking($State) {
  if (-not $State.CheckStartedAt -or $State.Done) { return $false }
  try { return (((Get-Date) - [datetime]$State.CheckStartedAt).TotalHours -lt 24) } catch { return $false }
}

Register-Route 'GET' '/api/updates' {
  param($Req)
  $st = Read-WebStateNow $StatePath
  [ordered]@{
    receivedAt = $st.ReceivedAt; ownedAt = $st.OwnedAt; ownedCount = @($st.Owned).Count
    missingDirs = @($st.MissingDirs); unreadableDirs = @($st.UnreadableDirs); hasResults = [bool]$st.ReceivedAt; rows = @(Get-UpdateDtos $st)
    checking = (Test-Checking $st); done = [bool]$st.Done; doneAt = $st.DoneAt; checkStartedAt = $st.CheckStartedAt
  }
}

# 持っている作品を集める（裏の処理）。結果は終わったあとサーバー側で保存し、AS Patch Finder に渡す URL にする
$script:OwnedJobBody = {
  param($Job, $A)
  $Job.Message = 'ゲームフォルダを調べています…'
  $missing = @($A.GameDirs | Where-Object { -not (Test-Path -LiteralPath $_) })
  $bad = New-Object System.Collections.Generic.List[string]
  $cands = Get-GameCandidates $A.GameDirs $A.Depth $bad
  if ($Job.CancelRequested) { throw 'cancelled' }
  $Job.Message = '持っている作品を集めています…'
  $links = Read-OwnedLinks $A.LinksPath
  $owned = @(Get-OwnedWorks $A.Sources $A.Folder $A.BackupDir $cands $A.Threshold $links)
  @{
    Owned = @($owned | ForEach-Object { [pscustomobject]@{ Code = [string]$_.Code; Path = [string]$_.Path; Name = [string]$_.Name; Version = [string]$_.Version } })
    Missing = $missing
    Unreadable = $bad.ToArray()
  }
}

Register-Route 'POST' '/api/updates/check' {
  param($Req)
  $s = Get-OwnedSettings
  if (-not @($s.gameDirs).Count) { throw '設定で「ゲームフォルダ」を足してください。' }
  $id = Start-OwnedJob $JobHost 'owned' $script:OwnedJobBody @{
    Sources = @($s.sources); Folder = $s.bookmarkFolder; GameDirs = @($s.gameDirs); Depth = $s.depth; Threshold = $s.threshold
    BackupDir = $BackupDir; LinksPath = $LinksPath
  }
  @{ id = $id }
}

$script:JobFinishers['owned'] = {
  param($Result)
  $owned = @($Result.Owned)
  $st = Read-WebStateNow $StatePath
  $st.Owned = $owned
  $st.OwnedAt = (Get-Date).ToString('s')
  $st.MissingDirs = @($Result.Missing)
  $st.UnreadableDirs = @($Result.Unreadable)
  if ($owned.Count) { $st.CheckStartedAt = (Get-Date).ToString('s'); $st.Done = $false; $st.DoneAt = $null }
  Save-WebStateNow $StatePath $st
  if (-not $owned.Count) { throw 'RJ番号がわかる持っている作品が見つかりませんでした。設定の気になるリストとゲームフォルダを確かめてください。' }
  $parts = @($owned | ForEach-Object { if ($_.Version) { "$($_.Code)~$([uri]::EscapeDataString($_.Version))" } else { $_.Code } })
  $url = 'https://www.anime-sharing.com/search/#apf-owned=' + ($parts -join ',') + "&apf-return=$Port.$Token"
  if ($url.Length -gt 30000) { throw "作品が多すぎて渡せません（$($owned.Count) 作品）。" }
  [ordered]@{ url = $url; ownedCount = $owned.Count; withVersion = @($owned | Where-Object Version).Count; missingDirs = @($Result.Missing); unreadableDirs = @($Result.Unreadable) }
}

# AS の結果（見出しと行）を確かめてから保存する。戻り値は作品の数
# $Done: AS Patch Finder が全部調べ終えたとき（TSV の読み込みも、調べ終えたものとして扱う）。このときはすぐ書く
# 途中の結果はメモリに置き、まとめて書く（Save-ASPending）。書けなくても結果はメモリに残り、次の機会に書くので、失敗にはしない
function Save-ASRows($Head, $Rows, [bool]$Done) {
  # 行ごとにパイプラインで文字にすると数千行で 0.5 秒ほどかかるので、[string[]] で変える（$null は '' になる）
  $head = [string[]]@($Head)
  $rows = @(foreach ($r in @($Rows)) { , [string[]]@($r) })
  $info = ConvertFrom-ASRows $head $rows
  # 先にメモリへ置く（すぐ書くときに失敗しても、行は残って次の機会に書かれる）
  $at = (Get-Date).ToString('s')
  Set-ASPending $head $rows $at
  Set-ASInfoCache $info
  if ($Done) {
    $st = Read-WebStateNow $StatePath
    $st.Done = $true; $st.DoneAt = $at
    Save-WebStateNow $StatePath $st
  } else { Save-ASPendingLogged }
  return $info.Count
}

Register-Route 'POST' '/api/as-results' {
  param($Req)
  if (-not $Req.Body -or -not $Req.Body.head) { throw 'AS Patch Finder の結果ではないようです。' }
  @{ ok = $true; count = (Save-ASRows $Req.Body.head $Req.Body.rows (ConvertTo-StrictBool $Req.Body.done 'done' -Default $false)) }
}

Register-Route 'POST' '/api/updates/import' {
  param($Req)
  $lines = @(([string]$Req.Body.text) -split "`r?`n" | Where-Object { $_.Trim() })
  if (-not $lines.Count) { throw 'ファイルが空です。' }
  $rows = @($lines | Select-Object -Skip 1 | ForEach-Object { , @($_ -split "`t") })
  @{ ok = $true; count = (Save-ASRows ($lines[0] -split "`t") $rows $true) }
}

# 版を直す計画。戻り値: @{ State; Owned（持っている作品の 1 件）; Row（Invoke-VersionRename に渡す形）; OldName; NewName }
function Get-VersionRenamePlan([string]$Code, [string]$Version) {
  $st = Read-WebStateNow $StatePath
  $o = @($st.Owned | Where-Object { $_.Code -eq $Code }) | Select-Object -First 1
  if (-not $o) { throw 'その作品が見つかりません。「AS で更新を調べる」をやり直してください。' }
  $ver = ConvertTo-FolderVersionText $Version
  $readable = '数字と . - _ で入れてください（1.10 / v1.10 / 2023-11-13 など）。'
  if (-not $ver) { throw "版を入れてください。$readable" }
  $isArchive = [bool](Test-Path -LiteralPath $o.Path -PathType Leaf)
  $ext = if ($isArchive) { [IO.Path]::GetExtension($o.Path) } else { '' }
  $oldName = Split-Path -Leaf $o.Path
  $newName = New-VersionedName $o.Name $ver $ext
  if ($newName -ceq $oldName) { throw 'フォルダ名は変わりません（もうその版になっています）。' }
  if (-not (Test-VersionReadBack $newName $ver $ext)) { throw "「$ver」はフォルダ名の版として読めない形です。$readable" }
  $row = [pscustomobject]@{ Code = $o.Code; Path = $o.Path; Name = $o.Name; IsArchive = $isArchive; Extension = $ext }
  [pscustomobject]@{ State = $st; Owned = $o; Row = $row; OldName = $oldName; NewName = $newName }
}

# 持っている作品の 1 件の場所を変える（名前を変えた・戻したあと）
function Set-OwnedPath($Owned, [string]$NewPath) {
  $leaf = Split-Path -Leaf $NewPath
  $isArchive = [bool](Test-Path -LiteralPath $NewPath -PathType Leaf)
  $Owned.Path = $NewPath
  $Owned.Name = $(if ($isArchive) { [IO.Path]::GetFileNameWithoutExtension($leaf) } else { $leaf })
  $Owned.Version = [string](Get-FolderVersion $Owned.Name)
}

Register-Route 'POST' '/api/updates/preview' {
  param($Req)
  $p = Get-VersionRenamePlan ([string]$Req.Body.code) ([string]$Req.Body.version)
  @{ oldName = $p.OldName; newName = $p.NewName }
}

Register-Route 'POST' '/api/updates/rename' {
  param($Req)
  if (Test-JobBusy $JobHost) { throw 'ほかの処理が動いています。終わるのを待ってください。' }
  $p = Get-VersionRenamePlan ([string]$Req.Body.code) ([string]$Req.Body.version)
  Assert-NotPlaying @([string]$p.Row.Path) 'フォルダ名を直してください'
  $links = Read-OwnedLinks $LinksPath
  $r = Invoke-VersionRename $p.Row $p.NewName $RenameLogDir $links $LinksPath
  if (-not $r.Done) { throw $r.Reason }
  if (Get-Command Update-LibraryAfterChanges -ErrorAction SilentlyContinue) { Update-LibraryAfterChanges -Moves @(, @([string]$p.Row.Path, [string]$r.NewPath)) }
  Set-OwnedPath $p.Owned $r.NewPath
  $p.State.Logs[$p.Owned.Code] = [string]$r.Log
  if (Get-Command Clear-CheckCandidates -ErrorAction SilentlyContinue) { Clear-CheckCandidates }
  Save-WebStateNow $StatePath $p.State
  $row = @(Get-UpdateDtos $p.State | Where-Object { $_.code -eq $p.Owned.Code }) | Select-Object -First 1
  @{ row = $row; log = $r.Log; newName = $p.NewName }
}

Register-Route 'POST' '/api/updates/undo' { param($Req) Invoke-RenameUndo ([string]$Req.Body.log) }

# フォルダ名を変えた記録で元に戻す（更新の画面・フォルダ名の画面の両方から）。更新の状態ファイルの場所も直す
function Invoke-RenameUndo([string]$log) {
  if (Test-JobBusy $JobHost) { throw 'ほかの処理が動いています。終わるのを待ってください。' }
  if (-not (Test-PathUnderDirs $log @($RenameLogDir)) -or -not (Test-Path -LiteralPath $log -PathType Leaf)) { throw 'その記録は戻せません。' }
  $entries = @((Get-Content -LiteralPath $log -Raw -Encoding UTF8 | ConvertFrom-Json).entries)
  $links = Read-OwnedLinks $LinksPath
  $r = Undo-FolderRename $log $links $LinksPath
  if (Get-Command Update-LibraryAfterChanges -ErrorAction SilentlyContinue) { Update-LibraryAfterChanges -Moves @($r.Moves) }
  $st = Read-WebStateNow $StatePath
  foreach ($e in $entries) {
    if (-not (Test-Path -LiteralPath $e.old) -or (Test-Path -LiteralPath $e.new)) { continue }
    foreach ($o in @($st.Owned | Where-Object { $_.Path -eq $e.new })) { Set-OwnedPath $o ([string]$e.old) }
  }
  if ($r.Done) { foreach ($k in @($st.Logs.Keys)) { if ($st.Logs[$k] -eq $log) { $st.Logs.Remove($k) } } }
  if ($r.Done -and (Get-Command Clear-CheckCandidates -ErrorAction SilentlyContinue)) { Clear-CheckCandidates }
  Save-WebStateNow $StatePath $st
  @{ done = $r.Done; skipped = @($r.Skipped | ForEach-Object { [ordered]@{ name = $_.Name; reason = $_.Reason } }) }
}

# ---------- 新しい版を取り込む（落としたアーカイブか展開したフォルダで、古い版を入れ替える） ----------

# ライブラリから起動して遊んでいる途中の作品に触る操作（消す・名前を変える・入れ替える）を断る。
# $Paths のどれかが、遊んでいる作品のフォルダと同じか、その中か、それを含むなら throw（$What は「〜してください」の部分）
function Assert-NotPlaying([string[]]$Paths, [string]$What) {
  foreach ($ps in @($script:PlaySessions.Values)) {
    if (-not $ps) { continue }
    $playing = [string]$ps.Path
    if (-not $playing) { continue }
    foreach ($p in @($Paths | Where-Object { $_ })) {
      if ((Test-SameOrUnder $playing $p) -or (Test-SameOrUnder $p $playing)) {
        throw "「$(Split-Path -Leaf $p)」を遊んでいる途中です。ゲームを終えてから$What。"
      }
    }
  }
}

# 取り込みの計画。戻り値: @{ State; Owned（持っている作品の 1 件）; Plan（Get-ImportPlan） }
function Get-NewVersionPlan([string]$Code, [string]$Source, [string]$Version) {
  $st = Read-WebStateNow $StatePath
  $o = @($st.Owned | Where-Object { $_.Code -eq $Code }) | Select-Object -First 1
  if (-not $o) { throw 'その作品が見つかりません。「AS で更新を調べる」をやり直してください。' }
  $plan = Get-ImportPlan $o $Source $Version @((Get-OwnedSettings).gameDirs)
  Assert-NotPlaying @($plan.OldPath) '取り込んでください'
  [pscustomobject]@{ State = $st; Owned = $o; Plan = $plan }
}

Register-Route 'POST' '/api/updates/new-version/preview' {
  param($Req)
  $p = (Get-NewVersionPlan ([string]$Req.Body.code) ([string]$Req.Body.source) ([string]$Req.Body.version)).Plan
  [ordered]@{
    oldName = (Split-Path -Leaf $p.OldPath); oldIsArchive = [bool]$p.OldIsArchive; newName = $p.NewName
    sourceName = (Split-Path -Leaf $p.Source); sourceIsArchive = [bool]$p.SourceIsArchive
    oldCanRecycle = [bool]$p.OldCanRecycle; sourceCanRecycle = [bool]$p.SourceCanRecycle
    oldSaves = $(if ($p.OldSaves) { [ordered]@{ count = [int]$p.OldSaves.Count; latest = $p.OldSaves.Latest.ToString('s'); tooBig = [bool]$p.OldSaves.TooBig } } else { $null })
  }
}

Register-Route 'POST' '/api/updates/new-version' {
  param($Req)
  Assert-NotBusy
  $oldMode = [string]$Req.Body.old
  if ($oldMode -notin @('recycle', 'keep')) { throw 'old は recycle か keep です。' }
  $archiveMode = [string]$Req.Body.archive
  if ($archiveMode -notin @('keep', 'recycle')) { throw 'archive は keep か recycle です。' }
  $x = Get-NewVersionPlan ([string]$Req.Body.code) ([string]$Req.Body.source) ([string]$Req.Body.version)
  $id = Start-OwnedJob $JobHost 'new-version' {
    param($Job, $A)
    $remover = if ($A.NoRecycle) { { param([string]$Path, [bool]$IsArchive, [bool]$Recycle) Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop } } else { $null }
    $links = Read-OwnedLinks $A.LinksPath
    $r = Invoke-VersionImport $A.Plan $A.OldMode $A.Hard $A.ArchiveMode $A.LogDir $links $A.LinksPath $A.SaveBackupDir $Job $remover
    $r | Add-Member -NotePropertyName Code -NotePropertyValue $A.Plan.Code
    $r | Add-Member -NotePropertyName NewName -NotePropertyValue $A.Plan.NewName
    $r | Add-Member -NotePropertyName Source -NotePropertyValue $A.Plan.Source
    $r | Add-Member -NotePropertyName OldMode -NotePropertyValue $A.OldMode
    $r
  } @{
    Plan = $x.Plan; OldMode = $oldMode; Hard = ([string]$Req.Body.hard -eq 'yes'); ArchiveMode = $archiveMode
    LogDir = $RenameLogDir; LinksPath = $LinksPath; SaveBackupDir = $SaveBackupDir; NoRecycle = [bool]$NoRecycle
  }
  @{ id = $id }
}

$script:JobFinishers['new-version'] = {
  param($Result)
  $st = Read-WebStateNow $StatePath
  foreach ($o in @($st.Owned | Where-Object { ([string]$_.Path).TrimEnd('\') -ieq $Result.OldPath })) { Set-OwnedPath $o $Result.NewPath }
  if ($st.Logs -and $st.Logs.ContainsKey($Result.Code)) { $st.Logs.Remove($Result.Code) }
  Save-WebStateNow $StatePath $st
  # ライブラリの行は新しい版へ移す（印・メモ・遊んだ時間はそのまま）。ごみ箱へ送ったアーカイブが目録にあれば外す
  $removed = @(if ($Result.ArchiveRemoved) { , @([string]$Result.Source, [string]$Result.NewPath) })
  if (Get-Command Update-LibraryAfterChanges -ErrorAction SilentlyContinue) {
    Update-LibraryAfterChanges -Moves @(, @([string]$Result.OldPath, [string]$Result.NewPath)) -Removed $removed -Rescan @([string]$Result.NewPath)
  }
  # 「重なった作品」の一覧から、もうないものを外す
  if ($script:Dedupe -and $script:Dedupe.Collected) {
    foreach ($grp in @($script:Dedupe.Groups)) { $grp.Items = @(@($grp.Items) | Where-Object { Test-Path -LiteralPath $_.Path }) }
    $script:Dedupe.Groups = @(@($script:Dedupe.Groups) | Where-Object { @($_.Items).Count -ge 2 })
    $script:Dedupe.Gen = New-Gen
  }
  if (Get-Command Clear-CheckCandidates -ErrorAction SilentlyContinue) { Clear-CheckCandidates }
  [ordered]@{
    newName = [string]$Result.NewName; newPath = [string]$Result.NewPath; oldRemoved = [bool]$Result.OldRemoved; oldRecycled = [bool]$Result.OldRecycled; oldMode = [string]$Result.OldMode
    savesBackedUp = [int]$Result.SavesBackedUp; savesCopied = [int]$Result.SavesCopied; saveBackupDir = [string]$Result.SaveBackupDir
    archiveRemoved = [bool]$Result.ArchiveRemoved; notes = @(@($Result.Notes) | ForEach-Object { [string]$_ })
  }
}

Register-Route 'POST' '/api/open-folder' {
  param($Req)
  $path = [string]$Req.Body.path
  if (-not (Test-PathUnderDirs $path @((Get-OwnedSettings).gameDirs))) { throw 'ゲームフォルダの中のものだけ開けます。' }
  if (-not (Test-Path -LiteralPath $path)) { throw "見つかりません: $path" }
  if (Test-Path -LiteralPath $path -PathType Leaf) { Start-Process explorer.exe "/select,`"$path`"" } else { Start-Process explorer.exe "`"$path`"" }
  @{ ok = $true }
}

# ---------- 照らし合わせ（気になるリストとゲームフォルダ） ----------
# 結果と手元の候補はサーバーのメモリに持つ（起動し直したら照らし合わせ直す）。
# 候補は「ゲームフォルダ|深さ」が同じあいだだけ使い回す。更新の画面で名前を変えたら捨てる

$script:Check = @{ Results = $null; Cands = $null; CandKey = ''; Missing = @(); Unreadable = @(); RanAt = $null; WishCount = 0 }

function Get-CandKey($s) { (@($s.gameDirs) -join '|') + "|$($s.depth)" }
function Clear-CheckCandidates { $script:Check.Cands = $null; $script:Check.CandKey = '' }

function Get-NoWishMessage([string]$Folder) {
  $hint = if ($Folder) { "選んでいるブックマークのフォルダ「$Folder」が正しいか確かめてください。" } else { '別のファイルや別の形式でエクスポートしたものを試してください。' }
  "気になるリストの中に DLsite の作品URL（RJ番号入り）が見つかりませんでした。$hint"
}

$script:CheckJobBody = {
  param($Job, $A)
  $Job.Message = '気になるリストを読んでいます…'
  $wish = @(Read-Wishlist $A.Sources $A.Folder)
  if (-not $wish.Count) { throw $A.NoWish }
  if ($Job.CancelRequested) { throw 'cancelled' }
  if ($A.Cands) { $cands = $A.Cands; $missing = @($A.Missing); $unreadable = @($A.Unreadable) }
  else {
    $Job.Message = 'ゲームフォルダを調べています…'
    $missing = @($A.GameDirs | Where-Object { -not (Test-Path -LiteralPath $_) })
    $bad = New-Object System.Collections.Generic.List[string]
    $cands = Get-GameCandidates $A.GameDirs $A.Depth $bad
    $unreadable = $bad.ToArray()
  }
  if ($Job.CancelRequested) { throw 'cancelled' }
  $Job.Message = '照らし合わせています…'
  $links = Read-OwnedLinks $A.LinksPath
  $res = @(Compare-Owned $wish $cands $A.Threshold $links)
  @{ Results = $res; Cands = $cands; Missing = $missing; Unreadable = $unreadable; WishCount = $wish.Count }
}

Register-Route 'POST' '/api/check/run' {
  param($Req)
  $s = Get-OwnedSettings
  if (-not @($s.sources).Count) { throw '設定で「気になるリスト」を足してください。' }
  if (-not @($s.gameDirs).Count) { throw '設定で「ゲームフォルダ」を足してください。' }
  $key = Get-CandKey $s
  $reuse = (ConvertTo-StrictBool $Req.Body.reuse 'reuse' -Default $false) -and $script:Check.Cands -and $script:Check.CandKey -eq $key
  $id = Start-OwnedJob $JobHost 'check' $script:CheckJobBody @{
    Sources = @($s.sources); Folder = $s.bookmarkFolder; GameDirs = @($s.gameDirs); Depth = $s.depth; Threshold = $s.threshold
    LinksPath = $LinksPath; NoWish = (Get-NoWishMessage $s.bookmarkFolder)
    Cands = $(if ($reuse) { $script:Check.Cands } else { $null }); Missing = @($script:Check.Missing); Unreadable = @($script:Check.Unreadable)
  }
  @{ id = $id; key = $key }
}

$script:JobFinishers['check'] = {
  param($Result)
  $s = Get-OwnedSettings
  $script:Check.Results = @($Result.Results)
  $script:Check.Cands = $Result.Cands
  $script:Check.CandKey = Get-CandKey $s
  $script:Check.Missing = @($Result.Missing)
  $script:Check.Unreadable = @($Result.Unreadable)
  $script:Check.WishCount = [int]$Result.WishCount
  $script:Check.RanAt = (Get-Date).ToString('s')
  [ordered]@{ wishCount = $script:Check.WishCount; candCount = @($Result.Cands | ForEach-Object { $_ }).Count; missingDirs = @($Result.Missing); unreadableDirs = @($Result.Unreadable) }
}

# 気になるリストのうち、ブラウザの Bookmarks ファイル（消せるもの）
function Get-BookmarkSources($s) { @(@($s.sources) | Where-Object { $_ -and (Test-Path -LiteralPath $_) -and (Test-BookmarksFile $_) }) }

function Get-CheckDto {
  $s = Get-OwnedSettings
  $info = Get-ASInfoForCheck
  $canDelete = [bool](Get-BookmarkSources $s).Count
  $rows = @(foreach ($r in @($script:Check.Results)) {
    if (-not $r) { continue }
    $a = $info[$r.Code]
    [ordered]@{
      code = $r.Code; title = $r.Title; url = $(if ([string]$r.Url -match '^https://') { $r.Url } else { '' })
      status = $r.Status; score = [double]$r.Score; how = $r.How; confirmed = [bool]$r.Confirmed
      match = $r.Match; matchPath = $r.MatchPath; near = $r.NearName; nearPath = $r.NearPath
      as = $(if ($a) { [ordered]@{ found = [bool]$a.Found; kind = $a.Kind; version = $a.Version; url = $(if ([string]$a.Url -match '^https://') { $a.Url } else { '' }) } } else { $null })
      defaultDelete = ($r.Status -eq 'owned')
    }
  })
  [ordered]@{
    ran = [bool]$script:Check.RanAt; ranAt = $script:Check.RanAt; wishCount = $script:Check.WishCount
    candCount = @($script:Check.Cands | ForEach-Object { $_ }).Count; missingDirs = @($script:Check.Missing); unreadableDirs = @($script:Check.Unreadable)
    rows = $rows; bookmarkFolder = $s.bookmarkFolder; gameDirCount = @($s.gameDirs).Count; threshold = $s.threshold
    canDelete = $canDelete
    deleteNote = $(if ($canDelete) { '' } else { '自動で消せるのは、気になるリストにブラウザ（Chrome / Edge）のブックマークを足しているときだけです（Session Buddy などのエクスポートしたファイルは消せません）。' })
  }
}

Register-Route 'GET' '/api/check' { param($Req) Get-CheckDto }

# 照らし合わせで使う AS の結果：更新で受け取ったものに、読み込んだ「気になる」の結果を重ねる
function Get-ASInfoForCheck {
  $info = @{}
  $st = Read-WebStateNow $StatePath
  # Get-ASInfo の戻り値は使い回すので、写してから重ねる
  if ($st.ReceivedAt) { try { $info = (Get-ASInfo $st).Clone() } catch { $info = @{} } }
  if ($st.WishReceivedAt) { try { $w = Get-ASInfo $st -Wish; foreach ($k in $w.Keys) { $info[$k] = $w[$k] } } catch { } }
  return $info
}

# 「持っていない作品を AS で検索」の結果（AS Patch Finder で保存した TSV）を読み込む。更新の結果とは別に残す
Register-Route 'POST' '/api/check/as-import' {
  param($Req)
  $lines = @(([string]$Req.Body.text) -split "`r?`n" | Where-Object { $_.Trim() })
  if (-not $lines.Count) { throw 'ファイルが空です。' }
  $head = @($lines[0] -split "`t")
  $rows = @($lines | Select-Object -Skip 1 | ForEach-Object { , @($_ -split "`t") })
  $info = ConvertFrom-ASRows $head $rows
  $st = Read-WebStateNow $StatePath
  $st.WishHead = $head; $st.WishRows = $rows; $st.WishReceivedAt = (Get-Date).ToString('s')
  Save-WebStateNow $StatePath $st
  @{ ok = $true; count = $info.Count }
}

Register-Route 'POST' '/api/check/link' {
  param($Req)
  $code = [string]$Req.Body.code
  $r = @($script:Check.Results | Where-Object { $_.Code -eq $code }) | Select-Object -First 1
  if (-not $r) { throw 'その作品が見つかりません。照らし合わせ直してください。' }
  $path = if ($r.MatchPath) { $r.MatchPath } else { $r.NearPath }
  if (-not $path) { throw 'この作品には手元の候補がありません。' }
  $same = ConvertTo-StrictBool $Req.Body.same 'same'
  [void](Update-OwnedLinks $LinksPath { param($l, $c, $p, $s) Set-OwnedLink $l $c $p $s } @($code, $path, $same))
  Update-CheckResultFor $r
  Get-CheckDto
}

# 対応を覚えたあと、その作品の行だけ比べ直す。作品ごとの比べ方はほかの作品に左右されないので、
# 全部を比べ直す（気になるリストを読み直し、全作品を比べる。数が多いと数秒、画面が止まる）のと同じ結果になる
function Update-CheckResultFor($Row) {
  if (-not $script:Check.Cands) { throw '先に「照らし合わせる」を押してください。' }
  $s = Get-OwnedSettings
  # Compare-Owned は作品名がないとき「(タイトル不明)」を入れるので、元に戻して渡す
  $title = $(if ($Row.Title -eq '(タイトル不明)') { '' } else { [string]$Row.Title })
  $wish = [pscustomobject]@{ Code = [string]$Row.Code; Url = [string]$Row.Url; Title = $title }
  $new = @(Compare-Owned @($wish) $script:Check.Cands $s.threshold (Read-OwnedLinks $LinksPath))[0]
  $script:Check.Results = @(foreach ($x in @($script:Check.Results)) { if ($x -and $x.Code -eq $Row.Code) { $new } else { $x } })
}

# ---------- ブックマークを消す ----------
# Edge のブックマークは、同期のオン・オフにかかわらず拡張機能「所持チェック ブックマーク係」で書き換える（画面が Edge で開いているので「Edge を終了してから」ができないため）。
# Edge 以外で同期がオンのものは書き換えない。Edge 以外で同期がオフのものは、そのブラウザが起動していなければ直接書き換える

$ExtensionDir = Join-Path $PSScriptRoot 'edge-extension'
$SyncedOtherBrowserMsg = '同期がオンの Edge 以外のブラウザ（Chrome など）のブックマークは書き換えられません（同期で元に戻されるため）。ブラウザで直接操作してください。'
$script:BookmarkOps = @{}   # id → @{ File; Profile; Urls; Before }

Register-Route 'POST' '/api/check/delete' {
  param($Req)
  $s = Get-OwnedSettings
  $files = @(Get-BookmarkSources $s)
  if (-not $files.Count) { throw '自動で消せるのは、気になるリストにブラウザ（Chrome / Edge）のブックマークを足しているときだけです（Session Buddy などのエクスポートしたファイルは消せません）。' }
  $codes = @($Req.Body.codes | ForEach-Object { ([string]$_).Trim().ToUpperInvariant() } | Where-Object { $_ } | Select-Object -Unique)
  if (-not $codes.Count) { throw '消す作品にチェックを入れてください。' }
  # 拡張機能がまだなら、どのファイルにも触れる前に入れ方だけを返す（途中で「やめる」を押されても、何も変わっていないように）
  $edgeFile = @($files | Where-Object { Get-EdgeProfileDir $_ }) | Select-Object -First 1
  if ($edgeFile -and -not $s.extensionReady) { return @{ results = @([ordered]@{ kind = 'needExtension'; file = $edgeFile; extensionDir = $ExtensionDir }) } }
  # 「たぶん持っている」を消すのは、その候補で合っていると確かめたということなので覚える
  $maybe = @($script:Check.Results | Where-Object { $_.Status -eq 'maybe' -and $_.MatchPath -and $codes -contains $_.Code })
  if ($maybe.Count) {
    [void](Update-OwnedLinks $LinksPath { param($l, $rows) foreach ($r in $rows) { Set-OwnedLink $l $r.Code $r.MatchPath $true } } @(, $maybe))
  }
  $folder = $s.bookmarkFolder
  $results = @(foreach ($bf in $files) {
    $edgeProfile = Get-EdgeProfileDir $bf
    if ($edgeProfile) {

      $urls = @(New-BookmarkOpUrls -Op 'delete' -Folder $folder -Codes $codes -RootIndex (Get-BookmarkRootIndex $bf $folder))
      New-BookmarkOp $bf $edgeProfile $urls $folder
      continue
    }
    if (Test-BookmarksSynced $bf) { [ordered]@{ kind = 'skipped'; file = $bf; reason = $SyncedOtherBrowserMsg }; continue }
    $running = if ($SkipBrowserCheck) { @() } else { @(Get-RunningBrowser $bf) }
    if ($running.Count) { [ordered]@{ kind = 'browserRunning'; file = $bf; browsers = $running }; continue }
    $r = Remove-BookmarksByCode $bf $codes $BackupDir -Folder $folder
    [ordered]@{ kind = 'done'; file = $bf; removed = @($r.Removed).Count; backup = [string]$r.Backup }
  })
  @{ results = $results }
}

# 拡張機能で書き換える操作を作る（バックアップを取ってから）。戻り値は画面に返す形
function New-BookmarkOp([string]$File, [string]$EdgeProfile, [string[]]$Urls, [string]$Folder) {
  [void](Backup-BookmarksFile $File $BackupDir)
  $id = [guid]::NewGuid().ToString('N').Substring(0, 12)
  $script:BookmarkOps[$id] = @{ File = $File; Profile = $EdgeProfile; Urls = @($Urls); Before = @{} }
  [ordered]@{ kind = 'edge'; id = $id; file = $File; folder = $Folder; steps = @($Urls).Count }
}

function Get-BookmarkOp([string]$Id, $Step) {
  $op = $script:BookmarkOps[$Id]
  if (-not $op) { throw 'その操作はもうありません。もう一度「消す」を押してください。' }
  $i = ConvertTo-StrictInt $Step 'step'
  if ($i -lt 0 -or $i -ge $op.Urls.Count) { throw '回数が違います。' }
  return @{ Op = $op; Index = $i }
}

Register-Route 'POST' '/api/bookmark-ops/{id}/open' {
  param($Req)
  $x = Get-BookmarkOp $Req.Params.id $Req.Body.step
  # 開く前の更新日時を覚える（前の回の書き出しを、この回の分と取り違えないように）
  $x.Op.Before[$x.Index] = (Get-Item -LiteralPath $x.Op.File).LastWriteTimeUtc
  $url = $x.Op.Urls[$x.Index]
  if (-not $NoBrowser) { Start-Process -FilePath 'msedge.exe' -ArgumentList "--profile-directory=`"$($x.Op.Profile)`"", $url }
  @{ url = $url }
}

Register-Route 'POST' '/api/bookmark-ops/{id}/done' {
  param($Req)
  $x = Get-BookmarkOp $Req.Params.id $Req.Body.step
  $before = $x.Op.Before[$x.Index]
  if ($null -eq $before) { throw '先に Edge で開いてください。' }
  @{ changed = [bool](Wait-FileChanged $x.Op.File $before 10000) }
}
