# owned-library.ps1 — 所持チェックの「ライブラリ」（持っている作品の目録・印とメモ・起動する exe・表紙）。画面なし。
# owned-core.ps1・owned-identify.ps1・owned-dedupe.ps1 のあとに読み込みます。
# ネットに送るのは、表紙を取るときの RJ番号だけです（DLsite の作品情報。今の作品名の取得と同じ所）。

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

# 目録（owned-library.json）。形: { ScannedAt; MissingDirs; Items: [ Get-LibraryItems の行 ] }
# ないときは空。読めない（壊れている）ときは、横に写しを残して空として読む
function Read-LibraryCatalog([string]$Path) {
  $empty = [pscustomobject]@{ ScannedAt = $null; MissingDirs = @(); Items = @() }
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
      MissingDirs = @($o.MissingDirs | Where-Object { $_ } | ForEach-Object { [string]$_ }); Items = $items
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

# owned-library-notes.json。形: { items: { 鍵: { mark; memo; exe; at } } }。戻り値: 鍵 → @{ mark; memo; exe; at }
function Read-LibraryNotes([string]$Path) {
  $notes = @{}
  if (-not (Test-Path -LiteralPath $Path)) { return $notes }
  try {
    $o = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($o.items) {
      foreach ($p in $o.items.PSObject.Properties) {
        $v = $p.Value
        $notes[$p.Name] = @{ mark = [string]$v.mark; memo = [string]$v.memo; exe = [string]$v.exe; at = [string]$v.at }
      }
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
    $v = $Notes[$k]
    $items[$k] = [ordered]@{ mark = [string]$v.mark; memo = [string]$v.memo; exe = [string]$v.exe; at = [string]$v.at }
  }
  Write-TextFileSafely $Path (ConvertTo-Json -InputObject ([ordered]@{ items = $items }) -Depth 5)
}

# 印（$script:LibraryMarks の鍵か空）と 1 行のメモ（改行は空白に、前後の空白は取る、500 字まで）を付ける。
# 全部空になり、起動する exe も覚えていなければ消す
function Set-LibraryNote($Notes, [string]$Key, [string]$Mark, [string]$Memo) {
  if (-not $Key) { throw '作品が指定されていません。' }
  $Mark = ([string]$Mark).Trim()
  if ($Mark -and -not $script:LibraryMarks.Contains($Mark)) { throw "知らない印です（$Mark）。" }
  $text = (([string]$Memo) -replace '[\r\n]+', ' ').Trim()
  if ($text.Length -gt $script:LibraryMemoMax) { throw "メモは $($script:LibraryMemoMax) 字までです（今 $($text.Length) 字）。" }
  $exe = if ($Notes.ContainsKey($Key)) { [string]$Notes[$Key].exe } else { '' }
  if (-not $Mark -and -not $text -and -not $exe) { $Notes.Remove($Key); return }
  $Notes[$Key] = @{ mark = $Mark; memo = $text; exe = $exe; at = (Get-Date).ToString('s') }
}

# 起動する exe（作品のフォルダからの相対パス）を覚える。印とメモはそのまま
function Set-LibraryExe($Notes, [string]$Key, [string]$Exe) {
  $cur = if ($Notes.ContainsKey($Key)) { $Notes[$Key] } else { @{ mark = ''; memo = '' } }
  $Notes[$Key] = @{ mark = [string]$cur.mark; memo = [string]$cur.memo; exe = [string]$Exe; at = (Get-Date).ToString('s') }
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

# ネットから文字を取る（UTF-8 で読む）
function Get-WebTextUtf8([string]$Url) {
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  $res = Invoke-WebRequest -Uri $Url -UseBasicParsing -UserAgent 'Mozilla/5.0' -TimeoutSec 30
  $ms = New-Object IO.MemoryStream
  $res.RawContentStream.Position = 0; $res.RawContentStream.CopyTo($ms)
  return [Text.Encoding]::UTF8.GetString($ms.ToArray())
}

# ネットからバイト列を取る。戻り値 @{ Bytes; Type（Content-Type） }
function Get-WebBytes([string]$Url) {
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  $res = Invoke-WebRequest -Uri $Url -UseBasicParsing -UserAgent 'Mozilla/5.0' -TimeoutSec 30
  $ms = New-Object IO.MemoryStream
  $res.RawContentStream.Position = 0; $res.RawContentStream.CopyTo($ms)
  return @{ Bytes = $ms.ToArray(); Type = [string]$res.Headers['Content-Type'] }
}

# 表紙のない作品（$Codes のうち index.json にないもの）について、DLsite の作品情報を 30 件ずつ取り、画像を $Dir に保存する。
#   見つからない（作品情報にない・画像がない）ものは missing として覚え、次は飛ばす。
#   つながらない・画像でない・2 MB を超えるものは覚えない（次に取り直す）。区切りごとに index.json を保存する（やめても取れた分は残る）
# $FetchText（URL → 文字）・$FetchBytes（URL → @{ Bytes; Type }）はテストで差し替える。$Job があれば進み具合を書き、やめるを見る
# 戻り値: @{ Got; Missing; Failed; Error（最後の理由） }
function Update-Covers([string[]]$Codes, [string]$Dir, [scriptblock]$FetchText = $null, [scriptblock]$FetchBytes = $null, [int]$GapMs = 800, $Job = $null) {
  if (-not $FetchText) { $FetchText = { param($u) Get-WebTextUtf8 $u } }
  if (-not $FetchBytes) { $FetchBytes = { param($u) Get-WebBytes $u } }
  New-Item -ItemType Directory -Force $Dir | Out-Null
  $idx = Read-CoverIndex $Dir
  $todo = @($Codes | Where-Object { $_ } | ForEach-Object { $_.ToUpperInvariant() } | Select-Object -Unique | Where-Object { -not $idx.ContainsKey($_) })
  $r = @{ Got = 0; Missing = 0; Failed = 0; Error = '' }
  if ($Job) { $Job.Total = $todo.Count; $Job.Done = 0 }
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
      $now = (Get-Date).ToString('s')
      $w = $info[$c]
      if (-not $w -or -not $w.Image) {
        $idx[$c] = @{ title = $(if ($w) { $w.Title } else { '' }); file = ''; missing = $true; at = $now }
        $r.Missing++
      } else {
        try {
          if ($GapMs) { Start-Sleep -Milliseconds ([Math]::Min($GapMs, 300)) }
          $img = & $FetchBytes $w.Image
          $ext = switch -regex ([string]$img.Type) { '^image/jpe?g' { '.jpg'; break } '^image/png' { '.png'; break } '^image/webp' { '.webp'; break } default { '' } }
          if (-not $ext) { throw "画像ではありません（$($img.Type)）" }
          if (@($img.Bytes).Length -gt $script:CoverMaxBytes) { throw '画像が大きすぎます（2 MB まで）' }
          [IO.File]::WriteAllBytes((Join-Path $Dir "$c$ext"), [byte[]]$img.Bytes)
          $idx[$c] = @{ title = $w.Title; file = "$c$ext"; missing = $false; at = $now }
          $r.Got++
        } catch { $r.Failed++; $r.Error = $_.Exception.Message }
      }
      if ($Job) { $Job.Done++ }
    }
    Save-CoverIndex $Dir $idx
  }
  if ($todo.Count) { Save-CoverIndex $Dir $idx }
  return $r
}

# ---------- 5. 画面に渡す形 ----------

# 目録の行に、AS の結果（ConvertFrom-ASRows の戻り値）・印とメモ・表紙を付ける。あるかないかもここで確かめる
function Get-LibraryDtos($Items, $ASInfo, $Notes, $Covers) {
  $date = { param($d) if ($d -is [datetime] -and $d -ne [datetime]::MinValue) { $d.ToString('s') } else { $null } }
  foreach ($it in @($Items)) {
    if (-not $it) { continue }
    $key = Get-LibraryKey $it.Code $it.Path
    $n = if ($Notes -and $Notes.ContainsKey($key)) { $Notes[$key] } else { $null }
    $c = if ($it.Code -and $Covers -and $Covers.ContainsKey($it.Code)) { $Covers[$it.Code] } else { $null }
    $a = if ($it.Code -and $ASInfo) { $ASInfo[$it.Code] } else { $null }
    [ordered]@{
      key = $key; path = $it.Path; name = $it.Name
      title = $(if ($c -and $c.title) { [string]$c.title } else { [string]$it.Name })
      code = [string]$it.Code; version = [string]$it.Version; isArchive = [bool]$it.IsArchive
      exists = [bool](Test-Path -LiteralPath $it.Path); size = [long]$it.Size; modified = (& $date $it.Modified)
      saves = $(if ($it.Saves) { [ordered]@{ count = [int]$it.Saves.Count; bytes = [long]$it.Saves.Bytes; latest = (& $date $it.Saves.Latest) } } else { $null })
      as = $(if ($a) { [ordered]@{ found = [bool]$a.Found; kind = [string]$a.Kind; cmp = [string]$a.Cmp; latest = [string]$a.Version; patch = [bool]$a.Patch; url = [string]$a.Url } } else { $null })
      cover = $(if ($c -and $c.file) { '/covers/' + $c.file } else { $null })
      mark = $(if ($n) { [string]$n.mark } else { '' }); memo = $(if ($n) { [string]$n.memo } else { '' }); exe = $(if ($n) { [string]$n.exe } else { '' })
    }
  }
}
