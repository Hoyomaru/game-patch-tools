# owned-web-tools.ps1 — 所持チェック（Web の画面）の道順のうち、段階 3 の仕事（フォルダ名・重なった作品・まとめて追加・まとめる・バックアップ）。
# owned-web.ps1 から、owned-web-routes.ps1 のあとに読み込まれます（Get-OwnedSettings・照らし合わせの $script:Check などを使います）。

$SearchCachePath = Join-Path $DataDir 'dlsite-search-cache.json'
$FakeDLsitePath = Join-Path $DataDir 'fake-dlsite.json'

# テスト用：DLsite の検索と作品名を fake-dlsite.json の答えにする（{ search: { 言葉: [ {code,title} ] | 'fail' }, titles: { 番号: 作品名 } }）
function Read-FakeDLsite {
  if (-not $FakeDLsite) { return $null }
  $o = Get-Content -LiteralPath $FakeDLsitePath -Raw -Encoding UTF8 | ConvertFrom-Json
  $search = @{}; $titles = @{}
  if ($o.search) { foreach ($p in $o.search.PSObject.Properties) { $search[$p.Name] = $p.Value } }
  if ($o.titles) { foreach ($p in $o.titles.PSObject.Properties) { $titles[$p.Name] = [string]$p.Value } }
  @{ Search = $search; Titles = $titles }
}

# ---------- フォルダ名をそろえる ----------

$RenameStateText = @{
  ok = '変えられる'; multi = '複数の作品に当たる'; notitle = '作品名が取れなかった'; exists = '同じ名前がもうある'
  nocode = 'RJ番号が決まっていない'; dupcode = '複数のフォルダに同じ番号'; pending = '作品名を取っていない'; skip = '変えない'
}
$RenameClueText = @{
  bookmark = 'ブックマークと一致'; inside = '中に書いてある'; 'search-exact' = 'DLsite で検索（一致）'
  search = 'DLsite で検索（候補）'; manual = '自分で入れた'; store = 'お店の URL'; '' = '見つからなかった'
}
$script:Rename = @{ Targets = @(); Titles = @{}; Collected = $false; Gen = '' }

# 一覧の世代：集め直す・名前を変える・消すたびに変わる。古い一覧のまま（行の番号がずれたまま）操作されないよう、画面はこれを送り返す
function New-Gen { [guid]::NewGuid().ToString('N').Substring(0, 12) }
function Assert-Gen([string]$Sent, [string]$Current) {
  if (-not $Sent -or $Sent -ne $Current) { throw '一覧が古くなっています（ほかの操作で変わりました）。画面を開き直すか、集め直してから、もう一度選んでください。' }
}
function Assert-NotBusy { if (Test-JobBusy $JobHost) { throw 'ほかの処理が動いています。終わるのを待ってください。' } }

function Get-RenameCodeLabel([string]$Code, [string]$Title) {
  if ($Code -match '^Manual:') { return ('（自分で入れた）' + ("$(Get-CodePrefix $Code) $(Get-ManualTitle $Code)").Trim()) }
  if ($Title) { return "$Code $Title" }
  return $Code
}

function Get-RenameDto {
  $n = @($script:Rename.Targets).Count
  $rows = @(for ($i = 0; $i -lt $n; $i++) {
    $t = $script:Rename.Targets[$i]
    $choices = @(@($t.Choices) | Where-Object { $_ } | ForEach-Object { [ordered]@{ code = [string]$_.Code; label = (Get-RenameCodeLabel ([string]$_.Code) ([string]$_.Title)) } })
    if ($t.Code -and -not @($choices | Where-Object { $_.code -eq $t.Code }).Count) {
      $choices = @([ordered]@{ code = [string]$t.Code; label = (Get-RenameCodeLabel ([string]$t.Code) ([string]$script:Rename.Titles[$t.Code])) }) + $choices
    }
    $canEdit = ($t.State -ne 'multi' -and $t.Clue -ne 'bookmark')
    # 自分で調べるときの手がかり（集めたときに作ったもの）。番号を変えられる行だけ
    $words = @()
    if ($canEdit) { $words = @(@($t.Words) | Where-Object { $_ } | ForEach-Object { [ordered]@{ kind = [string]$_.Kind; text = [string]$_.Text; term = [string]$_.Term } }) }
    [ordered]@{
      id = $i; oldName = $t.OldName; path = $t.Path; isArchive = [bool]$t.IsArchive; code = [string]$t.Code
      codeLabel = $(if ($t.Code) { Get-RenameCodeLabel ([string]$t.Code) ([string]$script:Rename.Titles[$t.Code]) } else { '' })
      choices = $choices; newName = [string]$t.NewName; clue = [string]$t.Clue; clueText = $RenameClueText[[string]$t.Clue]
      how = [string]$t.How; state = [string]$t.State; stateText = $RenameStateText[[string]$t.State]; auto = [bool]$t.Auto
      canEditCode = $canEdit; words = $words
    }
  })
  $logs = @()
  if (Test-Path -LiteralPath $RenameLogDir) {
    $logs = @(Get-ChildItem -LiteralPath $RenameLogDir -Filter 'rename-*.json' -File | Where-Object { $_.Name -notlike '*.links.json' } |
      Sort-Object LastWriteTime -Descending | ForEach-Object {
        $n = 0
        try { $n = @((Get-Content -LiteralPath $_.FullName -Raw -Encoding UTF8 | ConvertFrom-Json).entries | Where-Object done).Count } catch { }
        [ordered]@{ name = $_.Name; path = $_.FullName; at = $_.LastWriteTime.ToString('s'); count = $n }
      })
  }
  [ordered]@{ collected = [bool]$script:Rename.Collected; gen = $script:Rename.Gen; rows = $rows; logs = $logs }
}

