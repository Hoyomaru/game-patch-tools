# owned-dedupe.ps1 — 所持チェックの「重なった作品を片付ける」処理（画面なし）。
# owned-core.ps1・owned-identify.ps1・owned-stores.ps1 のあとに読み込みます。ネットには何も送りません。
# 同じ作品のフォルダ・アーカイブが2つ以上あるものを組にし、1つ残してほかを消せるようにします。

# ゲーム本体ではないもの（パッチ・翻訳・特典・アップデート・サントラなど）。同じ番号でも重なりではないので、組に入れない
# 英語の語は単語のときだけ（Patchwork・Dispatch・Updated を外さない）。EngPatch・MTLtranslation のような言語の頭は付いてよい
$script:PatchNameRe = '(?i)翻訳|パッチ|日本語化|英語化|特典|おまけ|サントラ|画集|設定資料|アップデート|差分|追加|' +
  '(?<![a-z])(?:eng?|jpn?|jp|mtl|chs|cht|kor)?(?:patch(?:es)?|translations?|bonus(?:es)?|soundtracks?|updates?|ost|dlc)(?![a-z])'
# 分割アーカイブ（RJ01234567.part2 など）。1つだけ消すと全体が壊れるので、組に入れない
$script:SplitArchiveRe = '(?i)\.part\d+$'
# 名前で組にするときの、整えた名前の短さの基準（これより短いものは名前では組にしない）
$script:NameKeyMinLen = 4
# 英数字だけの名前は「game」「setup」などが偶然そろいやすいので、少し長くないと組にしない
$script:NameKeyMinLenAscii = 6

# ---------- 1. 名前から番号と比べる名前を読む ----------

# RJ番号（大文字）、名前の頭の「Steam 数字」「FANZA 番号」。なければ ''
function Get-WorkCode([string]$Name) {
  if ($Name -match $script:CodeRe) { return $Matches[1].ToUpperInvariant() }
  if ($Name -match '^(?i)\s*steam\s+(\d+)(?=\s|$)') { return "Steam $($Matches[1])" }
  if ($Name -match '^(?i)\s*fanza\s+([a-z0-9_]+)(?=\s|$)') { return "FANZA $($Matches[1].ToLowerInvariant())" }
  return ''
}

# 名前で比べるための形。頭の番号（RJ番号・Steam・FANZA）を外してから Normalize-Title。短すぎるものは ''
function Get-WorkNameKey([string]$Name) {
  $s = $Name -replace $script:CodeRe, ' '
  $s = $s -replace '^(?i)\s*(?:steam\s+\d+|fanza\s+[a-z0-9_]+)(?=\s|$)', ' '
  $k = Normalize-Title $s
  $min = if ($k -match '^[\x00-\x7F]*$') { $script:NameKeyMinLenAscii } else { $script:NameKeyMinLen }
  if ($k.Length -lt $min) { return '' }
  return $k
}

function Test-PatchName([string]$Name) { return [bool]($Name -match $script:PatchNameRe) }

# 体験版・言語など「版の種類」を表す語。Normalize-Title はこれらを外して名前をそろえるので、
# 名前が同じでも中身が違う（体験版と製品版、English と日本語）ものを見分けるために、元の名前から別に読む
$script:EditionRe = '体験版|完全版|製品版|dl版|パッケージ版|日本語版|英語版|中国語版|韓国語版|簡体|繁体|简体|繁體|中文|(?<![a-z])(?:trial|demo|english|eng|chinese|korean|translated|translation)(?![a-z])'
$script:TrialRe = '体験版|(?<![a-z])(?:trial|demo)(?![a-z])'

# 版の種類の印（見つかった語を小文字・重なりなし・並べ替えて「,」でつないだもの）。なければ ''
function Get-WorkEdition([string]$Name) {
  if (-not $Name) { return '' }
  $s = $Name.Normalize([Text.NormalizationForm]::FormKC).ToLowerInvariant()
  $words = @([regex]::Matches($s, $script:EditionRe) | ForEach-Object { $_.Value } | Sort-Object -Unique)
  return ($words -join ',')
}

# 体験版（trial・demo を含む）なら真
function Test-TrialName([string]$Name) {
  if (-not $Name) { return $false }
  return [bool]($Name.Normalize([Text.NormalizationForm]::FormKC).ToLowerInvariant() -match $script:TrialRe)
}

# ---------- 2. 組を作る ----------

# 片付けの一覧の1行
function New-DedupeItem([string]$Path, [bool]$IsArchive) {
  $leaf = Split-Path -Leaf $Path
  $name = if ($IsArchive) { [IO.Path]::GetFileNameWithoutExtension($leaf) } else { $leaf }
  $mod = [datetime]::MinValue
  try { $mod = (Get-Item -LiteralPath $Path -Force -ErrorAction Stop).LastWriteTime } catch { }
  [pscustomobject]@{
    Path = $Path; Name = $name; IsArchive = $IsArchive
    Code = (Get-WorkCode $name); NameKey = (Get-WorkNameKey $name); Version = (Get-FolderVersion $name)
    Modified = $mod; Size = [long]-1; CanRecycle = (Test-RecycleAvailable $Path); Keep = $false; Delete = $false
    Saves = $null
  }
}

