# owned-identify.ps1 — 所持チェックの「ブックマークにない作品」の見分け・手がかり・DLsite 検索（画面なし）。owned-core.ps1 のあとに読み込みます。
# ネットに送るのは、検索する言葉（ゲームの中の作品名か、フォルダ名を整えたもの）だけです。

# ---------- 1. 作品の見分け ----------

# 直下にゲームの印があるか：.exe ファイル、*_Data フォルダ、www フォルダ、data\System.json、Game.ini、package.json
# （作品ごとに何度も呼ぶので、Join-Path ではなく [IO.Path]::Combine を使う。Join-Path は 1 回ごとに重い）
function Test-GameFolder([string]$Path) {
  if (-not [IO.Directory]::Exists($Path)) { return $false }
  foreach ($rel in 'data\System.json', 'Game.ini', 'package.json') {
    if ([IO.File]::Exists([IO.Path]::Combine($Path, $rel))) { return $true }
  }
  if ([IO.Directory]::Exists([IO.Path]::Combine($Path, 'www'))) { return $true }
  try {
    foreach ($f in [IO.Directory]::EnumerateFiles($Path, '*.exe')) { return $true }
    foreach ($d in [IO.Directory]::EnumerateDirectories($Path, '*_Data')) { return $true }
  } catch { }
  return $false
}

# パスの親を順にたどる（自分は含まない）
# （作品ごとに何度も呼ぶので、中身は C#：owned-core.ps1 の OwnedMatch2.Ancestors）
function Get-PathAncestors([string]$Path) { [OwnedMatch2]::Ancestors($Path) }