function Get-RenameSearchTerms {
  $cache = Read-SearchCache $SearchCachePath
  @(@($script:Rename.Targets) | Where-Object { $_.State -eq 'nocode' -and $_.Term } | ForEach-Object Term | Select-Object -Unique | Where-Object { Test-SearchNeeded $cache $_ })
}
function Get-RenameNeedTitles {
  @(@($script:Rename.Targets) | Where-Object { $_.State -in 'pending', 'notitle' } | ForEach-Object Code | Where-Object { $_ -and -not $script:Rename.Titles.ContainsKey($_) } | Select-Object -Unique)
}

$script:RenameCollectBody = {
  param($Job, $A)
  if ($A.Cands) { $cands = $A.Cands }
  else { $Job.Message = 'ゲームフォルダを調べています…'; $cands = Get-GameCandidates $A.GameDirs $A.Depth }
  if ($Job.CancelRequested) { throw 'cancelled' }
  $Job.Message = '名前を変えるフォルダを集めています…'
  $links = Read-OwnedLinks $A.LinksPath
  $wish = @(Get-OwnedWishlist $A.Sources $A.Folder $A.BackupDir)
  $known = @(Get-RenameTargets $wish $cands $A.Threshold $links $A.GameDirs)
  $excl = @(@($A.Exclude) + @($known | ForEach-Object Path) + @(Get-RenamedPaths $A.LogDir))
  $Job.Message = 'ブックマークにない作品を調べています…'
  $unknown = @(Get-UnknownTargets $cands $excl $A.GameDirs { param($i, $n) $Job.Done = $i; $Job.Total = $n })
  @{ Targets = @($known + $unknown) }
}

Register-Route 'POST' '/api/rename/collect' {
  param($Req)
  $s = Get-OwnedSettings
  if (-not @($s.gameDirs).Count) { throw '設定で「ゲームフォルダ」を足してください。' }
  $key = Get-CandKey $s
  $excl = @(@($script:Check.Results) | Where-Object { $_ -and $_.Status -in 'owned', 'maybe' -and $_.MatchPath } | ForEach-Object MatchPath)
  $id = Start-OwnedJob $JobHost 'rename-collect' $script:RenameCollectBody @{
    Sources = @($s.sources); Folder = $s.bookmarkFolder; GameDirs = @($s.gameDirs); Depth = $s.depth; Threshold = $s.threshold
    LinksPath = $LinksPath; BackupDir = $BackupDir; LogDir = $RenameLogDir; Exclude = $excl
    Cands = $(if ($script:Check.Cands -and $script:Check.CandKey -eq $key) { $script:Check.Cands } else { $null })
  }
  @{ id = $id }
}

$script:JobFinishers['rename-collect'] = {
  param($Result)
  $script:Rename.Targets = @($Result.Targets | Where-Object { $_ })
  $script:Rename.Collected = $true
  $script:Rename.Gen = New-Gen
  Set-SearchResults $script:Rename.Targets (Read-SearchCache $SearchCachePath)
  Update-TargetStates $script:Rename.Targets $script:Rename.Titles
  [ordered]@{ count = @($script:Rename.Targets).Count; searchTerms = @(Get-RenameSearchTerms).Count; needTitles = @(Get-RenameNeedTitles).Count }
}

# 言葉を 1 件ずつ検索する。1 件ごとに 800 ミリ秒あけ、つながらないことが 3 回続いたら止める
$script:RenameSearchBody = {
  param($Job, $A)
  $results = @{}; $n = 0; $failRun = 0; $gaveUp = $false
  $Job.Total = @($A.Terms).Count
  foreach ($term in @($A.Terms)) {
    if ($Job.CancelRequested) { break }
    $Job.Message = 'DLsite で検索しています…（止めても、そこまでの結果は使えます）'; $Job.Done = $n
    $fetch = $null
    if ($A.Fake) {
      $ans = $A.Fake.Search[$term]
      $fetch = {
        param($urls)
        foreach ($u in $urls) {
          if ($ans -eq 'fail' -or $null -eq $ans) { if ($ans -eq 'fail') { $null } else { '{"search_result":""}' }; continue }
          $html = (@($ans) | ForEach-Object { "<dd class=`"work_name`"><a href=`"https://www.dlsite.com/maniax/work/=/product_id/$($_.code).html`" title=`"$($_.title)`">x</a></dd>" }) -join ''
          ConvertTo-Json -InputObject @{ search_result = $html } -Compress
        }
      }.GetNewClosure()
    }
    $r = Search-DLsiteWithFallback $term 10 $null $fetch $(if ($A.Fake) { 0 } else { 800 })
    $results[$term] = [pscustomobject]@{ Ok = $r.Ok; At = (Get-Date -Format 'yyyy-MM-dd'); Hits = @($r.Hits); V = 2 }
    $n++; $Job.Done = $n
    if ($r.Ok) { $failRun = 0 } else { $failRun++; if ($failRun -ge 3) { $gaveUp = $true; break } }
    if (-not $A.Fake) { for ($i = 0; $i -lt 8 -and -not $Job.CancelRequested; $i++) { Start-Sleep -Milliseconds 100 } }
  }
  @{ Results = $results; Searched = $n; GaveUp = $gaveUp }
}

Register-Route 'POST' '/api/rename/search' {
  param($Req)
  if (-not $script:Rename.Collected) { throw '先に「対象を集める」を押してください。' }
  $terms = @(Get-RenameSearchTerms)
  $id = Start-OwnedJob $JobHost 'rename-search' $script:RenameSearchBody @{ Terms = $terms; Fake = (Read-FakeDLsite) }
  @{ id = $id; terms = $terms.Count }
}

$script:JobFinishers['rename-search'] = {
  param($Result)
  $cache = Read-SearchCache $SearchCachePath
  foreach ($k in $Result.Results.Keys) { $cache[$k] = $Result.Results[$k] }
  try { Save-SearchCache $SearchCachePath $cache } catch { }
  Set-SearchResults $script:Rename.Targets $cache
  Update-TargetStates $script:Rename.Targets $script:Rename.Titles
  [ordered]@{ searched = [int]$Result.Searched; gaveUp = [bool]$Result.GaveUp; needTitles = @(Get-RenameNeedTitles).Count }
}

