# 所持チェック：DLsite 以外のお店（Steam・FANZA・BOOTH・Getchu・DiGiket）と、自分で入れた作品名の扱い（画面なし）
# owned-core.ps1・owned-identify.ps1 のあと、owned-rename.ps1 の前に dot-source する
#
# 名前を変える対象の Code には、次のどれかを入れる
#   RJ01234567              DLsite
#   Steam 1234560           Steam（appid）
#   FANZA d_123456          FANZA（作品の番号）
#   BOOTH 1234567           BOOTH（商品の番号）
#   Getchu 123456           Getchu（商品の番号）
#   DiGiket ITM0123456      DiGiket（作品の番号）
#   Manual:<お店>:<作品名>  自分で入れた作品名（お店は空でもよい）

# 番号のわかる DLsite 以外のお店の Code（作品名をお店から取るもの）
$script:StoreCodeRe = '^(?:Steam|FANZA|BOOTH|Getchu|DiGiket) '
function Test-StoreCode([string]$Code) { return [bool]($Code -cmatch $script:StoreCodeRe) }

# ---------- 1. 番号の読み取り ----------

# 貼られた URL や文字から Code を読む。RJ番号を最初に見る。読めなければ ''
function ConvertTo-StoreCode([string]$Text) {
  if (-not $Text) { return '' }
  if ($Text -match $script:CodeRe) { return $Matches[1].ToUpperInvariant() }
  if ($Text -match '(?i)store\.steampowered\.com/(?:agecheck/)?app/(\d+)') { return "Steam $($Matches[1])" }
  if ($Text -match '(?i)^\s*steam\s*(\d+)\s*$') { return "Steam $($Matches[1])" }
  if ($Text -match '(?i)dlsoft\.dmm\.co\.jp/detail/([a-z0-9_]+)') { return "FANZA $($Matches[1].ToLowerInvariant())" }
  if ($Text -match '(?i)dmm\.co\.jp/.*[/?&]cid=([a-z0-9_]+)') { return "FANZA $($Matches[1].ToLowerInvariant())" }
  if ($Text -match '(?i)^\s*(d_\d+)\s*$') { return "FANZA $($Matches[1].ToLowerInvariant())" }
  # 一覧の「FANZA 番号」をそのまま入れたとき
  if ($Text -match '(?i)^\s*fanza\s+([a-z0-9_]+)\s*$') { return "FANZA $($Matches[1].ToLowerInvariant())" }
  # BOOTH：booth.pm/ja/items/<番号>、<ショップ>.booth.pm/items/<番号>
  if ($Text -match '(?i)booth\.pm/(?:[a-z-]+/)?items/(\d+)') { return "BOOTH $($Matches[1])" }
  if ($Text -match '(?i)^\s*booth\s+(\d+)\s*$') { return "BOOTH $($Matches[1])" }
  # Getchu：soft.phtml?id=<番号>、item/<番号>/
  if ($Text -match '(?i)getchu\.com/(?:soft\.phtml\?(?:[^#\s]*&)?id=|item/)(\d+)') { return "Getchu $($Matches[1])" }
  if ($Text -match '(?i)^\s*getchu\s+(\d+)\s*$') { return "Getchu $($Matches[1])" }
  # DiGiket：…/ID=ITM0123456/、ITM の番号だけ
  if ($Text -match '(?i)digiket\.com/.*?\bID=(ITM\d+)') { return "DiGiket $($Matches[1].ToUpperInvariant())" }
  if ($Text -match '(?i)^\s*(?:digiket\s+)?(ITM\d+)\s*$') { return "DiGiket $($Matches[1].ToUpperInvariant())" }
  return ''
}

function New-ManualCode([string]$Store, [string]$Title) {
  return "Manual:$($Store.Trim()):$($Title.Trim())"
}

# 名前の頭に付けるもの。自分で入れたものはお店の名前（空もあり）
function Get-CodePrefix([string]$Code) {
  if ($Code -match '^Manual:([^:]*):') { return $Matches[1] }
  return $Code
}

function Get-ManualTitle([string]$Code) {
  if ($Code -match '^Manual:[^:]*:(.*)$') { return $Matches[1] }
  return ''
}

# 作品のページの URL。自分で入れたものは ''
function Get-StorePageUrl([string]$Code) {
  if ($Code -match '^(?:RJ|VJ|BJ|RE)\d+$') { return "https://www.dlsite.com/maniax/work/=/product_id/$Code.html" }
  if ($Code -match '^Steam (\d+)$') { return "https://store.steampowered.com/app/$($Matches[1])/" }
  if ($Code -match '^FANZA (d_\d+)$') { return "https://www.dmm.co.jp/dc/doujin/-/detail/=/cid=$($Matches[1])/" }
  if ($Code -match '^FANZA ([a-z0-9_]+)$') { return "https://dlsoft.dmm.co.jp/detail/$($Matches[1])/" }
  if ($Code -match '^BOOTH (\d+)$') { return "https://booth.pm/ja/items/$($Matches[1])" }
  if ($Code -match '^Getchu (\d+)$') { return "https://www.getchu.com/soft.phtml?id=$($Matches[1])" }
  if ($Code -match '^DiGiket (ITM\d+)$') { return "https://www.digiket.com/work/show/_data/ID=$($Matches[1])/" }
  return ''
}

