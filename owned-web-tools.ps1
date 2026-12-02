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
$script:Rename = @{ Targets = @(); Titles = @{}; Collected = $false }

function Get-RenameCodeLabel([string]$Code, [string]$Title) {
  if ($Code -match '^Manual:') { return ('（自分で入れた）' + ("$(Get-CodePrefix $Code) $(Get-ManualTitle $Code)").Trim()) }
  if ($Title) { return "$Code $Title" }
  return $Code
}

function Get-RenameDto {
  $rows = @(for ($i = 0; $i -lt @($script:Rename.Targets).Count; $i++) {
    $t = $script:Rename.Targets[$i]
    $choices = @(@($t.Choices) | Where-Object { $_ } | ForEach-Object { [ordered]@{ code = [string]$_.Code; label = (Get-RenameCodeLabel ([string]$_.Code) ([string]$_.Title)) } })
    if ($t.Code -and -not @($choices | Where-Object { $_.code -eq $t.Code }).Count) {
      $choices = @([ordered]@{ code = [string]$t.Code; label = (Get-RenameCodeLabel ([string]$t.Code) ([string]$script:Rename.Titles[$t.Code])) }) + $choices
    }
    [ordered]@{
      id = $i; oldName = $t.OldName; path = $t.Path; isArchive = [bool]$t.IsArchive; code = [string]$t.Code
      codeLabel = $(if ($t.Code) { Get-RenameCodeLabel ([string]$t.Code) ([string]$script:Rename.Titles[$t.Code]) } else { '' })
      choices = $choices; newName = [string]$t.NewName; clue = [string]$t.Clue; clueText = $RenameClueText[[string]$t.Clue]
      how = [string]$t.How; state = [string]$t.State; stateText = $RenameStateText[[string]$t.State]; auto = [bool]$t.Auto
      canEditCode = ($t.State -ne 'multi' -and $t.Clue -ne 'bookmark')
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
  [ordered]@{ collected = [bool]$script:Rename.Collected; rows = $rows; logs = $logs }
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

# 正式な作品名を取る（送るのは番号だけ）。$Fake があれば、その答え
function Get-TitlesFor([string[]]$Codes, $Fake) {
  if ($Fake) { $t = @{}; foreach ($c in $Codes) { if ($Fake.Titles[$c]) { $t[$c] = $Fake.Titles[$c] } }; return $t }
  return (Get-StoreTitles $Codes)
}

$script:RenameTitlesBody = {
  param($Job, $A)
  $Job.Message = '作品名を取っています…（送るのは番号だけ）'
  if ($A.Fake) { $t = @{}; foreach ($c in @($A.Codes)) { if ($A.Fake.Titles[$c]) { $t[$c] = $A.Fake.Titles[$c] } }; return @{ Titles = $t } }
  @{ Titles = (Get-StoreTitles @($A.Codes)) }
}

Register-Route 'POST' '/api/rename/titles' {
  param($Req)
  if (-not $script:Rename.Collected) { throw '先に「対象を集める」を押してください。' }
  $id = Start-OwnedJob $JobHost 'rename-titles' $script:RenameTitlesBody @{ Codes = @(Get-RenameNeedTitles); Fake = (Read-FakeDLsite) }
  @{ id = $id }
}

$script:JobFinishers['rename-titles'] = {
  param($Result)
  $need = @(Get-RenameNeedTitles)
  foreach ($k in $Result.Titles.Keys) { $script:Rename.Titles[$k] = $Result.Titles[$k] }
  Update-TargetStates $script:Rename.Targets $script:Rename.Titles
  [ordered]@{ fetched = @($Result.Titles.Keys).Count; failed = @($need | Where-Object { -not $script:Rename.Titles.ContainsKey($_) }).Count }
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
  $t = Get-RenameTarget $Req.Params.id
  $clue = $t.Clue
  if (-not (Set-TargetCode $t ([string]$Req.Body.text))) { throw 'RJ番号（RJ01234567 など）か、DLsite・Steam・FANZA の作品ページの URL を入れてください。ほかのお店の作品は、作品名を入れてください。' }
  $t.Clue = $(if ($clue -eq 'inside') { 'inside' } elseif ($t.Code -match '^(Steam|FANZA) ') { 'store' } else { 'search' })
  if (-not $script:Rename.Titles.ContainsKey($t.Code)) {
    $got = Get-TitlesFor @($t.Code) (Read-FakeDLsite)
    foreach ($k in $got.Keys) { $script:Rename.Titles[$k] = $got[$k] }
  }
  Update-TargetStates $script:Rename.Targets $script:Rename.Titles
  $needTitle = $t.Code -match '^(Steam|FANZA) ' -and -not $script:Rename.Titles[$t.Code]
  @{ needTitle = $needTitle; store = $(if ($needTitle) { [string]$t.Code } else { '' }); list = (Get-RenameDto) }
}

Register-Route 'POST' '/api/rename/{id}/manual' {
  param($Req)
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
  $ids = @($Req.Body.ids | ForEach-Object { [int]$_ })
  if (-not $ids.Count) { throw '名前を変えるフォルダにチェックを入れてください。' }
  for ($i = 0; $i -lt @($script:Rename.Targets).Count; $i++) {
    $t = $script:Rename.Targets[$i]
    if ($t.State -eq 'ok' -and $ids -notcontains $i) { $t.State = 'skip' }
  }
  $links = Read-OwnedLinks $LinksPath
  $r = Invoke-FolderRename $script:Rename.Targets $RenameLogDir $links $LinksPath
  Clear-CheckCandidates
  # 変えたものは一覧から外す（もう一度集め直せば、残りが出る）
  $script:Rename.Targets = @(@($script:Rename.Targets) | Where-Object { $_.State -notin 'done' -and -not ($_.NewPath -and (Test-Path -LiteralPath $_.NewPath) -and -not (Test-Path -LiteralPath $_.Path)) })
  foreach ($t in @($script:Rename.Targets)) { if ($t.State -eq 'skip') { $t.State = 'pending' } }
  Update-TargetStates $script:Rename.Targets $script:Rename.Titles
  [ordered]@{
    done = [int]$r.Done; log = [string]$r.Log
    failed = @(@($r.Failed) | ForEach-Object { [ordered]@{ oldName = [string]$_.OldName; reason = [string]$_.Reason } })
  }
}

Register-Route 'POST' '/api/rename/undo' {
  param($Req)
  $r = Invoke-RenameUndo ([string]$Req.Body.log)
  Clear-CheckCandidates
  $r
}

# ---------- 重なった作品 ----------
# 組はサーバーのメモリに持つ。品の id は「組の番号-品の番号」

$script:Dedupe = @{ Groups = @(); Collected = $false }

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
    $Job.Message = "大きさを数えています…（$($all.Count) 件）"
    $sizes = Get-ItemSizesMany @($all | ForEach-Object Path)
    foreach ($it in $all) { $it.Size = [long]$sizes[$it.Path] }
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
  [ordered]@{ groups = @($script:Dedupe.Groups).Count }
}

Register-Route 'GET' '/api/dedupe' {
  param($Req)
  $code = ([string]$Req.Query['code']).Trim().ToUpperInvariant()
  $groups = @(for ($g = 0; $g -lt @($script:Dedupe.Groups).Count; $g++) {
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
          how = $(if ($grp.How -eq 'code' -and $it.Code) { '番号が一致' } else { '作品名が一致' })
        }
      })
    }
  })
  [ordered]@{ collected = [bool]$script:Dedupe.Collected; groups = $groups }
}

