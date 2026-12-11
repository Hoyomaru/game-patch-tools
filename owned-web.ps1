# owned-web.ps1 — 所持チェック（Web の画面）のサーバー。「所持チェック.bat」をダブルクリックで起動します。
# この PC の中（http://127.0.0.1）だけで待ち受け、起動のたびに作る合言葉がない操作は断ります。
# 画面は Edge のアプリ窓で開きます。画面からの合図が途絶えたら自分で終わります。
param(
  [string]$DataDir = $PSScriptRoot,   # 設定・記録・バックアップの置き場
  [int]$Port = 0,                     # 0 なら 8731〜8740 の空いているもの
  [switch]$NoBrowser,                 # 画面を開かない（テスト用）
  [int]$IdleSeconds = 90,             # 画面からの合図がこの秒数途絶えたら終わる
  [switch]$SkipBrowserCheck,          # ブックマークを直接書き換える前のブラウザの起動確認を飛ばす（テスト用）
  [switch]$FakeDLsite,                # DLsite の検索と作品名を <DataDir>\fake-dlsite.json の答えにする（テスト用）
  [switch]$NoRecycle,                 # 重なった作品を消すとき、ごみ箱を使わない（テスト用）
  [switch]$FakeLaunch,                # ライブラリの「起動」で、起動せずに <DataDir>\fake-launch.txt に書く（テスト用）
  [int]$FakePlaySeconds = 0,          # -FakeLaunch のとき、ゲームの代わりに、すぐ終わるランチャーからこの秒数動くものを起動する（テスト用）
  [int]$PlayPollSeconds = 5,          # 遊んでいるゲームが動いているかを確かめる間（秒）
  [int]$QuitWaitSeconds = 1800        # 終わるとき、動いている処理が区切りまで進むのをこの秒数まで待つ
)
$ErrorActionPreference = 'Stop'

# 窓なしで起動するので、起動できなかったとき・途中で止まったときは、ログに書いて知らせの窓を出す
$script:Started = $false
$script:StartedAt = Get-Date   # これより後に横に写した、読めなかった保存ファイルを画面に知らせる
trap {
  $msg = $_.Exception.Message
  try {
    New-Item -ItemType Directory -Force $DataDir | Out-Null
    Add-Content -LiteralPath (Join-Path $DataDir 'owned-web-error.log') -Value ('{0}  {1}' -f (Get-Date -Format 's'), $msg) -Encoding UTF8
  } catch { }
  if (-not $NoBrowser) {
    try {
      Add-Type -AssemblyName System.Windows.Forms
      $what = if ($script:Started) { '所持チェックが途中で止まりました。' } else { '所持チェックを起動できませんでした。' }
      [void][System.Windows.Forms.MessageBox]::Show("$what`n`n$msg`n`n（このフォルダの owned-web-error.log にも書きました）", '所持チェック', 'OK', 'Error')
    } catch { }
  }
  exit 1
}

$CoreScripts = @('owned-core.ps1', 'owned-identify.ps1', 'owned-stores.ps1', 'owned-rename.ps1', 'owned-dedupe.ps1', 'owned-library.ps1', 'owned-updates.ps1', 'owned-web-core.ps1', 'owned-import.ps1') |
  ForEach-Object { Join-Path $PSScriptRoot $_ }
foreach ($s in $CoreScripts) { . $s }
. (Join-Path $PSScriptRoot 'owned-jobs.ps1')

$WebRoot      = Join-Path $PSScriptRoot 'web'
$LockPath     = Join-Path $DataDir 'owned-web.lock'
$SettingsPath = Join-Path $DataDir 'owned-gui-settings.json'
$StatePath    = Join-Path $DataDir 'as-results.json'
$LinksPath    = Join-Path $DataDir 'owned-links.json'
$RenameLogDir = Join-Path $DataDir 'rename-logs'
$BackupDir    = Join-Path $DataDir 'bookmark-backups'
$SaveBackupDir = Join-Path $DataDir 'save-backups'
$LibraryPath  = Join-Path $DataDir 'owned-library.json'         # ライブラリの目録
$LibraryNotesPath = Join-Path $DataDir 'owned-library-notes.json'  # ライブラリの印・メモ・起動する exe
$CoverDir     = Join-Path $DataDir 'covers'                     # 表紙の画像（DLsite などのお店から取ったもの）と index.json