# 正式な作品名を取る（送るのは番号だけ）。$A.Fake があれば、その答え
$script:RenameTitlesBody = {
  param($Job, $A)
  $Job.Message = '作品名を取っています…（送るのは番号だけ）'
  if ($A.Fake) { $t = @{}; foreach ($c in @($A.Codes)) { if ($A.Fake.Titles[$c]) { $t[$c] = $A.Fake.Titles[$c] } }; return @{ Titles = $t; Codes = @($A.Codes) } }
  @{ Titles = (Get-StoreTitles @($A.Codes)); Codes = @($A.Codes) }
}

# code を送ると、その番号だけ取る（一覧で番号を入れたとき）。ほかの番号は、送ってよいと言われていないので送らない
Register-Route 'POST' '/api/rename/titles' {
  param($Req)
  if (-not $script:Rename.Collected) { throw '先に「対象を集める」を押してください。' }
  $one = $(if ($Req.Body) { ([string]$Req.Body.code).Trim() } else { '' })
  if ($one) {
    $codes = @()
    if (-not $script:Rename.Titles.ContainsKey($one) -and @(@($script:Rename.Targets) | Where-Object { $_ -and $_.Code -eq $one }).Count) { $codes = @($one) }
  } else { $codes = @(Get-RenameNeedTitles) }
  $id = Start-OwnedJob $JobHost 'rename-titles' $script:RenameTitlesBody @{ Codes = $codes; Fake = (Read-FakeDLsite) }
  @{ id = $id }
}

$script:JobFinishers['rename-titles'] = {
  param($Result)
  foreach ($k in $Result.Titles.Keys) { $script:Rename.Titles[$k] = $Result.Titles[$k] }
  Update-TargetStates $script:Rename.Targets $script:Rename.Titles
  # 取れなかった数は、頼んだ番号のうちで数える（一覧のほかの「作品名を取っていない」行は数えない）
  [ordered]@{ fetched = @($Result.Titles.Keys).Count; failed = @(@($Result.Codes) | Where-Object { $_ -and -not $script:Rename.Titles.ContainsKey($_) }).Count }
}

Register-Route 'GET' '/api/rename' { param($Req) Get-RenameDto }

function Get-RenameTarget($Id) {
  $i = 0
  if (-not [int]::TryParse([string]$Id, [ref]$i) -or $i -lt 0 -or $i -ge @($script:Rename.Targets).Count) { throw 'その行はもうありません。「対象を集める」からやり直してください。' }
  $t = $script:Rename.Targets[$i]
  if ($t.State -eq 'multi' -or $t.Clue -eq 'bookmark') { throw 'この行の番号は変えられません。' }
  return $t
}

Register-Route 'POST' '/api/rename/{id}/code' {
  param($Req)
  Assert-Gen ([string]$Req.Body.gen) $script:Rename.Gen
  $t = Get-RenameTarget $Req.Params.id
  $clue = $t.Clue
  if (-not (Set-TargetCode $t ([string]$Req.Body.text))) { throw 'RJ番号（RJ01234567 など）か、DLsite・Steam・FANZA・BOOTH・Getchu・DiGiket の作品ページの URL を入れてください。ほかのお店の作品は、作品名を入れてください。' }
  $t.Clue = $(if ($clue -eq 'inside') { 'inside' } elseif (Test-StoreCode $t.Code) { 'store' } else { 'search' })
  Update-TargetStates $script:Rename.Targets $script:Rename.Titles
  # 作品名はここで取らない（お店が遅いと最長 30 秒、画面全体が止まるため）。
  # fetchTitle のときは、画面が続けて /api/rename/titles に code を送り、裏の処理で取る（進み具合と「やめる」が出る）
  $fetch = -not $script:Rename.Titles.ContainsKey($t.Code)
  $isStore = [bool](Test-StoreCode $t.Code)
  $needTitle = $isStore -and -not $fetch -and -not $script:Rename.Titles[$t.Code]
  @{
    needTitle = $needTitle; fetchTitle = $fetch; code = [string]$t.Code
    store = $(if ($isStore) { [string]$t.Code } else { '' }); list = (Get-RenameDto)
  }
}

Register-Route 'POST' '/api/rename/{id}/manual' {
  param($Req)
  Assert-Gen ([string]$Req.Body.gen) $script:Rename.Gen
  $t = Get-RenameTarget $Req.Params.id
  $title = ([string]$Req.Body.title).Trim()
  if (-not $title) { throw '作品名を入れてください。' }
  $code = Set-TargetManual $t ([string]$Req.Body.store) $title
  $script:Rename.Titles[$code] = $title
  Update-TargetStates $script:Rename.Targets $script:Rename.Titles
  @{ list = (Get-RenameDto) }
}

