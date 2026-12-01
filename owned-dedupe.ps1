# owned-dedupe.ps1 — 所持チェックの「重なった作品を片付ける」処理（画面なし）。
# owned-core.ps1・owned-identify.ps1・owned-stores.ps1 のあとに読み込みます。ネットには何も送りません。
# 同じ作品のフォルダ・アーカイブが2つ以上あるものを組にし、1つ残してほかを消せるようにします。

# パッチ・翻訳らしい名前（ゲーム本体の重なりではないので、組に入れない）
$script:PatchNameRe = '(?i)patch|translation|翻訳|パッチ|日本語化|英語化'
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
    Modified = $mod; Size = [long]-1; CanRecycle = $true; Delete = $false
  }
}

# 同じ作品の組（2つ以上のもの）。Key / How（'code' か 'name'）/ Items
#   ・パッチ・翻訳は除く
#   ・番号の同じものを1組に。番号のないものは、名前が同じ番号の組がちょうど1つならそこへ入れる。
#     2つ以上の違う番号の組に当たるものは、どちらの作品か決められないので、どこにも入れない
#   ・残った番号のないものは、名前ごとに組にする
function Get-DuplicateGroups($Items) {
  $all = @($Items | Where-Object { $_ -and -not (Test-PatchName $_.Name) })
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
function ConvertTo-WorkVersion([string]$V) {
  if (-not $V) { return $null }
  $parts = @($V -split '[._\-]')
  if ($parts.Count -eq 3 -and ($parts -join '') -match '^\d+$' -and $parts[0].Length -in 2, 4) {
    $y = [int]$parts[0]; if ($parts[0].Length -eq 2) { $y += 2000 }
    $m = [int]$parts[1]; $d = [int]$parts[2]
    if ($m -ge 1 -and $m -le 12 -and $d -ge 1 -and $d -le 31) {
      try { return @{ Kind = 'date'; Date = (New-Object DateTime($y, $m, [Math]::Min($d, [DateTime]::DaysInMonth($y, $m)))) } } catch { }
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

# 組の中で1つだけ残し（Delete = $false）、ほかは Delete = $true にする。
# 残すもの：版が新しい（組の全部の版が互いに比べられるときだけ）→ フォルダ → 更新日時が新しい
function Set-DefaultKeep($Group) {
  $items = @($Group.Items)
  if ($items.Count -eq 0) { return }
  $cands = $items
  $comparable = $true
  for ($i = 0; $i -lt $items.Count -and $comparable; $i++) {
    for ($j = $i + 1; $j -lt $items.Count; $j++) {
      if ($null -eq (Compare-WorkVersion $items[$i].Version $items[$j].Version)) { $comparable = $false; break }
    }
  }
  if ($comparable) {
    $best = $items[0]
    foreach ($it in $items) { if ((Compare-WorkVersion $it.Version $best.Version) -gt 0) { $best = $it } }
    $cands = @($items | Where-Object { (Compare-WorkVersion $_.Version $best.Version) -eq 0 })
  }
  $folders = @($cands | Where-Object { -not $_.IsArchive })
  if ($folders.Count) { $cands = $folders }
  $keep = $cands[0]
  foreach ($it in $cands) { if ($it.Modified -gt $keep.Modified) { $keep = $it } }
  foreach ($it in $items) { $it.Delete = -not [object]::ReferenceEquals($it, $keep) }
}
