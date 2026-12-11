# owned-web-library.ps1 — 所持チェック（Web の画面）の道順のうち「ライブラリ」（持っている作品の一覧・起動・表紙・印とメモ）。
# owned-web.ps1 から、owned-web-tools.ps1 のあとに読み込まれます（Get-OwnedSettings・Get-CandKey・$script:Check・$FakeDLsitePath・$script:PlaySessions を使います）。
# 目録は owned-library.json、印とメモと起動する exe は owned-library-notes.json、表紙は covers\ に置きます。

# ---------- 目録を集める（裏の処理） ----------

$script:LibraryCollectBody = {
  param($Job, $A)
  $Job.Message = 'ゲームフォルダを調べています…'
  $missing = @($A.GameDirs | Where-Object { -not (Test-Path -LiteralPath $_) })
  $bad = New-Object System.Collections.Generic.List[string]
  $cands = if ($A.Cands) { $A.Cands } else { Get-GameCandidates $A.GameDirs $A.Depth $bad }
  if ($Job.CancelRequested) { throw 'cancelled' }
  $Job.Message = '作品を見分けています…'
  # ブックマークで「持っている」になった作品の番号（名前に番号のない作品に付ける）。読めなくても、名前の番号で作る
  $owned = @()
  try {
    $links = Read-OwnedLinks $A.LinksPath
    $owned = @(Get-OwnedWorks $A.Sources $A.Folder $A.BackupDir $cands $A.Threshold $links)
  } catch { }
  $items = @(Get-LibraryItems $cands $A.GameDirs $owned)
  $Job.Message = '大きさとセーブを数えています…'
  $Job.Total = $items.Count; $Job.Done = 0
  for ($i = 0; $i -lt $items.Count; $i += 16) {
    if ($Job.CancelRequested) { throw 'cancelled' }
    $chunk = @($items[$i..([Math]::Min($i + 15, $items.Count - 1))])
    Set-LibraryScans $chunk (Get-ItemScansMany @($chunk | ForEach-Object Path))
    $Job.Done = [Math]::Min($i + 16, $items.Count)
  }
  @{ Items = $items; Missing = $missing; Unreadable = $bad.ToArray() }
}

Register-Route 'POST' '/api/library/collect' {
  param($Req)
  $s = Get-OwnedSettings
  if (-not @($s.gameDirs).Count) { throw '設定で「ゲームフォルダ」を足してください。' }
  $key = Get-CandKey $s
  $id = Start-OwnedJob $JobHost 'library-collect' $script:LibraryCollectBody @{
    GameDirs = @($s.gameDirs); Depth = $s.depth; Sources = @($s.sources); Folder = $s.bookmarkFolder; Threshold = $s.threshold
    BackupDir = $BackupDir; LinksPath = $LinksPath
    Cands = $(if ($script:Check.Cands -and $script:Check.CandKey -eq $key) { $script:Check.Cands } else { $null })
  }
  @{ id = $id }
}

$script:JobFinishers['library-collect'] = {
  param($Result)
  $items = @($Result.Items | Where-Object { $_ })
  Save-LibraryCatalog $LibraryPath ([pscustomobject]@{ ScannedAt = (Get-Date).ToString('s'); MissingDirs = @($Result.Missing); UnreadableDirs = @($Result.Unreadable); Items = $items })
  [ordered]@{ count = $items.Count; missingDirs = @($Result.Missing); unreadableDirs = @($Result.Unreadable) }
}

# ---------- 名前を変えた・消したあと ----------