Register-Route 'POST' '/api/rename/apply' {
  param($Req)
  Assert-Gen ([string]$Req.Body.gen) $script:Rename.Gen
  Assert-NotBusy
  $ids = ConvertTo-StrictIntList $Req.Body.ids 'ids'
  if (-not $ids.Count) { throw '名前を変えるフォルダにチェックを入れてください。' }
  $all = @($script:Rename.Targets)
  Assert-NotPlaying @(foreach ($i in $ids) { if ($i -ge 0 -and $i -lt $all.Count) { [string]$all[$i].Path } }) '名前を変えてください'
  for ($i = 0; $i -lt $all.Count; $i++) {
    if ($all[$i].State -eq 'ok' -and $ids -notcontains $i) { $all[$i].State = 'skip' }
  }
  # 名前が変わったもの（新しい名前があり、元の名前がない）
  $isMoved = { param($t) $t.NewPath -and (Test-Path -LiteralPath $t.NewPath) -and -not (Test-Path -LiteralPath $t.Path) }
  $r = $null
  try {
    $links = Read-OwnedLinks $LinksPath
    $r = Invoke-FolderRename $script:Rename.Targets $RenameLogDir $links $LinksPath
  } finally {
    # 途中で失敗しても、選ばなかった行（skip）を残さない（残すとチェックを入れられなくなる）。
    # 変わったものはライブラリの目録に伝え、一覧から外す（もう一度集め直せば、残りが出る）
    # （if の式で代入すると、1 件だけのとき @(古い, 新しい) がほどけて 2 件に見えるので、別々に代入する）
    if ($r) { $moves = @($r.Moves) }
    else { $moves = @($all | Where-Object { & $isMoved $_ } | ForEach-Object { , @([string]$_.Path, [string]$_.NewPath) }) }
    if ($moves.Count) { Update-LibraryAfterChanges -Moves $moves }
    Clear-CheckCandidates
    $script:Rename.Targets = @($all | Where-Object { $_.State -notin 'done' -and -not (& $isMoved $_) })
    foreach ($t in @($script:Rename.Targets)) { if ($t.State -eq 'skip') { $t.State = 'pending' } }
    Update-TargetStates $script:Rename.Targets $script:Rename.Titles
    $script:Rename.Gen = New-Gen
  }
  [ordered]@{
    done = [int]$r.Done; log = [string]$r.Log
    failed = @(@($r.Failed) | ForEach-Object { [ordered]@{ oldName = [string]$_.OldName; reason = [string]$_.Reason } })
  }
}

Register-Route 'POST' '/api/rename/undo' {
  param($Req)
  Assert-NotBusy
  $r = Invoke-RenameUndo ([string]$Req.Body.log)
  Clear-CheckCandidates
  $r
}

# ---------- 重なった作品 ----------
# 組はサーバーのメモリに持つ。品の id は「組の番号-品の番号」

$script:Dedupe = @{ Groups = @(); Collected = $false; Gen = '' }

$script:DedupeCollectBody = {
  param($Job, $A)
  if ($A.Cands) { $cands = $A.Cands }
  else { $Job.Message = 'ゲームフォルダを調べています…'; $cands = Get-GameCandidates $A.GameDirs $A.Depth }
  if ($Job.CancelRequested) { throw 'cancelled' }
  $Job.Message = '重なった作品を探しています…'
  $items = @(Remove-LinkedUnits @(Get-WorkUnits $cands $A.GameDirs) $A.GameDirs | ForEach-Object { New-DedupeItem $_.Path $_.IsArchive })
  $groups = @(Get-DuplicateGroups $items)
  foreach ($g in $groups) { Set-DefaultKeep $g }
  $all = @($groups | ForEach-Object { $_.Items })
  if ($all.Count) {
    $Job.Message = "大きさとセーブを数えています…（$($all.Count) 件）"
    Set-DedupeScans $groups
  }
  @{ Groups = $groups }
}

Register-Route 'POST' '/api/dedupe/collect' {
  param($Req)
  $s = Get-OwnedSettings
  if (-not @($s.gameDirs).Count) { throw '設定で「ゲームフォルダ」を足してください。' }
  $key = Get-CandKey $s
  $id = Start-OwnedJob $JobHost 'dedupe-collect' $script:DedupeCollectBody @{
    GameDirs = @($s.gameDirs); Depth = $s.depth
    Cands = $(if ($script:Check.Cands -and $script:Check.CandKey -eq $key) { $script:Check.Cands } else { $null })
  }
  @{ id = $id }
}

$script:JobFinishers['dedupe-collect'] = {
  param($Result)
  $script:Dedupe.Groups = @($Result.Groups | Where-Object { $_ })
  $script:Dedupe.Collected = $true
  $script:Dedupe.Gen = New-Gen
  [ordered]@{ groups = @($script:Dedupe.Groups).Count }
}

Register-Route 'GET' '/api/dedupe' {
  param($Req)
  $code = ([string]$Req.Query['code']).Trim().ToUpperInvariant()
  $n = @($script:Dedupe.Groups).Count
  $groups = @(for ($g = 0; $g -lt $n; $g++) {
    $grp = $script:Dedupe.Groups[$g]
    $items = @($grp.Items)
    if ($code -and -not @($items | Where-Object { $_.Code -eq $code }).Count) { continue }
    [ordered]@{
      id = $g; key = [string]$grp.Key; how = [string]$grp.How
      items = @(for ($i = 0; $i -lt $items.Count; $i++) {
        $it = $items[$i]
        [ordered]@{
          id = "$g-$i"; name = $it.Name; path = $it.Path; version = [string]$it.Version; size = [long]$it.Size
          canRecycle = [bool]$it.CanRecycle; delete = [bool]$it.Delete; isArchive = [bool]$it.IsArchive
          saves = $(if ($it.Saves) { [ordered]@{ count = [int]$it.Saves.Count; bytes = [long]$it.Saves.Bytes; latest = $it.Saves.Latest.ToString('s'); tooBig = [bool]$it.Saves.TooBig } } else { $null })
          how = $(if ($grp.How -eq 'code' -and $it.Code) { '番号が一致' } else { '作品名が一致' })
        }
      })
    }
  })
  [ordered]@{ collected = [bool]$script:Dedupe.Collected; gen = $script:Dedupe.Gen; groups = $groups }
}