# 同じ作品の組（2つ以上のもの）。Key / How（'code' か 'name'）/ Items
#   ・パッチ・翻訳は除く
#   ・番号の同じものを1組に。番号のないものは、名前が同じ番号の組がちょうど1つならそこへ入れる。
#     2つ以上の違う番号の組に当たるものは、どちらの作品か決められないので、どこにも入れない
#   ・残った番号のないものは、名前ごとに組にする
function Get-DuplicateGroups($Items) {
  $all = @($Items | Where-Object { $_ -and -not (Test-PatchName $_.Name) -and -not ($_.IsArchive -and $_.Name -match $script:SplitArchiveRe) })
  $byCode = [ordered]@{}
  foreach ($it in $all) {
    if (-not $it.Code) { continue }
    if (-not $byCode.Contains($it.Code)) { $byCode[$it.Code] = New-Object System.Collections.Generic.List[object] }
    $byCode[$it.Code].Add($it)
  }
  # 名前 → それを持つ番号の一覧
  $codesByKey = @{}
  foreach ($code in $byCode.Keys) {
    foreach ($it in $byCode[$code]) {
      if (-not $it.NameKey) { continue }
      if (-not $codesByKey.ContainsKey($it.NameKey)) { $codesByKey[$it.NameKey] = @{} }
      $codesByKey[$it.NameKey][$code] = $true
    }
  }
  $byName = [ordered]@{}
  foreach ($it in $all) {
    if ($it.Code -or -not $it.NameKey) { continue }
    $hit = $codesByKey[$it.NameKey]
    if ($hit) {
      if ($hit.Count -eq 1) { $byCode[@($hit.Keys)[0]].Add($it) }
      continue
    }
    if (-not $byName.Contains($it.NameKey)) { $byName[$it.NameKey] = New-Object System.Collections.Generic.List[object] }
    $byName[$it.NameKey].Add($it)
  }
  foreach ($code in $byCode.Keys) {
    if ($byCode[$code].Count -ge 2) { [pscustomobject]@{ Key = $code; How = 'code'; Items = $byCode[$code].ToArray() } }
  }
  foreach ($k in $byName.Keys) {
    if ($byName[$k].Count -ge 2) { [pscustomobject]@{ Key = $k; How = 'name'; Items = $byName[$k].ToArray() } }
  }
}

# ---------- 3. 残すものを決める ----------

# 版を比べるための形。日付版なら @{ Kind = 'date'; Date }、番号なら @{ Kind = 'num'; Nums; Tail }。読めなければ $null
# 日付版とみなすのは「4 桁の年.月.日」か「2 桁の年.2 桁の月.2 桁の日」（23.11.13）で、本当にある日付のときだけ。
# 10.2.5 のような番号を日付と読まないよう、2 桁の年では月・日も 2 桁に限る。ない日付（23.02.30）は丸めずに番号とみなす
function ConvertTo-WorkVersion([string]$V) {
  if (-not $V) { return $null }
  $parts = @($V -split '[._\-]')
  if ($parts.Count -eq 3 -and ($parts -join '') -match '^\d+$' -and
      ($parts[0].Length -eq 4 -or ($parts[0].Length -eq 2 -and $parts[1].Length -eq 2 -and $parts[2].Length -eq 2))) {
    $y = [int]$parts[0]; if ($parts[0].Length -eq 2) { $y += 2000 }
    $m = [int]$parts[1]; $d = [int]$parts[2]
    if ($m -ge 1 -and $m -le 12 -and $d -ge 1 -and $d -le [DateTime]::DaysInMonth($y, $m)) {
      return @{ Kind = 'date'; Date = (New-Object DateTime($y, $m, $d)) }
    }
  }
  $nums = New-Object System.Collections.Generic.List[long]
  $tail = ''
  for ($i = 0; $i -lt $parts.Count; $i++) {
    if ($parts[$i] -notmatch '^(?i)(\d+)([a-z]*)$') { return $null }
    $nums.Add([long]$Matches[1])
    if ($Matches[2]) { if ($i -ne $parts.Count - 1) { return $null }; $tail = $Matches[2].ToLowerInvariant() }
  }
  return @{ Kind = 'num'; Nums = $nums.ToArray(); Tail = $tail }
}

# 1（A が新しい）/ -1 / 0（同じ）/ $null（比べられない：空・読めない・日付版と番号）
function Compare-WorkVersion([string]$A, [string]$B) {
  # 引数の $A・$B は [string] なので、別の名前に入れる（PowerShell の変数名は大文字小文字を区別しない）
  $va = ConvertTo-WorkVersion $A; $vb = ConvertTo-WorkVersion $B
  if (-not $va -or -not $vb -or $va.Kind -ne $vb.Kind) { return $null }
  if ($va.Kind -eq 'date') { return [Math]::Sign($va.Date.CompareTo($vb.Date)) }
  $n = [Math]::Max($va.Nums.Count, $vb.Nums.Count)
  for ($i = 0; $i -lt $n; $i++) {
    $x = if ($i -lt $va.Nums.Count) { $va.Nums[$i] } else { 0 }
    $y = if ($i -lt $vb.Nums.Count) { $vb.Nums[$i] } else { 0 }
    if ($x -ne $y) { return $(if ($x -gt $y) { 1 } else { -1 }) }
  }
  return [Math]::Sign([string]::CompareOrdinal($va.Tail, $vb.Tail))
}