Register-Route 'POST' '/api/dedupe/delete' {
  param($Req)
  $ids = @($Req.Body.deletes | ForEach-Object { [string]$_ })
  if (-not $ids.Count) { throw '消すものにチェックを入れてください。' }
  $hardOk = [string]$Req.Body.hard -eq 'yes'
  $touched = New-Object System.Collections.Generic.List[object]
  for ($g = 0; $g -lt @($script:Dedupe.Groups).Count; $g++) {
    $grp = $script:Dedupe.Groups[$g]
    $items = @($grp.Items)
    $sel = @(for ($i = 0; $i -lt $items.Count; $i++) { if ($ids -contains "$g-$i" -and ($hardOk -or $items[$i].CanRecycle)) { $i } })
    if ($sel.Count -ge $items.Count) { throw "「$($grp.Key)」の組の全部が選ばれています。組の中で 1 つは残します。" }
    for ($i = 0; $i -lt $items.Count; $i++) { $items[$i].Delete = ($sel -contains $i) }
    if ($sel.Count) { $touched.Add($grp) }
  }
  if (-not $touched.Count) { throw '消すものがありません（ごみ箱が使えないものを消さないことにしたときは、ほかのものにチェックを入れてください）。' }
  $id = Start-OwnedJob $JobHost 'dedupe-delete' {
    param($Job, $A)
    $Job.Message = '消しています…'
    $remover = if ($A.NoRecycle) { { param([string]$Path, [bool]$IsArchive, [bool]$Recycle) Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop } } else { $null }
    $links = Read-OwnedLinks $A.LinksPath
    Invoke-DedupeDelete $A.Groups $A.LogDir $links $A.LinksPath $remover
  } @{ Groups = $touched.ToArray(); LogDir = $RenameLogDir; LinksPath = $LinksPath; NoRecycle = [bool]$NoRecycle }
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
  Clear-CheckCandidates
  [ordered]@{
    done = [int]$Result.Done; freed = [long]$Result.Freed; log = [string]$Result.Log
    failed = @(@($Result.Failed) | ForEach-Object { [ordered]@{ name = [string]$_.Name; reason = [string]$_.Reason } })
  }
}