Register-Route 'POST' '/api/dedupe/delete' {
  param($Req)
  Assert-Gen ([string]$Req.Body.gen) $script:Dedupe.Gen
  Assert-NotBusy
  $ids = @($Req.Body.deletes | ForEach-Object { [string]$_ })
  if (-not $ids.Count) { throw '消すものにチェックを入れてください。' }
  $hardOk = [string]$Req.Body.hard -eq 'yes'
  # セーブ：'copy'（退避して、残すほうへ写す。省略したとき）か 'backup'（退避だけ）。どちらでも退避はする
  $saveMode = if ([string]$Req.Body.saves -eq 'backup') { 'backup' } else { 'copy' }
  $touched = New-Object System.Collections.Generic.List[object]
  $n = @($script:Dedupe.Groups).Count
  for ($g = 0; $g -lt $n; $g++) {
    $grp = $script:Dedupe.Groups[$g]
    $items = @($grp.Items)
    $sel = @(for ($i = 0; $i -lt $items.Count; $i++) { if ($ids -contains "$g-$i" -and ($hardOk -or $items[$i].CanRecycle)) { $i } })
    if ($sel.Count -ge $items.Count) { throw "「$($grp.Key)」の組の全部が選ばれています。組の中で 1 つは残します。" }
    for ($i = 0; $i -lt $items.Count; $i++) { $items[$i].Delete = ($sel -contains $i) }
    if ($sel.Count) { $touched.Add($grp) }
  }
  if (-not $touched.Count) { throw '消すものがありません（ごみ箱が使えないものを消さないことにしたときは、ほかのものにチェックを入れてください）。' }
  # 消すもの（セーブを写すときは、写し先の残すほうも）を遊んでいる途中なら断る
  Assert-NotPlaying @(foreach ($grp in $touched) { foreach ($it in @($grp.Items)) { if ($it.Delete -or $saveMode -eq 'copy') { [string]$it.Path } } }) '消してください'
  $id = Start-OwnedJob $JobHost 'dedupe-delete' {
    param($Job, $A)
    $Job.Message = '消しています…'
    $remover = if ($A.NoRecycle) { { param([string]$Path, [bool]$IsArchive, [bool]$Recycle) Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop } } else { $null }
    $links = Read-OwnedLinks $A.LinksPath
    Invoke-DedupeDelete $A.Groups $A.LogDir $links $A.LinksPath $remover $A.SaveMode $A.SaveBackupDir
  } @{ Groups = $touched.ToArray(); LogDir = $RenameLogDir; LinksPath = $LinksPath; NoRecycle = [bool]$NoRecycle; SaveMode = $saveMode; SaveBackupDir = $SaveBackupDir }
  @{ id = $id }
}

$script:JobFinishers['dedupe-delete'] = {
  param($Result)
  # 消えたものを組から外し、2 つ未満になった組は外す
  foreach ($grp in @($script:Dedupe.Groups)) {
    $grp.Items = @(@($grp.Items) | Where-Object { Test-Path -LiteralPath $_.Path })
    foreach ($it in @($grp.Items)) { $it.Delete = $false }
  }
  $script:Dedupe.Groups = @(@($script:Dedupe.Groups) | Where-Object { @($_.Items).Count -ge 2 })
  $script:Dedupe.Gen = New-Gen
  Clear-CheckCandidates
  # ライブラリの目録からも外し、記録を残したほうへまとめる。セーブを写した残すほうは数え直す
  if ($Result.Log -and (Test-Path -LiteralPath $Result.Log)) {
    try {
      $done = @(@((Get-Content -LiteralPath $Result.Log -Raw -Encoding UTF8 | ConvertFrom-Json).entries) | Where-Object { $_.done })
      $removed = @($done | ForEach-Object { , @([string]$_.path, [string]$_.kept) })
      $rescan = @($done | Where-Object { [int]$_.savesCopied -gt 0 } | ForEach-Object { [string]$_.kept } | Select-Object -Unique)
      if ($removed.Count) { Update-LibraryAfterChanges -Removed $removed -Rescan $rescan }
    } catch { Write-OwnedLog $DataDir ("消した記録を読めませんでした（ライブラリは「調べ直す」で直ります）`n" + (Format-ErrorDetail $_)) }
  }
  [ordered]@{
    done = [int]$Result.Done; freed = [long]$Result.Freed; log = [string]$Result.Log
    failed = @(@($Result.Failed) | ForEach-Object { [ordered]@{ name = [string]$_.Name; reason = [string]$_.Reason } })
    savesBackedUp = [int]$Result.SavesBackedUp; savesCopied = [int]$Result.SavesCopied
    saveBackupDir = [string]$Result.SaveBackupDir; saveNotes = @(@($Result.SaveNotes) | ForEach-Object { [string]$_ })
  }
}