# 残すもの（$Keep）に比べて、$It が「古いか同じ版」だと確かに言えるなら真。
# 版を比べられない（片方だけ版がある・番号と日付版）ときは、どちらが新しいかわからないので偽。どちらも版がなければ同じとみなす
function Test-NotNewerThan($It, $Keep) {
  if (-not $It.Version -and -not $Keep.Version) { return $true }
  $c = Compare-WorkVersion $Keep.Version $It.Version
  return ($null -ne $c -and $c -ge 0)
}

# 組の中で1つを残すもの（Keep = $true）に決め、最初の「消す」（Delete）を付ける。
# 残すもの：体験版より製品版 → 版が新しい（その中の版が互いに比べられるときだけ）→ フォルダ → 更新日時が新しい
# 最初から「消す」を付けるのは、同じものだと確かに言えるものだけ：番号の組で、残すものと
#   番号・整えた名前・版の種類（体験版・English など）が同じで、版が古いか同じ（比べられること）。
# 名前だけで当たったもの・名前の違うもの（前編/後編、特典など）・体験版や言語の違うもの・版を比べられないものは、
# 別のものかもしれないので付けない（一覧で選んでもらう）
function Set-DefaultKeep($Group) {
  $items = @($Group.Items)
  if ($items.Count -eq 0) { return }
  $cands = @($items | Where-Object { -not (Test-TrialName $_.Name) })
  if (-not $cands.Count) { $cands = $items }
  $comparable = $true
  for ($i = 0; $i -lt $cands.Count -and $comparable; $i++) {
    for ($j = $i + 1; $j -lt $cands.Count; $j++) {
      if ($null -eq (Compare-WorkVersion $cands[$i].Version $cands[$j].Version)) { $comparable = $false; break }
    }
  }
  if ($comparable -and $cands.Count -gt 1) {
    $best = $cands[0]
    foreach ($it in $cands) { if ((Compare-WorkVersion $it.Version $best.Version) -gt 0) { $best = $it } }
    $cands = @($cands | Where-Object { (Compare-WorkVersion $_.Version $best.Version) -eq 0 })
  }
  $folders = @($cands | Where-Object { -not $_.IsArchive })
  if ($folders.Count) { $cands = $folders }
  $keep = $cands[0]
  foreach ($it in $cands) { if ($it.Modified -gt $keep.Modified) { $keep = $it } }
  foreach ($it in $items) {
    $it.Keep = [object]::ReferenceEquals($it, $keep)
    $it.Delete = (-not $it.Keep) -and $Group.How -eq 'code' -and $it.Code -and $it.Code -eq $keep.Code -and
      $it.NameKey -eq $keep.NameKey -and (Get-WorkEdition $it.Name) -eq (Get-WorkEdition $keep.Name) -and (Test-NotNewerThan $it $keep)
  }
}

# ---------- 4. 大きさ・ごみ箱・消す・記録 ----------