# 名前に RJ番号のない手元の作品（ブックマークに当たらないもの）を見分ける。
#   作品のもと（ユニット）：
#     ・印のあるフォルダ（外側に印のあるフォルダがないもの。その下の候補はゲームの中のフォルダとして除く）
#     ・アーカイブ（ゲームのフォルダの中にあるものは除く）
#     ・印のない候補で、下に候補の印のあるフォルダがなく、直下の子にディスクで見て印のあるフォルダがちょうど1つのもの
#       （「Game」「data」のような名前の子は Get-GameCandidates が候補から除くので、ディスクで確かめる。そのフォルダ自身を作品にする）
#   印のあるフォルダのすぐ外側が印のない候補で、その下にあるユニットがそれ1つだけなら、外側を作品にする（「作品名\Game\Game.exe」「作品\作品」）。
#   ほかにアーカイブや別の作品があるなら（サークルのフォルダ）、まとめない。最後に、作品の下にある作品は除く
#   $ExcludePaths（ブックマークで当たった候補・「たぶん」の候補）とその親、② のゲームフォルダとその親は除く
# 戻り値: Path / OldName / IsArchive の一覧
function Get-UnknownWorks($Candidates, [string[]]$ExcludePaths, [string[]]$GameDirs) {
  $blocked = @{}
  foreach ($r in @($ExcludePaths)) {
    if (-not $r) { continue }
    $r = $r.TrimEnd('\'); $blocked[$r] = $true
    foreach ($a in @(Get-PathAncestors $r)) { $blocked[$a] = $true }
  }
  foreach ($u in @(Get-WorkUnits $Candidates $GameDirs)) {
    if ($u.Name -match $script:CodeRe) { continue }
    if ($blocked.ContainsKey($u.Path)) { continue }
    [pscustomobject]@{ Path = $u.Path; OldName = $u.Name; IsArchive = $u.IsArchive }
  }
}

# 手元の作品の単位を見分ける（Get-UnknownWorks の見分け方。名前に番号があるものも返す）。
#   ② のゲームフォルダとその親は除く。作品の下にある作品は除く
# 戻り値: Path / Name / IsArchive の一覧
function Get-WorkUnits($Candidates, [string[]]$GameDirs) {
  $byPath = @{}; $isDir = @{}
  foreach ($c in @($Candidates | ForEach-Object { $_ })) {
    $p = ([string]$c.Path).TrimEnd('\')
    $byPath[$p] = $c
    $isDir[$p] = [IO.Directory]::Exists($p)
  }
  $marker = @{}
  foreach ($p in @($byPath.Keys)) { if ($isDir[$p] -and (Test-GameFolder $p)) { $marker[$p] = $true } }
  # 親のどれかが $set に入っているか
  $inSet = { param([string]$p, [hashtable]$set) foreach ($a in [OwnedMatch2]::Ancestors($p)) { if ($set.ContainsKey($a)) { return $true } }; return $false }
  # 親のどれかに印のあるフォルダがある候補。候補ごとに 1 回だけ、ループで調べる
  # （候補ごとに scriptblock や Where-Object を何度も呼ぶと、2000 件で 1〜2 秒かかる）
  $underMarker = @{}
  foreach ($p in @($byPath.Keys)) { foreach ($a in [OwnedMatch2]::Ancestors($p)) { if ($marker.ContainsKey($a)) { $underMarker[$p] = $true; break } } }
  $topMarkers = @(foreach ($m in @($marker.Keys)) { if (-not $underMarker.ContainsKey($m)) { $m } })
  $archives = @(foreach ($p in @($byPath.Keys)) { if (-not $isDir[$p] -and -not $underMarker.ContainsKey($p)) { $p } })
  # 印のある候補を下に持つフォルダ
  $hasMarkerBelow = @{}
  foreach ($m in $topMarkers) { foreach ($a in [OwnedMatch2]::Ancestors($m)) { $hasMarkerBelow[$a] = $true } }
  $diskWorks = @()
  foreach ($p in @($byPath.Keys)) {
    if (-not $isDir[$p] -or $marker.ContainsKey($p) -or $hasMarkerBelow.ContainsKey($p) -or $underMarker.ContainsKey($p)) { continue }
    $kids = 0
    try { foreach ($d in [IO.Directory]::EnumerateDirectories($p)) { if (Test-GameFolder $d) { $kids++; if ($kids -gt 1) { break } } } } catch { }
    if ($kids -eq 1) { $diskWorks += $p }
  }
  # ディスクで見た作品のさらに下の候補は、その作品の中のもの
  $diskSet = @{}; foreach ($d in $diskWorks) { $diskSet[$d] = $true }
  if ($diskSet.Count) {
    $diskWorks = @(foreach ($d in $diskWorks) { if (-not (& $inSet $d $diskSet)) { $d } })
    $archives = @(foreach ($a in $archives) { if (-not (& $inSet $a $diskSet)) { $a } })
  }
  # フォルダごとに、その下にあるユニットの数
  $units = @($topMarkers) + @($archives) + @($diskWorks)
  $below = @{}
  foreach ($u in $units) { foreach ($a in [OwnedMatch2]::Ancestors($u)) { $below[$a] = 1 + [int]$below[$a] } }
  $works = [ordered]@{}
  foreach ($m in $topMarkers) {
    $w = $m
    $parent = [IO.Path]::GetDirectoryName($m)
    if ($parent -and $byPath.ContainsKey($parent) -and $isDir[$parent] -and [int]$below[$parent] -eq 1) { $w = $parent }
    $works[$w] = $false
  }
  foreach ($d in $diskWorks) { $works[$d] = $false }
  foreach ($a in $archives) { $works[$a] = $true }
  $workSet = @{}; foreach ($w in $works.Keys) { $workSet[$w] = $true }
  $blocked = @{}
  foreach ($r in @($GameDirs)) {
    if (-not $r) { continue }
    $r = $r.TrimEnd('\'); $blocked[$r] = $true
    foreach ($a in @(Get-PathAncestors $r)) { $blocked[$a] = $true }
  }
  foreach ($w in $works.Keys) {
    if ($blocked.ContainsKey($w)) { continue }
    $nested = $false
    foreach ($a in [OwnedMatch2]::Ancestors($w)) { if ($workSet.ContainsKey($a)) { $nested = $true; break } }
    if ($nested) { continue }
    # （Split-Path は 1 回ごとに重いので、.NET で名前を取る。$w は末尾の \ を外したパス）
    [pscustomobject]@{ Path = $w; Name = [IO.Path]::GetFileName($w); IsArchive = [bool]$works[$w] }
  }
}

# ---------- 2. 中の手がかりと検索する言葉 ----------

$script:InsideTextExt = '.txt', '.url', '.html', '.htm', '.md', '.ini', '.json', '.nfo'
# 1つの作品で見るファイルの数の上限（ゲームは数千ファイルあることがあるため。浅いところから見る）
$script:InsideMaxFiles = 5000

# フォルダの中のファイル名（$script:InsideMaxFiles 個まで）と、小さなテキストファイル（200KB 未満、50 個まで）の中身から RJ番号を探す。
# 戻り値: 見つけた順の RJ番号（大文字・重複なし）。アーカイブなら空
# ゲームは1作品で数万ファイルあることがあり、PowerShell のループでは遅いので、数える・読むところは C#（OwnedInside）で行う
if (-not ('OwnedInside' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Text.RegularExpressions;
public static class OwnedInside {
  public static string[] Find(string path, string pattern, int maxFiles, string[] textExt, long maxTextBytes, int maxTexts) {
    var found = new List<string>();
    if (!Directory.Exists(path)) return found.ToArray();
    var re = new Regex(pattern, RegexOptions.IgnoreCase);
    var exts = new HashSet<string>(textExt, StringComparer.OrdinalIgnoreCase);
    // 浅い階層から順に見る（readme などは浅いところにあることが多い）
    var files = new List<FileInfo>();
    var queue = new Queue<string>();
    queue.Enqueue(path);
    while (queue.Count > 0 && files.Count < maxFiles) {
      var d = new DirectoryInfo(queue.Dequeue());
      try {
        foreach (var f in d.EnumerateFiles()) { if (files.Count >= maxFiles) break; files.Add(f); }
        foreach (var s in d.EnumerateDirectories()) queue.Enqueue(s.FullName);
      } catch { }
    }
    foreach (var f in files) Add(found, re, f.Name);
    int n = 0;
    foreach (var f in files) {
      if (n >= maxTexts) break;
      long len; try { len = f.Length; } catch { continue; }
      if (len >= maxTextBytes || !exts.Contains(f.Extension)) continue;
      n++;
      try { Add(found, re, File.ReadAllText(f.FullName)); } catch { }
    }
    return found.ToArray();
  }
  // 何作品かを同時に調べる（ゲームフォルダが NAS などにあると、1ファイルごとの待ちが長いため）
  public static string[][] FindMany(string[] paths, string pattern, int maxFiles, string[] textExt, long maxTextBytes, int maxTexts, int parallel) {
    var result = new string[paths.Length][];
    var opt = new System.Threading.Tasks.ParallelOptions { MaxDegreeOfParallelism = Math.Max(1, parallel) };
    System.Threading.Tasks.Parallel.For(0, paths.Length, opt, i => {
      try { result[i] = Find(paths[i], pattern, maxFiles, textExt, maxTextBytes, maxTexts); } catch { result[i] = new string[0]; }
    });
    return result;
  }
  static void Add(List<string> found, Regex re, string s) {
    foreach (Match m in re.Matches(s)) { var c = m.Groups[1].Value.ToUpperInvariant(); if (!found.Contains(c)) found.Add(c); }
  }
}
'@
}
function Find-InsideCodes([string]$Path) {
  return [OwnedInside]::Find($Path, $script:CodeRe, $script:InsideMaxFiles, [string[]]$script:InsideTextExt, 200KB, 50)
}

# 同時に調べる作品の数
$script:InsideParallel = 8

# Find-InsideCodes を何作品か同時に行う。戻り値: パス → RJ番号の配列 のハッシュテーブル
function Find-InsideCodesMany([string[]]$Paths) {
  $out = @{}
  if (-not $Paths -or $Paths.Count -eq 0) { return $out }
  $r = [OwnedInside]::FindMany($Paths, $script:CodeRe, $script:InsideMaxFiles, [string[]]$script:InsideTextExt, 200KB, 50, $script:InsideParallel)
  for ($i = 0; $i -lt $Paths.Count; $i++) { $out[$Paths[$i]] = $r[$i] }
  return $out
}

function Read-JsonFile([string]$Path) {
  try { return (Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json) } catch { return $null }
}

# ゲームの中に書いてある作品名。なければ ''
#   ツクールMV/MZ の System.json の gameTitle → ツクールVX/XP の Game.ini の Title（Shift_JIS）→ package.json の window.title か name → Unity の *_Data\app.info の2行目
function Get-InnerGameTitle([string]$Path) {
  if (-not (Test-Path -LiteralPath $Path -PathType Container)) { return '' }
  foreach ($rel in 'data\System.json', 'www\data\System.json') {
    $p = Join-Path $Path $rel
    if (Test-Path -LiteralPath $p -PathType Leaf) { $j = Read-JsonFile $p; if ($j -and $j.gameTitle) { return ([string]$j.gameTitle).Trim() } }
  }
  $p = Join-Path $Path 'Game.ini'
  if (Test-Path -LiteralPath $p -PathType Leaf) {
    try {
      foreach ($l in [IO.File]::ReadAllLines($p, [Text.Encoding]::GetEncoding(932))) { if ($l -match '^\s*Title\s*=\s*(.+?)\s*$') { return $Matches[1] } }
    } catch { }
  }
  $p = Join-Path $Path 'package.json'
  if (Test-Path -LiteralPath $p -PathType Leaf) {
    $j = Read-JsonFile $p
    if ($j -and $j.window -and $j.window.title) { return ([string]$j.window.title).Trim() }
    if ($j -and $j.name) { return ([string]$j.name).Trim() }
  }
  foreach ($d in @(Get-ChildItem -LiteralPath $Path -Filter '*_Data' -Directory -Force -ErrorAction SilentlyContinue)) {
    $p = Join-Path $d.FullName 'app.info'
    if (Test-Path -LiteralPath $p -PathType Leaf) {
      try { $l = @([IO.File]::ReadAllLines($p, [Text.Encoding]::UTF8)); if ($l.Count -ge 2 -and $l[1].Trim()) { return $l[1].Trim() } } catch { }
    }
  }
  return ''
}

# テキストファイルを、文字コードを見分けて読む：BOM があればそれ、UTF-8 として正しければ UTF-8、ほかは Shift_JIS（日本語の readme に多い）
function Read-TextAnyEncoding([string]$Path) {
  $b = [IO.File]::ReadAllBytes($Path)
  if ($b.Length -ge 3 -and $b[0] -eq 0xEF -and $b[1] -eq 0xBB -and $b[2] -eq 0xBF) { return [Text.Encoding]::UTF8.GetString($b, 3, $b.Length - 3) }
  if ($b.Length -ge 2 -and $b[0] -eq 0xFF -and $b[1] -eq 0xFE) { return [Text.Encoding]::Unicode.GetString($b, 2, $b.Length - 2) }
  try { return (New-Object Text.UTF8Encoding($false, $true)).GetString($b) }
  catch { return [Text.Encoding]::GetEncoding(932).GetString($b) }
}

# readme らしいファイルの名前（拡張子を除いた名前の頭）
$script:ReadmeNameRe = '^(?:read[\s_-]?me|はじめに|始めに|お読みください|およみください|最初にお読み|必ずお読み|必読|説明書|取扱説明書|取り扱い説明書|マニュアル|manual|このゲームについて|ゲームについて|ゲーム説明|操作説明)'
# 「作品名：〇〇」のように、見出しの付いた行（【タイトル】〇〇 も）
$script:ReadmeLabelRe = '^[\s■□◆◇●○★☆・*#\-]*[【\[［]?\s*(?:作品名|作品タイトル|タイトル|ゲーム名|ゲームタイトル|ソフト名|製品名|title|game\s*title)\s*(?:[】\]］]\s*[:：]?|[:：])\s*(.+?)\s*$'
# 行の頭と終わりの飾り（■■ 〇〇 ■■、=== 〇〇 === など）
$script:ReadmeDecoRe = '^[\s■□◆◇●○★☆※=＝\-－─━_＿*＊#~〜・]+|[\s■□◆◇●○★☆※=＝\-－─━_＿*＊#~〜・]+$'

# readme の文字から作品名らしいもの。見出しの付いた行（作品名：〇〇）を先に探し、なければ最初の意味のある行。どちらもなければ ''
#   最初の行は、飾りを除いて 2〜60 文字のもの。「readme」「はじめに」などの見出しだけの行・URL・日付のような行は飛ばす（頭から 5 行まで見る）
function Get-ReadmeTitleFromText([string]$Text) {
  $lines = @(($Text -split "\r?\n") | Select-Object -First 80)
  foreach ($l in $lines) {
    if ($l -match $script:ReadmeLabelRe) {
      $v = ($Matches[1] -replace $script:ReadmeDecoRe, '' -replace '^[「『]|[」』]$', '').Trim()
      if ($v.Length -ge 2 -and $v.Length -le 80) { return $v }
    }
  }
  $seen = 0
  foreach ($l in $lines) {
    $v = ($l -replace '^#+\s*', '' -replace $script:ReadmeDecoRe, '').Trim()
    if (-not $v) { continue }
    $seen++
    if ($seen -gt 5) { break }
    $v = ($v -replace '^[【「『\[［](.+)[】」』\]］]$', '$1').Trim()
    if ($v.Length -lt 2 -or $v.Length -gt 60) { continue }
    # RJ番号の入った行（「作品番号 RJ01234567」など）も作品名ではない
    if ($v -match $script:ReadmeNameRe -or $v -match '(?i)https?://|^\d{2,4}[/.\-年]\d{1,2}' -or $v -match $script:CodeRe -or $v -notmatch '[\p{L}]') { continue }
    return $v
  }
  return ''
}

# フォルダ（と、すぐ下のフォルダ）の readme らしいテキストファイル（200KB 未満）から、作品名らしいものを $Max 個まで（重なりなし）。アーカイブ・ないパスは空
function Get-ReadmeTitles([string]$Path, [int]$Max = 2) {
  $out = New-Object System.Collections.Generic.List[string]
  if (-not $Path -or -not [IO.Directory]::Exists($Path)) { return $out.ToArray() }
  $dirs = @($Path)
  try { $dirs += @([IO.Directory]::EnumerateDirectories($Path)) } catch { }
  foreach ($d in $dirs) {
    $files = @()
    try { $files = @([IO.Directory]::EnumerateFiles($d) | Where-Object { [IO.Path]::GetExtension($_) -in '.txt', '.md', '' -and [IO.Path]::GetFileNameWithoutExtension($_) -match $script:ReadmeNameRe } | Sort-Object) } catch { }
    foreach ($f in $files) {
      try {
        if ((New-Object IO.FileInfo $f).Length -ge 200KB) { continue }
        $t = Get-ReadmeTitleFromText (Read-TextAnyEncoding $f)
      } catch { continue }
      if ($t -and -not $out.Contains($t)) { $out.Add($t) }
      if ($out.Count -ge $Max) { return $out.ToArray() }
    }
  }
  return $out.ToArray()
}

# フォルダ名（アーカイブなら拡張子を除く）から検索する言葉を作る：版・括弧の中・「体験版」などを除き、記号は空白1つにまとめる
function New-SearchTerm([string]$Name, [bool]$IsArchive) {
  $s = if ($IsArchive) { [IO.Path]::GetFileNameWithoutExtension($Name) } else { $Name }
  $s = $s.Normalize([Text.NormalizationForm]::FormKC)
  $s = $s -replace '\[[^\]]*\]|【[^】]*】|\([^)]*\)|〔[^〕]*〕', ' '
  $s = $s -replace '(?i)(?:(?<![a-z0-9])ver(?:sion)?\.?\s*|(?<![a-z0-9])v)\d+(?:[._\-]\d+)*[a-z]?(?![\w.])', ' '
  # 英語の語は単語のときだけ外す（Demon の demo・Industrial の trial・Patchwork の patch を消さない。Normalize-Title と同じ）
  $s = $s -replace '(?i)体験版|完全版|製品版|dl版|パッケージ版|日本語版|(?<![a-z])(?:trial|demo|english|translation|patch)(?![a-z])', ' '
  # v の付かない版（0.7.1EA・3.7.3 など、点で区切った数字）と、配布の印（win・Fixed など）
  $s = $s -replace '(?i)(?<![\p{L}\p{N}.])\d+(?:\.\d+)+[a-z]{0,3}(?![\p{L}\p{N}])', ' '
  $s = $s -replace '(?i)(?<![a-z])(win(?:dows)?(?:32|64)?|mac|linux|android|x64|x86|64bit|32bit|fixed|fix|ea|early access)(?![a-z])', ' '
  $s = $s -replace '[^\p{L}\p{N}]+', ' '
  return $s.Trim()
}

# 検索して 0 件だったときに使う、短くした言葉（最大2つ）。
# DLsite の検索は言葉をそのまま探すので、作品名が少し違う（ふりがな入りなど）・検索できない言葉が混ざると 0 件になるため
#   1. 空白で区切れていれば、一番長い部分  2. その前半（3文字以上のときだけ）。日本語などを含む言葉だけ
function Get-SearchFallbacks([string]$Term) {
  $out = New-Object System.Collections.Generic.List[string]
  # 英数字だけの言葉（英語版や DLsite 以外のお店の作品に多い）は、短くすると関係ない作品ばかり出るので短くしない
  if ($Term -notmatch '[^\x00-\x7F]') { return $out.ToArray() }
  $parts = @($Term -split '\s+' | Where-Object { $_ })
  if ($parts.Count -eq 0) { return $out.ToArray() }
  $longest = @($parts | Sort-Object Length -Descending)[0]
  if ($parts.Count -gt 1) { $out.Add($longest) }
  $half = $longest.Substring(0, [int][Math]::Ceiling($longest.Length / 2))
  if ($half.Length -ge 3 -and $half -ne $longest -and -not $out.Contains($half)) { $out.Add($half) }
  return $out.ToArray()
}

# ---------- 3. DLsite の検索と保存 ----------

$script:SearchFloors = 'maniax', 'home'   # R18 と全年齢の売り場

# DLsite の検索（/fsr/ajax/）の返事（JSON の中に HTML）から、作品を上から5件（同じ番号は1つ）読む。形が違えば空
# 戻り値: Code / Title の一覧
function ConvertFrom-DLsiteSearch([string]$Json) {
  $out = New-Object System.Collections.Generic.List[object]
  try { $html = [string]($Json | ConvertFrom-Json).search_result } catch { return $out.ToArray() }
  if (-not $html) { return $out.ToArray() }
  $re = '<dd class="work_name">.*?<a [^>]*href="[^"]*/product_id/((?:RJ|VJ|BJ|RE)\d{6,8})\.html"[^>]*title="([^"]*)"'
  foreach ($m in [regex]::Matches($html, $re, 'Singleline')) {
    $code = $m.Groups[1].Value.ToUpperInvariant()
    if (@($out | Where-Object Code -eq $code).Count) { continue }
    $out.Add([pscustomobject]@{ Code = $code; Title = [System.Web.HttpUtility]::HtmlDecode($m.Groups[2].Value) })
    if ($out.Count -ge 5) { break }
  }
  return $out.ToArray()
}

# DLsite の検索の URL。空白を %20 にすると DLsite が 403 で断るので + にする（+ そのものは %2B になる）
function Get-DLsiteSearchUrl([string]$Floor, [string]$Term) {
  return "https://www.dlsite.com/$Floor/fsr/ajax/=/language/jp/keyword/$([uri]::EscapeDataString($Term) -replace '%20', '+')/"
}

# いくつかの URL を同時に取る。戻り値: URL と同じ順の本文（取れなかったものは $null）。
# 待っている間は $Pump を呼ぶ（画面が止まらないように DoEvents を渡す）
function Get-WebTextsAsync([string[]]$Urls, [int]$TimeoutSec = 10, [scriptblock]$Pump = $null) {
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  Add-Type -AssemblyName System.Net.Http
  $client = New-Object System.Net.Http.HttpClient
  try {
    $client.Timeout = [TimeSpan]::FromSeconds($TimeoutSec)
    [void]$client.DefaultRequestHeaders.UserAgent.TryParseAdd('Mozilla/5.0')
    $tasks = @(foreach ($u in $Urls) { $client.GetAsync($u) })
    while (@($tasks | Where-Object { -not $_.IsCompleted }).Count) {
      if ($Pump) { & $Pump }
      Start-Sleep -Milliseconds 30
    }
    $out = New-Object 'object[]' $Urls.Count
    for ($i = 0; $i -lt $tasks.Count; $i++) {
      $t = $tasks[$i]
      if ($t.Status -ne 'RanToCompletion' -or -not $t.Result.IsSuccessStatusCode) { continue }
      try { $out[$i] = [Text.Encoding]::UTF8.GetString($t.Result.Content.ReadAsByteArrayAsync().Result) } catch { }
    }
    return $out
  } finally { $client.Dispose() }
}

# 検索する言葉で DLsite の R18 と全年齢の売り場を同時に検索する（送るのは言葉だけ）。
# $Fetch は URL の配列を受け取り、同じ順の本文（取れなければ $null）を返す（テストで差し替える）
# 戻り値: Ok（どちらも返事が取れたか）/ Hits（Code / Title / Floor の一覧。R18 → 全年齢の順。取れた分）
function Search-DLsite([string]$Term, [int]$TimeoutSec = 10, [scriptblock]$Pump = $null, [scriptblock]$Fetch = $null) {
  $floors = @($script:SearchFloors)
  $urls = [string[]]@($floors | ForEach-Object { Get-DLsiteSearchUrl $_ $Term })
  $texts = if ($Fetch) { @(& $Fetch $urls) } else { @(Get-WebTextsAsync $urls $TimeoutSec $Pump) }
  $ok = $true
  $hits = New-Object System.Collections.Generic.List[object]
  for ($i = 0; $i -lt $floors.Count; $i++) {
    $body = if ($i -lt $texts.Count) { $texts[$i] } else { $null }
    if ($null -eq $body) { $ok = $false; continue }
    foreach ($h in @(ConvertFrom-DLsiteSearch ([string]$body))) {
      $hits.Add([pscustomobject]@{ Code = $h.Code; Title = $h.Title; Floor = $floors[$i] })
    }
  }
  return [pscustomobject]@{ Ok = $ok; Hits = $hits.ToArray() }
}

# Search-DLsite して、返事は取れたのに 0 件なら、短くした言葉（Get-SearchFallbacks）で検索し直す。
# 問い合わせの間は $GapMs あける（その間も $Pump を呼ぶ）。戻り値: Search-DLsite の結果に UsedTerm（最後に検索した言葉）を足したもの
function Search-DLsiteWithFallback([string]$Term, [int]$TimeoutSec = 10, [scriptblock]$Pump = $null, [scriptblock]$Fetch = $null, [int]$GapMs = 800) {
  $r = Search-DLsite $Term $TimeoutSec $Pump $Fetch
  $used = $Term
  if ($r.Ok -and @($r.Hits).Count -eq 0) {
    foreach ($f in @(Get-SearchFallbacks $Term)) {
      for ($w = 0; $w -lt $GapMs; $w += 50) { if ($Pump) { & $Pump }; Start-Sleep -Milliseconds 50 }
      $r = Search-DLsite $f $TimeoutSec $Pump $Fetch
      $used = $f
      if (-not $r.Ok -or @($r.Hits).Count -gt 0) { break }
    }
  }
  return [pscustomobject]@{ Ok = $r.Ok; Hits = $r.Hits; UsedTerm = $used }
}

# 自動でチェックを付けてよい番号：ゲームの中の作品名で検索したときだけ、正規化した作品名が検索した言葉と同じものが全体で1つならその番号。ほかは ''
function Select-AutoCode($Hits, [string]$Term, [bool]$FromInnerTitle) {
  if (-not $FromInnerTitle) { return '' }
  $t = Normalize-Title $Term
  if (-not $t) { return '' }
  $same = @(@($Hits) | Where-Object { $_ -and (Normalize-Title $_.Title) -eq $t } | ForEach-Object Code | Select-Object -Unique)
  if ($same.Count -eq 1) { return [string]$same[0] }
  return ''
}

# 検索の結果の保存（dlsite-search-cache.json）。形: { "検索語": { "Ok": true, "At": "yyyy-MM-dd", "Hits": [ { "Code", "Title", "Floor" } ] } }
function Read-SearchCache([string]$Path) {
  $c = @{}
  if (-not (Test-Path -LiteralPath $Path)) { return $c }
  try {
    $o = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($p in $o.PSObject.Properties) { $c[$p.Name] = [pscustomobject]@{ Ok = [bool]$p.Value.Ok; At = [string]$p.Value.At; Hits = @($p.Value.Hits | Where-Object { $_ }); V = [int]$p.Value.V } }
  } catch {
    # 読めなければ空として続ける。そのまま次の保存で上書きすると、前の検索結果が全部消えるので、横に写しを残す
    $kept = try { Save-BrokenCopy $Path } catch { $null }
    Write-Warning "検索の記録（$Path）を読めなかったので、$kept に写して、空として続けます: $($_.Exception.Message)"
    return @{}
  }
  return $c
}

# 保存した検索結果では足りず、検索が要るか。失敗したもの・前のやり方（V が 2 未満。0 件でも短くして検索し直さなかった）で 0 件だったものは検索する
function Test-SearchNeeded([hashtable]$Cache, [string]$Term) {
  if (-not $Cache.ContainsKey($Term)) { return $true }
  $e = $Cache[$Term]
  if (-not $e.Ok) { return $true }
  return (@($e.Hits | Where-Object { $_ }).Count -eq 0 -and [int]$e.V -lt 2)
}

function Save-SearchCache([string]$Path, [hashtable]$Cache) {
  $o = [ordered]@{}
  foreach ($k in @($Cache.Keys | Sort-Object)) { $v = $Cache[$k]; $o[$k] = [ordered]@{ Ok = [bool]$v.Ok; At = [string]$v.At; Hits = @($v.Hits); V = [int]$v.V } }
  # 読めないと空として扱い、次の保存で全部失われるので、途中で止まっても壊れないように差し替えで書く
  Write-TextFileSafely $Path ($o | ConvertTo-Json -Depth 6)
}