# ---------- 画面を開く ----------

function Open-AppWindow([string]$Url) {
  if ($NoBrowser) { return }
  try { Start-Process 'msedge.exe' "--app=$Url" } catch { Start-Process $Url }
}

# ---------- 二重起動の防止 ----------
# 置き場（DataDir）ごとの名前付き Mutex を、動いている間ずっと持つ（終わる途中になったら手放す）。
# 取れなければ、ほかが動いている（か起動している途中）なので、その lock ができるのを待って画面を開き、終わる。
# lock の有無や ping だけで見ると、同時に起動したとき（.bat を素早く 2 回）や、フォルダを選ぶ窓などで
# ping に答えられないときに、2 つ目も待ち受けて、同じ設定・記録を 2 つのサーバーが書いていた

function Get-InstanceMutexName([string]$Dir) {
  $full = [IO.Path]::GetFullPath($Dir).TrimEnd('\').ToLowerInvariant()
  $md5 = [Security.Cryptography.MD5]::Create()
  try { $hash = -join ($md5.ComputeHash([Text.Encoding]::UTF8.GetBytes($full)) | ForEach-Object { $_.ToString('x2') }) } finally { $md5.Dispose() }
  "Local\owned-web-$hash"
}

# 動いている（pid が生きている）サーバーの lock。なければ $null
function Read-LiveLock {
  try {
    $l = Get-Content -LiteralPath $LockPath -Raw -Encoding UTF8 -ErrorAction Stop | ConvertFrom-Json
    if ($l.port -and $l.token -and (Get-Process -Id ([int]$l.pid) -ErrorAction SilentlyContinue)) { return $l }
  } catch { }
  return $null
}

$script:InstanceMutex = New-Object Threading.Mutex($false, (Get-InstanceMutexName $DataDir))
$script:MutexHeld = $false
try { $script:MutexHeld = $script:InstanceMutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $script:MutexHeld = $true }
if (-not $script:MutexHeld) {
  $until = (Get-Date).AddSeconds(30)
  while ((Get-Date) -lt $until) {
    $running = Read-LiveLock
    if ($running) { Open-AppWindow "http://127.0.0.1:$([int]$running.port)/#token=$($running.token)"; break }
    Start-Sleep -Milliseconds 200
  }
  $script:InstanceMutex.Dispose()
  exit 0
}

# 終わる途中になったら手放す（動いている処理を待つ間に起動されたら、新しく起動できるように）
function Release-InstanceMutex {
  if ($script:MutexHeld) { try { $script:InstanceMutex.ReleaseMutex() } catch { }; $script:MutexHeld = $false }
}

# ---------- 待ち受け ----------

$listener = $null
$candidates = if ($Port) { @($Port) } else { 8731..8740 }
foreach ($p in $candidates) {
  $l = New-Object Net.HttpListener
  $l.Prefixes.Add("http://127.0.0.1:$p/")
  try { $l.Start(); $listener = $l; $Port = $p; break } catch { $l.Close() }
}
if (-not $listener) { throw "待ち受けられる port がありません（$($candidates -join ', ')）" }

$Token = New-WebToken
$script:Started = $true
New-Item -ItemType Directory -Force $DataDir | Out-Null
Write-TextFileSafely $LockPath (ConvertTo-Json -InputObject ([ordered]@{ port = $Port; token = $Token; pid = $PID }) -Compress)

$JobHost = New-JobHost $CoreScripts

# ---------- 道順 ----------
# Register-Route 'GET' '/api/x' { param($Req) ... } — 戻り値を JSON で返す。throw の文言は 400 の { error } になる。
# パスの {name} は $Req.Params.name で受け取れる

$script:Routes = New-Object System.Collections.Generic.List[object]
$script:JobFinishers = @{}   # 処理の種類 → 終わったあとにサーバー側で 1 回だけ呼ぶもの（param($Result) を受け、新しい Result を返す）
function Register-Route([string]$Method, [string]$Path, [scriptblock]$Handler) {
  $re = '^' + ([regex]::Escape($Path) -replace '\\\{(\w+)}', '(?<$1>[^/]+)') + '$'
  $script:Routes.Add([pscustomobject]@{ Method = $Method; Regex = $re; Handler = $Handler })
}

# 応答の印（ハンドラーが 200 以外を返したいとき）
function New-HttpResult([int]$Status, $Body) { [pscustomobject]@{ __http = $true; Status = $Status; Body = $Body } }

function ConvertTo-JobDto($j) {
  [ordered]@{ id = $j.Id; kind = $j.Kind; state = $j.State; message = $j.Message; done = $j.Done; total = $j.Total; result = $j.Result; error = $j.Error }
}

$script:LastPing = Get-Date
$script:PingSeen = $false
$script:Running = $true

# ---------- 遊んだ時間 ----------
# ライブラリの「起動」で起動したゲームを数える（owned-library.ps1 の「遊んだ時間」）。待ち受けの輪の中で PlayPollSeconds ごとに確かめる。
# 裏の処理は 1 つずつしか動かないので使わない。遊んでいる間は、画面からの合図が途絶えても終わらない

$script:PlaySessions = @{}          # 作品の鍵 → 数えている途中のもの
$script:PlayCheckedAt = Get-Date

# -Final（終了のとき）は、そこまで数えて記録に書き、数えるのをやめる
function Invoke-PlayTick([switch]$Final) {
  $script:PlayCheckedAt = Get-Date
  if (-not $script:PlaySessions.Count) { return }
  $procs = @()
  try { $procs = @(Get-ProcessSnapshot) }
  catch {
    Write-OwnedLog $DataDir ("遊んでいるゲームを確かめられませんでした`n" + (Format-ErrorDetail $_))
    if (-not $Final) { return }   # その回は数えない（次に確かめ直す）
  }
  try { [void](Step-PlayTracking $script:PlaySessions $LibraryNotesPath $procs (Get-Date) -Final:$Final) }
  catch { Write-OwnedLog $DataDir ("遊んだ時間を記録に書けませんでした（次の区切りで書き直します）`n" + (Format-ErrorDetail $_)) }
}

# AS の途中の結果を書く（-Force: 時間を待たずに。終わるとき）。書けなければ記録に残して続ける
function Save-ASPendingLogged([switch]$Force) {
  try { $null = Save-ASPending $StatePath -Force:$Force }
  catch { Write-OwnedLog $DataDir ("AS の途中の結果を書けませんでした`n" + (Format-ErrorDetail $_)) }
}

Register-Route 'GET' '/api/ping' {
  param($Req)
  # 終わる途中なら 503。2 つ目の起動は、終わりかけのこちらを開かずに、新しく起動する
  if (-not $script:Running) { return (New-HttpResult 503 @{ error = '所持チェックを終了しています。' }) }
  $script:LastPing = Get-Date; $script:PingSeen = $true
  # 起動してから、読めなかった保存ファイルを横に写したもの（画面が帯で知らせる）
  @{ ok = $true; broken = @(Get-BrokenCopies $DataDir $script:StartedAt) }
}
# 動いている処理があれば、区切りまで進むのを待ってから終わる（waiting が真）
Register-Route 'POST' '/api/quit' { param($Req) $script:Running = $false; @{ ok = $true; waiting = [bool](Test-JobBusy $JobHost) } }

# 終わった処理の後始末（状態ファイルへの保存・一覧の更新など）。ファイルを取り合わないよう、サーバーの中で 1 回だけ行う。
# 画面が処理の様子を聞くのを待たずに、待ち受けの合間にも行う（処理の途中で画面を読み直したり閉じたりしても、後始末が抜けないように）
function Complete-FinishedJobs {
  foreach ($j in @(Get-UnfinishedJobs $JobHost $script:JobFinishers)) {
    $j.Finished = $true
    try { $j.Result = & $script:JobFinishers[$j.Kind] $j.Result }
    catch {
      $j.Error = $_.Exception.Message; $j.State = 'failed'; $j.Result = $null
      if (-not (Test-UserError $_)) { $j.ErrorDetail = Format-ErrorDetail $_ }
    }
  }
  # バグで失敗した処理は、1 回だけ記録に書く
  foreach ($j in @(@($JobHost.Jobs.Values) | Where-Object { $_.State -eq 'failed' -and $_.ErrorDetail -and -not $_.Logged })) {
    $j.Logged = $true
    Write-OwnedLog $DataDir ("裏の処理 {0} が失敗しました`n{1}" -f $j.Kind, $j.ErrorDetail)
  }
}

# 今動いている処理（なければ job が null）。/api/jobs/{id} より先に登録する（current を id として読まないように）
Register-Route 'GET' '/api/jobs/current' {
  param($Req)
  $j = Get-CurrentOwnedJob $JobHost
  $dto = if ($j) { $d = ConvertTo-JobDto $j; $d.result = $null; $d } else { $null }
  @{ job = $dto }
}
Register-Route 'GET' '/api/jobs/{id}' {
  param($Req)
  $j = Get-OwnedJob $JobHost $Req.Params.id
  if (-not $j) { return (New-HttpResult 404 @{ error = 'その処理はありません' }) }
  # 処理は別のスレッドで動くので、State はいつでも running から done に変わりうる。
  # 先に State を 1 回だけ読み、そのとき終わっていたものだけ、後始末を済ませてから結果ごと返す。
  # そのあとに終わったものは running のまま返す（後始末の前の結果を、終わったものとして画面に渡さない。次に聞かれたときに返す）
  $wasRunning = $j.State -eq 'running'
  Complete-FinishedJobs
  $dto = ConvertTo-JobDto $j
  if ($wasRunning) { $dto.state = 'running'; $dto.result = $null }
  $dto
}
Register-Route 'POST' '/api/jobs/{id}/cancel' {
  param($Req)
  if (-not (Get-OwnedJob $JobHost $Req.Params.id)) { return (New-HttpResult 404 @{ error = 'その処理はありません' }) }
  Stop-OwnedJob $JobHost $Req.Params.id
  @{ ok = $true }
}

# 道順の続き（設定・更新）は owned-web-routes.ps1 に置く
$RoutesScript = Join-Path $PSScriptRoot 'owned-web-routes.ps1'
if (Test-Path -LiteralPath $RoutesScript) { . $RoutesScript }
$ToolsScript = Join-Path $PSScriptRoot 'owned-web-tools.ps1'
if (Test-Path -LiteralPath $ToolsScript) { . $ToolsScript }
$LibraryScript = Join-Path $PSScriptRoot 'owned-web-library.ps1'
if (Test-Path -LiteralPath $LibraryScript) { . $LibraryScript }

# ---------- 1 つの要求 ----------

function Send-Response($Ctx, [int]$Status, [byte[]]$Bytes, [string]$Type, [switch]$NoCache, [hashtable]$Headers) {
  $res = $Ctx.Response
  $res.StatusCode = $Status
  $res.ContentType = $Type
  $res.Headers['X-Content-Type-Options'] = 'nosniff'
  # ほかのサイトに埋め込ませない・この画面のファイル以外のスクリプトを動かさない（style 属性は画面の部品が使う）
  $res.Headers['Content-Security-Policy'] = "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
  $res.Headers['Referrer-Policy'] = 'no-referrer'
  if ($NoCache) { $res.Headers['Cache-Control'] = 'no-store' }
  if ($Headers) { foreach ($k in $Headers.Keys) { $res.Headers[$k] = [string]$Headers[$k] } }
  $res.ContentLength64 = $Bytes.Length
  if ($Bytes.Length) { $res.OutputStream.Write($Bytes, 0, $Bytes.Length) }
  $res.OutputStream.Close()
}

function Send-Json($Ctx, [int]$Status, $Body) {
  $json = ConvertTo-Json -InputObject $Body -Depth 10 -Compress
  if ($null -eq $json) { $json = 'null' }
  Send-Response $Ctx $Status ([Text.Encoding]::UTF8.GetBytes($json)) 'application/json; charset=utf-8' -NoCache
}

function Invoke-Request($Ctx) {
  $r = $Ctx.Request
  $path = $r.Url.AbsolutePath
  $check = Test-WebRequest ([string]$r.Headers['Host']) ([string]$r.Headers['Origin']) ([string]$r.Headers['X-Owned-Token']) $path $r.HttpMethod $Port $Token
  if (-not $check.Ok) {
    # 画面を localhost などで開いたときは、JSON ではなく、開き直す場所を文で出す
    if (-not $path.StartsWith('/api/') -and $check.Status -eq 403) {
      $msg = "この画面は http://127.0.0.1:$Port/ で開いてください（$($check.Reason)）。デスクトップの「所持チェック」から開くと、正しい場所で開きます。"
      Send-Response $Ctx 403 ([Text.Encoding]::UTF8.GetBytes($msg)) 'text/plain; charset=utf-8' -NoCache; return
    }
    Send-Json $Ctx $check.Status @{ error = $check.Reason }; return
  }
  # 先に、終わった処理の後始末を済ませる（後始末の前の古い一覧で答えないように）
  Complete-FinishedJobs
  # 終わる途中（動いている処理を待っている間）は、様子を聞く・やめる・合図のほかは受けない
  if (-not $script:Running -and $r.HttpMethod -ne 'GET' -and $path -notmatch '^/api/(jobs/[^/]+/cancel|quit)$') {
    Send-Json $Ctx 409 @{ error = '所持チェックを終了しています。起動し直してください。' }; return
  }

  if (-not $path.StartsWith('/api/')) {
    # 表紙の画像（covers\RJ番号.jpg など）。名前の形が合うものだけ
    $cover = Resolve-CoverFile $CoverDir $path
    if ($cover) {
      # ブラウザに覚えさせ、変わっていなければ 304 で返す（ライブラリを開くたびに全部の表紙を読み直さない。取り直したら日時が変わる）
      $mod = [IO.File]::GetLastWriteTimeUtc($cover)
      $head = @{ 'Last-Modified' = $mod.ToString('r'); 'Cache-Control' = 'no-cache' }
      # ?v=（取った日時）付きの URL は、取り直すと変わるので、ブラウザがずっと覚えてよい（聞き直しにも来ない）
      if ($r.QueryString['v']) { $head['Cache-Control'] = 'private, max-age=31536000, immutable' }
      if (Test-NotModified ([string]$r.Headers['If-Modified-Since']) $mod) { Send-Response $Ctx 304 ([byte[]]@()) (Get-WebContentType $cover) -Headers $head; return }
      Send-Response $Ctx 200 ([IO.File]::ReadAllBytes($cover)) (Get-WebContentType $cover) -Headers $head; return
    }
    $file = Resolve-WebFile $WebRoot $path
    if (-not $file) { Send-Response $Ctx 404 ([Text.Encoding]::UTF8.GetBytes('見つかりません')) 'text/plain; charset=utf-8'; return }
    Send-Response $Ctx 200 ([IO.File]::ReadAllBytes($file)) (Get-WebContentType $file) -NoCache
    return
  }

  foreach ($route in $script:Routes) {
    if ($route.Method -ne $r.HttpMethod) { continue }
    $m = [regex]::Match($path, $route.Regex)
    if (-not $m.Success) { continue }
    $params = @{}
    foreach ($g in $m.Groups) { if ($g.Name -notmatch '^\d+$') { $params[$g.Name] = [Uri]::UnescapeDataString($g.Value) } }
    $body = $null
    if ($r.HasEntityBody) {
      $sr = New-Object IO.StreamReader($r.InputStream, [Text.Encoding]::UTF8)
      $text = $sr.ReadToEnd(); $sr.Close()
      if ($text.Trim()) {
        try { $body = $text | ConvertFrom-Json } catch { Send-Json $Ctx 400 @{ error = '送られた中身を読めません' }; return }
      }
    }
    $query = @{}
    foreach ($k in $r.QueryString.AllKeys) { if ($k) { $query[$k] = $r.QueryString[$k] } }
    $req = [pscustomobject]@{ Method = $r.HttpMethod; Path = $path; Params = $params; Query = $query; Body = $body }
    try {
      $out = & $route.Handler $req
      if ($out -is [psobject] -and $out.PSObject.Properties['__http']) { Send-Json $Ctx $out.Status $out.Body }
      else { Send-Json $Ctx 200 $out }
    } catch {
      # throw '文言' は利用者向け（400）。それ以外はバグなので、中身を記録に書いて 500
      if (Test-UserError $_) { Send-Json $Ctx 400 @{ error = $_.Exception.Message } }
      else {
        Write-OwnedLog $DataDir ("{0} {1}`n{2}" -f $r.HttpMethod, $path, (Format-ErrorDetail $_))
        Send-Json $Ctx 500 @{ error = "$($_.Exception.Message)（くわしくは owned-web-error.log に書きました）" }
      }
    }
    return
  }
  Send-Json $Ctx 404 @{ error = 'その操作はありません' }
}

# ---------- 動かす ----------

Open-AppWindow "http://127.0.0.1:$Port/#token=$Token"
# 終わる合図（「終了」か、画面からの合図が途絶えた）のあとも、動いている処理があれば区切りまで待つ。
# 待つ間も要求には答える（処理の様子を聞ける・2 つ目の起動が「動いている」と分かる）。
# 待たずに打ち切ると、消している途中で止まり、記録や owned-links.json が書かれないことがある
$stopUntil = $null
$lastLoop = Get-Date
try {
  $task = $listener.GetContextAsync()
  while ($true) {
    # スリープ・休止から戻った直後に「合図が途絶えた」とみなして終わらない
    $now = Get-Date
    $script:LastPing = Update-IdleClock $script:LastPing $lastLoop $now
    $lastLoop = $now
    if ($task.Wait(200)) {
      $ctx = $task.Result
      try { Invoke-Request $ctx } catch {
        Write-OwnedLog $DataDir (Format-ErrorDetail $_)
        try { Send-Json $ctx 500 @{ error = $_.Exception.Message } } catch { }
      }
      # 要求を受けたら、画面が開いているとみなす（フォルダを選ぶ窓の間は合図を処理できず、待たせていた合図がまとめて届くため）
      if ($script:PingSeen) { $script:LastPing = Get-Date }
      $task = $listener.GetContextAsync()
    }
    Complete-FinishedJobs
    # AS の途中の結果は、送られてこなくなっても ASSaveSeconds たてば書く
    Save-ASPendingLogged
    if ($script:PlaySessions.Count -and ((Get-Date) - $script:PlayCheckedAt).TotalSeconds -ge $PlayPollSeconds) { Invoke-PlayTick }
    if ($script:Running) {
      # 最初の合図までは長めに待つ（Edge が開くまで時間がかかることがある）。
      # 遊んでいるゲームがあれば、画面を閉じても終わらない（遊び終わってから終わる）
      $limit = if ($script:PingSeen) { $IdleSeconds } else { [Math]::Max(120, $IdleSeconds) }
      if (((Get-Date) - $script:LastPing).TotalSeconds -gt $limit -and -not $script:PlaySessions.Count) { $script:Running = $false }
    }
    if (-not $script:Running) {
      if (-not $stopUntil) {
        # 「終了」のときは、遊んでいる途中のものをそこまで記録する
        Invoke-PlayTick -Final
        Save-ASPendingLogged -Force
        $stopUntil = (Get-Date).AddSeconds($QuitWaitSeconds); [void](Request-JobHostStop $JobHost); Release-InstanceMutex
      }
      if (-not (Test-JobBusy $JobHost) -or (Get-Date) -gt $stopUntil) { break }
    }
  }
  Complete-FinishedJobs
} finally {
  # 途中で止まったときも、遊んでいる途中のものと AS の途中の結果は書けるだけ書く
  try { Invoke-PlayTick -Final } catch { }
  try { Save-ASPendingLogged -Force } catch { }
  try { $listener.Stop(); $listener.Close() } catch { }
  try { Close-JobHost $JobHost } catch { }
  Release-InstanceMutex
  try { $script:InstanceMutex.Dispose() } catch { }
  try {
    $l = Get-Content -LiteralPath $LockPath -Raw -Encoding UTF8 | ConvertFrom-Json
    if ([int]$l.pid -eq $PID) { Remove-Item -LiteralPath $LockPath -Force }
  } catch { }
}
