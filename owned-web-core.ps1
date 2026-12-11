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

# URL のパス /covers/<番号>.(jpg|png|webp) を表紙の置き場（$CoverDir）の中のファイルにする。形が違う・ないものは $null
# 番号は RJ番号か、お店の番号（Steam_1234560・FANZA_d_123456・BOOTH_1234567・Getchu_123456・DiGiket_ITM0123456）
# （名前の形を決めてあるので、.. や index.json は通らない）
function Resolve-CoverFile([string]$CoverDir, [string]$UrlPath) {
  $m = [regex]::Match([string]$UrlPath, '^/covers/((?:(?:RJ|VJ|BJ|RE)\d{6,8}|Steam_\d+|FANZA_[a-z0-9_]+|BOOTH_\d+|Getchu_\d+|DiGiket_ITM\d+)\.(?:jpg|png|webp))$', 'IgnoreCase')
  if (-not $m.Success -or -not $CoverDir) { return $null }
  $full = Join-Path $CoverDir $m.Groups[1].Value
  if (-not (Test-Path -LiteralPath $full -PathType Leaf)) { return $null }
  return $full
}

# If-Modified-Since（RFC 1123 の日時）より後に変わっていなければ $true。読めない・ないときは $false（全部返す）
function Test-NotModified([string]$IfModifiedSince, [datetime]$LastWriteUtc) {
  if (-not $IfModifiedSince) { return $false }
  $since = [datetime]::MinValue
  $styles = [Globalization.DateTimeStyles]::AdjustToUniversal -bor [Globalization.DateTimeStyles]::AssumeUniversal
  if (-not [datetime]::TryParseExact($IfModifiedSince.Trim(), 'r', [Globalization.CultureInfo]::InvariantCulture, $styles, [ref]$since)) { return $false }
  # Last-Modified は秒までなので、秒未満を切り捨てて比べる
  $mod = $LastWriteUtc.AddTicks(-($LastWriteUtc.Ticks % [TimeSpan]::TicksPerSecond))
  return $mod -le $since
}