# フォルダの中のファイルの大きさを足す。ゲームは数万ファイルあることがあり、NAS だと遅いので C# で並行して数える
if (-not ('OwnedSize' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
public static class OwnedSize {
  public static long Of(string path) {
    try { if (File.Exists(path)) return new FileInfo(path).Length; } catch { return 0; }
    if (!Directory.Exists(path)) return 0;
    long sum = 0;
    var stack = new Stack<string>();
    stack.Push(path);
    while (stack.Count > 0) {
      var d = new DirectoryInfo(stack.Pop());
      try {
        foreach (var f in d.EnumerateFiles()) { try { sum += f.Length; } catch { } }
        foreach (var s in d.EnumerateDirectories()) {
          // つなぎ（ジャンクション・シンボリックリンク）の先は数えない
          if ((s.Attributes & FileAttributes.ReparsePoint) == 0) stack.Push(s.FullName);
        }
      } catch { }
    }
    return sum;
  }
  public static long[] Many(string[] paths, int parallel) {
    var result = new long[paths.Length];
    var opt = new System.Threading.Tasks.ParallelOptions { MaxDegreeOfParallelism = Math.Max(1, parallel) };
    System.Threading.Tasks.Parallel.For(0, paths.Length, opt, i => { result[i] = Of(paths[i]); });
    return result;
  }
}
'@
}

# ---------- 4a. セーブ ----------
# 大きさを数えるついでに、セーブらしいファイルを集める（ディスクを 2 回たどらない。NAS だと遅いため）。
# セーブとみなすもの：
#   ・名前が save・saves・savedata・save_data・savefile・savefiles・save data のフォルダの中のファイル全部
#     （ツクール MV の www\save、MZ・ウディタの save / Save、ティラノなどの savedata、Ren'Py の game\saves）
#   ・どこにあっても *.rpgsave・*.rmmzsave・*.sav、ツクールの古い形の Save数字.rvdata2 / .rvdata / .rxdata、Save数字.lsd
# つなぎ（ジャンクションなど）の先は見ない。アーカイブは大きさだけ
if (-not ('OwnedScan' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Text.RegularExpressions;
public class OwnedSaveFile { public string Rel; public long Length; public DateTime Modified; }
public class OwnedScanResult {
  public long Size;
  public List<OwnedSaveFile> Saves = new List<OwnedSaveFile>();
  public long SaveBytes;
  public bool TooMany;
}
public static class OwnedScan {
  public const int MaxSaveFiles = 20000;
  static readonly Regex DirRe = new Regex(@"^(save|saves|savedata|save_data|savefile|savefiles|save data)$", RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
  static readonly Regex FileRe = new Regex(@"(\.(rpgsave|rmmzsave|sav)$)|(^save\d*\.(rvdata2|rvdata|rxdata)$)|(^save\d+\.lsd$)", RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
  public static bool IsSaveDirName(string name) { return DirRe.IsMatch(name); }
  public static OwnedScanResult Of(string path) {
    var r = new OwnedScanResult();
    try { if (File.Exists(path)) { r.Size = new FileInfo(path).Length; return r; } } catch { return r; }
    if (!Directory.Exists(path)) return r;
    // (場所, 中の相対パス, セーブのフォルダの中か)
    var stack = new Stack<Tuple<string, string, bool>>();
    stack.Push(Tuple.Create(path, "", false));
    while (stack.Count > 0) {
      var cur = stack.Pop();
      var d = new DirectoryInfo(cur.Item1);
      try {
        foreach (var f in d.EnumerateFiles()) {
          long len = 0;
          try { len = f.Length; } catch { }
          r.Size += len;
          if (!cur.Item3 && !FileRe.IsMatch(f.Name)) continue;
          if (r.Saves.Count >= MaxSaveFiles) { r.TooMany = true; continue; }
          var m = DateTime.MinValue;
          try { m = f.LastWriteTime; } catch { }
          r.Saves.Add(new OwnedSaveFile { Rel = cur.Item2.Length == 0 ? f.Name : cur.Item2 + "\\" + f.Name, Length = len, Modified = m });
          r.SaveBytes += len;
        }
        foreach (var s in d.EnumerateDirectories()) {
          if ((s.Attributes & FileAttributes.ReparsePoint) != 0) continue;
          stack.Push(Tuple.Create(s.FullName, cur.Item2.Length == 0 ? s.Name : cur.Item2 + "\\" + s.Name, cur.Item3 || DirRe.IsMatch(s.Name)));
        }
      } catch { }
    }
    return r;
  }
  public static OwnedScanResult[] Many(string[] paths, int parallel) {
    var result = new OwnedScanResult[paths.Length];
    var opt = new System.Threading.Tasks.ParallelOptions { MaxDegreeOfParallelism = Math.Max(1, parallel) };
    System.Threading.Tasks.Parallel.For(0, paths.Length, opt, i => { result[i] = Of(paths[i]); });
    return result;
  }
}
'@
}

# 1 つの作品で、これを超えるセーブは自動で扱わない（セーブ以外が混ざっている恐れがあるため）。消さずに知らせる
$script:SaveMaxBytes = 1GB

# OwnedScanResult → セーブの情報（Files：作品のフォルダからの相対パス / Count / Bytes / Latest / TooBig）。セーブがなければ $null
function ConvertTo-SaveInfo($Scan) {
  if (-not $Scan -or $Scan.Saves.Count -eq 0) { return $null }
  $latest = [datetime]::MinValue
  foreach ($f in $Scan.Saves) { if ($f.Modified -gt $latest) { $latest = $f.Modified } }
  [pscustomobject]@{
    Files = @($Scan.Saves | ForEach-Object { $_.Rel }); Count = $Scan.Saves.Count; Bytes = [long]$Scan.SaveBytes
    Latest = $latest; TooBig = [bool]($Scan.TooMany -or $Scan.SaveBytes -gt $script:SaveMaxBytes)
  }
}

# パス → @{ Size; Saves }（Saves は ConvertTo-SaveInfo の形か $null）
function Get-ItemScansMany([string[]]$Paths) {
  $out = @{}
  $ps = @($Paths | Where-Object { $_ })
  if ($ps.Count -eq 0) { return $out }
  $scans = [OwnedScan]::Many([string[]]$ps, 4)
  for ($i = 0; $i -lt $ps.Count; $i++) { $out[$ps[$i]] = @{ Size = [long]$scans[$i].Size; Saves = (ConvertTo-SaveInfo $scans[$i]) } }
  return $out
}

# 組の各行の大きさとセーブを埋める
function Set-DedupeScans($Groups) {
  $all = @($Groups | ForEach-Object { $_.Items })
  if (-not $all.Count) { return }
  $scans = Get-ItemScansMany @($all | ForEach-Object Path)
  foreach ($it in $all) { $s = $scans[$it.Path]; $it.Size = [long]$s.Size; $it.Saves = $s.Saves }
}

# ゲームの本体の場所：$Path から 3 階層下までで、いちばん浅いところにある「印のあるフォルダ」（Test-GameFolder）。
# 二重に展開した「作品\作品\Game.exe」や「作品\Game\www」でも、セーブの場所を同じ形でそろえるため。なければ $Path
function Get-GameRoot([string]$Path) {
  $level = @($Path)
  for ($depth = 0; $depth -le 3 -and $level.Count; $depth++) {
    foreach ($p in $level) { if (Test-GameFolder $p) { return $p } }
    $next = New-Object System.Collections.Generic.List[string]
    foreach ($p in $level) {
      try {
        foreach ($d in [IO.Directory]::EnumerateDirectories($p)) {
          if (([IO.File]::GetAttributes($d) -band [IO.FileAttributes]::ReparsePoint) -ne 0) { continue }
          if ([OwnedScan]::IsSaveDirName([IO.Path]::GetFileName($d))) { continue }
          $next.Add($d)
          if ($next.Count -ge 200) { break }
        }
      } catch { }
    }
    $level = $next.ToArray()
  }
  return $Path
}

# $SrcRoot の中の $Rels を $DestRoot へ写す（行き先の相対パスは $DestRels、なければ同じ相対パス）。あるものは上書きしない（飛ばす）。
# 写したあとで大きさを確かめる。戻り値 @{ Copied; Skipped }。写せなければ throw
function Copy-SaveFiles([string]$SrcRoot, [string[]]$Rels, [string]$DestRoot, [string[]]$DestRels = $null) {
  $copied = 0; $skipped = 0
  $Rels = @($Rels)
  for ($i = 0; $i -lt $Rels.Count; $i++) {
    $rel = $Rels[$i]
    $src = Join-Path $SrcRoot $rel
    $dst = Join-Path $DestRoot $(if ($DestRels) { $DestRels[$i] } else { $rel })
    if ([IO.File]::Exists($dst) -or [IO.Directory]::Exists($dst)) { $skipped++; continue }
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dst))
    [IO.File]::Copy($src, $dst, $false)
    [IO.File]::SetLastWriteTime($dst, [IO.File]::GetLastWriteTime($src))
    if ((New-Object IO.FileInfo $dst).Length -ne (New-Object IO.FileInfo $src).Length) { throw "写したファイルの大きさが合いません：$rel" }
    $copied++
  }
  @{ Copied = $copied; Skipped = $skipped }
}

# 消すものの中のセーブ（作品のフォルダからの相対パス）を、残すもののゲームの本体の位置にそろえた相対パスにする。
# ゲームの本体の外にあるセーブは、作品のフォルダからの相対パスのまま
function Get-SaveTargetRels([string]$SrcPath, [string[]]$Rels, [string]$KeptPath) {
  $srcRoot = Get-GameRoot $SrcPath
  $keptRoot = Get-GameRoot $KeptPath
  $prefix = if ($srcRoot.Length -gt $SrcPath.Length) { $srcRoot.Substring($SrcPath.TrimEnd('\').Length + 1) + '\' } else { '' }
  $keptPrefix = if ($keptRoot.Length -gt $KeptPath.Length) { $keptRoot.Substring($KeptPath.TrimEnd('\').Length + 1) + '\' } else { '' }
  foreach ($rel in @($Rels)) {
    if ($prefix -and $rel.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) { $keptPrefix + $rel.Substring($prefix.Length) }
    elseif ($prefix) { $rel }
    else { $keptPrefix + $rel }
  }
}

# パス → バイト数
function Get-ItemSizesMany([string[]]$Paths) {
  $out = @{}
  $ps = @($Paths | Where-Object { $_ })
  if ($ps.Count -eq 0) { return $out }
  $sizes = [OwnedSize]::Many([string[]]$ps, 4)
  for ($i = 0; $i -lt $ps.Count; $i++) { $out[$ps[$i]] = $sizes[$i] }
  return $out
}

# ごみ箱に送れる場所か。UNC と、固定ドライブ（Fixed）でないもの（USB メモリ・ネットワークのドライブなど）は $false
function Test-RecycleAvailable([string]$Path) {
  if (-not $Path -or $Path.StartsWith('\')) { return $false }
  try {
    $root = [IO.Path]::GetPathRoot($Path)
    if (-not $root) { return $false }
    return ([IO.DriveInfo]::new($root).DriveType -eq [IO.DriveType]::Fixed)
  } catch { return $false }
}

# owned-links.json：消したところ（とその下）を指す Same は残したほうへ付け替え、Diff からは取り除く（大文字小文字は区別しない）
function Update-LinksAfterDelete($Links, [string]$DeletedPath, [string]$KeptPath) {
  $del = $DeletedPath.TrimEnd('\')
  $under = { param([string]$p) ($p -ieq $del) -or $p.StartsWith($del + '\', [StringComparison]::OrdinalIgnoreCase) }
  foreach ($k in @($Links.Same.Keys)) { if (& $under ([string]$Links.Same[$k])) { $Links.Same[$k] = $KeptPath } }
  foreach ($k in @($Links.Diff.Keys)) { $Links.Diff[$k] = @(@($Links.Diff[$k]) | Where-Object { -not (& $under ([string]$_)) }) }
}

function Write-DedupeLog([string]$Path, $Entries) {
  # 1 件消すたびに書き直すので、途中で止まっても記録が壊れないように差し替えで書く
  Write-TextFileSafely $Path ([ordered]@{ entries = @($Entries) } | ConvertTo-Json -Depth 4)
}

# ごみ箱へ送る（SHFileOperation）。ごみ箱に入らない（大きすぎる・ごみ箱を切ってある）ときは Windows が知らせる（FOF_WANTNUKEWARNING）。
# Microsoft.VisualBasic の OnlyErrorDialogs は FOF_SILENT・FOF_NOCONFIRMATION で、知らせずにそのまま消すことがあるので使わない
if (-not ('OwnedRecycle' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class OwnedRecycle {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct SHFILEOPSTRUCT {
    public IntPtr hwnd; public uint wFunc; public string pFrom; public string pTo; public ushort fFlags;
    [MarshalAs(UnmanagedType.Bool)] public bool fAnyOperationsAborted; public IntPtr hNameMappings; public string lpszProgressTitle;
  }
  [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
  static extern int SHFileOperationW(ref SHFILEOPSTRUCT op);
  // FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING
  public const ushort Flags = 0x0040 | 0x0010 | 0x4000;
  // 0 なら送れた。取り消した・失敗したときは理由の文字を返す
  public static string Send(string path) {
    var op = new SHFILEOPSTRUCT { wFunc = 3, pFrom = path + "\0\0", fFlags = Flags };
    int r = SHFileOperationW(ref op);
    if (op.fAnyOperationsAborted) return "取り消しました";
    if (r != 0) return "ごみ箱へ送れませんでした（コード 0x" + r.ToString("X") + "）";
    return "";
  }
}
'@
}

# 既定の消し方：ごみ箱に送れるならごみ箱、そうでなければそのまま消す
$script:DefaultRemover = {
  param([string]$Path, [bool]$IsArchive, [bool]$Recycle)
  if ($Recycle) {
    $err = [OwnedRecycle]::Send($Path)
    if ($err) { throw $err }
    if (Test-Path -LiteralPath $Path) { throw 'ごみ箱へ送れませんでした' }
  } else {
    Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop
  }
}

# Delete = $true のものを消す。組ごとに、残すもの（Delete = $false）が今もあるか確かめ、なければその組は消さない。
# 消す前に記録ファイル（$LogDir\dedupe-日時.json）に全件を書き、1件ごとに done を書き足す。
# owned-links.json があれば、先に同じ名前の .links.json にコピーし、消せたものだけ直す。
# セーブ（消すときにもう一度数える。集めたあとで遊んだ分も守るため）：
#   ・セーブのあるものは、消す前に $SaveBackupDir\<日時>\<組の名前>\<消すものの名前>\ へ写す（退避）。退避できなければ消さない。
#     $SaveBackupDir がないときや、セーブが $script:SaveMaxBytes を超えるときも消さない
#   ・$SaveMode が 'copy' なら、組の中でセーブを最後に書いたのが一番新しいものから、残すほうへ写す（ゲームの本体の位置をそろえる）。
#     残すほうがアーカイブのとき・残すほうにもうセーブがあるときは写さない（混ぜると片方のセーブが見えなくなることがあるため）
# 戻り値: Log / Done（消した数）/ Freed（消したものの大きさの合計）/ Failed（@{ Name; Reason } の一覧）/
#   SavesBackedUp（セーブを退避したものの数）/ SavesCopied（残すほうへ写したファイルの数）/ SaveBackupDir（今回の退避先。なければ ''）/ SaveNotes（知らせ）
function Invoke-DedupeDelete($Groups, [string]$LogDir, $Links, [string]$LinksPath, [scriptblock]$Remover = $null, [string]$SaveMode = 'copy', [string]$SaveBackupDir = '') {
  if (-not $Remover) { $Remover = $script:DefaultRemover }
  $failed = New-Object System.Collections.Generic.List[object]
  $notes = New-Object System.Collections.Generic.List[string]
  $todo = New-Object System.Collections.Generic.List[object]
  $stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
  $saveRun = if ($SaveBackupDir) { Join-Path $SaveBackupDir $stamp } else { '' }
  foreach ($g in @($Groups)) {
    $keep = @($g.Items | Where-Object { -not $_.Delete })
    $dels = @($g.Items | Where-Object { $_.Delete })
    if ($dels.Count -eq 0) { continue }
    if ($keep.Count -eq 0 -or -not (Test-Path -LiteralPath $keep[0].Path)) {
      $failed.Add([pscustomobject]@{ Name = [string]$g.Key; Reason = '残すものが見つからないので、この組は消しませんでした' })
      continue
    }
    $keepId = Get-FileIdentity $keep[0].Path
    $mine = New-Object System.Collections.Generic.List[object]
    foreach ($d in $dels) {
      $delId = Get-FileIdentity $d.Path
      # 残すものと同じ実体（つなぎや、同じ場所の別の書き方）なら、消すと残すものも消えるので消さない
      if ($keepId -and $delId -eq $keepId) {
        $failed.Add([pscustomobject]@{ Name = (Split-Path -Leaf $d.Path); Reason = '残すものと同じ場所を別の道すじで見ているので、消しませんでした' })
        continue
      }
      # 実体の印が取れない（NAS などでファイルの番号がない）と、同じ場所かどうか確かめられない。
      # ごみ箱に送れるなら戻せるので消すが、ごみ箱が使えない（元に戻せない）ものは、残すものまで消える恐れがあるので消さない
      if ((-not $keepId -or -not $delId) -and -not $d.CanRecycle) {
        $failed.Add([pscustomobject]@{ Name = (Split-Path -Leaf $d.Path); Reason = '残すものと同じ場所かどうか確かめられず、ごみ箱も使えない場所なので、消しませんでした' })
        continue
      }
      $saves = if ($d.IsArchive) { $null } else { ConvertTo-SaveInfo ([OwnedScan]::Of($d.Path)) }
      if ($saves -and $saves.TooBig) {
        $failed.Add([pscustomobject]@{ Name = (Split-Path -Leaf $d.Path); Reason = 'セーブらしいものが 1 GB を超える（か多すぎる）ので、消しませんでした。中を確かめてから手で消してください' })
        continue
      }
      if ($saves -and -not $saveRun) {
        $failed.Add([pscustomobject]@{ Name = (Split-Path -Leaf $d.Path); Reason = 'セーブを退避する場所がないので、消しませんでした' })
        continue
      }
      $mine.Add([pscustomobject]@{ Item = $d; Kept = $keep[0].Path; Group = $g; Saves = $saves; CopyFrom = $false })
    }
    # 残すほうへ写すのは、セーブを最後に書いたのが一番新しいもの 1 つだけ
    $savers = @($mine | Where-Object { $_.Saves })
    if ($savers.Count -and $SaveMode -eq 'copy') {
      $label = [string]$g.Key
      if ($keep[0].IsArchive) {
        $notes.Add("「$label」は残すほうがアーカイブなので、セーブは写さずに退避だけしました。")
      } elseif ((ConvertTo-SaveInfo ([OwnedScan]::Of($keep[0].Path)))) {
        $notes.Add("「$label」は残すほうにもセーブがあるので、写さずに退避だけしました（混ぜると、片方のセーブが見えなくなることがあるため）。")
      } else {
        $src = $savers[0]
        foreach ($t in $savers) { if ($t.Saves.Latest -gt $src.Saves.Latest) { $src = $t } }
        $src.CopyFrom = $true
      }
    }
    foreach ($t in $mine) { $todo.Add($t) }
  }
  $empty = { param($log) [pscustomobject]@{ Log = $log; Done = 0; Freed = [long]0; Failed = $failed.ToArray(); SavesBackedUp = 0; SavesCopied = 0; SaveBackupDir = ''; SaveNotes = $notes.ToArray() } }
  if ($todo.Count -eq 0) { return (& $empty '') }
  $todo = @($todo | Sort-Object { ([string]$_.Item.Path).Split('\').Count } -Descending)
  New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
  $log = Join-Path $LogDir ('dedupe-' + $stamp + '.json')
  if ($LinksPath -and (Test-Path -LiteralPath $LinksPath)) { Copy-Item -LiteralPath $LinksPath -Destination ($log -replace '\.json$', '.links.json') }
  $entries = @($todo | ForEach-Object {
    [pscustomobject]@{ path = $_.Item.Path; size = [long]$_.Item.Size; recycle = [bool]$_.Item.CanRecycle; kept = $_.Kept; done = $false; saveBackup = ''; savesCopied = 0 } })
  Write-DedupeLog $log $entries
  $done = 0; [long]$freed = 0; $backedUp = 0; $copiedFiles = 0
  $moved = New-Object System.Collections.Generic.List[object]
  for ($i = 0; $i -lt $todo.Count; $i++) {
    $t = $todo[$i]
    $it = $t.Item
    try {
      if ($t.Saves) {
        $dest = Join-Path (Join-Path $saveRun (ConvertTo-SafeFileName ([string]$t.Group.Key))) (Split-Path -Leaf $it.Path)
        for ($n = 2; Test-Path -LiteralPath $dest; $n++) { $dest = ($dest -replace ' \(\d+\)$', '') + " ($n)" }
        try { [void](Copy-SaveFiles $it.Path $t.Saves.Files $dest) }
        catch { throw "セーブを退避できなかったので、消しませんでした（$($_.Exception.Message)）" }
        $entries[$i].saveBackup = $dest; $backedUp++
        if ($t.CopyFrom) {
          try {
            $c = Copy-SaveFiles $it.Path $t.Saves.Files $t.Kept @(Get-SaveTargetRels $it.Path $t.Saves.Files $t.Kept)
            $entries[$i].savesCopied = [int]$c.Copied; $copiedFiles += $c.Copied
            if ($c.Skipped) { $notes.Add("「$($t.Group.Key)」のセーブのうち $($c.Skipped) 個は、残すほうに同じ名前のものがあったので写していません（退避先にあります）。") }
          } catch {
            $notes.Add("「$($t.Group.Key)」のセーブを残すほうへ写せませんでした（$($_.Exception.Message)）。退避先にあります。")
          }
        }
        Write-DedupeLog $log $entries
      }
      & $Remover ([string]$it.Path) ([bool]$it.IsArchive) ([bool]$it.CanRecycle)
      $entries[$i].done = $true; $done++
      if ($it.Size -gt 0) { $freed += $it.Size }
      Update-LinksAfterDelete $Links $it.Path $todo[$i].Kept
      $moved.Add(@($it.Path, $todo[$i].Kept))
      Write-DedupeLog $log $entries
    } catch {
      $failed.Add([pscustomobject]@{ Name = (Split-Path -Leaf $it.Path); Reason = $_.Exception.Message })
    }
  }
  # 消している間に画面で覚えた対応を消さないよう、保存の直前に読み直して、消した分だけ直す
  if ($done -and $LinksPath) {
    $pairs = $moved.ToArray()
    [void](Update-OwnedLinks $LinksPath { param($l, $ps) foreach ($p in $ps) { Update-LinksAfterDelete $l $p[0] $p[1] } } @(, $pairs))
  }
  return [pscustomobject]@{
    Log = $log; Done = $done; Freed = $freed; Failed = $failed.ToArray()
    SavesBackedUp = $backedUp; SavesCopied = $copiedFiles; SaveBackupDir = $(if ($backedUp) { $saveRun } else { '' }); SaveNotes = $notes.ToArray()
  }
}

# ---------- 5. 同じ場所を2つの道すじで見ているもの ----------

# ファイル・フォルダの実体の印（ボリュームの番号＋ファイルの番号）。つなぎ（ジャンクションなど）は先の実体になる。取れなければ ''
if (-not ('OwnedFileId' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class OwnedFileId {
  [StructLayout(LayoutKind.Sequential)]
  struct BY_HANDLE_FILE_INFORMATION {
    public uint Attributes; public long Created; public long Accessed; public long Written;
    public uint VolumeSerial; public uint SizeHigh; public uint SizeLow; public uint Links; public uint IndexHigh; public uint IndexLow;
  }
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr sec, uint disposition, uint flags, IntPtr template);
  [DllImport("kernel32.dll", SetLastError = true)]
  static extern bool GetFileInformationByHandle(SafeFileHandle h, out BY_HANDLE_FILE_INFORMATION info);
  public static string Of(string path) {
    // 読み書きはしない（access 0）。FILE_FLAG_BACKUP_SEMANTICS でフォルダも開ける
    using (var h = CreateFileW(path, 0, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero)) {
      if (h.IsInvalid) return "";
      BY_HANDLE_FILE_INFORMATION info;
      if (!GetFileInformationByHandle(h, out info)) return "";
      if (info.IndexHigh == 0 && info.IndexLow == 0) return "";
      return info.VolumeSerial.ToString("X8") + ":" + info.IndexHigh.ToString("X8") + info.IndexLow.ToString("X8");
    }
  }
}
'@
}
function Get-FileIdentity([string]$Path) {
  if (-not $Path) { return '' }
  try { return [OwnedFileId]::Of($Path) } catch { return '' }
}

# ゲームフォルダより下で、つなぎ（ジャンクション・シンボリックリンク）を通った先にある作品を除く。
# 同じ作品が2つの道すじで見えると「重なり」になり、片方を消すともう片方も消えてしまうため。ゲームフォルダそのものやその上がつなぎなのはかまわない
function Remove-LinkedUnits($Units, [string[]]$GameDirs) {
  $roots = @($GameDirs | Where-Object { $_ } | ForEach-Object { $_.TrimEnd('\') })
  foreach ($u in @($Units | Where-Object { $_ })) {
    $p = ([string]$u.Path).TrimEnd('\')
    $root = @($roots | Where-Object { $p.StartsWith($_ + '\', [StringComparison]::OrdinalIgnoreCase) } | Sort-Object Length -Descending)[0]
    $linked = $false
    if ($root) {
      $cur = $p
      while ($cur -and $cur.Length -gt $root.Length) {
        try {
          if (([IO.File]::GetAttributes($cur) -band [IO.FileAttributes]::ReparsePoint) -ne 0) { $linked = $true; break }
        } catch { }
        $cur = [IO.Path]::GetDirectoryName($cur)
      }
    }
    if (-not $linked) { $u }
  }
}