# ---------- 2. 正式な作品名を取る（送るのは番号だけ） ----------

# Steam の appdetails の返事から作品名。success が偽・形が違えば ''
function ConvertFrom-SteamAppDetails([string]$Json, [string]$AppId) {
  try {
    $o = ($Json | ConvertFrom-Json).$AppId
    if ($o -and $o.success -and $o.data.name) { return ([string]$o.data.name).Trim() }
  } catch { }
  return ''
}

# FANZA の作品ページの作品名。見出し（h1）を使い、なければ og:title（長いと途中で切れる）。どちらもなければ ''（年齢確認のページなど）
#   見出しが作品名でない（年齢認証・サイトの名前など）ことがあるので、使う h1 は
#   class に productTitle があるもの、または og:title（末尾の「...」を除く）と同じ書き出しのものだけ
function ConvertFrom-FanzaPage([string]$Html) {
  $og = ''
  if ($Html -match '<meta\s+property="og:title"\s+content="([^"]*)"') { $og = [System.Web.HttpUtility]::HtmlDecode($Matches[1]).Trim() }
  $stem = ($og -replace '(\.\.\.|…)\s*$', '').Trim()
  $byStem = ''
  foreach ($m in [regex]::Matches($Html, '<h1([^>]*)>(.*?)</h1>', 'Singleline')) {
    $t = [System.Web.HttpUtility]::HtmlDecode(($m.Groups[2].Value -replace '<[^>]+>', '' -replace '\s+', ' ')).Trim()
    if (-not $t) { continue }
    if ($m.Groups[1].Value -match 'productTitle') { return $t }
    if (-not $byStem -and $stem -and $t.StartsWith($stem)) { $byStem = $t }
  }
  if ($byStem) { return $byStem }
  return $og
}

# BOOTH の商品の JSON（https://booth.pm/ja/items/<番号>.json）の name。形が違えば ''
function ConvertFrom-BoothItemJson([string]$Json) {
  try {
    $o = $Json | ConvertFrom-Json
    if ($o -and $o.name) { return ([string]$o.name).Trim() }
  } catch { }
  return ''
}

# タグを外し、空白をまとめ、&amp; などを戻す
function ConvertFrom-HtmlText([string]$Html) {
  return [System.Web.HttpUtility]::HtmlDecode(($Html -replace '<[^>]+>', '' -replace '\s+', ' ')).Trim()
}

function Get-OgTitle([string]$Html) {
  if ($Html -match '<meta\s+property="og:title"\s+content="([^"]*)"') { return [System.Web.HttpUtility]::HtmlDecode($Matches[1]).Trim() }
  return ''
}

# Getchu の商品ページの作品名。見出し（id="soft-title"）を使い、なければ og:title から「 | ブランド」を外したもの。どちらもなければ ''（年齢確認のページなど）
#   見出しの中のリンク（「（このタイトルの関連商品）」）は作品名ではないので外す
function ConvertFrom-GetchuPage([string]$Html) {
  if ($Html -match '(?s)<h2[^>]*id="soft-title"[^>]*>(.*?)</h2>') {
    $t = ConvertFrom-HtmlText ($Matches[1] -replace '(?s)<nobr>.*?</nobr>|<a\b.*?</a>', '')
    if ($t) { return $t }
  }
  return ((Get-OgTitle $Html) -replace '\s*\|[^|]*$', '').Trim()
}

# DiGiket の作品ページの作品名。見出し（class に works-page-title）を使い、なければ og:title から「 [サークル] | DiGiket」を外したもの
function ConvertFrom-DiGiketPage([string]$Html) {
  if ($Html -match '(?s)<h1[^>]*class="[^"]*works-page-title[^"]*"[^>]*>(.*?)</h1>') {
    $t = ConvertFrom-HtmlText $Matches[1]
    if ($t) { return $t }
  }
  $og = Get-OgTitle $Html
  if ($og -notmatch '\|\s*DiGiket\s*$') { return '' }
  return ($og -replace '\s*\|\s*DiGiket\s*$', '' -replace '\s*\[[^\]]*\]\s*$', '').Trim()
}