function Get-WebContentType([string]$Path) {
  switch ([IO.Path]::GetExtension($Path).ToLowerInvariant()) {
    '.html' { 'text/html; charset=utf-8' }
    '.js'   { 'text/javascript; charset=utf-8' }
    '.css'  { 'text/css; charset=utf-8' }
    '.json' { 'application/json; charset=utf-8' }
    '.svg'  { 'image/svg+xml' }
    '.png'  { 'image/png' }
    '.jpg'  { 'image/jpeg' }
    '.webp' { 'image/webp' }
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
# Owned: 持っている作品（Get-OwnedWorks の Code・Path・Name・Version）/ OwnedAt: それを集めた日時 / MissingDirs: そのとき見つからなかったゲームフォルダ / UnreadableDirs: 開けなかったフォルダ
# CheckStartedAt: 「AS で更新を調べる」で AS に渡した日時 / Done・DoneAt: AS Patch Finder が全部調べ終えたか・その日時
# Logs: 版を直した作品の RJ番号 → 戻すための記録（rename-logs の中のファイル）

# FileStamp・ASStamp はファイルには書かない（Get-ASInfo が、読んだ AS の結果を使い回してよいかを見るための印）。
#   FileStamp: 読んだファイルの更新日時と大きさ / ASStamp: Head・Rows の出どころ（ファイルなら FileStamp、メモリの途中結果なら p:世代）
function New-WebState {
  [pscustomobject]@{ ReceivedAt = $null; Head = @(); Rows = @(); Owned = @(); OwnedAt = $null; MissingDirs = @(); UnreadableDirs = @(); CheckStartedAt = $null; Done = $false; DoneAt = $null; Logs = @{}
    WishHead = @(); WishRows = @(); WishReceivedAt = $null; FileStamp = ''; ASStamp = '' }
}

# ないときは空の形。壊れていたら横に写して（次の保存で消えないように）空の形
function Read-WebState([string]$Path) {
  $s = New-WebState
  if (-not (Test-Path -LiteralPath $Path)) { return $s }
  try {
    # 印は読む前に取る（読んでいる間に書き換わったら、印が古いほうになり、次に読んだときに読み直される）
    $fi = New-Object IO.FileInfo $Path
    $stamp = "f:$($fi.LastWriteTimeUtc.Ticks):$($fi.Length)"
    $o = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    $s.FileStamp = $stamp; $s.ASStamp = $stamp
    foreach ($k in 'ReceivedAt', 'OwnedAt', 'CheckStartedAt', 'DoneAt', 'WishReceivedAt') { if ($o.$k) { $s.$k = [string]$o.$k } }
    if ($null -ne $o.WishHead) { $s.WishHead = @($o.WishHead | ForEach-Object { [string]$_ }) }
    # 行は [string[]] で文字にする（行ごとにパイプラインを通すと、数千行で 0.5 秒ほどかかる）
    if ($null -ne $o.WishRows) { $s.WishRows = @(foreach ($r in @($o.WishRows)) { , [string[]]@($r) }) }
    $s.Done = [bool]$o.Done
    if ($o.Logs) { foreach ($p in $o.Logs.PSObject.Properties) { $s.Logs[$p.Name] = [string]$p.Value } }
    foreach ($k in 'Head', 'MissingDirs', 'UnreadableDirs') { if ($null -ne $o.$k) { $s.$k = @($o.$k | ForEach-Object { [string]$_ }) } }
    if ($null -ne $o.Rows) { $s.Rows = @(foreach ($r in @($o.Rows)) { , [string[]]@($r) }) }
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
    CheckStartedAt = $State.CheckStartedAt; Done = [bool]$State.Done; DoneAt = $State.DoneAt; Logs = $(if ($State.Logs) { $State.Logs } else { @{} })
    WishReceivedAt = $State.WishReceivedAt; WishHead = @($State.WishHead); WishRows = @($State.WishRows)
    Head = @($State.Head); Rows = @($State.Rows); Owned = @($State.Owned); MissingDirs = @($State.MissingDirs); UnreadableDirs = @($State.UnreadableDirs)
  }
  # 字下げしない（PowerShell 5.1 の字下げは空白がとても多く、AS の結果が数千行あると、ファイルが何倍にもなる）
  Write-TextFileSafely $Path (ConvertTo-Json -InputObject $o -Depth 10 -Compress)
}

# ---------- AS の途中結果のまとめ書き ----------
# AS Patch Finder は 1 作品調べるたびに「全部の結果」を送ってくる。そのたびに大きな as-results.json を
# 書き直すと、ウイルス対策ソフトなどとぶつかりやすいので、途中の結果はメモリに置き、ASSaveSeconds ごとにまとめて書く。
# 状態を読む所は Read-WebStateNow（メモリの途中結果を重ねる）、書く所は Save-WebStateNow を使う
$script:ASPending = $null
$script:ASSavedAt = [datetime]::MinValue
$script:ASSaveSeconds = 30

$script:ASGen = 0

# Stamp: この途中結果の印（Get-ASInfo の使い回しに使う。置くたびに変わる）
function Set-ASPending($Head, $Rows, [string]$ReceivedAt) {
  $script:ASGen++
  $script:ASPending = @{ Head = @($Head); Rows = @($Rows); ReceivedAt = $ReceivedAt; Stamp = "p:$script:ASGen" }
}

# メモリの途中結果を $State に重ねて返す（無ければそのまま）
function Merge-ASPending($State) {
  $p = $script:ASPending
  if ($p) { $State.Head = $p.Head; $State.Rows = $p.Rows; $State.ReceivedAt = $p.ReceivedAt; $State.ASStamp = $p.Stamp }
  return $State
}

# ---------- 読んだ AS の結果の使い回し ----------
# ライブラリ・更新・照らし合わせの画面は、開くたびに AS の結果（数千行）を ConvertFrom-ASRows で読み直していた。
# 同じ結果（印が同じ）なら、前に読んだものを返す。戻り値は使い回すので、書き換えないこと（重ねるときは写してから）。
# -Wish は「気になる」の結果（WishHead・WishRows。ファイルにだけある）
$script:ASInfoCache = @{}
function Get-ASInfo($State, [switch]$Wish) {
  # 印には、受け取った日時と行の数も入れる（ファイルの時刻は、続けて書くと同じになることがあるため）
  if ($Wish) { $kind = 'wish'; $head = $State.WishHead; $rows = $State.WishRows; $stamp = [string]$State.FileStamp; $at = $State.WishReceivedAt }
  else { $kind = 'owned'; $head = $State.Head; $rows = $State.Rows; $stamp = [string]$State.ASStamp; $at = $State.ReceivedAt }
  $stamp = Get-ASInfoKey $stamp $at $rows
  $c = $script:ASInfoCache[$kind]
  if ($stamp -and $c -and $c.Stamp -eq $stamp) { return $c.Info }
  $info = ConvertFrom-ASRows $head $rows
  if ($stamp) { $script:ASInfoCache[$kind] = @{ Stamp = $stamp; Info = $info } }
  return $info
}
function Get-ASInfoKey([string]$Stamp, $ReceivedAt, $Rows) { if ($Stamp) { "$Stamp|$ReceivedAt|$(@($Rows).Count)" } else { '' } }
# Save-ASRows がもう読んだもの（$Info）を、今の途中結果のものとして覚えておく（次に画面が開いたとき読み直さない）
function Set-ASInfoCache($Info) {
  $p = $script:ASPending
  if ($p) { $script:ASInfoCache['owned'] = @{ Stamp = (Get-ASInfoKey $p.Stamp $p.ReceivedAt $p.Rows); Info = $Info } }
}

function Read-WebStateNow([string]$Path) { Merge-ASPending (Read-WebState $Path) }

# Read-WebStateNow で読んだ（途中結果を重ねた）状態を書く。書けたら途中結果は要らない
function Save-WebStateNow([string]$Path, $State) {
  Save-WebState $Path $State
  $script:ASPending = $null
  $script:ASSavedAt = Get-Date
}

# 途中結果があり、前に書いてから ASSaveSeconds たった（または -Force）なら書く。戻り値: 書いたか
# 書けなければ途中結果を残したまま例外を投げる（次に呼ばれたときに書き直す）
function Save-ASPending([string]$Path, [switch]$Force) {
  if (-not $script:ASPending) { return $false }
  if (-not $Force -and ((Get-Date) - $script:ASSavedAt).TotalSeconds -lt $script:ASSaveSeconds) { return $false }
  # 書けなかったときも、次に試すのは ASSaveSeconds 後（サーバーのループで何度も待たない）
  $script:ASSavedAt = Get-Date
  Save-WebStateNow $Path (Read-WebStateNow $Path)
  return $true
}

# Get-UpdateRows の 1 行を、画面に渡す形（JSON）にする。suggested は「版を ○○ に」に入れる版
# $UndoLog: この作品の版を直したときの記録（「戻す」に使う）。スレッドの URL は https のものだけ渡す（javascript: などを画面のリンクにしない）
function ConvertTo-UpdateDto($Row, [string]$UndoLog = '') {
  $url = [string]$Row.Url
  if ($url -notmatch '^https://') { $url = '' }
  @{
    code = [string]$Row.Code; title = [string]$Row.Title; name = [string]$Row.Name; path = [string]$Row.Path
    isArchive = [bool]$Row.IsArchive; localVer = [string]$Row.LocalVer; folderVer = [string]$Row.FolderVer
    latest = [string]$Row.Latest; url = $url; fixed = [bool]$Row.Fixed; undoLog = $UndoLog
    suggested = $(if ($Row.Latest) { ConvertTo-FolderVersionText ([string]$Row.Latest) } else { '' })
  }
}

# ---------- 要求の値を型どおりに読む ----------
# [int]$null は 0、[int[]] の @($null) は @(0)、[bool]'false' は真になるので、画面以外から来た値や
# 書き間違えた値が、黙って「0 行目」「はい」として通ってしまう。型が違えば理由つきで断る（400 になる）

# 整数。JSON の整数か、数字だけの文字。ほかは断る
function ConvertTo-StrictInt($Value, [string]$Name) {
  if ($Value -is [int] -or $Value -is [long]) { return [int]$Value }
  if ($Value -is [double] -or $Value -is [decimal]) { if ($Value -eq [math]::Truncate($Value)) { return [int]$Value } }
  if ($Value -is [string] -and $Value -match '^\s*-?\d{1,9}\s*$') { return [int]$Value }
  throw "送られた $Name が整数ではありません。"
}

# 整数の並び。ない（$null）なら空。1 つでも整数でなければ断る
function ConvertTo-StrictIntList($Value, [string]$Name) {
  if ($null -eq $Value) { return ,([int[]]@()) }
  $out = New-Object System.Collections.Generic.List[int]
  foreach ($v in @($Value)) { $out.Add((ConvertTo-StrictInt $v $Name)) }
  return ,($out.ToArray())
}

# 真偽。JSON の true・false だけ。ないときは -Default（渡さなければ断る）
function ConvertTo-StrictBool($Value, [string]$Name, $Default = $null) {
  if ($Value -is [bool]) { return $Value }
  if ($null -eq $Value -and $null -ne $Default) { return [bool]$Default }
  throw "送られた $Name が真偽（true / false）ではありません。"
}

# ---------- 失敗の分け方と記録 ----------

# 利用者向けの文言か（throw '文言' で投げたもの）。そうでないもの（null のメソッド・型の変換・コマンドの失敗など）はバグとして記録する
function Test-UserError($ErrorRecord) {
  return [string]$ErrorRecord.FullyQualifiedErrorId -eq [string]$ErrorRecord.Exception.Message
}

# 記録に書く、失敗の中身（例外の種類・文言・スクリプトの場所）
function Format-ErrorDetail($ErrorRecord) {
  $e = $ErrorRecord.Exception
  "$($e.GetType().FullName): $($e.Message)`n$($ErrorRecord.ScriptStackTrace)"
}

# owned-web-error.log に日時を付けて足す。MaxBytes を超えたら owned-web-error.1.log に回す（1 つ前の分だけ残す）。
# 書けなくても例外にしない（記録のせいで画面の操作を失敗させない）
function Write-OwnedLog([string]$Dir, [string]$Text, [int]$MaxBytes = 524288) {
  try {
    $log = Join-Path $Dir 'owned-web-error.log'
    if ((Test-Path -LiteralPath $log) -and (Get-Item -LiteralPath $log).Length -gt $MaxBytes) {
      Move-Item -LiteralPath $log -Destination (Join-Path $Dir 'owned-web-error.1.log') -Force -ErrorAction Stop
    }
    Add-Content -LiteralPath $log -Value ('{0}  {1}' -f (Get-Date -Format 's'), $Text) -Encoding UTF8 -ErrorAction Stop
  } catch { }
}

# 画面からの合図の時計。サーバーのループの 1 回の間が GapSeconds より空いたら（PC がスリープ・休止から戻ったなど）、
# 今を合図の時刻にする（戻ってすぐ「合図が途絶えた」とみなして終わらないように。画面は戻れば合図を送り直す）
function Update-IdleClock([datetime]$LastPing, [datetime]$LastLoop, [datetime]$Now, [int]$GapSeconds = 30) {
  if (($Now - $LastLoop).TotalSeconds -gt $GapSeconds) { return $Now }
  return $LastPing
}
