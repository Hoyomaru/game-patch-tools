# owned-web-core.ps1 — 所持チェックの Web の画面のための判定（画面なし）。owned-core.ps1・owned-rename.ps1・owned-updates.ps1 のあとに読み込みます。
# 合言葉、要求の確かめ（この PC の、この画面からだけ操作できるように）、画面のファイルの場所、状態ファイル、パスがゲームフォルダの中か、を扱います。

# 起動のたびに作る合言葉（32 バイトの乱数の 16 進）
function New-WebToken {
  $bytes = New-Object byte[] 32
  $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
  try { $rng.GetBytes($bytes) } finally { $rng.Dispose() }
  return (($bytes | ForEach-Object { $_.ToString('x2') }) -join '')
}

# 要求を受けてよいか。戻り値: @{ Ok; Status（断るときの HTTP の番号）; Reason }
#   Host は 127.0.0.1:<port> だけ（DNS rebinding 対策。localhost も受けない）
#   /api/ は合言葉が要る。画面からの要求は Origin が自分のもの（または Origin なし）だけ。
#   /api/as-results は AS Patch Finder（anime-sharing.com のページ）から来るので Origin は見ず、合言葉で受ける
#   それ以外（画面のファイル）は GET だけ、合言葉なしで受ける
function Test-WebRequest([string]$HostHeader, [string]$Origin, [string]$Token, [string]$Path, [string]$Method, [int]$Port, [string]$Expected) {
  $no = { param([int]$status, [string]$why) [pscustomobject]@{ Ok = $false; Status = $status; Reason = $why } }
  $self = "127.0.0.1:$Port"
  if ($HostHeader -ne $self) { return (& $no 403 'Host が違います') }
  if ($Path.StartsWith('/api/')) {
    if (-not $Token -or -not $Expected -or -not [string]::Equals($Token, $Expected, [StringComparison]::Ordinal)) { return (& $no 403 '合言葉が違います') }
    if ($Path -ne '/api/as-results' -and $Origin -and $Origin -ne "http://$self") { return (& $no 403 'ほかのページからの要求です') }
    return [pscustomobject]@{ Ok = $true; Status = 200; Reason = '' }
  }
  if ($Method -ne 'GET' -and $Method -ne 'HEAD') { return (& $no 405 'GET だけです') }
  return [pscustomobject]@{ Ok = $true; Status = 200; Reason = '' }
}

# URL のパスを web/ の中のファイルにする。web/ の外・ないファイル・フォルダは $null
function Resolve-WebFile([string]$WebRoot, [string]$UrlPath) {
  $rel = [Uri]::UnescapeDataString([string]$UrlPath)
  if (-not $rel -or $rel -eq '/') { $rel = '/index.html' }
  $rel = $rel.Replace('/', '\').TrimStart('\')
  $rootFull = [IO.Path]::GetFullPath($WebRoot).TrimEnd('\') + '\'
  try { $full = [IO.Path]::GetFullPath((Join-Path $rootFull $rel)) } catch { return $null }
  if (-not $full.StartsWith($rootFull, [StringComparison]::OrdinalIgnoreCase)) { return $null }
  if (-not (Test-Path -LiteralPath $full -PathType Leaf)) { return $null }
  return $full
}

function Get-WebContentType([string]$Path) {
  switch ([IO.Path]::GetExtension($Path).ToLowerInvariant()) {
    '.html' { 'text/html; charset=utf-8' }
    '.js'   { 'text/javascript; charset=utf-8' }
    '.css'  { 'text/css; charset=utf-8' }
    '.json' { 'application/json; charset=utf-8' }
    '.svg'  { 'image/svg+xml' }
    '.png'  { 'image/png' }
    '.ico'  { 'image/x-icon' }
    default { 'application/octet-stream' }
  }
}

# $Path が $Dirs のどれかの中にあるか（フォルダそのものは含めない。.. を解いてから比べ、大文字小文字は区別しない）
function Test-PathUnderDirs([string]$Path, [string[]]$Dirs) {
  if (-not $Path) { return $false }
  try { $full = [IO.Path]::GetFullPath($Path).TrimEnd('\') } catch { return $false }
  foreach ($d in @($Dirs)) {
    if (-not $d) { continue }
    try { $base = [IO.Path]::GetFullPath($d).TrimEnd('\') + '\' } catch { continue }
    if ($full.StartsWith($base, [StringComparison]::OrdinalIgnoreCase)) { return $true }
  }
  return $false
}

# ---------- 状態ファイル（as-results.json） ----------
# ReceivedAt: AS の結果を受け取った日時 / Head・Rows: AS Patch Finder の見出しと行（TSV と同じ項目）
# Owned: 持っている作品（Get-OwnedWorks の Code・Path・Name・Version）/ OwnedAt: それを集めた日時 / MissingDirs: そのとき見つからなかったゲームフォルダ

function New-WebState {
  [pscustomobject]@{ ReceivedAt = $null; Head = @(); Rows = @(); Owned = @(); OwnedAt = $null; MissingDirs = @() }
}

# ないときは空の形。壊れていたら横に写して（次の保存で消えないように）空の形
function Read-WebState([string]$Path) {
  $s = New-WebState
  if (-not (Test-Path -LiteralPath $Path)) { return $s }
  try {
    $o = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($k in 'ReceivedAt', 'OwnedAt') { if ($o.$k) { $s.$k = [string]$o.$k } }
    foreach ($k in 'Head', 'MissingDirs') { if ($null -ne $o.$k) { $s.$k = @($o.$k | ForEach-Object { [string]$_ }) } }
    if ($null -ne $o.Rows) { $s.Rows = @($o.Rows | ForEach-Object { , @($_ | ForEach-Object { [string]$_ }) }) }
    if ($null -ne $o.Owned) {
      $s.Owned = @($o.Owned | ForEach-Object { [pscustomobject]@{ Code = [string]$_.Code; Path = [string]$_.Path; Name = [string]$_.Name; Version = [string]$_.Version } })
    }
  } catch {
    Save-BrokenCopy $Path | Out-Null
    return (New-WebState)
  }
  return $s
}

function Save-WebState([string]$Path, $State) {
  $o = [ordered]@{
    ReceivedAt = $State.ReceivedAt; OwnedAt = $State.OwnedAt
    Head = @($State.Head); Rows = @($State.Rows); Owned = @($State.Owned); MissingDirs = @($State.MissingDirs)
  }
  Write-TextFileSafely $Path (ConvertTo-Json -InputObject $o -Depth 10)
}

# Get-UpdateRows の 1 行を、画面に渡す形（JSON）にする。suggested は「版を ○○ に」に入れる版
function ConvertTo-UpdateDto($Row) {
  @{
    code = [string]$Row.Code; title = [string]$Row.Title; name = [string]$Row.Name; path = [string]$Row.Path
    isArchive = [bool]$Row.IsArchive; localVer = [string]$Row.LocalVer; folderVer = [string]$Row.FolderVer
    latest = [string]$Row.Latest; url = [string]$Row.Url; fixed = [bool]$Row.Fixed
    suggested = $(if ($Row.Latest) { ConvertTo-FolderVersionText ([string]$Row.Latest) } else { '' })
  }
}