# URL の本文を文字コード（既定は UTF-8）を指定して取る。取れなければ $null。$Session を渡すと cookie を付ける
function Get-WebText([string]$Url, $Session = $null, [string]$Encoding = 'utf-8') {
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  # 進み具合の表示があると、1 回に 0.5〜1 秒余計にかかる（PowerShell 5.1）
  $ProgressPreference = 'SilentlyContinue'
  try {
    $p = @{ Uri = $Url; UseBasicParsing = $true; UserAgent = 'Mozilla/5.0'; TimeoutSec = 10 }
    if ($Session) { $p.WebSession = $Session }
    $res = Invoke-WebRequest @p
    $ms = New-Object IO.MemoryStream
    $res.RawContentStream.Position = 0; $res.RawContentStream.CopyTo($ms)
    return [Text.Encoding]::GetEncoding($Encoding).GetString($ms.ToArray())
  } catch { return $null }
}

function Get-WebTextUtf8([string]$Url, $Session = $null) { return (Get-WebText $Url $Session 'utf-8') }

# 年齢確認の cookie を付けた session
function New-AgeCheckSession([string]$Name, [string]$Value, [string]$Domain) {
  $s = New-Object Microsoft.PowerShell.Commands.WebRequestSession
  $s.Cookies.Add((New-Object Net.Cookie($Name, $Value, '/', $Domain)))
  return $s
}

# Code ごとの正式な作品名（Code → 作品名）。取れなかった数を $script:StoreFailedCount に入れる
#   RJ はまとめて DLsite、ほかのお店は1件ずつ（間は 800 ミリ秒）、自分で入れたものはネットに出ない
#   Getchu は EUC-JP、DiGiket は Shift_JIS のページ
function Get-StoreTitles([string[]]$Codes) {
  $titles = @{}
  $script:StoreFailedCount = 0
  $list = @($Codes | Where-Object { $_ } | Select-Object -Unique)
  $rj = @($list | Where-Object { $_ -match '^(?:RJ|VJ|BJ|RE)\d+$' })
  if ($rj.Count) {
    $got = Get-DLsiteTitles $rj
    foreach ($k in $got.Keys) { $titles[$k] = $got[$k] }
    $script:StoreFailedCount += [int]$script:DLsiteFailedCount
  }
  $fanzaSession = $null
  $getchuSession = $null
  $first = $true
  foreach ($c in $list) {
    if ($c -match '^Manual:') { $titles[$c] = Get-ManualTitle $c; continue }
    if (-not (Test-StoreCode $c)) { continue }
    if (-not $first) { Start-Sleep -Milliseconds 800 }
    $first = $false
    $t = ''
    if ($c -match '^Steam (\d+)$') {
      $id = $Matches[1]
      $body = Get-WebTextUtf8 "https://store.steampowered.com/api/appdetails?appids=$id&l=japanese"
      if ($body) { $t = ConvertFrom-SteamAppDetails $body $id }
    } elseif ($c -match '^FANZA ') {
      if (-not $fanzaSession) { $fanzaSession = New-AgeCheckSession 'age_check_done' '1' '.dmm.co.jp' }
      $body = Get-WebTextUtf8 (Get-StorePageUrl $c) $fanzaSession
      if ($body) { $t = ConvertFrom-FanzaPage $body }
    } elseif ($c -match '^BOOTH (\d+)$') {
      $body = Get-WebTextUtf8 "https://booth.pm/ja/items/$($Matches[1]).json"
      if ($body) { $t = ConvertFrom-BoothItemJson $body }
    } elseif ($c -match '^Getchu ') {
      if (-not $getchuSession) { $getchuSession = New-AgeCheckSession 'getchu_adalt_flag' 'getchu.com' '.getchu.com' }
      $body = Get-WebText (Get-StorePageUrl $c) $getchuSession 'euc-jp'
      if ($body) { $t = ConvertFrom-GetchuPage $body }
    } elseif ($c -match '^DiGiket ') {
      $body = Get-WebText (Get-StorePageUrl $c) $null 'shift_jis'
      if ($body) { $t = ConvertFrom-DiGiketPage $body }
    }
    if ($t) { $titles[$c] = $t } else { $script:StoreFailedCount++ }
  }
  return $titles
}

# ---------- 3. Steam 版の印 ----------

# <Path>\steam_appid.txt か、直下のフォルダの steam_appid.txt の中身が数字だけならその数字。ほかは ''
function Find-SteamAppId([string]$Path) {
  if (-not [IO.Directory]::Exists($Path)) { return '' }
  $dirs = @($Path)
  try { $dirs += @([IO.Directory]::EnumerateDirectories($Path)) } catch { }
  foreach ($d in $dirs) {
    $f = Join-Path $d 'steam_appid.txt'
    if (-not [IO.File]::Exists($f)) { continue }
    try { $s = [IO.File]::ReadAllText($f).Trim() } catch { continue }
    if ($s -match '^\d+$') { return $s }
  }
  return ''
}
