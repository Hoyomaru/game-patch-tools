# owned-library.ps1 — 所持チェックの「ライブラリ」（持っている作品の目録・印とメモ・起動する exe・表紙）。画面なし。
# owned-core.ps1・owned-identify.ps1・owned-dedupe.ps1 のあとに読み込みます。
# ネットに送るのは、表紙を取るときの作品の番号だけです（RJ番号は DLsite、Steam などの番号はそのお店。作品名の取得と同じ所）。

# ---------- 1. 目録 ----------

# 作品の単位（Get-WorkUnits：番号のない作品・アーカイブも）を目録の行にする。大きさとセーブはまだ（Set-LibraryScans で埋める）
#   RJ番号は名前から。なければ $Owned（Get-OwnedWorks：ブックマークで「持っている」になったもの）のうち、その作品か、その中を指すものの番号
# 戻り値: Path / Name / Code / Version / IsArchive / Size（-1）/ Modified / Saves（$null）
function Get-LibraryItems($Candidates, [string[]]$GameDirs, $Owned) {
  $codeByPath = @{}
  foreach ($o in @($Owned)) { if ($o -and $o.Code -and $o.Path) { $codeByPath[([string]$o.Path).TrimEnd('\')] = ([string]$o.Code).ToUpperInvariant() } }
  foreach ($u in @(Get-WorkUnits $Candidates $GameDirs)) {
    $path = [string]$u.Path
    $name = if ($u.IsArchive) { [IO.Path]::GetFileNameWithoutExtension($path) } else { [string]$u.Name }
    $code = if ($name -match $script:CodeRe) { $Matches[1].ToUpperInvariant() } else { '' }
    if (-not $code) {
      $p = $path.TrimEnd('\')
      if ($codeByPath.ContainsKey($p)) { $code = $codeByPath[$p] }
      else {
        foreach ($k in $codeByPath.Keys) { if ($k.StartsWith($p + '\', [StringComparison]::OrdinalIgnoreCase)) { $code = $codeByPath[$k]; break } }
      }
    }
    $mod = [datetime]::MinValue
    try { $mod = (Get-Item -LiteralPath $path -Force -ErrorAction Stop).LastWriteTime } catch { }
    [pscustomobject]@{
      Path = $path; Name = $name; Code = $code; Version = (Get-FolderVersion $name); IsArchive = [bool]$u.IsArchive
      Size = [long]-1; Modified = $mod; Saves = $null
    }
  }
}

# Get-ItemScansMany の結果（パス → @{ Size; Saves }）で、大きさとセーブを埋める。結果にないものは -1 と $null のまま
function Set-LibraryScans($Items, $Scans) {
  foreach ($it in @($Items)) {
    $s = $Scans[$it.Path]
    if (-not $s) { continue }
    $it.Size = [long]$s.Size
    $it.Saves = if ($s.Saves) { [pscustomobject]@{ Count = [int]$s.Saves.Count; Bytes = [long]$s.Saves.Bytes; Latest = [datetime]$s.Saves.Latest } } else { $null }
  }
}

function ConvertTo-LibraryDate($Value) {
  if (-not $Value) { return [datetime]::MinValue }
  try { return [datetime]::Parse([string]$Value, [Globalization.CultureInfo]::InvariantCulture) } catch { return [datetime]::MinValue }
}

# 目録（owned-library.json）。形: { ScannedAt; MissingDirs; UnreadableDirs（開けなかったフォルダ）; Items: [ Get-LibraryItems の行 ] }
# ないときは空。読めない（壊れている）ときは、横に写しを残して空として読む
function Read-LibraryCatalog([string]$Path) {
  $empty = [pscustomobject]@{ ScannedAt = $null; MissingDirs = @(); UnreadableDirs = @(); Items = @() }
  if (-not (Test-Path -LiteralPath $Path)) { return $empty }
  try {
    $o = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    $items = @(foreach ($i in @($o.Items)) {
        if (-not $i -or -not $i.Path) { continue }
        [pscustomobject]@{
          Path = [string]$i.Path; Name = [string]$i.Name; Code = [string]$i.Code; Version = [string]$i.Version; IsArchive = [bool]$i.IsArchive
          Size = $(if ($null -ne $i.Size) { [long]$i.Size } else { [long]-1 }); Modified = (ConvertTo-LibraryDate $i.Modified)
          Saves = $(if ($i.Saves) { [pscustomobject]@{ Count = [int]$i.Saves.Count; Bytes = [long]$i.Saves.Bytes; Latest = (ConvertTo-LibraryDate $i.Saves.Latest) } } else { $null })
        }
      })
    return [pscustomobject]@{
      ScannedAt = $(if ($o.ScannedAt) { [string]$o.ScannedAt } else { $null })
      MissingDirs = @($o.MissingDirs | Where-Object { $_ } | ForEach-Object { [string]$_ })
      UnreadableDirs = @($o.UnreadableDirs | Where-Object { $_ } | ForEach-Object { [string]$_ }); Items = $items
    }
  } catch {
    Save-BrokenCopy $Path | Out-Null
    return $empty
  }
}

function Save-LibraryCatalog([string]$Path, $Catalog) {
  $date = { param($d) if ($d -is [datetime] -and $d -ne [datetime]::MinValue) { $d.ToString('s') } else { $null } }
  $o = [ordered]@{
    ScannedAt = $Catalog.ScannedAt
    MissingDirs = @($Catalog.MissingDirs | Where-Object { $_ })
    UnreadableDirs = @($Catalog.UnreadableDirs | Where-Object { $_ })
    Items = @(foreach ($i in @($Catalog.Items)) {
        if (-not $i) { continue }
        [ordered]@{
          Path = $i.Path; Name = $i.Name; Code = [string]$i.Code; Version = [string]$i.Version; IsArchive = [bool]$i.IsArchive
          Size = [long]$i.Size; Modified = (& $date $i.Modified)
          Saves = $(if ($i.Saves) { [ordered]@{ Count = [int]$i.Saves.Count; Bytes = [long]$i.Saves.Bytes; Latest = (& $date $i.Saves.Latest) } } else { $null })
        }
      })
  }
  Write-TextFileSafely $Path (ConvertTo-Json -InputObject $o -Depth 6)
}

# ---------- 2. 印とメモ ----------

$script:LibraryMarks = [ordered]@{ playing = '遊びかけ'; cleared = 'クリア済み'; later = 'あとで遊ぶ'; dropped = 'やめた' }
$script:LibraryMemoMax = 500

# 作品の鍵：RJ番号があれば番号（名前を変えても・集め直しても同じ）、なければ小文字のパス
function Get-LibraryKey([string]$Code, [string]$Path) {
  if ($Code) { return $Code.ToUpperInvariant() }
  return 'path:' + ([string]$Path).TrimEnd('\').ToLowerInvariant()
}

# 作品ごとの記録の形をそろえる（ない欄は空・0）。
#   mark・memo・at（印・メモ・exe を変えた日時）・exe（起動する exe）・playSeconds（遊んだ秒数の合計）・lastPlayed（最後に遊んだ日時）・playCount（遊んだ回数）
function ConvertTo-LibraryNote($V) {
  $num = { param($x) $n = [long]0; if ($null -ne $x -and [long]::TryParse([string]$x, [ref]$n) -and $n -gt 0) { $n } else { [long]0 } }
  @{
    mark = [string]$V.mark; memo = [string]$V.memo; exe = [string]$V.exe; at = [string]$V.at
    playSeconds = (& $num $V.playSeconds); lastPlayed = [string]$V.lastPlayed; playCount = [int](& $num $V.playCount)
  }
}

# 印・メモ・exe・遊んだ記録のどれかがあるか（なければ記録から消す）
function Test-LibraryNoteUsed($N) {
  [bool]($N.mark -or $N.memo -or $N.exe -or [long]$N.playSeconds -gt 0 -or [int]$N.playCount -gt 0)
}

# owned-library-notes.json。形: { items: { 鍵: { mark; memo; exe; at; playSeconds; lastPlayed; playCount } } }。
# 戻り値: 鍵 → ConvertTo-LibraryNote の形
function Read-LibraryNotes([string]$Path) {
  $notes = @{}
  if (-not (Test-Path -LiteralPath $Path)) { return $notes }
  try {
    $o = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($o.items) {
      foreach ($p in $o.items.PSObject.Properties) { $notes[$p.Name] = ConvertTo-LibraryNote $p.Value }
    }
  } catch {
    Save-BrokenCopy $Path | Out-Null
    return @{}
  }
  return $notes
}

function Save-LibraryNotes([string]$Path, $Notes) {
  $dir = Split-Path -Parent $Path
  if ($dir) { New-Item -ItemType Directory -Force $dir | Out-Null }
  $items = [ordered]@{}
  foreach ($k in @($Notes.Keys | Sort-Object)) {
    $v = ConvertTo-LibraryNote $Notes[$k]
    $items[$k] = [ordered]@{
      mark = $v.mark; memo = $v.memo; exe = $v.exe; at = $v.at
      playSeconds = $v.playSeconds; lastPlayed = $v.lastPlayed; playCount = $v.playCount
    }
  }
  Write-TextFileSafely $Path (ConvertTo-Json -InputObject ([ordered]@{ items = $items }) -Depth 5)
}

# 印（$script:LibraryMarks の鍵か空）と 1 行のメモ（改行は空白に、前後の空白は取る、500 字まで）を付ける。
# 全部空になり、起動する exe も遊んだ記録もなければ消す
function Set-LibraryNote($Notes, [string]$Key, [string]$Mark, [string]$Memo) {
  if (-not $Key) { throw '作品が指定されていません。' }
  $Mark = ([string]$Mark).Trim()
  if ($Mark -and -not $script:LibraryMarks.Contains($Mark)) { throw "知らない印です（$Mark）。" }
  $text = (([string]$Memo) -replace '[\r\n]+', ' ').Trim()
  if ($text.Length -gt $script:LibraryMemoMax) { throw "メモは $($script:LibraryMemoMax) 字までです（今 $($text.Length) 字）。" }
  $n = ConvertTo-LibraryNote $(if ($Notes.ContainsKey($Key)) { $Notes[$Key] } else { @{} })
  $n.mark = $Mark; $n.memo = $text; $n.at = (Get-Date).ToString('s')
  if (-not (Test-LibraryNoteUsed $n)) { $Notes.Remove($Key); return }
  $Notes[$Key] = $n
}

# 起動する exe（作品のフォルダからの相対パス）を覚える。印・メモ・遊んだ記録はそのまま
function Set-LibraryExe($Notes, [string]$Key, [string]$Exe) {
  $n = ConvertTo-LibraryNote $(if ($Notes.ContainsKey($Key)) { $Notes[$Key] } else { @{} })
  $n.exe = [string]$Exe; $n.at = (Get-Date).ToString('s')
  $Notes[$Key] = $n
}

# ---------- 3. 起動 ----------

# ゲームではない exe（アンインストーラー・インストーラー・クラッシュの報告・ランタイムの入れ物など）
$script:NotGameExeRe = '^(?:unins\d*|uninstall(?:er)?|setup|install(?:er)?|unitycrashhandler(?:32|64)?|crashpad_handler|notification_helper|vc_?redist.*|dxsetup|dxwebsetup|nwjc|payload|zsync|zsyncmake)\.exe$'

# 作品のフォルダ（$Path）で、ゲームの本体（Get-GameRoot）の直下にある起動できる exe。$Path からの相対パスを名前順で返す。
# アーカイブ・ないパスは空
function Get-GameExes([string]$Path) {
  if (-not $Path -or -not [IO.Directory]::Exists($Path)) { return @() }
  $root = Get-GameRoot $Path
  $base = $Path.TrimEnd('\')
  $prefix = if ($root.TrimEnd('\').Length -gt $base.Length) { $root.TrimEnd('\').Substring($base.Length + 1) + '\' } else { '' }
  $names = @()
  try {
    foreach ($f in [IO.Directory]::EnumerateFiles($root, '*.exe')) {
      $n = [IO.Path]::GetFileName($f)
      if ($n -notmatch $script:NotGameExeRe) { $names += $n }
    }
  } catch { }
  return @($names | Sort-Object | ForEach-Object { $prefix + $_ })
}

# 起動するものを決める。$Exe（画面で選んだもの）→ $Saved（覚えたもの。もうなければ使わない）→ 1 つだけならそれ。
# 決まらなければ Choose に一覧を入れて返す（File は $null）。一覧にない $Exe・exe がないときは throw
function Resolve-LaunchTarget([string]$Path, [string]$Exe, [string]$Saved) {
  $list = @(Get-GameExes $Path)
  if (-not $list.Count) { throw '起動できる exe が見つかりません。フォルダを開いて確かめてください。' }
  $pick = $null
  if ($Exe) {
    $pick = @($list | Where-Object { $_ -eq $Exe })[0]
    if (-not $pick) { throw '起動できる exe の一覧にないものです。集め直してから選んでください。' }
  } elseif ($Saved -and @($list | Where-Object { $_ -eq $Saved }).Count) {
    $pick = @($list | Where-Object { $_ -eq $Saved })[0]
  } elseif ($list.Count -eq 1) {
    $pick = $list[0]
  }
  if (-not $pick) { return [pscustomobject]@{ File = $null; Dir = $null; Rel = ''; Choose = $list } }
  $file = Join-Path $Path $pick
  [pscustomobject]@{ File = $file; Dir = (Split-Path -Parent $file); Rel = $pick; Choose = @() }
}

# ---------- 4. 表紙 ----------

$script:CoverMaxBytes = 2MB
$script:DLsiteInfoUrl = 'https://www.dlsite.com/maniax/product/info/ajax?cdn_cache_min=1&product_id='

# DLsite の作品情報（product/info/ajax の答え）→ @{ RJ番号 = @{ Title; Image } }。
# Image は img.dlsite.jp の https の URL だけ（ほかは空）。答えが読めなければ throw
function ConvertFrom-DLsiteInfo([string]$Json) {
  $o = $Json | ConvertFrom-Json
  $res = @{}
  if ($null -eq $o -or $o -is [array]) { return $res }
  foreach ($p in $o.PSObject.Properties) {
    $v = $p.Value
    if (-not $v) { continue }
    $img = [string]$v.work_image
    if ($img.StartsWith('//')) { $img = 'https:' + $img }
    $u = $null
    if (-not ([Uri]::TryCreate($img, [UriKind]::Absolute, [ref]$u)) -or $u.Scheme -ne 'https' -or $u.Host -ne 'img.dlsite.jp') { $img = '' }
    $res[$p.Name.ToUpperInvariant()] = [pscustomobject]@{ Title = [string]$v.work_name; Image = $img }
  }
  return $res
}

# covers\index.json。形: { RJ番号: { title; file; missing; at } }。戻り値: RJ番号 → @{ title; file; missing; at }
function Read-CoverIndex([string]$Dir) {
  $idx = @{}
  $p = Join-Path $Dir 'index.json'
  if (-not (Test-Path -LiteralPath $p)) { return $idx }
  try {
    $o = Get-Content -LiteralPath $p -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($q in $o.PSObject.Properties) {
      $v = $q.Value
      $idx[$q.Name] = @{ title = [string]$v.title; file = [string]$v.file; missing = [bool]$v.missing; at = [string]$v.at }
    }
  } catch {
    Save-BrokenCopy $p | Out-Null
    return @{}
  }
  return $idx
}

function Save-CoverIndex([string]$Dir, $Index) {
  $o = [ordered]@{}
  foreach ($k in @($Index.Keys | Sort-Object)) {
    $v = $Index[$k]
    $o[$k] = [ordered]@{ title = [string]$v.title; file = [string]$v.file; missing = [bool]$v.missing; at = [string]$v.at }
  }
  Write-TextFileSafely (Join-Path $Dir 'index.json') (ConvertTo-Json -InputObject $o -Depth 4)
}

# ネットから文字を取る（UTF-8 で読む）。取れなければ throw（表紙を取る処理が理由を出す）。
# owned-stores.ps1 の Get-WebTextUtf8（取れなければ $null）とは別の名前にする（同じ名前だと、あとで読んだほうが上書きする）
function Get-CoverWebText([string]$Url) {
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  # 進み具合の表示があると、1 回に 0.5〜1 秒余計にかかる（PowerShell 5.1）
  $ProgressPreference = 'SilentlyContinue'
  $res = Invoke-WebRequest -Uri $Url -UseBasicParsing -UserAgent 'Mozilla/5.0' -TimeoutSec 30
  $ms = New-Object IO.MemoryStream
  $res.RawContentStream.Position = 0; $res.RawContentStream.CopyTo($ms)
  return [Text.Encoding]::UTF8.GetString($ms.ToArray())
}

# ネットからバイト列を取る。$Referer があれば付ける（Getchu は付けないと画像を断る）。戻り値 @{ Bytes; Type（Content-Type） }
function Get-WebBytes([string]$Url, [string]$Referer = '') {
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  $ProgressPreference = 'SilentlyContinue'
  $p = @{ Uri = $Url; UseBasicParsing = $true; UserAgent = 'Mozilla/5.0'; TimeoutSec = 30 }
  if ($Referer) { $p.Headers = @{ Referer = $Referer } }
  $res = Invoke-WebRequest @p
  $ms = New-Object IO.MemoryStream
  $res.RawContentStream.Position = 0; $res.RawContentStream.CopyTo($ms)
  return @{ Bytes = $ms.ToArray(); Type = [string]$res.Headers['Content-Type'] }
}

# 表紙を探す鍵。RJ番号があればそれ、なければ名前の頭の「Steam 番号」などお店の番号。どちらもなければ ''
function Get-LibraryCoverKey($Item) {
  if (-not $Item) { return '' }
  if ($Item.Code) { return ([string]$Item.Code).ToUpperInvariant() }
  $c = Get-WorkCode ([string]$Item.Name)
  if (Test-StoreCode $c) { return $c }
  return ''
}

# 表紙のファイル名（拡張子なし）。「Steam 1234560」→「Steam_1234560」
function Get-CoverFileStem([string]$Key) { return ($Key -replace ' ', '_') }

# 1 件の表紙を保存し、$Idx と $R（数）を直す。$W = @{ Title; Image; Referer }（$null は見つからない）
function Save-OneCover([string]$Key, $W, [string]$Dir, $Idx, $R, [scriptblock]$FetchBytes, [int]$GapMs) {
  $now = (Get-Date).ToString('s')
  if (-not $W -or -not $W.Image) {
    $Idx[$Key] = @{ title = $(if ($W) { [string]$W.Title } else { '' }); file = ''; missing = $true; at = $now }
    $R.Missing++
    return
  }
  try {
    if ($GapMs) { Start-Sleep -Milliseconds ([Math]::Min($GapMs, 300)) }
    $img = & $FetchBytes $W.Image ([string]$W.Referer)
    $ext = switch -regex ([string]$img.Type) { '^image/jpe?g' { '.jpg'; break } '^image/png' { '.png'; break } '^image/webp' { '.webp'; break } default { '' } }
    if (-not $ext) { throw "画像ではありません（$($img.Type)）" }
    if (@($img.Bytes).Length -gt $script:CoverMaxBytes) { throw '画像が大きすぎます（2 MB まで）' }
    $file = (Get-CoverFileStem $Key) + $ext
    [IO.File]::WriteAllBytes((Join-Path $Dir $file), [byte[]]$img.Bytes)
    $Idx[$Key] = @{ title = [string]$W.Title; file = $file; missing = $false; at = $now }
    $R.Got++
  } catch { $R.Failed++; $R.Error = $_.Exception.Message }
}

# 表紙のない作品（$Codes のうち index.json にないもの）の表紙を取り、画像を $Dir に保存する。
#   RJ番号は DLsite の作品情報を 30 件ずつ、Steam などお店の番号は 1 件ずつ（Get-StoreCover）。ほかの形（自分で入れた作品名など）は飛ばす
#   見つからない（作品情報にない・画像がない）ものは missing として覚え、次は飛ばす。
#   つながらない・画像でない・2 MB を超えるものは覚えない（次に取り直す）。区切りごとに index.json を保存する（やめても取れた分は残る）
# $FetchText（URL → 文字）・$FetchBytes（URL, Referer → @{ Bytes; Type }）・$FetchStore（お店の番号 → @{ Title; Image; Referer }）は
# テストで差し替える。$Job があれば進み具合を書き、やめるを見る
# 戻り値: @{ Got; Missing; Failed; Error（最後の理由） }
function Update-Covers([string[]]$Codes, [string]$Dir, [scriptblock]$FetchText = $null, [scriptblock]$FetchBytes = $null, [int]$GapMs = 800, $Job = $null, [scriptblock]$FetchStore = $null) {
  if (-not $FetchText) { $FetchText = { param($u) Get-CoverWebText $u } }
  if (-not $FetchBytes) { $FetchBytes = { param($u, $ref) Get-WebBytes $u $ref } }
  # 年齢確認の cookie を使い回す（& で呼ぶので、この関数の $storeSessions が見える）
  $storeSessions = @{}
  if (-not $FetchStore) { $FetchStore = { param($c) Get-StoreCover $c $storeSessions } }
  New-Item -ItemType Directory -Force $Dir | Out-Null
  $idx = Read-CoverIndex $Dir
  $keys = @($Codes | Where-Object { $_ } | ForEach-Object {
      if ($_ -match '^(?:RJ|VJ|BJ|RE)\d+$') { $_.ToUpperInvariant() } elseif (Test-StoreCode $_) { $_ }
    } | Select-Object -Unique | Where-Object { -not $idx.ContainsKey($_) })
  $todo = @($keys | Where-Object { $_ -match '^(?:RJ|VJ|BJ|RE)\d+$' })
  $stores = @($keys | Where-Object { Test-StoreCode $_ })
  $r = @{ Got = 0; Missing = 0; Failed = 0; Error = '' }
  if ($Job) { $Job.Total = $keys.Count; $Job.Done = 0 }
  for ($i = 0; $i -lt $todo.Count; $i += 30) {
    if ($Job -and $Job.CancelRequested) { break }
    $chunk = @($todo[$i..([Math]::Min($i + 29, $todo.Count - 1))])
    if ($i -gt 0 -and $GapMs) { Start-Sleep -Milliseconds $GapMs }
    try { $info = ConvertFrom-DLsiteInfo (& $FetchText ($script:DLsiteInfoUrl + ($chunk -join ','))) }
    catch {
      $r.Failed += $chunk.Count; $r.Error = $_.Exception.Message
      if ($Job) { $Job.Done += $chunk.Count }
      continue
    }
    foreach ($c in $chunk) {
      if ($Job -and $Job.CancelRequested) { break }
      $w = $info[$c]
      $one = if ($w) { @{ Title = $w.Title; Image = $w.Image; Referer = '' } } else { $null }
      Save-OneCover $c $one $Dir $idx $r $FetchBytes $GapMs
      if ($Job) { $Job.Done++ }
    }
    Save-CoverIndex $Dir $idx
  }
  # お店は 1 件ずつ。間を空け、1 件ごとに index.json を保存する
  $first = -not $todo.Count
  foreach ($c in $stores) {
    if ($Job -and $Job.CancelRequested) { break }
    if (-not $first -and $GapMs) { Start-Sleep -Milliseconds $GapMs }
    $first = $false
    $w = $null
    try { $w = & $FetchStore $c }
    catch {
      $r.Failed++; $r.Error = $_.Exception.Message
      if ($Job) { $Job.Done++ }
      continue
    }
    Save-OneCover $c $w $Dir $idx $r $FetchBytes $GapMs
    if ($Job) { $Job.Done++ }
    Save-CoverIndex $Dir $idx
  }
  if ($keys.Count) { Save-CoverIndex $Dir $idx }
  return $r
}

# ---------- 5. 遊んだ時間 ----------
# ライブラリの「起動」で起動したゲームが終わるまでを数える（所持チェックのサーバーの輪の中で 5 秒おきに確かめる）。
# 「遊んでいる」とみなすのは、次のどれかが動いている間:
#   ・起動したプロセス
#   ・起動から 60 秒以内に生まれたその子・孫（Game.exe → nw.exe のように、ランチャーがすぐ終わるゲーム。親が終わっても親の番号は残る）
#   ・作品のフォルダの中の exe（親が分からなくても）
# 60 秒を過ぎて生まれたフォルダの外の子（ゲームから開いたブラウザなど）は数えない。番号の使い回しは、作られた時刻で見分ける

$script:PlayHandoffSeconds = 60   # 起動からこの秒数までに生まれた子・孫を追う
$script:PlayMaxGapSeconds = 60    # 確かめる間がこれを超えたら（スリープなど）、その間は数えない
$script:PlayEndMisses = 2         # 続けてこの回数見つからなければ終わり
$script:PlayFlushSeconds = 60     # これだけたまったら、遊んでいる途中でも記録に書く

# 今のプロセスの一覧（Toolhelp のスナップショット。WMI より速い）。戻り値: Id / ParentId / Path（取れなければ空）/ Created（取れなければ MinValue）
# C# は初めて呼んだときに作る（裏の処理の runspace では作らない）
function Get-ProcessSnapshot {
  if (-not ('OwnedProcs' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class OwnedProcs {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct PROCESSENTRY32W {
    public uint dwSize; public uint cntUsage; public uint th32ProcessID; public IntPtr th32DefaultHeapID; public uint th32ModuleID;
    public uint cntThreads; public uint th32ParentProcessID; public int pcPriClassBase; public uint dwFlags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szExeFile;
  }
  [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32FirstW(IntPtr h, ref PROCESSENTRY32W e);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32NextW(IntPtr h, ref PROCESSENTRY32W e);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool QueryFullProcessImageNameW(IntPtr h, uint flags, StringBuilder sb, ref uint size);
  [DllImport("kernel32.dll")] static extern bool GetProcessTimes(IntPtr h, out long created, out long exited, out long kernel, out long user);

  public class Info { public int Id; public int ParentId; public string Path; public DateTime Created; }

  public static List<Info> Snapshot() {
    var list = new List<Info>();
    IntPtr snap = CreateToolhelp32Snapshot(2 /* TH32CS_SNAPPROCESS */, 0);
    if (snap == new IntPtr(-1)) throw new InvalidOperationException("プロセスの一覧を取れません（" + Marshal.GetLastWin32Error() + "）");
    try {
      var e = new PROCESSENTRY32W();
      e.dwSize = (uint)Marshal.SizeOf(typeof(PROCESSENTRY32W));
      if (!Process32FirstW(snap, ref e)) return list;
      do {
        var i = new Info { Id = (int)e.th32ProcessID, ParentId = (int)e.th32ParentProcessID, Path = "", Created = DateTime.MinValue };
        IntPtr h = OpenProcess(0x1000 /* PROCESS_QUERY_LIMITED_INFORMATION */, false, e.th32ProcessID);
        if (h != IntPtr.Zero) {
          try {
            var sb = new StringBuilder(1024);
            uint n = (uint)sb.Capacity;
            if (QueryFullProcessImageNameW(h, 0, sb, ref n)) i.Path = sb.ToString(0, (int)n);
            long c, x, k, u;
            if (GetProcessTimes(h, out c, out x, out k, out u) && c > 0) i.Created = DateTime.FromFileTime(c);
          } finally { CloseHandle(h); }
        }
        list.Add(i);
      } while (Process32NextW(snap, ref e));
    } finally { CloseHandle(snap); }
    return list;
  }
}
'@
  }
  [OwnedProcs]::Snapshot()
}

# 作られた時刻が同じか（どちらか分からなければ同じとみなす。取り方で 1 秒未満ずれることがある）
function Test-SameCreated([datetime]$A, [datetime]$B) {
  if ($A -eq [datetime]::MinValue -or $B -eq [datetime]::MinValue) { return $true }
  [Math]::Abs(($A - $B).TotalSeconds) -lt 1
}

# 起動したものを数え始める。同じ作品を数えている途中なら、新しく数え始めず、そのプロセスも見る。
# $ProcessId が 0（起動したプロセスが分からない）なら、作品のフォルダの中の exe だけで見る
function Add-PlaySession([hashtable]$Sessions, [string]$Key, [string]$Path, [int]$ProcessId, [datetime]$Created, [datetime]$Now) {
  $s = $Sessions[$Key]
  if (-not $s) {
    $s = [pscustomobject]@{
      Key = $Key; Path = ([string]$Path).TrimEnd('\'); Started = $Now; LastCheck = $Now; LastSeen = $Now
      Pending = [double]0; Counted = $false; Misses = 0; Known = @{}
    }
    $Sessions[$Key] = $s
  }
  # Known: 追っているプロセスの番号 → @{ Created; Until（この時刻までに生まれた子を追う） }
  if ($ProcessId) { $s.Known[$ProcessId] = @{ Created = $Created; Until = $Now.AddSeconds($script:PlayHandoffSeconds) } }
}

# 遊んでいるか。起動から 60 秒以内に生まれた子・孫を Known に足していく
function Test-PlayAlive($Session, $Procs) {
  $procs = @($Procs | Where-Object { $_ })
  $added = $true
  while ($added) {
    $added = $false
    foreach ($p in $procs) {
      if ($Session.Known.ContainsKey([int]$p.Id)) { continue }
      $parent = $Session.Known[[int]$p.ParentId]
      if (-not $parent -or $p.Created -eq [datetime]::MinValue) { continue }
      if ($parent.Created -ne [datetime]::MinValue -and $p.Created -lt $parent.Created.AddSeconds(-1)) { continue }   # 親より前に作られた（番号の使い回し）
      if ($p.Created -gt $parent.Until) { continue }
      $Session.Known[[int]$p.Id] = @{ Created = $p.Created; Until = $parent.Until }
      $added = $true
    }
  }
  $prefix = $Session.Path + '\'
  foreach ($p in $procs) {
    $k = $Session.Known[[int]$p.Id]
    if ($k -and (Test-SameCreated $k.Created $p.Created)) { return $true }
    if ($p.Path -and ([string]$p.Path).StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) { return $true }
  }
  return $false
}

# 5 秒おきに呼ぶ。動いていれば前に確かめてからの秒数を足す（60 秒を超える間は足さない）。
# 続けて 2 回見つからなければ終わり。戻り値: 終わったもの（$Sessions から外す）
function Update-PlaySessions([hashtable]$Sessions, $Procs, [datetime]$Now) {
  $ended = @()
  foreach ($key in @($Sessions.Keys)) {
    $s = $Sessions[$key]
    $gap = ($Now - $s.LastCheck).TotalSeconds
    if (Test-PlayAlive $s $Procs) {
      if ($gap -gt 0 -and $gap -le $script:PlayMaxGapSeconds) { $s.Pending += $gap }
      $s.LastSeen = $Now
      $s.Misses = 0
    } else {
      $s.Misses++
      if ($s.Misses -ge $script:PlayEndMisses) { $ended += $s; $Sessions.Remove($key) }
    }
    $s.LastCheck = $Now
  }
  $ended
}

# 数えた分（1 秒単位）を作品の記録に足す。最後に遊んだ日時は最後に動いているのを見た時刻。
# 回数は、その起動で初めて足すときに 1 つ増やす（1 秒に満たないものは足さないので、すぐ落ちた起動は数えない）。戻り値: 足したか
function Add-LibraryPlay($Notes, $Session) {
  $secs = [long][Math]::Floor($Session.Pending)
  if ($secs -le 0) { return $false }
  $n = ConvertTo-LibraryNote $(if ($Notes.ContainsKey($Session.Key)) { $Notes[$Session.Key] } else { @{} })
  $n.playSeconds += $secs
  $n.lastPlayed = $Session.LastSeen.ToString('s')
  if (-not $Session.Counted) { $n.playCount++; $Session.Counted = $true }
  $Notes[$Session.Key] = $n
  $Session.Pending -= $secs
  return $true
}

# サーバーの輪から呼ぶ 1 回分。$Procs（Get-ProcessSnapshot）で確かめ、終わったもの・1 分たまったものを記録に書く。
# -Final（終了のとき）は、そこまで数えて全部書き、数えるのをやめる。
# 書けなければ、数えた分を戻して throw する（次の区切りで書き直す）。戻り値: 終わったもの
function Step-PlayTracking([hashtable]$Sessions, [string]$NotesPath, $Procs, [datetime]$Now, [switch]$Final) {
  $ended = @(Update-PlaySessions $Sessions $Procs $Now)
  if ($Final) { $ended += @($Sessions.Values); $Sessions.Clear() }
  $flush = @($ended) + @($Sessions.Values | Where-Object { $_.Pending -ge $script:PlayFlushSeconds })
  $flush = @($flush | Where-Object { $_.Pending -ge 1 })
  if ($flush.Count) {
    $before = @($flush | ForEach-Object { @{ S = $_; Pending = $_.Pending; Counted = $_.Counted } })
    try {
      $notes = Read-LibraryNotes $NotesPath
      foreach ($s in $flush) { [void](Add-LibraryPlay $notes $s) }
      Save-LibraryNotes $NotesPath $notes
    } catch {
      foreach ($b in $before) { $b.S.Pending = $b.Pending; $b.S.Counted = $b.Counted }
      # 終わったものは、次の区切りで書けるよう数えている一覧に戻す（終了のときは戻さない）
      if (-not $Final) { foreach ($s in $ended) { if ($s.Pending -ge 1 -and -not $Sessions.ContainsKey($s.Key)) { $Sessions[$s.Key] = $s } } }
      throw
    }
  }
  $ended
}

# ---------- 6. 画面に渡す形 ----------

# フォルダかファイルがあるか（Test-Path -LiteralPath と同じ答え。作品の数だけ呼ぶので、速い .NET で見る）
function Test-LibraryPathExists([string]$Path) {
  if (-not $Path) { return $false }
  return ([IO.Directory]::Exists($Path) -or [IO.File]::Exists($Path))
}

# 目録の行に、AS の結果（ConvertFrom-ASRows の戻り値）・印とメモ・表紙・遊んだ記録を付ける。あるかないかもここで確かめる
# $Sessions（数えている途中のもの）があれば、その分も足し、playing を真にする
function Get-LibraryDtos($Items, $ASInfo, $Notes, $Covers, $Sessions = $null) {
  $date = { param($d) if ($d -is [datetime] -and $d -ne [datetime]::MinValue) { $d.ToString('s') } else { $null } }
  foreach ($it in @($Items)) {
    if (-not $it) { continue }
    $key = Get-LibraryKey $it.Code $it.Path
    $n = if ($Notes -and $Notes.ContainsKey($key)) { ConvertTo-LibraryNote $Notes[$key] } else { $null }
    $ses = if ($Sessions -and $Sessions.ContainsKey($key)) { $Sessions[$key] } else { $null }
    $playSeconds = $(if ($n) { [long]$n.playSeconds } else { [long]0 }) + $(if ($ses) { [long][Math]::Floor($ses.Pending) } else { [long]0 })
    $playCount = $(if ($n) { [int]$n.playCount } else { 0 }) + $(if ($ses -and -not $ses.Counted) { 1 } else { 0 })
    $lastPlayed = if ($ses) { $ses.LastSeen.ToString('s') } elseif ($n -and $n.lastPlayed) { [string]$n.lastPlayed } else { $null }
    $ck = Get-LibraryCoverKey $it
    $c = if ($ck -and $Covers -and $Covers.ContainsKey($ck)) { $Covers[$ck] } else { $null }
    $a = if ($it.Code -and $ASInfo) { $ASInfo[$it.Code] } else { $null }
    [ordered]@{
      key = $key; path = $it.Path; name = $it.Name
      title = $(if ($c -and $c.title) { [string]$c.title } else { [string]$it.Name })
      code = [string]$it.Code; version = [string]$it.Version; isArchive = [bool]$it.IsArchive
      exists = (Test-LibraryPathExists ([string]$it.Path)); size = [long]$it.Size; modified = (& $date $it.Modified)
      saves = $(if ($it.Saves) { [ordered]@{ count = [int]$it.Saves.Count; bytes = [long]$it.Saves.Bytes; latest = (& $date $it.Saves.Latest) } } else { $null })
      as = $(if ($a) { [ordered]@{ found = [bool]$a.Found; kind = [string]$a.Kind; cmp = [string]$a.Cmp; latest = [string]$a.Version; patch = [bool]$a.Patch; url = [string]$a.Url } } else { $null })
      # ?v= に取った日時を付ける（取り直すと URL が変わる）。サーバーは ?v= 付きの表紙を「ずっと覚えてよい」で返すので、
      # ライブラリを開くたびに、表紙ごとに「変わったか」を聞きに来ない
      cover = $(if ($c -and $c.file) { '/covers/' + $c.file + $(if ($c.at) { '?v=' + [uri]::EscapeDataString([string]$c.at) } else { '' }) } else { $null })
      mark = $(if ($n) { [string]$n.mark } else { '' }); memo = $(if ($n) { [string]$n.memo } else { '' }); exe = $(if ($n) { [string]$n.exe } else { '' })
      playSeconds = $playSeconds; playCount = $playCount; lastPlayed = $lastPlayed; playing = [bool]$ses
    }
  }
}

# ---------- 7. 名前を変えた・消したあと ----------
# 名前の変更（とその取り消し）・重なった作品の削除のあと、目録（owned-library.json）と記録（owned-library-notes.json）を直す。
# 次に「調べ直す」まで、ライブラリに古いパスが残ったり、印・メモ・遊んだ時間が別の行に離れたりしないように。ディスクには触らない

# 鍵 $From の記録を $To へまとめ、$From を消す。$To にもあれば:
#   印・exe は $To を先に（なければ $From）。メモは違えば「$To / $From」（500 字を超えるなら $To だけ）
#   遊んだ秒数・回数は足す。最後に遊んだ日・変えた日時は新しいほう
function Merge-LibraryNote($Notes, [string]$From, [string]$To) {
  if (-not $Notes -or -not $From -or -not $To -or $From -eq $To -or -not $Notes.ContainsKey($From)) { return }
  $f = ConvertTo-LibraryNote $Notes[$From]
  $Notes.Remove($From)
  if (-not $Notes.ContainsKey($To)) { $Notes[$To] = $f; return }
  $t = ConvertTo-LibraryNote $Notes[$To]
  $later = { param([string]$a, [string]$b) if ([string]::CompareOrdinal($a, $b) -ge 0) { $a } else { $b } }
  $memo = if (-not $t.memo) { $f.memo } elseif (-not $f.memo -or $f.memo -eq $t.memo) { $t.memo } else {
    $j = $t.memo + ' / ' + $f.memo
    if ($j.Length -gt 500) { $t.memo } else { $j }
  }
  $Notes[$To] = @{
    mark = $(if ($t.mark) { $t.mark } else { $f.mark }); memo = $memo; exe = $(if ($t.exe) { $t.exe } else { $f.exe })
    at = (& $later $t.at $f.at); playSeconds = [long]$t.playSeconds + [long]$f.playSeconds
    lastPlayed = (& $later $t.lastPlayed $f.lastPlayed); playCount = [int]$t.playCount + [int]$f.playCount
  }
}

# パス $Path が $Base そのものか、その中か（大文字小文字は見ない）。当たれば新しい根 $NewBase に付け替えたパス、外れなら $null
function Convert-UnderPath([string]$Path, [string]$Base, [string]$NewBase) {
  if ($Path.Equals($Base, [StringComparison]::OrdinalIgnoreCase)) { return $NewBase }
  if ($Path.StartsWith($Base + '\', [StringComparison]::OrdinalIgnoreCase)) { return $NewBase + $Path.Substring($Base.Length) }
  return $null
}

# 目録の作品の鍵をすべて集める（大文字小文字は見ない）
function Get-LibraryKeySet($Catalog) {
  $set = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
  foreach ($it in @($Catalog.Items)) { if ($it) { [void]$set.Add((Get-LibraryKey $it.Code $it.Path)) } }
  ,$set
}

# 名前を変えた: $Moves は @(古いパス, 新しいパス) の並び（変えた順。取り消しなら戻した順）。
#   そのもの → パス・名前・版・番号を新しい名前から。番号は名前から読む。名前になければ、前の番号は名前から読んだものでないときだけ保つ（ブックマーク由来）
#   その中の作品 → パスだけ付け替える
#   鍵が変わった作品の記録は新しい鍵へ移す（同じ鍵の作品がまだ目録にあれば動かさない）
# 戻り値: 目録が変わったか
function Move-LibraryPaths($Catalog, $Notes, $Moves) {
  if (-not $Catalog) { return $false }
  $changed = $false
  $pairs = New-Object System.Collections.ArrayList
  foreach ($m in @($Moves)) {
    if (-not $m -or @($m).Count -lt 2) { continue }
    $old = ([string]$m[0]).TrimEnd('\'); $new = ([string]$m[1]).TrimEnd('\')
    if (-not $old -or -not $new) { continue }
    foreach ($it in @($Catalog.Items)) {
      if (-not $it) { continue }
      $np = Convert-UnderPath ([string]$it.Path) $old $new
      if ($null -eq $np) { continue }
      $oldKey = Get-LibraryKey $it.Code $it.Path
      if ($np -eq $new) {
        # 新しい版を取り込んだとき（アーカイブ → 展開したフォルダ）は、フォルダとして扱う
        if ($it.IsArchive -and [IO.Directory]::Exists($np)) { $it.IsArchive = $false }
        $leaf = [IO.Path]::GetFileName($np)
        $name = if ($it.IsArchive) { [IO.Path]::GetFileNameWithoutExtension($leaf) } else { $leaf }
        $nameCode = if ([string]$it.Name -match $script:CodeRe) { $Matches[1].ToUpperInvariant() } else { '' }
        $code = if ($name -match $script:CodeRe) { $Matches[1].ToUpperInvariant() }
          elseif ($it.Code -and ([string]$it.Code).ToUpperInvariant() -ne $nameCode) { [string]$it.Code }
          else { '' }
        $it.Name = $name; $it.Code = $code; $it.Version = (Get-FolderVersion $name)
      }
      $it.Path = $np
      $changed = $true
      $newKey = Get-LibraryKey $it.Code $it.Path
      if ($oldKey -ne $newKey) { [void]$pairs.Add(@($oldKey, $newKey)) }
    }
  }
  if ($Notes -and $pairs.Count) {
    $used = Get-LibraryKeySet $Catalog
    foreach ($p in $pairs) { if (-not $used.Contains($p[0])) { Merge-LibraryNote $Notes $p[0] $p[1] } }
  }
  return $changed
}

# 重なった作品を消した: $Removed は @(消したパス, 残したパス) の並び。
#   消したもの（とその中の作品）を目録から外す。その鍵を使う作品がもうなければ、記録を残したほうの鍵へまとめる
#   残したほうの鍵は目録の行から。目録になければ、残したパス（名前に番号があれば番号）から
# 戻り値: 目録が変わったか
function Remove-LibraryPaths($Catalog, $Notes, $Removed) {
  if (-not $Catalog) { return $false }
  $changed = $false
  foreach ($r in @($Removed)) {
    if (-not $r -or @($r).Count -lt 1) { continue }
    $del = ([string]$r[0]).TrimEnd('\'); $kept = if (@($r).Count -gt 1) { ([string]$r[1]).TrimEnd('\') } else { '' }
    if (-not $del) { continue }
    $rest = New-Object System.Collections.ArrayList
    $gone = New-Object System.Collections.ArrayList
    foreach ($it in @($Catalog.Items)) {
      if (-not $it) { continue }
      if ($null -ne (Convert-UnderPath ([string]$it.Path) $del $del)) { [void]$gone.Add((Get-LibraryKey $it.Code $it.Path)) }
      else { [void]$rest.Add($it) }
    }
    if (-not $gone.Count) { continue }
    $Catalog.Items = [object[]]$rest.ToArray()
    $changed = $true
    if (-not $Notes -or -not $kept) { continue }
    $ki = @($rest | Where-Object { ([string]$_.Path).Equals($kept, [StringComparison]::OrdinalIgnoreCase) }) | Select-Object -First 1
    $keptKey = if ($ki) { Get-LibraryKey $ki.Code $ki.Path } else {
      $code = if ([IO.Path]::GetFileName($kept) -match $script:CodeRe) { $Matches[1].ToUpperInvariant() } else { '' }
      Get-LibraryKey $code $kept
    }
    $used = Get-LibraryKeySet $Catalog
    foreach ($k in @($gone | Select-Object -Unique)) { if (-not $used.Contains($k)) { Merge-LibraryNote $Notes $k $keptKey } }
  }
  return $changed
}

# 所持チェックの外（エクスプローラーなど）で消した・動かした作品を目録から外す。
# 作品のあるゲームフォルダ（$GameDirs のどれか）は開けるのに、その作品だけ見つからないものを外す。
# ゲームフォルダごと見つからない（USB メモリを抜いた・NAS が止まっているなど）ときや、ゲームフォルダの外のものは外さない。
# 印・メモ・遊んだ時間（owned-library-notes.json）はそのまま（同じ作品を入れ直したときに付いてくるように）。戻り値: 外した数
function Remove-LibraryGone($Catalog, [string[]]$GameDirs) {
  if (-not $Catalog) { return 0 }
  $bases = @(foreach ($d in @($GameDirs)) {
      if (-not $d) { continue }
      try { $b = [IO.Path]::GetFullPath($d).TrimEnd('\') } catch { continue }
      if (Test-Path -LiteralPath $b -PathType Container) { $b + '\' }
    })
  if (-not $bases.Count) { return 0 }
  $n = 0
  # ライブラリを開くたびに全部の作品で行うので、Where-Object と Test-Path ではなく、ループと .NET で見る（2000 作品で 0.5 秒ほど違う）
  $rest = @(foreach ($it in @($Catalog.Items)) {
      if (-not $it) { continue }
      $p = [string]$it.Path
      $under = $false
      foreach ($b in $bases) { if ($p.StartsWith($b, [StringComparison]::OrdinalIgnoreCase)) { $under = $true; break } }
      if ($under -and -not (Test-LibraryPathExists $p)) { $n++; continue }
      $it
    })
  if ($n) { $Catalog.Items = [object[]]$rest }
  return $n
}
