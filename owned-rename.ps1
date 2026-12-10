# owned-rename.ps1 — 所持チェックの「フォルダ名をそろえる」処理（画面なし）。owned-core.ps1 のあとに読み込みます。
# 「持っている」作品のうち RJ番号の入っていないフォルダ・アーカイブの名前を「RJ番号 正式な作品名 v版」にそろえ、元に戻せるようにします。

# 新しいフルパスの長さの上限（Windows の 260 文字より少し余裕を持たせる）
$script:RenameMaxPath = 240
# 版の文字（Get-FolderVersion と同じ形）
$script:VersionRe = '(?i)(?:(?<![a-z0-9])ver(?:sion)?\.?\s*|(?<![a-z0-9])v)\d+(?:[._\-]\d+)*[a-z]?(?![\w.])'

# ---------- 1. 新しい名前を作る ----------

# Windows のファイル名に使えない文字を全角にし、改行・タブ・続く空白を空白1つにまとめ、末尾の点と空白を取る
function ConvertTo-SafeFileName([string]$s) {
  $map = @{ '\' = '＼'; '/' = '／'; ':' = '：'; '*' = '＊'; '?' = '？'; '"' = '＂'; '<' = '＜'; '>' = '＞'; '|' = '｜' }
  $sb = New-Object System.Text.StringBuilder
  foreach ($ch in $s.ToCharArray()) {
    $k = [string]$ch
    if ($map.ContainsKey($k)) { [void]$sb.Append($map[$k]) }
    elseif ([char]::IsControl($ch)) { [void]$sb.Append(' ') }
    else { [void]$sb.Append($ch) }
  }
  return (($sb.ToString() -replace '\s+', ' ').Trim() -replace '[\s.]+$', '')
}

# 「RJ番号 正式な作品名 v版」（版は今の名前から読めたときだけ）。アーカイブは元の拡張子を付ける。
#   ・作品名の中の版の文字（「Ver2」など）は取り除く。残すと、変えたあとに Get-FolderVersion が作品名の方の版を読んでしまう
#   ・親のパスと合わせて $script:RenameMaxPath を超えるときは、作品名を切り詰める
#   ・$InnerLen（フォルダの中のいちばん長いパスの、フォルダより後ろの長さ）を渡すと、中のファイルも 259 文字に収まるようにする。
#     もともと超えていたものは、今の名前より長くしない
# 作品名が空になったら '' を返す
function New-RenameName([string]$Code, [string]$Title, [string]$OldName, [bool]$IsArchive, [string]$ParentPath, [int]$InnerLen = 0) {
  $ext = ''; $base = $OldName
  if ($IsArchive) { $ext = [IO.Path]::GetExtension($OldName); $base = [IO.Path]::GetFileNameWithoutExtension($OldName) }
  $ver = Get-FolderVersion $base
  $tail = $(if ($ver) { " v$ver" } else { '' }) + $ext
  $t = $Title -replace $script:VersionRe, ' ' -replace '\(\s*\)|\[\s*\]|（\s*）|【\s*】', ' '
  $t = ConvertTo-SafeFileName $t
  if (-not $t) { return '' }
  $p = $ParentPath.TrimEnd('\').Length + 1
  $nameMax = [Math]::Min($script:RenameMaxPath - $p, 259 - $p - $InnerLen)
  $nameMax = [Math]::Max($nameMax, $OldName.Length)
  # $Code は名前の頭（RJ番号・「Steam 番号」・お店の名前）。空なら頭を付けない
  $head = if ($Code) { (ConvertTo-SafeFileName $Code) + ' ' } else { '' }
  $room = $nameMax - $head.Length - $tail.Length
  if ($t.Length -gt $room) { $t = (ConvertTo-SafeFileName $t.Substring(0, [Math]::Max(1, $room))) }
  if (-not $t) { return '' }
  return "$head$t$tail"
}

# フォルダの中のいちばん長いパスの、フォルダより後ろの長さ（先頭の \ を含む）。中が空なら 0
function Get-InnerPathLength([string]$Path) {
  $max = 0
  foreach ($f in @(Get-ChildItem -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue)) {
    $n = $f.FullName.Length - $Path.TrimEnd('\').Length
    if ($n -gt $max) { $max = $n }
  }
  return $max
}

# ---------- 2. 名前を変える対象を選ぶ ----------

# 対象：照らし合わせで「持っている」になった作品（RJ番号の一致・作品名の完全一致・確かめた対応）の、名前に RJ番号がない手元の候補
#   ・1つの候補に2つ以上の作品が当たったら、変えずに State = 'multi'（違う RJ番号を付けないため）
#   ・候補のすぐ外側も同じ名前の候補なら（二重に展開した「作品\作品」）、外側を対象にする
#   ・② に登録したゲームフォルダそのものは対象にしない
# 戻り値: Code / Path / OldName / IsArchive / How / State（'pending' か 'multi'） / NewName / NewPath の一覧
function Get-RenameTargets($Wishlist, $Candidates, [double]$Threshold, $Links, [string[]]$GameDirs) {
  $cl = @($Candidates | ForEach-Object { $_ })
  $byPath = @{}
  foreach ($c in $cl) { if (-not $byPath.ContainsKey([string]$c.Path)) { $byPath[[string]$c.Path] = $c } }
  $roots = @{}
  foreach ($d in @($GameDirs)) { if ($d) { $roots[$d.TrimEnd('\')] = $true } }
  $groups = [ordered]@{}
  foreach ($r in @(Compare-Owned @($Wishlist) $cl $Threshold $Links)) {
    if ($r.Status -ne 'owned' -or -not $r.MatchPath) { continue }
    $c = $byPath[[string]$r.MatchPath]
    if (-not $c -or $c.Code) { continue }
    $parent = Split-Path -Parent $c.Path
    $pc = $byPath[$parent]
    if ($pc -and -not $pc.Code -and $pc.Norm -eq $c.Norm) { $c = $pc }
    # ゲームフォルダそのものと、その親にあたるもの（名前を変えると ② の登録先が見つからなくなる）は変えない
    $cp = ([string]$c.Path).TrimEnd('\')
    if ($roots.ContainsKey($cp) -or @($roots.Keys | Where-Object { $_.StartsWith($cp + '\', [StringComparison]::OrdinalIgnoreCase) }).Count) { continue }
    $key = [string]$c.Path
    if (-not $groups.Contains($key)) { $groups[$key] = @{ Cand = $c; Hits = New-Object System.Collections.Generic.List[object] } }
    if (-not @($groups[$key].Hits | Where-Object Code -eq $r.Code).Count) { $groups[$key].Hits.Add($r) }
  }
  foreach ($g in $groups.Values) {
    $c = $g.Cand
    $isArchive = -not (Test-Path -LiteralPath $c.Path -PathType Container)
    $oldName = Split-Path -Leaf $c.Path
    $state = if ($g.Hits.Count -gt 1) { 'multi' } else { 'pending' }
    foreach ($r in $g.Hits) {
      New-RenameTarget $r.Code ([string]$c.Path) $oldName $isArchive $r.How $state 'bookmark' $true
    }
  }
}

# 名前を変える対象の1行。Clue（手がかり）: 'bookmark' / 'inside' / 'search-exact' / 'search' / 'manual' / ''
# Choices: RJ番号の候補（Code / Title）、Auto: 最初からチェックを付けるか、Term: 検索する言葉、FromInnerTitle: Term がゲームの中の作品名か
function New-RenameTarget([string]$Code, [string]$Path, [string]$OldName, [bool]$IsArchive, [string]$How, [string]$State, [string]$Clue, [bool]$Auto) {
  [pscustomobject]@{
    Code = $Code; Path = $Path; OldName = $OldName; IsArchive = $IsArchive; How = $How; State = $State; NewName = ''; NewPath = ''
    Clue = $Clue; Choices = @(); Auto = $Auto; Term = ''; FromInnerTitle = $false; InnerLen = $null
    InnerTitle = ''; Exes = @(); Readmes = @(); Words = @()
  }
}

# 自分で調べるときの手がかり（画面でコピー・検索する）：フォルダ名・ゲームの中の作品名・readme に書いてある作品名・exe の名前の順。
# Text はそのままの文字（コピー用）、Term は版や括弧を除いた検索する言葉。同じ Term は 1 つにする
function New-RenameWords($Target) {
  $out = New-Object System.Collections.Generic.List[object]
  $seen = @{}
  $add = {
    param([string]$Kind, [string]$Text, [bool]$IsArchive)
    if (-not $Text) { return }
    $term = New-SearchTerm $Text $IsArchive
    if (-not $term) { $term = $Text }
    if ($seen.ContainsKey($term)) { return }
    $seen[$term] = $true
    $out.Add([pscustomobject]@{ Kind = $Kind; Text = $Text; Term = $term })
  }
  & $add 'フォルダ名' ([string]$Target.OldName) ([bool]$Target.IsArchive)
  & $add 'ゲームの中の作品名' ([string]$Target.InnerTitle) $false
  foreach ($r in @($Target.Readmes | Where-Object { $_ })) { & $add 'readme' ([string]$r) $false }
  foreach ($e in @($Target.Exes | Where-Object { $_ })) { & $add 'exe' ([string]$e) $false }
  return , $out.ToArray()
}

# 調べるときの手がかりにしない exe の名前（どの作品にもある名前）
$script:PlainExeRe = '^(?:game|rpg_rt|nw|start|launch(?:er)?|play|main|app|run|config|settings?|notification_helper)$'

# フォルダの中の起動できる exe の名前（拡張子なし・Game などのありふれた名前は除く）。画面で、コピーや検索に使う。
# Get-GameExes（owned-library.ps1）を読み込んでいなければ空
function Get-ExeWords([string]$Path) {
  if (-not (Get-Command Get-GameExes -ErrorAction SilentlyContinue)) { return @() }
  return @(@(Get-GameExes $Path) | ForEach-Object { [IO.Path]::GetFileNameWithoutExtension($_) } |
      Where-Object { $_ -and $_ -notmatch $script:PlainExeRe } | Select-Object -Unique)
}

# ブックマークに当たらない作品（Get-UnknownWorks）を対象の行にする。
#   中に書いてある RJ番号が1つ → Code を入れて State = 'pending'、Clue = 'inside'、Auto
#   それ以外 → State = 'nocode'。中で2つ以上見つかった番号は Choices に。Term はゲームの中の作品名、なければフォルダ名から作る
function Get-UnknownTargets($Candidates, [string[]]$ExcludePaths, [string[]]$GameDirs, [scriptblock]$OnProgress = $null) {
  $ws = @(Get-UnknownWorks $Candidates $ExcludePaths $GameDirs)
  # 中の RJ番号は、何作品かずつまとめて同時に調べる（間に進み具合を出す）
  $inside = @{}
  $step = [Math]::Max(1, 4 * $script:InsideParallel)
  for ($k = 0; $k -lt $ws.Count; $k += $step) {
    if ($OnProgress) { & $OnProgress $k $ws.Count }
    $part = @($ws[$k..([Math]::Min($k + $step, $ws.Count) - 1)] | ForEach-Object Path)
    $r = Find-InsideCodesMany $part
    foreach ($p in $r.Keys) { $inside[$p] = $r[$p] }
  }
  if ($OnProgress -and $ws.Count) { & $OnProgress $ws.Count $ws.Count }
  foreach ($w in $ws) {
    $codes = @($inside[$w.Path])
    # exe の名前は、画面で自分で調べるときの手がかり（コピー・検索）にする
    $exes = @(); $readmes = @()
    if (-not $w.IsArchive) { $exes = @(Get-ExeWords $w.Path); $readmes = @(Get-ReadmeTitles $w.Path) }
    if ($codes.Count -eq 1) {
      $t = New-RenameTarget $codes[0] $w.Path $w.OldName $w.IsArchive '' 'pending' 'inside' $true
      $t.Exes = $exes; $t.Readmes = $readmes
      $t.Words = New-RenameWords $t
      $t
      continue
    }
    $t = New-RenameTarget '' $w.Path $w.OldName $w.IsArchive '' 'nocode' '' $false
    $t.Exes = $exes; $t.Readmes = $readmes
    $t.Choices = @($codes | ForEach-Object { [pscustomobject]@{ Code = $_; Title = '' } })
    # Steam 版の印（steam_appid.txt）があれば、候補の先頭に Steam の番号を置く（チェックは付けない）
    if ($codes.Count -eq 0 -and -not $w.IsArchive) {
      $appid = Find-SteamAppId $w.Path
      if ($appid) { $t.Choices = @([pscustomobject]@{ Code = "Steam $appid"; Title = '' }) }
    }
    $inner = Get-InnerGameTitle $w.Path
    $t.InnerTitle = [string]$inner
    # ゲームの中の作品名にも版（v1.1.0 など）が付いていることがあるので、フォルダ名と同じくゴミを取る
    $innerTerm = if ($inner) { New-SearchTerm $inner $false } else { '' }
    if ($innerTerm) { $t.Term = $innerTerm; $t.FromInnerTitle = $true } else { $t.Term = New-SearchTerm $w.OldName $w.IsArchive }
    $t.Words = New-RenameWords $t
    $t
  }
}

# State = 'nocode' の行に、保存した検索結果（Read-SearchCache の形）から候補を足す。
# Select-AutoCode の番号があれば Code を入れて State = 'pending'、Clue = 'search-exact'、Auto。候補だけなら Clue = 'search'
function Set-SearchResults($Targets, [hashtable]$Cache) {
  foreach ($t in @($Targets)) {
    if ($t.State -ne 'nocode' -or -not $t.Term -or -not $Cache.ContainsKey($t.Term)) { continue }
    $hits = @($Cache[$t.Term].Hits | Where-Object { $_ })
    $have = @($t.Choices | ForEach-Object Code)
    $t.Choices = @(@($t.Choices) + @($hits | Where-Object { $have -notcontains $_.Code } | ForEach-Object { [pscustomobject]@{ Code = $_.Code; Title = $_.Title } }))
    # 片方の売り場の検索が失敗していたら「両方合わせて1つだけ」を確かめられないので、候補だけにする
    $auto = if ($Cache[$t.Term].Ok) { Select-AutoCode $hits $t.Term $t.FromInnerTitle } else { '' }
    if ($auto) { $t.Code = $auto; $t.Clue = 'search-exact'; $t.Auto = $true; $t.State = 'pending' }
    elseif ($hits.Count) { $t.Clue = 'search' }
  }
}

# 自分で入れた RJ番号か DLsite の URL から番号を取り出して行に入れる。取り出せなければ $false
function Set-TargetCode($Target, [string]$Text) {
  $code = ConvertTo-StoreCode $Text
  if (-not $code) { return $false }
  $Target.Code = $code
  $Target.Clue = $(if (Test-StoreCode $code) { 'store' } else { 'manual' })
  $Target.State = 'pending'; $Target.NewName = ''; $Target.NewPath = ''
  return $true
}

# 作品名（とお店の名前）を自分で入れる。Code を返す（呼ぶ側が作品名の表に Code → 作品名 を入れる）
function Set-TargetManual($Target, [string]$Store, [string]$Title) {
  $Target.Code = New-ManualCode $Store $Title
  $Target.Clue = 'manual'; $Target.State = 'pending'; $Target.NewName = ''; $Target.NewPath = ''
  return $Target.Code
}

# 番号が変わったあとに、番号のある行の新しい名前と状態を作り直す（'multi' と 'skip' はそのまま）。
# 同じ番号が2つ以上のフォルダにあれば、その行はすべて 'dupcode'（違うフォルダに同じ番号を付けない）
function Update-TargetStates($Targets, [hashtable]$Titles) {
  $all = @($Targets)
  foreach ($t in $all) { if ($t.Code -and $t.State -notin 'multi', 'skip') { $t.State = 'pending'; $t.NewName = ''; $t.NewPath = '' } }
  Set-RenameNames $all $Titles
  $live = @($all | Where-Object { $_.Code -and $_.State -notin 'multi', 'skip', 'nocode' })
  foreach ($grp in @($live | Group-Object Code)) {
    if (@($grp.Group | ForEach-Object Path | Select-Object -Unique).Count -gt 1) { foreach ($t in $grp.Group) { $t.State = 'dupcode' } }
  }
}

# State = 'pending' の対象に新しい名前を入れる。$Titles: @{ RJ番号 = 正式な作品名 }（Get-DLsiteTitles の戻り値）
#   作品名が取れなかった → 'notitle'、同じ名前のものがもうある → 'exists'、それ以外 → 'ok'
function Set-RenameNames($Targets, [hashtable]$Titles) {
  foreach ($t in @($Targets)) {
    if ($t.State -ne 'pending') { continue }
    $title = $Titles[$t.Code]
    if (-not $title) { $t.State = 'notitle'; continue }
    $parent = Split-Path -Parent $t.Path
    # 中のパスの長さは、フォルダごとに 1 回だけ数えて覚える（番号を入れるたびに全部のフォルダの中を数え直さない。
    # 名前を変えてもフォルダより後ろの長さは変わらない）
    if (-not $t.PSObject.Properties['InnerLen']) { $t | Add-Member -NotePropertyName InnerLen -NotePropertyValue $null }
    if ($null -eq $t.InnerLen) { $t.InnerLen = if ($t.IsArchive) { 0 } else { Get-InnerPathLength $t.Path } }
    $inner = [int]$t.InnerLen
    $t.NewName = New-RenameName (Get-CodePrefix $t.Code) $title $t.OldName $t.IsArchive $parent $inner
    if (-not $t.NewName) { $t.State = 'notitle'; continue }
    $t.NewPath = Join-Path $parent $t.NewName
    # 大文字・小文字だけ違う名前なら、新しい名前で見つかるのは自分自身なので「もうある」としない
    $t.State = if ($t.NewPath -ine $t.Path -and (Test-Path -LiteralPath $t.NewPath)) { 'exists' } else { 'ok' }
  }
}

# ---------- 3. 名前を変える・戻す ----------

# owned-links.json に覚えているパスのうち、$OldPath そのものと、その下にあるパスを $NewPath に書き換える（大文字小文字は区別しない）
function Update-LinkPaths($Links, [string]$OldPath, [string]$NewPath) {
  $old = $OldPath.TrimEnd('\')
  $fix = {
    param([string]$p)
    if ($p -ieq $old) { return $NewPath }
    if ($p.StartsWith($old + '\', [StringComparison]::OrdinalIgnoreCase)) { return $NewPath + $p.Substring($old.Length) }
    return $p
  }
  foreach ($k in @($Links.Same.Keys)) { $Links.Same[$k] = & $fix ([string]$Links.Same[$k]) }
  foreach ($k in @($Links.Diff.Keys)) { $Links.Diff[$k] = @(@($Links.Diff[$k]) | ForEach-Object { & $fix ([string]$_) }) }
}

# 名前を変えた分（@(古いパス, 新しいパス) の並び）だけ、owned-links.json を読み直して直す。
# 前に読んだ中身を丸ごと書き戻すと、その間に画面で覚えた対応が消えるため（Update-OwnedLinks）
function Save-LinkPathMoves([string]$LinksPath, $Moves) {
  $pairs = @($Moves)
  if (-not $LinksPath -or -not $pairs.Count) { return }
  [void](Update-OwnedLinks $LinksPath { param($l, $ps) foreach ($p in $ps) { Update-LinkPaths $l $p[0] $p[1] } } @(, $pairs))
}

# これまでに名前を変えたフォルダ（rename-*.json の done が真の new）。戻したものは done が偽になるので入らない。読めない記録は飛ばす
function Get-RenamedPaths([string]$LogDir) {
  $out = New-Object System.Collections.Generic.List[string]
  if (-not $LogDir -or -not [IO.Directory]::Exists($LogDir)) { return $out.ToArray() }
  foreach ($f in @(Get-ChildItem -LiteralPath $LogDir -Filter 'rename-*.json' -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -notlike '*.links.json' })) {
    try {
      foreach ($e in @((Get-Content -LiteralPath $f.FullName -Raw -Encoding UTF8 | ConvertFrom-Json).entries)) { if ($e -and $e.done -and $e.new) { $out.Add([string]$e.new) } }
    } catch { }
  }
  return $out.ToArray()
}

function Write-RenameLog([string]$Path, $Entries) {
  # 1 件変えるたびに書き直すので、途中で止まっても記録が壊れない（戻せなくならない）ように差し替えで書く
  Write-TextFileSafely $Path ([ordered]@{ entries = @($Entries) } | ConvertTo-Json -Depth 4)
}

# State = 'ok' の対象の名前を変える。変える前に記録ファイル（$LogDir\rename-日時.json）に全件を書き、1件ごとに done を書き足す。
# owned-links.json があれば、先に同じ名前の .links.json にコピーしてから書き換える。
# 使用中などで変えられなかったものは飛ばして続ける。
# 戻り値: Log（記録ファイル）/ Done（変えた数）/ Failed（@{ OldName; Reason } の一覧） / Moves（変えたもの。@(古いパス, 新しいパス) の並び）
function Invoke-FolderRename($Targets, [string]$LogDir, $Links, [string]$LinksPath) {
  # 入れ子になった別の作品があっても困らないよう、深い方から変える
  $todo = @(@($Targets) | Where-Object { $_.State -eq 'ok' } | Sort-Object { ([string]$_.Path).Split('\').Count } -Descending)
  $failed = New-Object System.Collections.Generic.List[object]
  if ($todo.Count -eq 0) { return [pscustomobject]@{ Log = ''; Done = 0; Failed = @(); Moves = @() } }
  New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
  $log = Join-Path $LogDir ('rename-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '.json')
  if ($LinksPath -and (Test-Path -LiteralPath $LinksPath)) { Copy-Item -LiteralPath $LinksPath -Destination ($log -replace '\.json$', '.links.json') }
  $entries = @($todo | ForEach-Object { [pscustomobject]@{ old = $_.Path; new = $_.NewPath; done = $false } })
  Write-RenameLog $log $entries
  $done = 0
  $moved = New-Object System.Collections.Generic.List[object]
  for ($i = 0; $i -lt $todo.Count; $i++) {
    try {
      Rename-ItemCaseSafe $todo[$i].Path $todo[$i].NewName
      $entries[$i].done = $true; $done++
      Update-LinkPaths $Links $todo[$i].Path $todo[$i].NewPath
      $moved.Add(@($todo[$i].Path, $todo[$i].NewPath))
      Write-RenameLog $log $entries
    } catch {
      $failed.Add([pscustomobject]@{ OldName = $todo[$i].OldName; Reason = $_.Exception.Message })
    }
  }
  Save-LinkPathMoves $LinksPath $moved.ToArray()
  return [pscustomobject]@{ Log = $log; Done = $done; Failed = $failed.ToArray(); Moves = $moved.ToArray() }
}

# 名前を変える。大文字・小文字だけ違う名前（V1.0A → v1.0a）は、Windows ではそのままだと変えられないので、仮の名前を通す
function Rename-ItemCaseSafe([string]$Path, [string]$NewName) {
  $leaf = Split-Path -Leaf $Path
  if ($NewName -ieq $leaf -and $NewName -cne $leaf) {
    $parent = Split-Path -Parent $Path
    $tmp = "$NewName.renaming-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
    Rename-Item -LiteralPath $Path -NewName $tmp -ErrorAction Stop
    try { Rename-Item -LiteralPath (Join-Path $parent $tmp) -NewName $NewName -ErrorAction Stop }
    catch { Rename-Item -LiteralPath (Join-Path $parent $tmp) -NewName $leaf -ErrorAction SilentlyContinue; throw }
  } else {
    Rename-Item -LiteralPath $Path -NewName $NewName -ErrorAction Stop
  }
}

# 記録ファイルの done のものを逆の順に元の名前へ戻し、owned-links.json のパスも戻す。戻したものは done を外す（2回戻しても困らない）。
# 元の名前のものがもうある・新しい名前のものが見つからない（手で動かした）ものは飛ばす。
# 入れ子（内側を変えたあとに外側を変えた）で外側を戻せなかったときは、内側を今の場所（外側の新しい名前の下）で見つけて戻す
# 戻り値: Done（戻した数）/ Skipped（@{ Name; Reason } の一覧） / Moves（戻したもの。@(今のパス, 戻したパス) の並び）
function Undo-FolderRename([string]$LogPath, $Links, [string]$LinksPath) {
  $entries = @((Get-Content -LiteralPath $LogPath -Raw -Encoding UTF8 | ConvertFrom-Json).entries)
  $skipped = New-Object System.Collections.Generic.List[object]
  $done = 0
  $moved = New-Object System.Collections.Generic.List[object]
  $stillRenamed = New-Object System.Collections.Generic.List[object]   # 戻せなかったもの（@(古いパス, 新しいパス)）。この下のパスは新しいほうにある
  for ($i = $entries.Count - 1; $i -ge 0; $i--) {
    $e = $entries[$i]
    if (-not $e.done) { continue }
    # 記録の new は、そのあと外側の名前が変わっていれば古い。戻せなかった外側の分だけ、今の場所に読み替える
    $cur = [string]$e.new
    foreach ($r in $stillRenamed) {
      if ($cur.StartsWith($r[0] + '\', [StringComparison]::OrdinalIgnoreCase)) { $cur = $r[1] + $cur.Substring($r[0].Length) }
    }
    $back = Join-Path (Split-Path -Parent $cur) (Split-Path -Leaf $e.old)
    $name = Split-Path -Leaf $cur
    if (-not (Test-Path -LiteralPath $cur)) {
      $skipped.Add([pscustomobject]@{ Name = $name; Reason = '見つかりません（名前を変えたか、動かした）' }); $stillRenamed.Add(@([string]$e.old, $cur)); continue
    }
    # 大文字・小文字だけ違う名前なら、元の名前で見つかるのは自分自身なので、あるとみなさない
    if ($back -ine $cur -and (Test-Path -LiteralPath $back)) {
      $skipped.Add([pscustomobject]@{ Name = $name; Reason = "元の名前「$(Split-Path -Leaf $e.old)」のものがもうあります" }); $stillRenamed.Add(@([string]$e.old, $cur)); continue
    }
    try {
      Rename-ItemCaseSafe $cur (Split-Path -Leaf $e.old)
      $e.done = $false; $done++
      Update-LinkPaths $Links $cur $back
      $moved.Add(@($cur, $back))
      Write-RenameLog $LogPath $entries
    } catch {
      $skipped.Add([pscustomobject]@{ Name = $name; Reason = $_.Exception.Message }); $stillRenamed.Add(@([string]$e.old, $cur))
    }
  }
  Save-LinkPathMoves $LinksPath $moved.ToArray()
  return [pscustomobject]@{ Done = $done; Skipped = $skipped.ToArray(); Moves = $moved.ToArray() }
}