# フォルダ名を変えた（戻した）・重なった作品を消したあと、目録と記録を直す（調べ直さなくても、ライブラリが今のパスで出るように）。
#   $Moves: @(古いパス, 新しいパス) の並び（変えた順）。$Removed: @(消したパス, 残したパス) の並び。
#   $Rescan: 大きさとセーブを数え直すパス（消すときに、セーブを残すほうへ写したもの）
# 目録がまだなければ何もしない。失敗しても元の処理（名前の変更・削除）は止めず、ログにだけ書く
function Update-LibraryAfterChanges($Moves = @(), $Removed = @(), [string[]]$Rescan = @()) {
  try {
    if (-not (Test-Path -LiteralPath $LibraryPath)) { return }
    $cat = Read-LibraryCatalog $LibraryPath
    $notes = Read-LibraryNotes $LibraryNotesPath
    $moved = Move-LibraryPaths $cat $notes $Moves
    $removed = Remove-LibraryPaths $cat $notes $Removed
    $scan = @(@($cat.Items) | Where-Object { $p = [string]$_.Path; @($Rescan | Where-Object { $_ -and ([string]$_).TrimEnd('\') -ieq $p }).Count })
    if ($scan.Count) { Set-LibraryScans $scan (Get-ItemScansMany @($scan | ForEach-Object Path)) }
    # 記録が先（ディスクはもう新しい名前なので、目録を書けなくても、集め直せば記録の鍵と合う）
    if ($moved -or $removed) { Save-LibraryNotes $LibraryNotesPath $notes }
    if ($moved -or $removed -or $scan.Count) { Save-LibraryCatalog $LibraryPath $cat }
  } catch {
    Write-OwnedLog $DataDir ("ライブラリの目録を直せませんでした（「調べ直す」で直ります）`n" + (Format-ErrorDetail $_))
  }
}

# ---------- 一覧 ----------

Register-Route 'GET' '/api/library' {
  param($Req)
  $cat = Read-LibraryCatalog $LibraryPath
  # 所持チェックの外で消した作品は、集め直さなくても一覧から外す（ゲームフォルダごと見つからないときは残す）
  try {
    if ((Remove-LibraryGone $cat @((Get-OwnedSettings).gameDirs)) -gt 0) { Save-LibraryCatalog $LibraryPath $cat }
  } catch {
    Write-OwnedLog $DataDir ("見つからない作品を目録から外せませんでした`n" + (Format-ErrorDetail $_))
  }
  $st = Read-WebStateNow $StatePath
  $as = $null
  if ($st.ReceivedAt -and @($st.Head).Count) { try { $as = Get-ASInfo $st } catch { $as = $null } }
  [ordered]@{
    scannedAt = $cat.ScannedAt; missingDirs = @($cat.MissingDirs); unreadableDirs = @($cat.UnreadableDirs); asReceivedAt = $st.ReceivedAt
    marks = @($script:LibraryMarks.Keys | ForEach-Object { [ordered]@{ value = $_; label = $script:LibraryMarks[$_] } })
    items = @(Get-LibraryDtos $cat.Items $as (Read-LibraryNotes $LibraryNotesPath) (Read-CoverIndex $CoverDir) $script:PlaySessions)
  }
}

# メニューに出す数。updates: 新しい版があって、まだ直していない作品 / playing: 遊んでいる作品。
# 画面がページを移るたびと 30 秒ごとに聞くので、軽いものだけ（AS の結果は Get-ASInfo が使い回す）
Register-Route 'GET' '/api/nav' {
  param($Req)
  $updates = 0
  try { $updates = @(Get-UpdateDtos (Read-WebStateNow $StatePath) | Where-Object { -not $_.fixed }).Count } catch { }
  @{ updates = $updates; playing = $(if ($script:PlaySessions) { $script:PlaySessions.Count } else { 0 }) }
}

# 目録の中の作品（パスで探す。大文字小文字は問わない）。なければ $null
function Find-LibraryItem([string]$Path) {
  $p = ([string]$Path).TrimEnd('\')
  @((Read-LibraryCatalog $LibraryPath).Items | Where-Object { $_.Path.TrimEnd('\') -eq $p })[0]
}

# ---------- 印とメモ ----------

Register-Route 'PUT' '/api/library/note' {
  param($Req)
  $key = [string]$Req.Body.key
  $known = @{}
  foreach ($it in @((Read-LibraryCatalog $LibraryPath).Items)) { $known[(Get-LibraryKey $it.Code $it.Path)] = $true }
  if (-not $key -or -not $known.ContainsKey($key)) { throw 'その作品はライブラリにありません。集め直してください。' }
  $notes = Read-LibraryNotes $LibraryNotesPath
  Set-LibraryNote $notes $key ([string]$Req.Body.mark) ([string]$Req.Body.memo)
  Save-LibraryNotes $LibraryNotesPath $notes
  @{ ok = $true }
}

# ---------- 起動 ----------
# 起動するのは、作品の中でサーバーが見つけた exe だけ（画面から任意のパスは起動させない）。
# 2 つ以上あって決まらなければ choose で一覧を返し、画面で選んだものを覚える

Register-Route 'POST' '/api/library/launch' {
  param($Req)
  $path = [string]$Req.Body.path
  if (-not (Test-PathUnderDirs $path @((Get-OwnedSettings).gameDirs))) { throw 'ゲームフォルダの中の作品だけ起動できます。' }
  if (-not [IO.Directory]::Exists($path)) { throw 'フォルダの作品だけ起動できます（アーカイブは展開してから）。' }
  $it = Find-LibraryItem $path
  $key = Get-LibraryKey $(if ($it) { $it.Code } else { '' }) $path
  $notes = Read-LibraryNotes $LibraryNotesPath
  $saved = if ($notes.ContainsKey($key)) { [string]$notes[$key].exe } else { '' }
  $chosen = [string]$Req.Body.exe
  $t = Resolve-LaunchTarget $path $chosen $saved
  if (-not $t.File) { return [ordered]@{ launched = $false; choose = @($t.Choose) } }
  $proc = $null
  if ($FakeLaunch) {
    Add-Content -LiteralPath (Join-Path $DataDir 'fake-launch.txt') -Value $t.File -Encoding UTF8
    if ($FakePlaySeconds -gt 0) {
      # テスト用：ランチャー型のゲームの代わり。powershell（ランチャー）が ping（FakePlaySeconds 秒ほど動く）を起動してすぐ終わる
      $psi = New-Object Diagnostics.ProcessStartInfo 'powershell.exe'
      $psi.Arguments = "-NoProfile -Command `"Start-Process ping.exe -ArgumentList '-n','$($FakePlaySeconds + 1)','127.0.0.1' -WindowStyle Hidden`""
      $psi.UseShellExecute = $false
      $psi.CreateNoWindow = $true
      $proc = [Diagnostics.Process]::Start($psi)
    }
  } else {
    # Start-Process は [ ] をワイルドカードとして読むことがある（フォルダ名に [RJ…] が多い）ので、パスをそのまま渡す
    $psi = New-Object Diagnostics.ProcessStartInfo $t.File
    $psi.WorkingDirectory = $t.Dir
    $psi.UseShellExecute = $true
    $proc = [Diagnostics.Process]::Start($psi)
  }
  # 遊んだ時間を数え始める。起動したプロセスが分からなくても、作品のフォルダの中の exe で見る
  if (-not $FakeLaunch -or $proc) {
    $procId = 0; $created = [datetime]::MinValue
    if ($proc) {
      try { $procId = $proc.Id } catch { }
      try { $created = $proc.StartTime } catch { }   # すぐ終わったときなどは取れない
    }
    Add-PlaySession $script:PlaySessions $key $path $procId $created (Get-Date)
  }
  if ($chosen -and $t.Rel -ne $saved) { Set-LibraryExe $notes $key $t.Rel; Save-LibraryNotes $LibraryNotesPath $notes }
  [ordered]@{ launched = $true; exe = $t.Rel }
}

# ---------- 表紙（裏の処理） ----------

$script:LibraryCoversBody = {
  param($Job, $A)
  $Job.Message = 'お店から表紙を取っています…'
  $ft = $null; $fb = $null; $fs = $null; $gap = 800
  if ($null -ne $A.FakeInfo) {
    # テスト用：作品情報は fake-dlsite.json の info、お店の作品は Steam だけ表紙あり、画像は小さな JPEG の頭だけ
    $info = [string]$A.FakeInfo
    $ft = { param($u) $info }.GetNewClosure()
    $fb = { param($u, $ref) @{ Bytes = [byte[]](0xFF, 0xD8, 0xFF, 0xE0, 0, 0); Type = 'image/jpeg' } }
    $fs = { param($c) if ($c -like 'Steam *') { @{ Title = ''; Image = 'https://shared.akamai.steamstatic.com/x/header.jpg'; Referer = '' } } else { @{ Title = ''; Image = ''; Referer = '' } } }
    $gap = 0
  }
  $r = Update-Covers $A.Codes $A.Dir $ft $fb $gap $Job $fs
  if ($Job.CancelRequested) { throw 'cancelled' }
  [ordered]@{ got = $r.Got; missing = $r.Missing; failed = $r.Failed; error = $r.Error }
}

Register-Route 'POST' '/api/library/covers' {
  param($Req)
  $codes = @((Read-LibraryCatalog $LibraryPath).Items | ForEach-Object { Get-LibraryCoverKey $_ } | Where-Object { $_ } | Select-Object -Unique)
  if (-not $codes.Count) { throw '表紙を取れる作品（RJ番号か、Steam などお店の番号のわかる作品）がありません。先に「集め直す」を押してください。' }
  $fakeInfo = $null
  if ($FakeDLsite) {
    $o = Get-Content -LiteralPath $FakeDLsitePath -Raw -Encoding UTF8 | ConvertFrom-Json
    $fakeInfo = if ($o.info) { ConvertTo-Json -InputObject $o.info -Depth 5 -Compress } else { '{}' }
  }
  $id = Start-OwnedJob $JobHost 'library-covers' $script:LibraryCoversBody @{ Codes = $codes; Dir = $CoverDir; FakeInfo = $fakeInfo }
  @{ id = $id }
}