# 退避したセーブのフォルダを開く。dir（今回の退避先）を渡すとそこを、なければ save-backups を開く
Register-Route 'POST' '/api/save-backups/open-folder' {
  param($Req)
  $dir = [string]$Req.Body.dir
  if ($dir) {
    if (-not (Test-PathUnderDirs $dir @($SaveBackupDir))) { throw 'セーブの退避先の中だけ開けます。' }
    if (-not (Test-Path -LiteralPath $dir -PathType Container)) { throw "見つかりません: $dir" }
  } else {
    New-Item -ItemType Directory -Force $SaveBackupDir | Out-Null
    $dir = $SaveBackupDir
  }
  Start-Process explorer.exe "`"$dir`""
  @{ ok = $true }
}

# ---------- ブックマークを書き換える（まとめて追加・まとめる・バックアップから戻す） ----------

# 書き込み先：気になるリストの Bookmarks ファイルが 1 つならそれ、複数なら $Target（その中にあるもの）
function Resolve-BookmarkTarget([string]$Target) {
  $files = @(Get-BookmarkSources (Get-OwnedSettings))
  if (-not $files.Count) { throw '気になるリストに、ブラウザ（Chrome / Edge）のブックマークを足してください。' }
  if ($Target) {
    $hit = @($files | Where-Object { $_ -ieq $Target })
    if (-not $hit.Count) { throw 'その書き込み先は、気になるリストのブックマークではありません。' }
    return $hit[0]
  }
  if ($files.Count -eq 1) { return $files[0] }
  throw 'ブックマークが複数あるので、書き込み先を選んでください。'
}

# 1 つのファイルへの書き換え。消すと同じ決まり。$EdgeUrls は拡張機能に渡す URL、$Direct は直接書き換える処理（@{ Count; Backup } を返す）
function Invoke-BookmarkWrite([string]$File, [string]$Folder, [string[]]$EdgeUrls, [scriptblock]$Direct) {
  $s = Get-OwnedSettings
  $edgeProfile = Get-EdgeProfileDir $File
  if ($edgeProfile) {
    if (-not $s.extensionReady) { return [ordered]@{ kind = 'needExtension'; file = $File; extensionDir = $ExtensionDir } }
    return (New-BookmarkOp $File $edgeProfile $EdgeUrls $Folder)
  }
  if (Test-BookmarksSynced $File) { return [ordered]@{ kind = 'skipped'; file = $File; reason = $SyncedOtherBrowserMsg } }
  $running = if ($SkipBrowserCheck) { @() } else { @(Get-RunningBrowser $File) }
  if ($running.Count) { return [ordered]@{ kind = 'browserRunning'; file = $File; browsers = $running } }
  $r = & $Direct
  [ordered]@{ kind = 'done'; file = $File; count = [int]$r.Count; backup = [string]$r.Backup }
}

$script:Plans = @{}   # 下見の id → @{ Kind; File; Folder; Items / Codes / Sub }

# --- まとめて追加 ---

$script:BulkPreviewBody = {
  param($Job, $A)
  $items = @(Read-WishlistFromText $A.Text)
  if (-not $items.Count) { throw 'DLsite の作品URL（RJ番号入り）が見つかりませんでした。' }
  $titleError = ''; $failed = 0
  if ($A.FetchTitles) {
    $need = @($items | Where-Object { -not $_.Title } | ForEach-Object Code)
    if ($need.Count) {
      $Job.Message = "作品名を取っています…（送るのは RJ 番号だけ・$($need.Count) 件）"
      if ($A.Fake) { $titles = @{}; foreach ($c in $need) { if ($A.Fake.Titles[$c]) { $titles[$c] = $A.Fake.Titles[$c] } } }
      else { $st = @{}; $titles = Get-DLsiteTitles $need $st; $failed = [int]$st.Failed; $titleError = [string]$st.LastError }
      foreach ($it in $items) { if (-not $it.Title -and $titles[$it.Code]) { $it.Title = $titles[$it.Code] } }
    }
  }
  $ownedN = 0; $missing = @()
  if ($A.SkipOwned -and @($A.GameDirs).Count) {
    $Job.Message = 'ゲームフォルダと照らし合わせています…'
    $missing = @($A.GameDirs | Where-Object { -not (Test-Path -LiteralPath $_) })
    $cands = if ($A.Cands) { $A.Cands } else { Get-GameCandidates $A.GameDirs $A.Depth }
    $owned = @{}
    Compare-Owned $items $cands $A.Threshold (Read-OwnedLinks $A.LinksPath) | Where-Object Status -eq 'owned' | ForEach-Object { $owned[$_.Code] = 1 }
    $ownedN = $owned.Count
    $items = @($items | Where-Object { -not $owned[$_.Code] })
  }
  $plan = Add-BookmarksToFolder $A.File $A.Folder $items $A.BackupDir -DryRun
  $added = @($plan.Added)
  @{ File = $A.File; Items = $items; Added = $added.Count; Skipped = [int]$plan.Skipped; Owned = $ownedN; NoTitle = @($added | Where-Object { $_ -match '^(?:RJ|VJ|BJ|RE)\d+$' }).Count
     TitleFailed = $failed; TitleError = $titleError; Missing = $missing }
}

Register-Route 'POST' '/api/bulk-add/preview' {
  param($Req)
  $s = Get-OwnedSettings
  if (-not $s.bookmarkFolder) { throw '先に設定で「ブックマークのフォルダ」（追加先）を選んでください。' }
  $file = Resolve-BookmarkTarget ([string]$Req.Body.target)
  $key = Get-CandKey $s
  $id = Start-OwnedJob $JobHost 'bulk-preview' $script:BulkPreviewBody @{
    Text = [string]$Req.Body.text; FetchTitles = (ConvertTo-StrictBool $Req.Body.fetchTitles 'fetchTitles' -Default $false); SkipOwned = (ConvertTo-StrictBool $Req.Body.skipOwned 'skipOwned' -Default $false)
    File = $file; Folder = $s.bookmarkFolder; BackupDir = $BackupDir; LinksPath = $LinksPath
    GameDirs = @($s.gameDirs); Depth = $s.depth; Threshold = $s.threshold; Fake = (Read-FakeDLsite)
    Cands = $(if ($script:Check.Cands -and $script:Check.CandKey -eq $key) { $script:Check.Cands } else { $null })
  }
  @{ id = $id }
}

$script:JobFinishers['bulk-preview'] = {
  param($Result)
  $s = Get-OwnedSettings
  $planId = [guid]::NewGuid().ToString('N').Substring(0, 12)
  $script:Plans[$planId] = @{ Kind = 'add'; File = [string]$Result.File; Folder = $s.bookmarkFolder; Items = @($Result.Items) }
  [ordered]@{
    planId = $planId; folder = $s.bookmarkFolder; added = [int]$Result.Added; skippedInFolder = [int]$Result.Skipped; owned = [int]$Result.Owned
    noTitle = [int]$Result.NoTitle; titleFailed = [int]$Result.TitleFailed; titleError = [string]$Result.TitleError; missingDirs = @($Result.Missing)
  }
}

function Get-Plan([string]$Id, [string]$Kind) {
  $p = $script:Plans[$Id]
  if (-not $p -or $p.Kind -ne $Kind) { throw 'その下見はもうありません。もう一度、下見からやり直してください。' }
  return $p
}

Register-Route 'POST' '/api/bulk-add/apply' {
  param($Req)
  $p = Get-Plan ([string]$Req.Body.planId) 'add'
  $send = @($p.Items | ForEach-Object { [pscustomobject]@{ Code = $_.Code; Url = $_.Url; Title = $(if ($_.Title -and $_.Title -ne '(タイトル不明)') { $_.Title } else { $_.Code }) } })
  $urls = @(New-BookmarkOpUrls -Op 'add' -Folder $p.Folder -Items $send -RootIndex (Get-BookmarkRootIndex $p.File $p.Folder))
  $r = Invoke-BookmarkWrite $p.File $p.Folder $urls { $x = Add-BookmarksToFolder $p.File $p.Folder $p.Items $BackupDir; @{ Count = @($x.Added).Count; Backup = $x.Backup } }
  if ($r.kind -in 'done', 'edge') { $script:Plans.Remove([string]$Req.Body.planId) }
  @{ results = @($r) }
}

# --- AS で見つかった作品をまとめる ---

Register-Route 'POST' '/api/as-move/preview' {
  param($Req)
  $s = Get-OwnedSettings
  if (-not $script:Check.Results) { throw '先に「照らし合わせる」を押してください。' }
  if (-not $s.bookmarkFolder) { throw '先に設定で「ブックマークのフォルダ」を選んでください（その中にサブフォルダを作ります）。' }
  $name = ([string]$Req.Body.name).Trim()
  if (-not $name) { throw 'まとめる先のフォルダ名を入れてください。' }
  $file = Resolve-BookmarkTarget ([string]$Req.Body.target)
  $info = Get-ASInfoForCheck
  # 持っている作品は消す対象なので除く。「見送り」の印を付けた作品も除く
  $rows = @($script:Check.Results | Where-Object { $_.Status -ne 'owned' -and $info[$_.Code] -and $info[$_.Code].Found })
  $skipN = @($rows | Where-Object { $info[$_.Code].Mark -eq '見送り' }).Count
  $codes = @($rows | Where-Object { $info[$_.Code].Mark -ne '見送り' } | ForEach-Object Code)
  if (-not $codes.Count) { throw 'まとめる作品がありません（AS で見つかった「持っていない」「たぶん」の作品がありません。AS の結果を読み込んだか確かめてください）。' }
  $plan = Move-BookmarksToSubfolder $file $s.bookmarkFolder $name $codes $BackupDir -DryRun
  if (-not @($plan.Moved).Count) { throw "まとめるものはありません（どれもすでに「$name」の中にあります）。" }
  $planId = [guid]::NewGuid().ToString('N').Substring(0, 12)
  $script:Plans[$planId] = @{ Kind = 'move'; File = $file; Folder = $s.bookmarkFolder; Codes = $codes; Sub = $name }
  [ordered]@{ planId = $planId; folder = $s.bookmarkFolder; name = $name; moved = @($plan.Moved).Count; created = [bool]$plan.Created; skippedMark = $skipN }
}

Register-Route 'POST' '/api/as-move/apply' {
  param($Req)
  $p = Get-Plan ([string]$Req.Body.planId) 'move'
  $urls = @(New-BookmarkOpUrls -Op 'move' -Folder $p.Folder -Codes $p.Codes -Sub $p.Sub -RootIndex (Get-BookmarkRootIndex $p.File $p.Folder))
  $r = Invoke-BookmarkWrite $p.File $p.Folder $urls { $x = Move-BookmarksToSubfolder $p.File $p.Folder $p.Sub $p.Codes $BackupDir; @{ Count = @($x.Moved).Count; Backup = $x.Backup } }
  if ($r.kind -in 'done', 'edge') { $script:Plans.Remove([string]$Req.Body.planId) }
  @{ results = @($r) }
}

# --- バックアップから戻す ---

# Edge のブックマークは、別プロセス（owned-restore.ps1）が Edge の終わるのを待って戻す。その状態は restore-status.json
$RestoreStatusPath = Join-Path $DataDir 'restore-status.json'
$RestoreTimeoutSeconds = 600

# 状態ファイルの pid が、いまも動いている別プロセス（powershell）なら、そのプロセス
function Get-RestoreHelperProcess($St) {
  if (-not $St -or $St.state -ne 'waiting' -or -not $St.pid) { return $null }
  $p = Get-Process -Id ([int]$St.pid) -ErrorAction SilentlyContinue
  if (-not $p -or $p.ProcessName -ne 'powershell') { return $null }
  # 再起動のあとなどで pid が別の PowerShell（このサーバーかもしれない）に使い回されていたら、別プロセスではない。
  # 別プロセスは起動してから waiting を書くので、起動した時刻は状態の時刻より前になる
  try { if ($p.StartTime -gt ([datetime]$St.at).AddSeconds(5)) { return $null } } catch { return $null }
  return $p
}

function Read-RestoreStatus {
  if (-not (Test-Path -LiteralPath $RestoreStatusPath)) { return $null }
  try { Get-Content -LiteralPath $RestoreStatusPath -Raw -Encoding UTF8 | ConvertFrom-Json } catch { $null }
}

# 画面に出す状態。待っているはずの別プロセスがもういなければ、途中で止まったとみなす
# 別プロセスを起動した直後（まだ waiting を書いていない）なら真。30 秒たっても書かなければ、起動できなかったとみなす
function Test-RestoreStarting($St) {
  $St -and $St.state -eq 'starting' -and ((Get-Date) - [datetime]$St.at).TotalSeconds -lt 30
}

function Get-RestoreStatus {
  $st = Read-RestoreStatus
  if ($st -and (($st.state -eq 'waiting' -and -not (Get-RestoreHelperProcess $st)) -or ($st.state -eq 'starting' -and -not (Test-RestoreStarting $st)))) {
    $st.state = 'failed'; $st.message = '戻す処理が途中で止まりました。'
  }
  $st
}

Register-Route 'GET' '/api/backups' {
  param($Req)
  $items = @()
  if (Test-Path -LiteralPath $BackupDir) {
    $items = @(Get-ChildItem -LiteralPath $BackupDir -Filter 'Bookmarks-*' -File | Where-Object { $_.Name -notlike '*.tmp' } | ForEach-Object {
      # 日時は名前から（コピーしたファイルの更新日時は元のファイルのままなので）
      $at = if ($_.Name -match '(\d{8})-(\d{6})') { [datetime]::ParseExact($Matches[1] + $Matches[2], 'yyyyMMddHHmmss', $null).ToString('s') } else { $_.LastWriteTime.ToString('s') }
      [pscustomobject][ordered]@{ name = $_.Name; at = $at; browser = $(if ($_.Name -match '^Bookmarks-([^-]+)-') { $Matches[1] } else { '' }); size = $_.Length }
    } | Sort-Object at -Descending)
  }
  $files = @(Get-BookmarkSources (Get-OwnedSettings))
  @{ items = $items; targets = $files; dir = $BackupDir; restore = (Get-RestoreStatus) }
}

Register-Route 'POST' '/api/backups/restore' {
  param($Req)
  $name = [string]$Req.Body.name
  $src = Join-Path $BackupDir $name
  if (-not $name -or $name -match '[\\/]' -or -not (Test-PathUnderDirs $src @($BackupDir)) -or -not (Test-Path -LiteralPath $src -PathType Leaf)) { throw 'そのバックアップは見つかりません。' }
  if (-not (Test-BookmarksFile $src)) { throw 'このファイルはブックマークのバックアップではないようです。' }
  $target = Resolve-BookmarkTarget ([string]$Req.Body.target)
  if (-not (Test-BackupFitsTarget $name $target)) {
    $from = if ($name -match '^Bookmarks-(Edge|Chrome)-') { $Matches[1] } else { '' }
    throw "このバックアップは $from のブックマークなので、$(Get-BookmarksBrowserTag $target) には戻しません。戻し先を選び直してください。"
  }
  if (Test-BookmarksSynced $target) {
    throw '同期がオンなので戻せません（ファイルを戻しても、同期で今の状態に戻されます）。Edge の「お気に入り」→「削除したお気に入りの復元」を使うか、同期をオフにしてから使ってください。'
  }
  if (Get-EdgeProfileDir $target) {
    # この画面も Edge で開いているので、Edge が全部終わるのを別プロセスに待ってもらう
    $st = Read-RestoreStatus
    if ((Get-RestoreHelperProcess $st) -or (Test-RestoreStarting $st)) { throw 'Edge のブックマークを戻す準備をしています（Edge が終わるのを待っています）。やめるときは「やめる」を押してください。' }
    Remove-Item -LiteralPath "$RestoreStatusPath.cancel" -Force -ErrorAction SilentlyContinue
    Write-TextFileSafely $RestoreStatusPath (ConvertTo-Json -Compress -InputObject ([ordered]@{ state = 'starting'; pid = 0; source = $name; target = $target; before = ''; at = (Get-Date).ToString('s'); message = '' }))
    $wait = if ($SkipBrowserCheck) { '""' } else { 'msedge' }
    # 画面を開かないテストのときは、知らせの窓も出さない
    try {
    Start-Process powershell.exe -WindowStyle Hidden -ArgumentList (@(
      '-NoProfile', '-ExecutionPolicy', 'Bypass', '-STA', '-File', "`"$(Join-Path $PSScriptRoot 'owned-restore.ps1')`"",
      '-Source', "`"$src`"", '-Target', "`"$target`"", '-BackupDir', "`"$BackupDir`"", '-StatusPath', "`"$RestoreStatusPath`"",
      '-WaitProcess', $wait, '-TimeoutSeconds', $RestoreTimeoutSeconds) + $(if ($NoBrowser) { @('-NoUI') } else { @() })) | Out-Null
    } catch {
      Write-TextFileSafely $RestoreStatusPath (ConvertTo-Json -Compress -InputObject ([ordered]@{ state = 'failed'; pid = 0; source = $name; target = $target; before = ''; at = (Get-Date).ToString('s'); message = $_.Exception.Message }))
      throw "戻す処理を始められませんでした（$($_.Exception.Message)）。"
    }
    return [ordered]@{ kind = 'edgeWaiting'; file = $target; timeoutMinutes = [int]($RestoreTimeoutSeconds / 60) }
  }
  $running = if ($SkipBrowserCheck) { @() } else { @(Get-RunningBrowser $target) }
  if ($running.Count) { return [ordered]@{ kind = 'browserRunning'; file = $target; browsers = $running } }
  $before = Backup-BookmarksFile $target $BackupDir 'before-restore'
  Copy-Item -LiteralPath $src -Destination $target -Force
  [ordered]@{ kind = 'done'; file = $target; before = (Split-Path -Leaf $before) }
}

Register-Route 'POST' '/api/backups/restore-cancel' {
  param($Req)
  # 先に「やめる」の印を置く。別プロセスは起動したとき・waiting を書いたあと・待つ間・戻す直前に印を見て、戻さずに終わる
  #（状態の cancelled だけだと、別プロセスが同じころに waiting を書いて上書きし、やめたのに戻すことがあった）
  Write-TextFileSafely "$RestoreStatusPath.cancel" 'cancel'
  $st = Read-RestoreStatus
  $markCancelled = {
    $cur = Read-RestoreStatus
    if ($cur -and $cur.state -notin 'done', 'cancelled', 'failed', 'timeout') {
      $cur.state = 'cancelled'; $cur.at = (Get-Date).ToString('s'); $cur.message = 'やめたので、戻していません。'
      Write-TextFileSafely $RestoreStatusPath (ConvertTo-Json -Compress -InputObject $cur)
    }
  }
  # 起動した直後なら、別プロセスが動き出すのを少し待つ
  $until = (Get-Date).AddSeconds(5)
  while ((Test-RestoreStarting $st) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 200; $st = Read-RestoreStatus }
  $p = Get-RestoreHelperProcess $st
  if ($p) {
    # 印を見て自分で終わるのを待つ（戻している途中で止めないように）。知らせの窓で止まっているなどで終わらなければ止める
    if (-not $p.WaitForExit(8000)) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  }
  & $markCancelled
  $after = Read-RestoreStatus
  # 押したときにはもう戻し終わっていたら done のまま（tooLate）
  @{ ok = $true; tooLate = [bool]($after -and $after.state -eq 'done') }
}

Register-Route 'POST' '/api/backups/open-folder' {
  param($Req)
  New-Item -ItemType Directory -Force $BackupDir | Out-Null
  Start-Process explorer.exe "`"$BackupDir`""
  @{ ok = $true }
}
