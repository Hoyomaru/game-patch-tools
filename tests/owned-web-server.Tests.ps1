# Web の画面のサーバー（owned-web.ps1）のテスト。サーバーを別の PowerShell で起動して、HTTP で確かめます。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
$script:ServerScript = Join-Path $root 'owned-web.ps1'

# サーバーを起動し、lock ができるまで待つ。戻り値: @{ Process; Port; Token; DataDir }
function Start-TestServer([string]$DataDir, [int]$Port, [int]$IdleSeconds = 30, [string[]]$ExtraArgs = @()) {
  New-Item -ItemType Directory -Force $DataDir | Out-Null
  $p = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList (@(
    '-NoProfile', '-ExecutionPolicy', 'Bypass', '-STA', '-File', "`"$script:ServerScript`"",
    '-DataDir', "`"$DataDir`"", '-Port', $Port, '-NoBrowser', '-IdleSeconds', $IdleSeconds) + $ExtraArgs)
  $lock = Join-Path $DataDir 'owned-web.lock'
  $until = (Get-Date).AddSeconds(30)
  while ((Get-Date) -lt $until) {
    if (Test-Path -LiteralPath $lock) {
      try { $l = Get-Content -LiteralPath $lock -Raw -Encoding UTF8 | ConvertFrom-Json; return @{ Process = $p; Port = [int]$l.port; Token = [string]$l.token; DataDir = $DataDir } } catch { }
    }
    if ($p.HasExited) { throw "サーバーがすぐ終わりました（終了コード $($p.ExitCode)）" }
    Start-Sleep -Milliseconds 100
  }
  throw 'サーバーが 30 秒で起動しませんでした'
}

# HTTP の要求。戻り値: @{ Status; Body（JSON なら読んだもの、そうでなければ文字） }
function Send-Http($Server, [string]$Method, [string]$Path, $Body = $null, [switch]$NoToken, [string]$HostHeader, [string]$Origin = 'self', [string]$Token) {
  $req = [Net.HttpWebRequest]::Create("http://127.0.0.1:$($Server.Port)$Path")
  $req.Method = $Method
  $req.Timeout = 30000
  if ($HostHeader) { $req.Host = $HostHeader }
  if ($Origin -eq 'self') { $req.Headers.Add('Origin', "http://127.0.0.1:$($Server.Port)") } elseif ($Origin) { $req.Headers.Add('Origin', $Origin) }
  if (-not $NoToken) { $req.Headers.Add('X-Owned-Token', $(if ($Token) { $Token } else { $Server.Token })) }
  if ($null -ne $Body) {
    $bytes = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json -InputObject $Body -Depth 10 -Compress))
    $req.ContentType = 'application/json; charset=utf-8'
    $s = $req.GetRequestStream(); $s.Write($bytes, 0, $bytes.Length); $s.Close()
  } elseif ($Method -ne 'GET') { $req.ContentLength = 0 }
  try { $res = $req.GetResponse() } catch [Net.WebException] { $res = $_.Exception.Response; if (-not $res) { throw } }
  $sr = New-Object IO.StreamReader($res.GetResponseStream(), [Text.Encoding]::UTF8)
  $text = $sr.ReadToEnd(); $sr.Close()
  $status = [int]$res.StatusCode; $type = [string]$res.ContentType; $res.Close()
  $out = if ($type -like 'application/json*' -and $text) { $text | ConvertFrom-Json } else { $text }
  return @{ Status = $status; Body = $out }
}

function Invoke-Api($Server, [string]$Method, [string]$Path, $Body = $null) {
  $r = Send-Http $Server $Method $Path $Body
  if ($r.Status -ne 200) { throw "$Method $Path → $($r.Status) $($r.Body | ConvertTo-Json -Compress)" }
  return $r.Body
}

function Stop-TestServer($Server) {
  try { [void](Send-Http $Server 'POST' '/api/quit') } catch { }
  if (-not $Server.Process.WaitForExit(15000)) { $Server.Process.Kill() }
}

Describe 'サーバー' {
  $srv = Start-TestServer (Join-Path $TestDrive 'data') 18731

  It '合言葉つきの ping は 200' { (Invoke-Api $srv 'GET' '/api/ping').ok | Should Be $true }
  It '合言葉なしの API は 403' { (Send-Http $srv 'GET' '/api/ping' -NoToken).Status | Should Be 403 }
  It '古い合言葉の API は 403' { (Send-Http $srv 'POST' '/api/as-results' @{ head = @(); rows = @() } -Token ('0' * 64) -Origin 'https://www.anime-sharing.com').Status | Should Be 403 }
  It 'Host が localhost の要求は 403' { (Send-Http $srv 'GET' '/' -HostHeader 'localhost:18731' -NoToken).Status | Should Be 403 }
  It '画面の index.html を返す' { (Send-Http $srv 'GET' '/' -NoToken -Origin '').Body | Should Match '<html' }
  It '知らない API は 404' { (Send-Http $srv 'GET' '/api/nope').Status | Should Be 404 }
  It '知らない job は 404' { (Send-Http $srv 'GET' '/api/jobs/zzz').Status | Should Be 404 }
  It '動いている処理がなければ /api/jobs/current は job が null（/api/jobs/{id} に取られない）' {
    $r = Send-Http $srv 'GET' '/api/jobs/current'
    $r.Status | Should Be 200
    $r.Body.PSObject.Properties.Name -contains 'job' | Should Be $true
    $r.Body.job | Should Be $null
  }

  It '2 つ目を起動しても待ち受けず、すぐ終わる' {
    $p2 = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList @(
      '-NoProfile', '-ExecutionPolicy', 'Bypass', '-STA', '-File', "`"$script:ServerScript`"", '-DataDir', "`"$($srv.DataDir)`"", '-Port', 18732, '-NoBrowser')
    $p2.WaitForExit(20000) | Should Be $true
    (Get-Content -LiteralPath (Join-Path $srv.DataDir 'owned-web.lock') -Raw | ConvertFrom-Json).pid | Should Be $srv.Process.Id
  }

  It 'quit で終わり、lock が消える' {
    (Invoke-Api $srv 'POST' '/api/quit').ok | Should Be $true
    $srv.Process.WaitForExit(15000) | Should Be $true
    Test-Path -LiteralPath (Join-Path $srv.DataDir 'owned-web.lock') | Should Be $false
  }
}

Describe 'サーバー：同時に 2 つ起動しても 1 つだけ動く' {
  It '同じ置き場で同時に起動すると、1 つは待ち受けずに終わり、lock は残ったほうを指す' {
    $data = Join-Path $TestDrive 'twin'
    New-Item -ItemType Directory -Force $data | Out-Null
    $start = { param([int]$port) Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList @(
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-STA', '-File', "`"$script:ServerScript`"", '-DataDir', "`"$data`"", '-Port', $port, '-NoBrowser', '-IdleSeconds', 30) }
    # lock を書く前に両方が「動いているものはない」と判断すると、2 つとも待ち受けていた
    $a = & $start 18771; $b = & $start 18772
    $until = (Get-Date).AddSeconds(40)
    while ((Get-Date) -lt $until -and -not ($a.HasExited -or $b.HasExited)) { Start-Sleep -Milliseconds 200 }
    Start-Sleep -Seconds 2
    $alive = @($a, $b | Where-Object { -not $_.HasExited })
    try {
      $alive.Count | Should Be 1
      $lock = Get-Content -LiteralPath (Join-Path $data 'owned-web.lock') -Raw -Encoding UTF8 | ConvertFrom-Json
      $lock.pid | Should Be $alive[0].Id
    } finally {
      foreach ($p in @($a, $b)) { if (-not $p.HasExited) { try { $p.Kill() } catch { } } }
    }
  }
}

Describe 'サーバー：設定ファイルが壊れていても止まらない' {
  It '写しを残して初回の形で答え、ping が写しを知らせる。画面から保存し直せる' {
    $data = Join-Path $TestDrive 'broken-settings'
    New-Item -ItemType Directory -Force $data | Out-Null
    [IO.File]::WriteAllText((Join-Path $data 'owned-gui-settings.json'), '{ 壊れた', (New-Object Text.UTF8Encoding $false))
    $srv = Start-TestServer $data 18763
    try {
      $s = Send-Http $srv 'GET' '/api/settings'
      $s.Status | Should Be 200
      $s.Body.depth | Should Be 2
      $p = Invoke-Api $srv 'GET' '/api/ping'
      @($p.broken).Count | Should Be 1
      $p.broken[0].file | Should Be 'owned-gui-settings.json'
      $p.broken[0].copy | Should Match '^owned-gui-settings\.broken-\d{8}-\d{6}-\d{3}\.json$'
      (Invoke-Api $srv 'PUT' '/api/settings' @{ depth = 3 }).depth | Should Be 3
      (Get-Content -LiteralPath (Join-Path $data 'owned-gui-settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json).Depth | Should Be 3
    } finally { Stop-TestServer $srv }
  }
}

Describe 'サーバー：合図が途絶えたら終わる' {
  It 'IdleSeconds のあいだ合図がなければ終わる（最初の合図のあと）' {
    $srv = Start-TestServer (Join-Path $TestDrive 'idle') 18733 -IdleSeconds 3
    [void](Invoke-Api $srv 'GET' '/api/ping')
    $srv.Process.WaitForExit(15000) | Should Be $true
  }
}

Describe '設定の API' {
  $data = Join-Path $TestDrive 'settings'
  New-Item -ItemType Directory -Force $data | Out-Null
  # 前の画面が書いた設定（知らない項目も入っている）
  [IO.File]::WriteAllText((Join-Path $data 'owned-gui-settings.json'), '{"Sources":["C:\\架空\\Bookmarks"],"GameDirs":[],"Depth":3,"Threshold":0.6,"BookmarkFolder":"お気に入りバー / DL","ExtensionReady":true,"Extra":1}', (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18734

  It '今の設定を読める' {
    $s = Invoke-Api $srv 'GET' '/api/settings'
    $s.sources[0] | Should Be 'C:\架空\Bookmarks'
    $s.depth | Should Be 3
    $s.bookmarkFolder | Should Be 'お気に入りバー / DL'
    $s.extensionReady | Should Be $true
  }
  It '設定を保存して読み戻せる（日本語のパス）' {
    $r = Invoke-Api $srv 'PUT' '/api/settings' @{ gameDirs = @('C:\架空\ゲーム', 'D:\架空\未プレイ') }
    $r.gameDirs.Count | Should Be 2
    (Invoke-Api $srv 'GET' '/api/settings').gameDirs[0] | Should Be 'C:\架空\ゲーム'
  }
  It '知らない項目と ExtensionReady はファイルに残る' {
    $o = Get-Content -LiteralPath (Join-Path $data 'owned-gui-settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    $o.Extra | Should Be 1
    $o.ExtensionReady | Should Be $true
    $o.Depth | Should Be 3
  }
  It '範囲外の判定の厳しさ・見る深さは 400' {
    (Send-Http $srv 'PUT' '/api/settings' @{ threshold = 2 }).Status | Should Be 400
    (Send-Http $srv 'PUT' '/api/settings' @{ depth = 0 }).Status | Should Be 400
    (Invoke-Api $srv 'GET' '/api/settings').threshold | Should Be 0.6
  }
  It '空の行と重複は外す' {
    (Invoke-Api $srv 'PUT' '/api/settings' @{ gameDirs = @('C:\架空\ゲーム', '', 'C:\架空\ゲーム') }).gameDirs.Count | Should Be 1
  }
  It 'フォルダ・ファイルは絶対パスだけ（相対パスは、読む場所が起動したフォルダでずれるので断る）' {
    (Send-Http $srv 'PUT' '/api/settings' @{ gameDirs = @('架空\ゲーム') }).Status | Should Be 400
    (Send-Http $srv 'PUT' '/api/settings' @{ sources = @('.\Bookmarks') }).Status | Should Be 400
    (Invoke-Api $srv 'GET' '/api/settings').gameDirs[0] | Should Be 'C:\架空\ゲーム'
  }
  It '拡張機能の印は真偽だけ（文字の "false" を真にしない）' {
    (Send-Http $srv 'PUT' '/api/settings' @{ extensionReady = 'false' }).Status | Should Be 400
    (Invoke-Api $srv 'GET' '/api/settings').extensionReady | Should Be $true
  }
  It 'ブックマークのフォルダの一覧' {
    $bm = Join-Path $data 'Bookmarks'
    [IO.File]::WriteAllText($bm, '{"roots":{"bookmark_bar":{"name":"ブックマーク バー","type":"folder","children":[{"name":"架空の棚","type":"folder","children":[]}]}}}', (New-Object Text.UTF8Encoding $false))
    $r = Invoke-Api $srv 'GET' ('/api/bookmark-folders?source=' + [Uri]::EscapeDataString($bm))
    @($r.folders) -contains 'ブックマーク バー / 架空の棚' | Should Be $true
  }
  It 'ないブックマークのファイルは 400' {
    (Send-Http $srv 'GET' ('/api/bookmark-folders?source=' + [Uri]::EscapeDataString('C:\架空\ない'))).Status | Should Be 400
  }

  Stop-TestServer $srv
}

$script:Head = @("作品コード`t種類`t見つけ方`t最新`tバージョン`tパッチ/翻訳`t新着/更新`tURL`tタイトル`t印`tリスト`t手元の版`t手元と比べて" -split "`t")
function Row([string]$code, [string]$ver, [string]$local, [string]$cmp) {
  , @("$code`tスレッド`tコード`t★`t$ver`t`t`thttps://example.invalid/$code`tタイトル $code`t`t持っている`t$local`t$cmp" -split "`t")
}
function Invoke-JobWait($Server, [string]$Path, $Body = @{}) {
  $id = (Invoke-Api $Server 'POST' $Path $Body).id
  $until = (Get-Date).AddSeconds(60)
  while ((Get-Date) -lt $until) {
    $j = Invoke-Api $Server 'GET' "/api/jobs/$id"
    if ($j.state -ne 'running') { return $j }
    Start-Sleep -Milliseconds 200
  }
  throw "job が 60 秒で終わりませんでした"
}
function New-UpdatesData([string]$Dir, [string[]]$GameDirs) {
  New-Item -ItemType Directory -Force $Dir | Out-Null
  $o = [ordered]@{ Sources = @(); GameDirs = $GameDirs; Depth = 2; Threshold = 0.6; BookmarkFolder = ''; ExtensionReady = $false }
  [IO.File]::WriteAllText((Join-Path $Dir 'owned-gui-settings.json'), (ConvertTo-Json -InputObject $o), (New-Object Text.UTF8Encoding $false))
}

Describe '更新の API' {
  $data = Join-Path $TestDrive 'updates'
  $games = Join-Path $TestDrive 'ゲーム'
  New-Item -ItemType Directory -Force (Join-Path $games '架空の冒険2 v1.02 [RJ01000001]') | Out-Null
  New-UpdatesData $data @($games, (Join-Path $TestDrive 'つながっていないドライブ'))
  $srv = Start-TestServer $data 18735

  It '結果がまだないときは hasResults が false で行なし' {
    $u = Invoke-Api $srv 'GET' '/api/updates'
    $u.hasResults | Should Be $false
    @($u.rows).Count | Should Be 0
  }
  It 'check で持っている作品を集め、apf-return つきの URL を返す' {
    $j = Invoke-JobWait $srv '/api/updates/check'
    $j.state | Should Be 'done'
    $j.result.url | Should Match ('^https://www\.anime-sharing\.com/search/#apf-owned=RJ01000001~v?1\.02&apf-return=18735\.' + $srv.Token + '$')
    $j.result.ownedCount | Should Be 1
  }
  It '見つからないゲームフォルダがあっても続け、missingDirs に出す' {
    $u = Invoke-Api $srv 'GET' '/api/updates'
    @($u.missingDirs) -contains (Join-Path $TestDrive 'つながっていないドライブ') | Should Be $true
    $u.ownedCount | Should Be 1
  }
  It 'AS の結果を受けると更新の行ができる（Origin が AS でも合言葉があれば受ける）' {
    $r = Send-Http $srv 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000001' 'v1.10' 'v1.02' '新しい版あり'); done = $true } -Origin 'https://www.anime-sharing.com'
    $r.Status | Should Be 200
    $u = Invoke-Api $srv 'GET' '/api/updates'
    $u.hasResults | Should Be $true
    @($u.rows).Count | Should Be 1
    $u.rows[0].suggested | Should Be 'v1.10'
    $u.rows[0].code | Should Be 'RJ01000001'
  }
  It 'AS の結果の形が違えば 400' {
    (Send-Http $srv 'POST' '/api/as-results' @{ head = @('作品コード'); rows = @() }).Status | Should Be 400
  }
  It '版を直す前に、新しい名前が見られる' {
    $p = Invoke-Api $srv 'POST' '/api/updates/preview' @{ code = 'RJ01000001'; version = '1.10' }
    $p.oldName | Should Be '架空の冒険2 v1.02 [RJ01000001]'
    $p.newName | Should Be '架空の冒険2 v1.10 [RJ01000001]'
  }
  It '読めない版の形は 400 で理由' {
    $r = Send-Http $srv 'POST' '/api/updates/preview' @{ code = 'RJ01000001'; version = '最新' }
    $r.Status | Should Be 400
    $r.Body.error | Should Match '数字と'
  }
  It '版を直すと、ライブラリの目録の名前と版も変わり、戻すと戻る' {
    Set-Content -LiteralPath (Join-Path $games '架空の冒険2 v1.02 [RJ01000001]\Game.exe') 'x'   # ライブラリは exe のあるものを作品にする
    [void](Invoke-JobWait $srv '/api/library/collect')
    $r = Invoke-Api $srv 'POST' '/api/updates/rename' @{ code = 'RJ01000001'; version = 'v1.10' }
    try {
      $lib = @((Invoke-Api $srv 'GET' '/api/library').items)
      $lib.Count | Should Be 1
      $lib[0].name | Should Be '架空の冒険2 v1.10 [RJ01000001]'
      $lib[0].version | Should Be '1.10'
    } finally { $u = Invoke-Api $srv 'POST' '/api/updates/undo' @{ log = $r.log } }
    $u.done | Should Be 1
    (Invoke-Api $srv 'GET' '/api/library').items[0].name | Should Be '架空の冒険2 v1.02 [RJ01000001]'
  }
  It '版を直すと名前が変わり、行は直したになり、戻すと元に戻る' {
    $r = Invoke-Api $srv 'POST' '/api/updates/rename' @{ code = 'RJ01000001'; version = 'v1.10' }
    Test-Path -LiteralPath (Join-Path $games '架空の冒険2 v1.10 [RJ01000001]') | Should Be $true
    $r.row.fixed | Should Be $true
    $u = Invoke-Api $srv 'POST' '/api/updates/undo' @{ log = $r.log }
    $u.done | Should Be 1
    Test-Path -LiteralPath (Join-Path $games '架空の冒険2 v1.02 [RJ01000001]') | Should Be $true
    (Invoke-Api $srv 'GET' '/api/updates').rows[0].fixed | Should Be $false
  }
  It '同じ名前がもうあれば変えずに理由を返す' {
    $dup = Join-Path $games '架空の冒険2 v1.10 [RJ01000001]'
    New-Item -ItemType Directory $dup | Out-Null
    $r = Send-Http $srv 'POST' '/api/updates/rename' @{ code = 'RJ01000001'; version = 'v1.10' }
    $r.Status | Should Be 400
    $r.Body.error | Should Be '同じ名前のものがもうあります'
    Test-Path -LiteralPath (Join-Path $games '架空の冒険2 v1.02 [RJ01000001]') | Should Be $true
    Remove-Item -LiteralPath $dup
  }
  It '記録の置き場の外の記録では戻さない' {
    (Send-Http $srv 'POST' '/api/updates/undo' @{ log = 'C:\Windows\win.ini' }).Status | Should Be 400
  }
  It 'TSV の中身を読み込める' {
    $text = (@(($script:Head -join "`t"), ((Row 'RJ01000001' 'v2.0' 'v1.02' '新しい版あり') -join "`t")) -join "`r`n")
    (Invoke-Api $srv 'POST' '/api/updates/import' @{ text = $text }).count | Should Be 1
    (Invoke-Api $srv 'GET' '/api/updates').rows[0].latest | Should Be 'v2.0'
  }
  It 'ゲームフォルダの外は開かない' {
    (Send-Http $srv 'POST' '/api/open-folder' @{ path = 'C:\Windows' }).Status | Should Be 400
  }

  It '起動し直したあとに届いた結果でも、残した持っている作品で行を作る' {
    Stop-TestServer $srv
    $srv2 = Start-TestServer $data 18735
    try {
      [void](Invoke-Api $srv2 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000001' 'v1.20' 'v1.02' '新しい版あり'); done = $true })
      $u = Invoke-Api $srv2 'GET' '/api/updates'
      @($u.rows).Count | Should Be 1
      $u.rows[0].suggested | Should Be 'v1.20'
      # 前の起動の合言葉では受けない
      (Send-Http $srv2 'POST' '/api/as-results' @{ head = $script:Head; rows = @() } -Token $srv.Token).Status | Should Be 403
    } finally { Stop-TestServer $srv2 }
  }
}

Describe '更新の API：ゲームフォルダが全部見つからない' {
  $data = Join-Path $TestDrive 'nodrive'
  New-UpdatesData $data @((Join-Path $TestDrive 'ない1'), (Join-Path $TestDrive 'ない2'))
  $srv = Start-TestServer $data 18736
  It 'check は failed で理由' {
    $j = Invoke-JobWait $srv '/api/updates/check'
    $j.state | Should Be 'failed'
    $j.error | Should Not BeNullOrEmpty
  }
  Stop-TestServer $srv
}

Describe 'レビューで見つかったこと' {
  $data = Join-Path $TestDrive 'review'
  $games = Join-Path $TestDrive 'ゲーム2'
  New-Item -ItemType Directory -Force (Join-Path $games '架空の冒険2 v1.02 [RJ01000001]') | Out-Null
  New-UpdatesData $data @($games)
  $srv = Start-TestServer $data 18737 -IdleSeconds 3

  It '画面のファイルに CSP（ほかのサイトに埋め込ませない）が付く' {
    $req = [Net.HttpWebRequest]::Create("http://127.0.0.1:18737/")
    $res = $req.GetResponse(); $csp = $res.Headers['Content-Security-Policy']; $res.Close()
    $csp | Should Match "default-src 'self'"
    $csp | Should Match "frame-ancestors 'none'"
  }
  It '合図でなくても、要求があるあいだはサーバーが止まらない（フォルダを選ぶ窓を開いている間など）' {
    [void](Invoke-Api $srv 'GET' '/api/ping')
    foreach ($i in 1..5) { Start-Sleep -Milliseconds 1000; [void](Invoke-Api $srv 'GET' '/api/settings') }
    $srv.Process.HasExited | Should Be $false
  }
  It 'check を始めると調べている途中になり、AS から done が届くと調べ終わりになる' {
    $j = Invoke-JobWait $srv '/api/updates/check'
    $u = Invoke-Api $srv 'GET' '/api/updates'
    $u.checking | Should Be $true
    $u.done | Should Be $false
    [void](Invoke-Api $srv 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000001' 'v1.10' 'v1.02' '新しい版あり'); done = $false })
    (Invoke-Api $srv 'GET' '/api/updates').checking | Should Be $true
    [void](Invoke-Api $srv 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000001' 'v1.10' 'v1.02' '新しい版あり'); done = $true })
    $u = Invoke-Api $srv 'GET' '/api/updates'
    $u.checking | Should Be $false
    $u.done | Should Be $true
    $u.doneAt | Should Not BeNullOrEmpty
  }
  It '版を直したあと、画面を開き直しても「戻す」のための記録が行に残り、戻すと消える' {
    $r = Invoke-Api $srv 'POST' '/api/updates/rename' @{ code = 'RJ01000001'; version = 'v1.10' }
    (Invoke-Api $srv 'GET' '/api/updates').rows[0].undoLog | Should Be $r.log
    [void](Invoke-Api $srv 'POST' '/api/updates/undo' @{ log = $r.log })
    (Invoke-Api $srv 'GET' '/api/updates').rows[0].undoLog | Should Be ''
  }
  Stop-TestServer $srv
}

# 架空の Bookmarks（フォルダ「ブックマーク バー / 架空の棚」に DLsite の作品 4 つ）
function New-TestBookmarks([string]$Path, [switch]$Synced) {
  New-Item -ItemType Directory -Force (Split-Path -Parent $Path) | Out-Null
  $u = { param($code, $name) [ordered]@{ type = 'url'; name = "$name | DLsite"; url = "https://www.dlsite.com/maniax/work/=/product_id/$code.html" } }
  $o = [ordered]@{
    roots = [ordered]@{
      bookmark_bar = [ordered]@{ name = 'ブックマーク バー'; type = 'folder'; children = @(
        [ordered]@{ name = '架空の棚'; type = 'folder'; children = @(
          (& $u 'RJ01000001' '架空の冒険2'), (& $u 'RJ01000006' '架空の旅路'), (& $u 'RJ01000007' '夜明けの物語 外伝の章'), (& $u 'RJ01000009' 'どこにもない作品')) }) }
      other = [ordered]@{ name = 'その他のブックマーク'; type = 'folder'; children = @() }
    }
    version = 1
  }
  if ($Synced) { $o['sync_metadata'] = 'abc' }
  [IO.File]::WriteAllText($Path, (ConvertTo-Json -InputObject $o -Depth 20), (New-Object Text.UTF8Encoding $false))
}
function New-CheckData([string]$Dir, [string]$Bookmarks, [string[]]$GameDirs, [bool]$ExtensionReady = $false) {
  New-Item -ItemType Directory -Force $Dir | Out-Null
  $o = [ordered]@{ Sources = @($Bookmarks); GameDirs = $GameDirs; Depth = 2; Threshold = 0.6; BookmarkFolder = 'ブックマーク バー / 架空の棚'; ExtensionReady = $ExtensionReady }
  [IO.File]::WriteAllText((Join-Path $Dir 'owned-gui-settings.json'), (ConvertTo-Json -InputObject $o), (New-Object Text.UTF8Encoding $false))
}
function Get-Row($Check, [string]$Code) { @($Check.rows | Where-Object { $_.code -eq $Code })[0] }

Describe '照らし合わせの API' {
  $data = Join-Path $TestDrive 'check'
  $games = Join-Path $TestDrive 'ゲーム3'
  foreach ($n in '架空の冒険2 v1.02 [RJ01000001]', '架空の旅路', '夜明けの物語') { New-Item -ItemType Directory -Force (Join-Path $games $n) | Out-Null }
  $bm = Join-Path $TestDrive 'export\Bookmarks'
  New-TestBookmarks $bm
  New-CheckData $data $bm @($games)
  $srv = Start-TestServer $data 18738

  It 'まだ照らし合わせていなければ ran が false' { (Invoke-Api $srv 'GET' '/api/check').ran | Should Be $false }
  It '照らし合わせると、持っている・たぶん・持っていないに分かれる' {
    $j = Invoke-JobWait $srv '/api/check/run'
    $j.state | Should Be 'done'
    $j.result.wishCount | Should Be 4
    $c = Invoke-Api $srv 'GET' '/api/check'
    $c.ran | Should Be $true
    (Get-Row $c 'RJ01000001').status | Should Be 'owned'
    (Get-Row $c 'RJ01000006').status | Should Be 'owned'
    (Get-Row $c 'RJ01000007').status | Should Be 'maybe'
    (Get-Row $c 'RJ01000009').status | Should Be 'notowned'
    (Get-Row $c 'RJ01000001').defaultDelete | Should Be $true
    (Get-Row $c 'RJ01000007').defaultDelete | Should Be $false
    (Get-Row $c 'RJ01000007').matchPath | Should Be (Join-Path $games '夜明けの物語')
    $c.canDelete | Should Be $true
  }
  It '処理が終わった直後に聞いても、後始末の済んだ結果だけが done で返る（間を空けずに何度も聞く）' {
    # 処理は別のスレッドで動くので、「終わったか」を見たあとに終わると、後始末の前の結果が done で返ることがあった
    for ($n = 0; $n -lt 8; $n++) {
      $id = (Invoke-Api $srv 'POST' '/api/check/run' @{ reuse = $true }).id
      $until = (Get-Date).AddSeconds(60)
      do { $j = Invoke-Api $srv 'GET' "/api/jobs/$id" } while ($j.state -eq 'running' -and (Get-Date) -lt $until)
      $j.state | Should Be 'done'
      # 後始末の結果には candCount がある（後始末の前の結果は Cands・Results）
      $j.result.PSObject.Properties.Name -ccontains 'candCount' | Should Be $true
      (Invoke-Api $srv 'GET' '/api/check').ran | Should Be $true
    }
  }
  It '前回の候補でも同じ結果' {
    [void](Invoke-JobWait $srv '/api/check/run' @{ reuse = $true })
    (Get-Row (Invoke-Api $srv 'GET' '/api/check') 'RJ01000007').status | Should Be 'maybe'
  }
  It '「この候補で合っている」と覚えると、持っている（確かめた）になる' {
    $c = Invoke-Api $srv 'POST' '/api/check/link' @{ code = 'RJ01000007'; same = $true }
    (Get-Row $c 'RJ01000007').status | Should Be 'owned'
    (Get-Row $c 'RJ01000007').confirmed | Should Be $true
    $links = Get-Content -LiteralPath (Join-Path $data 'owned-links.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    $links.same.RJ01000007 | Should Be (Join-Path $games '夜明けの物語')
  }
  It '「合っている」の same が真偽でなければ 400 で、何も覚えない（文字の "false" を真にしない）' {
    $before = Get-Content -LiteralPath (Join-Path $data 'owned-links.json') -Raw -Encoding UTF8
    $r = Send-Http $srv 'POST' '/api/check/link' @{ code = 'RJ01000007'; same = 'false' }
    $r.Status | Should Be 400
    $r.Body.error | Should Match 'same'
    Get-Content -LiteralPath (Join-Path $data 'owned-links.json') -Raw -Encoding UTF8 | Should Be $before
  }
  It '「別の作品」と覚えると、その候補を使わない' {
    $c = Invoke-Api $srv 'POST' '/api/check/link' @{ code = 'RJ01000007'; same = $false }
    (Get-Row $c 'RJ01000007').status | Should Be 'notowned'
  }
  It '更新の画面で版を直したら、前回の候補を捨てて新しい名前で照らし合わせる' {
    [void](Invoke-JobWait $srv '/api/updates/check')
    [void](Invoke-Api $srv 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000001' 'v1.10' 'v1.02' '新しい版あり'); done = $true })
    [void](Invoke-Api $srv 'POST' '/api/updates/rename' @{ code = 'RJ01000001'; version = 'v1.10' })
    [void](Invoke-JobWait $srv '/api/check/run' @{ reuse = $true })
    (Get-Row (Invoke-Api $srv 'GET' '/api/check') 'RJ01000001').matchPath | Should Be (Join-Path $games '架空の冒険2 v1.10 [RJ01000001]')
  }
  It 'AS の結果があれば、その作品の欄に出る' {
    (Get-Row (Invoke-Api $srv 'GET' '/api/check') 'RJ01000001').as.version | Should Be 'v1.10'
  }
  It '気になるリストに作品がなければ、理由つきで失敗' {
    [void](Invoke-Api $srv 'PUT' '/api/settings' @{ bookmarkFolder = 'その他のブックマーク' })
    $j = Invoke-JobWait $srv '/api/check/run'
    $j.state | Should Be 'failed'
    $j.error | Should Match 'その他のブックマーク'
    [void](Invoke-Api $srv 'PUT' '/api/settings' @{ bookmarkFolder = 'ブックマーク バー / 架空の棚' })
  }
  Stop-TestServer $srv
}

Describe 'ブックマークを消す API' {
  $games = Join-Path $TestDrive 'ゲーム4'
  foreach ($n in '架空の冒険2 v1.02 [RJ01000001]', '架空の旅路', '夜明けの物語') { New-Item -ItemType Directory -Force (Join-Path $games $n) | Out-Null }

  Context 'Edge 以外で同期がオフ（ファイルを直接書き換える）' {
    $data = Join-Path $TestDrive 'del1'
    $bm = Join-Path $TestDrive 'plain\Bookmarks'
    New-TestBookmarks $bm
    New-CheckData $data $bm @($games)
    $srv = Start-TestServer $data 18739 -ExtraArgs @('-SkipBrowserCheck')
    [void](Invoke-JobWait $srv '/api/check/run')
    It '選んだ作品だけ消え、バックアップができ、「たぶん」は合っていると覚える' {
      $r = Invoke-Api $srv 'POST' '/api/check/delete' @{ codes = @('RJ01000001', 'RJ01000007') }
      $x = @($r.results)[0]
      $x.kind | Should Be 'done'
      $x.removed | Should Be 2
      Test-Path -LiteralPath $x.backup | Should Be $true
      $text = Get-Content -LiteralPath $bm -Raw -Encoding UTF8
      $text | Should Not Match 'RJ01000001'
      $text | Should Not Match 'RJ01000007'
      $text | Should Match 'RJ01000006'
      (Get-Content -LiteralPath (Join-Path $data 'owned-links.json') -Raw -Encoding UTF8 | ConvertFrom-Json).same.RJ01000007 | Should Be (Join-Path $games '夜明けの物語')
    }
    Stop-TestServer $srv
  }

  Context 'Edge 以外で同期がオン' {
    $data = Join-Path $TestDrive 'del2'
    $bm = Join-Path $TestDrive 'synced\Bookmarks'
    New-TestBookmarks $bm -Synced
    New-CheckData $data $bm @($games)
    $srv = Start-TestServer $data 18740 -ExtraArgs @('-SkipBrowserCheck')
    [void](Invoke-JobWait $srv '/api/check/run')
    It '書き換えずに理由を返す' {
      $x = @((Invoke-Api $srv 'POST' '/api/check/delete' @{ codes = @('RJ01000001') }).results)[0]
      $x.kind | Should Be 'skipped'
      $x.reason | Should Match '同期'
      Get-Content -LiteralPath $bm -Raw -Encoding UTF8 | Should Match 'RJ01000001'
    }
    Stop-TestServer $srv
  }

  Context 'Edge（拡張機能で書き換える）' {
    $data = Join-Path $TestDrive 'del3'
    $bm = Join-Path $TestDrive 'Microsoft\Edge\User Data\Default\Bookmarks'
    New-TestBookmarks $bm -Synced
    New-CheckData $data $bm @($games)
    $srv = Start-TestServer $data 18741 -ExtraArgs @('-SkipBrowserCheck')
    [void](Invoke-JobWait $srv '/api/check/run')
    It '拡張機能を入れたと答えていなければ、入れ方を返して何もしない' {
      $x = @((Invoke-Api $srv 'POST' '/api/check/delete' @{ codes = @('RJ01000001') }).results)[0]
      $x.kind | Should Be 'needExtension'
      $x.extensionDir | Should Match 'edge-extension$'
    }
    It '入れたと答えると、Edge で開く URL ができ、書き換わらなければ changed が false' {
      [void](Invoke-Api $srv 'PUT' '/api/settings' @{ extensionReady = $true })
      $x = @((Invoke-Api $srv 'POST' '/api/check/delete' @{ codes = @('RJ01000001') }).results)[0]
      $x.kind | Should Be 'edge'
      $x.steps | Should Be 1
      (Invoke-Api $srv 'POST' "/api/bookmark-ops/$($x.id)/open" @{ step = 0 }).url | Should Match '^https://www\.dlsite\.com/maniax/#gpt-bookmarks='
      (Invoke-Api $srv 'POST' "/api/bookmark-ops/$($x.id)/done" @{ step = 0 }).changed | Should Be $false
      @(Get-ChildItem (Join-Path $data 'bookmark-backups')).Count | Should Be 1
    }
    Stop-TestServer $srv
  }

  Context 'エクスポートしたファイルだけ' {
    $data = Join-Path $TestDrive 'del4'
    $txt = Join-Path $TestDrive 'export.txt'
    [IO.File]::WriteAllText($txt, "https://www.dlsite.com/maniax/work/=/product_id/RJ01000001.html 架空の冒険2", (New-Object Text.UTF8Encoding $false))
    New-CheckData $data $txt @($games)
    $srv = Start-TestServer $data 18742 -ExtraArgs @('-SkipBrowserCheck')
    It '消せないことを理由つきで知らせる' {
      $c = Invoke-Api $srv 'GET' '/api/check'
      $c.canDelete | Should Be $false
      $c.deleteNote | Should Match 'エクスポート'
      (Send-Http $srv 'POST' '/api/check/delete' @{ codes = @('RJ01000001') }).Status | Should Be 400
    }
    Stop-TestServer $srv
  }
}

Describe 'レビュー（段階 2）で見つかったこと' {
  $games = Join-Path $TestDrive 'ゲーム5'
  New-Item -ItemType Directory -Force (Join-Path $games '架空の冒険2 v1.02 [RJ01000001]') | Out-Null
  $data = Join-Path $TestDrive 'rev2'
  $plain = Join-Path $TestDrive 'rev2plain\Bookmarks'
  $edge = Join-Path $TestDrive 'rev2\Microsoft\Edge\User Data\Default\Bookmarks'
  New-TestBookmarks $plain; New-TestBookmarks $edge -Synced
  New-CheckData $data $plain @($games)
  $o = Get-Content -LiteralPath (Join-Path $data 'owned-gui-settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  $o.Sources = @($plain, $edge)
  [IO.File]::WriteAllText((Join-Path $data 'owned-gui-settings.json'), (ConvertTo-Json $o), (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18743 -ExtraArgs @('-SkipBrowserCheck')
  [void](Invoke-JobWait $srv '/api/check/run')
  It '拡張機能がまだなら、ほかのファイルも含めて何も変えずに入れ方だけを返す' {
    $r = @((Invoke-Api $srv 'POST' '/api/check/delete' @{ codes = @('RJ01000001', 'RJ01000007') }).results)
    $r.Count | Should Be 1
    $r[0].kind | Should Be 'needExtension'
    Get-Content -LiteralPath $plain -Raw -Encoding UTF8 | Should Match 'RJ01000001'
    Test-Path -LiteralPath (Join-Path $data 'owned-links.json') | Should Be $false
  }
  Stop-TestServer $srv
}

Describe 'フォルダ名をそろえる API' {
  $data = Join-Path $TestDrive 'ren'
  $games = Join-Path $TestDrive 'ゲーム6'
  $a = Join-Path $games '番号のない作品A'; $b = Join-Path $games '名前だけの作品B'; $c = Join-Path $games '消える作品C'
  foreach ($d in $a, $b, $c) { New-Item -ItemType Directory -Force $d | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  Set-Content -LiteralPath (Join-Path $a 'readme.txt') '作品番号 RJ01000020 です'
  Set-Content -LiteralPath (Join-Path $c 'readme.txt') '作品番号 RJ01000022 です'
  New-UpdatesData $data @($games)
  $fake = [ordered]@{
    search = [ordered]@{ '名前だけの作品B' = @([ordered]@{ code = 'RJ01000021'; title = '名前だけの作品B' }) }
    titles = [ordered]@{ RJ01000020 = '架空の作品A'; RJ01000021 = '架空の作品B'; RJ01000022 = '架空の作品C' }
  }
  [IO.File]::WriteAllText((Join-Path $data 'fake-dlsite.json'), (ConvertTo-Json -InputObject $fake -Depth 5), (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18744 -ExtraArgs @('-FakeDLsite')
  function Get-RenRow($r, [string]$name) { @($r.rows | Where-Object { $_.oldName -eq $name })[0] }

  It '対象を集めると、中に番号がある作品と、番号のない作品に分かれる' {
    $j = Invoke-JobWait $srv '/api/rename/collect'
    $j.state | Should Be 'done'
    $j.result.searchTerms | Should Be 1
    $r = Invoke-Api $srv 'GET' '/api/rename'
    (Get-RenRow $r '番号のない作品A').code | Should Be 'RJ01000020'
    (Get-RenRow $r '名前だけの作品B').state | Should Be 'nocode'
  }
  It 'DLsite で検索すると候補が付き、作品名を取ると変えられるになる' {
    $j = Invoke-JobWait $srv '/api/rename/search'
    $j.result.searched | Should Be 1
    $b2 = Get-RenRow (Invoke-Api $srv 'GET' '/api/rename') '名前だけの作品B'
    @($b2.choices | ForEach-Object code) -contains 'RJ01000021' | Should Be $true
    [void](Invoke-JobWait $srv '/api/rename/titles')
    $a2 = Get-RenRow (Invoke-Api $srv 'GET' '/api/rename') '番号のない作品A'
    $a2.state | Should Be 'ok'
    $a2.newName | Should Match '^RJ01000020 架空の作品A'
  }
  It '番号を入れると、その作品も変えられるになる。番号でなければ 400' {
    $b2 = Get-RenRow (Invoke-Api $srv 'GET' '/api/rename') '名前だけの作品B'
    (Send-Http $srv 'POST' "/api/rename/$($b2.id)/code" @{ text = 'なにか'; gen = (Invoke-Api $srv 'GET' '/api/rename').gen }).Status | Should Be 400
    $r = Invoke-Api $srv 'POST' "/api/rename/$($b2.id)/code" @{ text = 'RJ01000021'; gen = (Invoke-Api $srv 'GET' '/api/rename').gen }
    (Get-RenRow $r.list '名前だけの作品B').state | Should Be 'ok'
  }
  It 'ids がない・整数でないときは 400 で、どれも変えない（0 行目を変えない）' {
    $r = Invoke-Api $srv 'GET' '/api/rename'
    (Send-Http $srv 'POST' '/api/rename/apply' @{ gen = $r.gen }).Status | Should Be 400
    (Send-Http $srv 'POST' '/api/rename/apply' @{ ids = @('x'); gen = $r.gen }).Status | Should Be 400
    $after = Invoke-Api $srv 'GET' '/api/rename'
    @($after.rows | Where-Object { $_.state -eq 'ok' }).Count | Should Be @($r.rows | Where-Object { $_.state -eq 'ok' }).Count
    @(Get-ChildItem $games -Directory | Where-Object Name -like 'RJ01000020*').Count | Should Be 0
  }
  It '名前を変えると変わり、元のフォルダが消えていた行だけ飛ばし、記録で戻せる' {
    $r = Invoke-Api $srv 'GET' '/api/rename'
    Remove-Item -LiteralPath $c -Recurse -Force
    $ids = @($r.rows | Where-Object { $_.state -eq 'ok' } | ForEach-Object id)
    $res = Invoke-Api $srv 'POST' '/api/rename/apply' @{ ids = $ids; gen = $r.gen }
    $res.done | Should Be 2
    @($res.failed).Count | Should Be 1
    Test-Path -LiteralPath $a | Should Be $false
    @(Get-ChildItem $games -Directory | Where-Object Name -like 'RJ01000020*').Count | Should Be 1
    $u = Invoke-Api $srv 'POST' '/api/rename/undo' @{ log = $res.log }
    $u.done | Should Be 2
    Test-Path -LiteralPath $a | Should Be $true
    @((Invoke-Api $srv 'GET' '/api/rename').logs).Count | Should Be 1
  }
  Stop-TestServer $srv
}

Describe 'フォルダ名をそろえる API：DLsite につながらない' {
  $data = Join-Path $TestDrive 'ren2'
  $games = Join-Path $TestDrive 'ゲーム7'
  foreach ($n in '作品一', '作品二', '作品三', '作品四') { $d = Join-Path $games $n; New-Item -ItemType Directory -Force $d | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  New-UpdatesData $data @($games)
  $fake = [ordered]@{ search = [ordered]@{ '作品一' = 'fail'; '作品二' = 'fail'; '作品三' = 'fail'; '作品四' = 'fail' }; titles = [ordered]@{} }
  [IO.File]::WriteAllText((Join-Path $data 'fake-dlsite.json'), (ConvertTo-Json -InputObject $fake -Depth 5), (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18745 -ExtraArgs @('-FakeDLsite')
  It '3 回続けて失敗したら止める' {
    [void](Invoke-JobWait $srv '/api/rename/collect')
    $j = Invoke-JobWait $srv '/api/rename/search'
    $j.result.gaveUp | Should Be $true
    $j.result.searched | Should Be 3
  }
  Stop-TestServer $srv
}

Describe '重なった作品の API' {
  $data = Join-Path $TestDrive 'dd'
  $games = Join-Path $TestDrive 'ゲーム8'
  $old = Join-Path $games '架空の冒険2 v1.02 [RJ01000030]'; $new = Join-Path $games '架空の冒険2 v1.10 [RJ01000030]'
  foreach ($d in $old, $new, (Join-Path $games '別の作品 [RJ01000031]')) { New-Item -ItemType Directory -Force $d | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  New-UpdatesData $data @($games)
  $srv = Start-TestServer $data 18746 -ExtraArgs @('-NoRecycle')

  It '同じ番号の 2 つが 1 組になり、新しい版を残す提案になる' {
    $j = Invoke-JobWait $srv '/api/dedupe/collect'
    $j.state | Should Be 'done'
    $d = Invoke-Api $srv 'GET' '/api/dedupe'
    @($d.groups).Count | Should Be 1
    $g = $d.groups[0]
    (@($g.items | Where-Object { $_.path -eq $old })[0]).delete | Should Be $true
    (@($g.items | Where-Object { $_.path -eq $new })[0]).delete | Should Be $false
  }
  It 'code で 1 作品の組だけに絞れる' {
    @((Invoke-Api $srv 'GET' '/api/dedupe?code=RJ01000031').groups).Count | Should Be 0
    @((Invoke-Api $srv 'GET' '/api/dedupe?code=RJ01000030').groups).Count | Should Be 1
  }
  It '組の全部を選ぶと断る' {
    $g = (Invoke-Api $srv 'GET' '/api/dedupe').groups[0]
    (Send-Http $srv 'POST' '/api/dedupe/delete' @{ deletes = @($g.items | ForEach-Object id); hard = 'yes'; gen = (Invoke-Api $srv 'GET' '/api/dedupe').gen }).Status | Should Be 400
    Test-Path -LiteralPath $old | Should Be $true
  }
  It '古い方を消すと消え、新しい方は残る' {
    $g = (Invoke-Api $srv 'GET' '/api/dedupe').groups[0]
    $oid = (@($g.items | Where-Object { $_.path -eq $old })[0]).id
    $j = Invoke-JobWait $srv '/api/dedupe/delete' @{ deletes = @($oid); hard = 'yes'; gen = (Invoke-Api $srv 'GET' '/api/dedupe').gen }
    $j.state | Should Be 'done'
    $j.result.done | Should Be 1
    Test-Path -LiteralPath $old | Should Be $false
    Test-Path -LiteralPath $new | Should Be $true
    @((Invoke-Api $srv 'GET' '/api/dedupe').groups).Count | Should Be 0
  }
  Stop-TestServer $srv
}

Describe '重なった作品の API（セーブを守る）' {
  $data = Join-Path $TestDrive 'dd-save'
  $games = Join-Path $TestDrive 'ゲーム-save'
  $old = Join-Path $games '架空の冒険3 v1.00 [RJ01000050]'; $new = Join-Path $games '架空の冒険3 v1.10 [RJ01000050]'
  foreach ($d in $old, $new) { New-Item -ItemType Directory -Force (Join-Path $d 'www') | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  New-Item -ItemType Directory -Force (Join-Path $old 'www\save') | Out-Null
  [IO.File]::WriteAllText((Join-Path $old 'www\save\file1.rpgsave'), 'old-save')
  New-UpdatesData $data @($games)
  $srv = Start-TestServer $data 18764 -ExtraArgs @('-NoRecycle')

  It '探すと、セーブのあるものに数が付く（ないものは null）' {
    [void](Invoke-JobWait $srv '/api/dedupe/collect')
    $g = (Invoke-Api $srv 'GET' '/api/dedupe').groups[0]
    $o = @($g.items | Where-Object { $_.path -eq $old })[0]
    $o.saves.count | Should Be 1
    $o.saves.bytes | Should Be 8
    $o.saves.tooBig | Should Be $false
    $o.saves.latest | Should Match '^\d{4}-\d{2}-\d{2}T'
    (@($g.items | Where-Object { $_.path -eq $new })[0]).saves | Should BeNullOrEmpty
  }
  It '退避先の外のフォルダは開かない' {
    (Send-Http $srv 'POST' '/api/save-backups/open-folder' @{ dir = 'C:\Windows' }).Status | Should Be 400
  }
  It '消すと、退避してから残すほうへ写し、結果に数と退避先が出る' {
    $d = Invoke-Api $srv 'GET' '/api/dedupe'
    $oid = (@($d.groups[0].items | Where-Object { $_.path -eq $old })[0]).id
    $j = Invoke-JobWait $srv '/api/dedupe/delete' @{ deletes = @($oid); hard = 'yes'; gen = $d.gen; saves = 'copy' }
    $j.state | Should Be 'done'
    $j.result.done | Should Be 1
    $j.result.savesBackedUp | Should Be 1
    $j.result.savesCopied | Should Be 1
    $j.result.saveBackupDir | Should Match ([regex]::Escape((Join-Path $data 'save-backups')))
    Get-Content -LiteralPath (Join-Path $new 'www\save\file1.rpgsave') -Raw | Should Be 'old-save'
    @(Get-ChildItem -LiteralPath (Join-Path $data 'save-backups') -Recurse -Filter 'file1.rpgsave').Count | Should Be 1
  }
  Stop-TestServer $srv
}

Describe '裏の処理の後始末（画面が様子を聞かなくても）' {
  $data = Join-Path $TestDrive 'fin'
  $games = Join-Path $TestDrive 'ゲーム-fin'
  foreach ($d in (Join-Path $games '架空の冒険2 v1.02 [RJ01000040]'), (Join-Path $games '架空の冒険2 v1.10 [RJ01000040]')) { New-Item -ItemType Directory -Force $d | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  New-UpdatesData $data @($games)
  $srv = Start-TestServer $data 18761 -ExtraArgs @('-NoRecycle')

  It '処理を始めたあと様子を聞かなくても、終われば一覧ができている（途中で画面を読み直したとき）' {
    [void](Invoke-Api $srv 'POST' '/api/dedupe/collect')
    $until = (Get-Date).AddSeconds(30); $groups = @()
    while ((Get-Date) -lt $until -and -not $groups.Count) { Start-Sleep -Milliseconds 300; $groups = @((Invoke-Api $srv 'GET' '/api/dedupe').groups) }
    $groups.Count | Should Be 1
  }
  It '処理が動いていなければ、終了は待たない（waiting が偽）' {
    $q = Invoke-Api $srv 'POST' '/api/quit'
    $q.waiting | Should Be $false
    $srv.Process.WaitForExit(15000) | Should Be $true
  }
}

Describe 'ブックマークを書き換える 3 つの API' {
  $data = Join-Path $TestDrive 'bmw'
  $games = Join-Path $TestDrive 'ゲーム9'
  New-Item -ItemType Directory -Force (Join-Path $games '架空の冒険2 v1.02 [RJ01000001]') | Out-Null
  $bm = Join-Path $TestDrive 'bmwplain\Bookmarks'
  New-TestBookmarks $bm
  New-CheckData $data $bm @($games)
  $srv = Start-TestServer $data 18747 -ExtraArgs @('-SkipBrowserCheck', '-FakeDLsite')
  [IO.File]::WriteAllText((Join-Path $data 'fake-dlsite.json'), '{"search":{},"titles":{}}', (New-Object Text.UTF8Encoding $false))

  It 'まとめて追加の下見：フォルダにある・持っている・作品名なしを数え、残りだけ足す' {
    $text = "https://www.dlsite.com/maniax/work/=/product_id/RJ01000001.html`nhttps://www.dlsite.com/maniax/work/=/product_id/RJ01000006.html`nhttps://www.dlsite.com/maniax/work/=/product_id/RJ01000040.html"
    $j = Invoke-JobWait $srv '/api/bulk-add/preview' @{ text = $text; fetchTitles = $false; skipOwned = $true }
    $j.state | Should Be 'done'
    $j.result.added | Should Be 1
    $j.result.skippedInFolder | Should Be 1
    $j.result.owned | Should Be 1
    $j.result.noTitle | Should Be 1
    $x = @((Invoke-Api $srv 'POST' '/api/bulk-add/apply' @{ planId = $j.result.planId }).results)[0]
    $x.kind | Should Be 'done'
    $x.count | Should Be 1
    Get-Content -LiteralPath $bm -Raw -Encoding UTF8 | Should Match 'RJ01000040'
  }
  It 'AS で見つかった作品をまとめる：読み込んだ AS の結果で見つかった作品を、サブフォルダへ移す' {
    [void](Invoke-JobWait $srv '/api/check/run')
    $tsv = (@(($script:Head -join "`t"), ((Row 'RJ01000009' 'v1.0' '' '') -join "`t")) -join "`r`n")
    (Invoke-Api $srv 'POST' '/api/check/as-import' @{ text = $tsv }).count | Should Be 1
    $p = Invoke-Api $srv 'POST' '/api/as-move/preview' @{ name = 'ASで見つかった' }
    $p.moved | Should Be 1
    $p.created | Should Be $true
    $x = @((Invoke-Api $srv 'POST' '/api/as-move/apply' @{ planId = $p.planId }).results)[0]
    $x.kind | Should Be 'done'
    $o = Get-Content -LiteralPath $bm -Raw -Encoding UTF8 | ConvertFrom-Json
    $shelf = @($o.roots.bookmark_bar.children | Where-Object name -eq '架空の棚')[0]
    $sub = @($shelf.children | Where-Object name -eq 'ASで見つかった')[0]
    @($sub.children | Where-Object { $_.url -match 'RJ01000009' }).Count | Should Be 1
  }
  It 'バックアップの一覧から戻すと、戻す前の分も取ってから上書きする' {
    $list = @((Invoke-Api $srv 'GET' '/api/backups').items)
    $list.Count -ge 2 | Should Be $true
    $oldest = $list[-1]
    $r = Invoke-Api $srv 'POST' '/api/backups/restore' @{ name = $oldest.name }
    $r.kind | Should Be 'done'
    @(Get-ChildItem (Join-Path $data 'bookmark-backups') -Filter 'Bookmarks-*before-restore-*').Count | Should Be 1
    Get-Content -LiteralPath $bm -Raw -Encoding UTF8 | Should Not Match 'RJ01000040'
  }
  It 'バックアップの外の名前は断る' {
    (Send-Http $srv 'POST' '/api/backups/restore' @{ name = '..\..\Bookmarks' }).Status | Should Be 400
  }
  Stop-TestServer $srv
}

Describe 'バックアップから戻す：同期がオン' {
  $data = Join-Path $TestDrive 'bmw2'
  $bm = Join-Path $TestDrive 'bmw2synced\Bookmarks'
  New-TestBookmarks $bm -Synced
  New-CheckData $data $bm @((Join-Path $TestDrive 'ゲーム9'))
  New-Item -ItemType Directory -Force (Join-Path $data 'bookmark-backups') | Out-Null
  Copy-Item -LiteralPath $bm -Destination (Join-Path $data 'bookmark-backups\Bookmarks-Other-20260101-000000')
  $srv = Start-TestServer $data 18748 -ExtraArgs @('-SkipBrowserCheck')
  It '戻さずに理由を返す' {
    $r = Send-Http $srv 'POST' '/api/backups/restore' @{ name = 'Bookmarks-Other-20260101-000000' }
    $r.Status | Should Be 400
    $r.Body.error | Should Match '同期'
  }
  Stop-TestServer $srv
}

Describe 'レビュー（段階 3）で見つかったこと' {
  $data = Join-Path $TestDrive 'rv3'
  $games = Join-Path $TestDrive 'ゲーム10'
  $old = Join-Path $games '架空の冒険2 v1.02 [RJ01000030]'; $new = Join-Path $games '架空の冒険2 v1.10 [RJ01000030]'
  $a = Join-Path $games '番号のない作品A'
  foreach ($d in $old, $new, $a) { New-Item -ItemType Directory -Force $d | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  Set-Content -LiteralPath (Join-Path $a 'readme.txt') '作品番号 RJ01000020 です'
  $bm1 = Join-Path $TestDrive 'rv3a\Bookmarks'; $bm2 = Join-Path $TestDrive 'rv3b\Bookmarks'
  New-TestBookmarks $bm1; New-TestBookmarks $bm2
  New-CheckData $data $bm1 @($games)
  $o = Get-Content -LiteralPath (Join-Path $data 'owned-gui-settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  $o.Sources = @($bm1, $bm2)
  [IO.File]::WriteAllText((Join-Path $data 'owned-gui-settings.json'), (ConvertTo-Json $o), (New-Object Text.UTF8Encoding $false))
  [IO.File]::WriteAllText((Join-Path $data 'fake-dlsite.json'), '{"search":{},"titles":{"RJ01000020":"架空の作品A"}}', (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18749 -ExtraArgs @('-SkipBrowserCheck', '-FakeDLsite', '-NoRecycle')

  It '重なった作品：古い一覧（世代が違う）のまま消そうとすると断る' {
    [void](Invoke-JobWait $srv '/api/dedupe/collect')
    $d = Invoke-Api $srv 'GET' '/api/dedupe'
    $oid = (@($d.groups[0].items | Where-Object { $_.path -eq $old })[0]).id
    (Send-Http $srv 'POST' '/api/dedupe/delete' @{ deletes = @($oid); hard = 'yes'; gen = 'old' }).Status | Should Be 400
    [void](Invoke-JobWait $srv '/api/dedupe/collect')
    (Send-Http $srv 'POST' '/api/dedupe/delete' @{ deletes = @($oid); hard = 'yes'; gen = $d.gen }).Status | Should Be 400
    Test-Path -LiteralPath $old | Should Be $true
  }
  It 'フォルダ名：古い一覧のまま名前を変えようとすると断る' {
    [void](Invoke-JobWait $srv '/api/rename/collect')
    $r = Invoke-Api $srv 'GET' '/api/rename'
    [void](Invoke-JobWait $srv '/api/rename/collect')
    (Send-Http $srv 'POST' '/api/rename/apply' @{ ids = @(0); gen = $r.gen }).Status | Should Be 400
    (Send-Http $srv 'POST' "/api/rename/0/code" @{ text = 'RJ01000020'; gen = $r.gen }).Status | Should Be 400
    Test-Path -LiteralPath $a | Should Be $true
  }
  It 'まとめて追加：ブックマークが 2 つあっても、選んだ書き込み先で下見できる' {
    $j = Invoke-JobWait $srv '/api/bulk-add/preview' @{ text = 'https://www.dlsite.com/maniax/work/=/product_id/RJ01000041.html'; fetchTitles = $false; skipOwned = $false; target = $bm2 }
    $j.state | Should Be 'done'
    $x = @((Invoke-Api $srv 'POST' '/api/bulk-add/apply' @{ planId = $j.result.planId }).results)[0]
    $x.file | Should Be $bm2
    Get-Content -LiteralPath $bm2 -Raw -Encoding UTF8 | Should Match 'RJ01000041'
    Get-Content -LiteralPath $bm1 -Raw -Encoding UTF8 | Should Not Match 'RJ01000041'
  }
  Stop-TestServer $srv
}

Describe 'バックアップから戻す：Edge（別プロセスで待って戻す）' {
  $data = Join-Path $TestDrive 'rsE'
  $edge = Join-Path $data 'Microsoft\Edge\User Data\Default\Bookmarks'
  New-TestBookmarks $edge
  New-CheckData $data $edge @((Join-Path $TestDrive 'ゲーム9'))
  $bkDir = Join-Path $data 'bookmark-backups'
  New-Item -ItemType Directory -Force $bkDir | Out-Null
  $name = 'Bookmarks-Edge-20260101-000000'
  Copy-Item -LiteralPath $edge -Destination (Join-Path $bkDir $name)
  $status = Join-Path $data 'restore-status.json'
  $srv = Start-TestServer $data 18750 -ExtraArgs @('-SkipBrowserCheck')

  function Set-EdgeChanged { [IO.File]::WriteAllText($edge, ([IO.File]::ReadAllText($edge) -replace 'RJ01000001', 'RJ01999999'), (New-Object Text.UTF8Encoding $false)) }
  function Wait-RestoreState([string]$Want) {
    $until = (Get-Date).AddSeconds(20)
    while ((Get-Date) -lt $until) {
      $r = (Invoke-Api $srv 'GET' '/api/backups').restore
      if ($r -and $r.state -eq $Want) { return $r }
      Start-Sleep -Milliseconds 300
    }
    return (Invoke-Api $srv 'GET' '/api/backups').restore
  }
  # 本物の別プロセスを、PING が終わるまで待つ形で起動する（サーバーの代わりに）
  function Start-WaitingHelper {
    $p = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList @(
      '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$(Join-Path $root 'owned-restore.ps1')`"",
      '-Source', "`"$(Join-Path $bkDir $name)`"", '-Target', "`"$edge`"", '-BackupDir', "`"$bkDir`"",
      '-StatusPath', "`"$status`"", '-WaitProcess', 'PING', '-TimeoutSeconds', '60', '-NoUI')
    [void](Wait-RestoreState 'waiting')
    $p
  }

  It 'Edge のブックマークは別プロセスで戻し、状態が done になる' {
    Set-EdgeChanged
    $r = Invoke-Api $srv 'POST' '/api/backups/restore' @{ name = $name }
    $r.kind | Should Be 'edgeWaiting'
    $r.timeoutMinutes | Should Be 10
    (Wait-RestoreState 'done').state | Should Be 'done'
    [IO.File]::ReadAllText($edge) | Should Match 'RJ01000001'
    # テスト（-NoBrowser）では知らせの窓を出さないので、別プロセスはすぐ終わる
    $until = (Get-Date).AddSeconds(8); $left = 1
    while ((Get-Date) -lt $until -and $left) {
      $left = @(Get-CimInstance Win32_Process -Filter "Name='powershell.exe'" | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($status) }).Count
      if ($left) { Start-Sleep -Milliseconds 300 }
    }
    $left | Should Be 0
  }
  It '待っている途中なら、2 つ目は断る' {
    $ping = Start-Process ping.exe -PassThru -WindowStyle Hidden -ArgumentList '-n', '60', '127.0.0.1'
    $h = Start-WaitingHelper
    try {
      $r = Send-Http $srv 'POST' '/api/backups/restore' @{ name = $name }
      $r.Status | Should Be 400
      $r.Body.error | Should Match '準備'
    } finally { $script:Helper = $h; $script:Ping = $ping }
  }
  It 'やめると、待っている別プロセスを止めて cancelled になり、ファイルは変えない' {
    Set-EdgeChanged
    (Invoke-Api $srv 'POST' '/api/backups/restore-cancel').ok | Should Be $true
    $script:Helper.WaitForExit(10000) | Should Be $true
    Stop-Process -Id $script:Ping.Id -ErrorAction SilentlyContinue
    (Invoke-Api $srv 'GET' '/api/backups').restore.state | Should Be 'cancelled'
    [IO.File]::ReadAllText($edge) | Should Match 'RJ01999999'
  }
  It '状態の pid が後から起動した別の PowerShell なら（使い回し）、待っているとみなさず、やめても止めない' {
    $other = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', 'Start-Sleep 60'
    try {
      $at = (Get-Date).AddHours(-1).ToString('s')
      [IO.File]::WriteAllText($status, "{`"state`":`"waiting`",`"pid`":$($other.Id),`"source`":`"x`",`"target`":`"x`",`"before`":`"`",`"at`":`"$at`",`"message`":`"`"}", (New-Object Text.UTF8Encoding $false))
      (Invoke-Api $srv 'GET' '/api/backups').restore.state | Should Be 'failed'
      [void](Invoke-Api $srv 'POST' '/api/backups/restore-cancel')
      Start-Sleep -Milliseconds 500
      $other.HasExited | Should Be $false
    } finally { Stop-Process -Id $other.Id -ErrorAction SilentlyContinue }
  }
  It '起動した直後（starting）に「やめる」を押しても、やめたことになる' {
    [IO.File]::WriteAllText($status, "{`"state`":`"starting`",`"pid`":0,`"source`":`"x`",`"target`":`"x`",`"before`":`"`",`"at`":`"$((Get-Date).ToString('s'))`",`"message`":`"`"}", (New-Object Text.UTF8Encoding $false))
    [void](Invoke-Api $srv 'POST' '/api/backups/restore-cancel')
    (Invoke-Api $srv 'GET' '/api/backups').restore.state | Should Be 'cancelled'
  }
  It '別プロセスがいなくなっていたら failed と出し、次の「戻す」は受ける' {
    [IO.File]::WriteAllText($status, '{"state":"waiting","pid":999999,"source":"x","target":"x","before":"","at":"2026-01-01T00:00:00","message":""}', (New-Object Text.UTF8Encoding $false))
    $r = (Invoke-Api $srv 'GET' '/api/backups').restore
    $r.state | Should Be 'failed'
    $r.message | Should Match '止まりました'
    (Invoke-Api $srv 'POST' '/api/backups/restore' @{ name = $name }).kind | Should Be 'edgeWaiting'
    (Wait-RestoreState 'done').state | Should Be 'done'
  }
  Stop-TestServer $srv
}

Describe 'サーバー：起動できないとき' {
  It 'port がふさがっていれば、ログに理由を書いて 1 で終わる' {
    $data = Join-Path $TestDrive 'busyport'
    New-Item -ItemType Directory -Force $data | Out-Null
    $l = New-Object Net.HttpListener
    $l.Prefixes.Add('http://127.0.0.1:18760/')
    $l.Start()
    try {
      $p = Start-Process powershell.exe -PassThru -Wait -WindowStyle Hidden -ArgumentList @(
        '-NoProfile', '-ExecutionPolicy', 'Bypass', '-STA', '-File', "`"$script:ServerScript`"",
        '-DataDir', "`"$data`"", '-Port', '18760', '-NoBrowser')
    } finally { $l.Close() }
    $p.ExitCode | Should Be 1
    $log = Join-Path $data 'owned-web-error.log'
    Test-Path -LiteralPath $log | Should Be $true
    Get-Content -LiteralPath $log -Raw -Encoding UTF8 | Should Match 'port'
  }
}

Describe 'ライブラリの API' {
  $data = Join-Path $TestDrive 'lib'
  $games = Join-Path $TestDrive 'ゲーム-lib'
  $house = Join-Path $games '[RJ01000060] 架空の館 v1.0'
  $garden = Join-Path $games '番号のない庭'
  $zip = Join-Path $games '[RJ01000061] 包みの話.zip'
  New-Item -ItemType Directory -Force (Join-Path $house 'www\save'), $garden | Out-Null
  Set-Content -LiteralPath (Join-Path $house 'Game.exe') 'x'
  Set-Content -LiteralPath (Join-Path $house 'unins000.exe') 'x'
  [IO.File]::WriteAllText((Join-Path $house 'www\save\file1.rpgsave'), 'save-1')
  Set-Content -LiteralPath (Join-Path $garden 'Game.exe') 'x'
  Set-Content -LiteralPath (Join-Path $garden 'Config.exe') 'x'
  Set-Content -LiteralPath $zip 'zip'
  New-UpdatesData $data @($games)
  $fake = [ordered]@{
    search = [ordered]@{}; titles = [ordered]@{}
    info = [ordered]@{ RJ01000060 = [ordered]@{ work_name = '架空の館（DLsite）'; work_image = '//img.dlsite.jp/x/RJ01000060_img_main.jpg' } }
  }
  [IO.File]::WriteAllText((Join-Path $data 'fake-dlsite.json'), (ConvertTo-Json -InputObject $fake -Depth 5), (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18781 -ExtraArgs @('-FakeDLsite', '-FakeLaunch')
  function Get-LibRow([string]$name) { @((Invoke-Api $srv 'GET' '/api/library').items | Where-Object { $_.name -eq $name })[0] }

  It '集める前は空' {
    $r = Invoke-Api $srv 'GET' '/api/library'
    $r.scannedAt | Should BeNullOrEmpty
    @($r.items).Count | Should Be 0
    @($r.marks).Count | Should Be 4
  }
  It '集め直すと、番号のない作品・アーカイブも入り、目録が保存される' {
    $j = Invoke-JobWait $srv '/api/library/collect'
    $j.state | Should Be 'done'
    $j.result.count | Should Be 3
    $r = Invoke-Api $srv 'GET' '/api/library'
    $r.scannedAt | Should Match '^\d{4}-'
    @($r.items).Count | Should Be 3
    Test-Path -LiteralPath (Join-Path $data 'owned-library.json') | Should Be $true
  }
  It '版・大きさ・セーブ・あるかないか' {
    $h = Get-LibRow '[RJ01000060] 架空の館 v1.0'
    $h.code | Should Be 'RJ01000060'
    $h.version | Should Be '1.0'
    $h.size | Should BeGreaterThan 0
    $h.saves.count | Should Be 1
    $h.exists | Should Be $true
    (Get-LibRow '[RJ01000061] 包みの話').isArchive | Should Be $true
  }
  It 'AS の結果を付ける' {
    [void](Invoke-Api $srv 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000060' '1.1' '1.0' '新しい版あり'); done = $true })
    $h = Get-LibRow '[RJ01000060] 架空の館 v1.0'
    $h.as.cmp | Should Be '新しい版あり'
    $h.as.latest | Should Be '1.1'
  }
  It '印とメモを付けられ、知らない印は断る' {
    [void](Invoke-Api $srv 'PUT' '/api/library/note' @{ key = 'RJ01000060'; mark = 'playing'; memo = '2 章' })
    $h = Get-LibRow '[RJ01000060] 架空の館 v1.0'
    $h.mark | Should Be 'playing'
    $h.memo | Should Be '2 章'
    (Send-Http $srv 'PUT' '/api/library/note' @{ key = 'RJ01000060'; mark = 'nope'; memo = '' }).Status | Should Be 400
    Test-Path -LiteralPath (Join-Path $data 'owned-library-notes.json') | Should Be $true
  }
  It 'exe が 1 つなら起動する（アンインストーラーは数えない）' {
    $r = Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $house }
    $r.launched | Should Be $true
    Get-Content -LiteralPath (Join-Path $data 'fake-launch.txt') -Raw -Encoding UTF8 | Should Match ([regex]::Escape((Join-Path $house 'Game.exe')))
  }
  It '2 つ以上なら選ばせ、選んだら起動して覚える' {
    $r = Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $garden }
    $r.launched | Should Be $false
    @($r.choose) -join '|' | Should Be 'Config.exe|Game.exe'
    (Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $garden; exe = 'Game.exe' }).launched | Should Be $true
    (Get-LibRow '番号のない庭').exe | Should Be 'Game.exe'
    (Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $garden }).launched | Should Be $true
  }
  It 'ゲームフォルダの外・アーカイブ・一覧にない exe は断る' {
    (Send-Http $srv 'POST' '/api/library/launch' @{ path = 'C:\Windows' }).Status | Should Be 400
    (Send-Http $srv 'POST' '/api/library/launch' @{ path = $zip }).Status | Should Be 400
    (Send-Http $srv 'POST' '/api/library/launch' @{ path = $house; exe = 'unins000.exe' }).Status | Should Be 400
  }
  It '表紙を取ると、作品名と画像が付き、見つからない作品は覚える' {
    $j = Invoke-JobWait $srv '/api/library/covers'
    $j.state | Should Be 'done'
    $j.result.got | Should Be 1
    $j.result.missing | Should Be 1
    $h = Get-LibRow '[RJ01000060] 架空の館 v1.0'
    $h.title | Should Be '架空の館（DLsite）'
    $h.cover | Should Be '/covers/RJ01000060.jpg'
    (Get-LibRow '[RJ01000061] 包みの話').cover | Should BeNullOrEmpty
  }
  It '表紙の画像は合言葉なしの GET で出し、ほかの名前は 404' {
    (Send-Http $srv 'GET' '/covers/RJ01000060.jpg' -NoToken -Origin '').Status | Should Be 200
    (Send-Http $srv 'GET' '/covers/RJ01000061.jpg' -NoToken -Origin '').Status | Should Be 404
    (Send-Http $srv 'GET' '/covers/index.json' -NoToken -Origin '').Status | Should Be 404
  }
  Stop-TestServer $srv
}

# 遊んだ時間：-FakeLaunch -FakePlaySeconds N で、すぐ終わるランチャー（powershell）が N 秒動くもの（ping）を起動する（ランチャー型のゲームと同じ形）
function New-PlayData([string]$Name) {
  $data = Join-Path $TestDrive "play-$Name"
  $games = Join-Path $TestDrive "ゲーム-play-$Name"
  $work = Join-Path $games '[RJ01000070] 架空の遊び場'
  New-Item -ItemType Directory -Force $work | Out-Null
  Set-Content -LiteralPath (Join-Path $work 'Game.exe') 'x'
  New-UpdatesData $data @($games)
  @{ Data = $data; Work = $work }
}
function Get-PlayRow($Server) { @((Invoke-Api $Server 'GET' '/api/library').items | Where-Object { $_.code -eq 'RJ01000070' })[0] }
function Read-PlayNote([string]$Data) {
  $p = Join-Path $Data 'owned-library-notes.json'
  if (-not (Test-Path -LiteralPath $p)) { return $null }
  (Get-Content -LiteralPath $p -Raw -Encoding UTF8 | ConvertFrom-Json).items.RJ01000070
}
function Wait-Until([scriptblock]$Cond, [int]$Seconds = 30) {
  $until = (Get-Date).AddSeconds($Seconds)
  while ((Get-Date) -lt $until) { if (& $Cond) { return $true }; Start-Sleep -Milliseconds 300 }
  return $false
}

Describe 'ライブラリの遊んだ時間' {
  $d = New-PlayData 'a'
  $srv = Start-TestServer $d.Data 18791 -ExtraArgs @('-FakeLaunch', '-FakePlaySeconds', '4', '-PlayPollSeconds', '1')
  [void](Invoke-JobWait $srv '/api/library/collect')

  It '起動する前は、遊んだ記録なし' {
    $r = Get-PlayRow $srv
    $r.playSeconds | Should Be 0
    $r.playCount | Should Be 0
    $r.playing | Should Be $false
  }
  It '起動すると「遊んでいる」になり、ランチャーが終わっても子が動いている間は数え続ける' {
    (Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $d.Work }).launched | Should Be $true
    (Get-PlayRow $srv).playing | Should Be $true
    Wait-Until { (Get-PlayRow $srv).playSeconds -ge 2 } 20 | Should Be $true
    (Get-PlayRow $srv).playing | Should Be $true
  }
  It '終わったら記録に書き、「遊んでいる」でなくなる' {
    Wait-Until { -not (Get-PlayRow $srv).playing } 30 | Should Be $true
    $r = Get-PlayRow $srv
    $r.playSeconds | Should BeGreaterThan 1
    $r.playSeconds | Should BeLessThan 10
    $r.playCount | Should Be 1
    $r.lastPlayed | Should Match '^\d{4}-\d{2}-\d{2}T'
    $n = Read-PlayNote $d.Data
    $n.playSeconds | Should Be $r.playSeconds
    $n.playCount | Should Be 1
  }
  It '印とメモを付けても、遊んだ記録は残る' {
    [void](Invoke-Api $srv 'PUT' '/api/library/note' @{ key = 'RJ01000070'; mark = 'cleared'; memo = '' })
    [void](Invoke-Api $srv 'PUT' '/api/library/note' @{ key = 'RJ01000070'; mark = ''; memo = '' })
    (Get-PlayRow $srv).playCount | Should Be 1
    (Read-PlayNote $d.Data).playCount | Should Be 1
  }
  Stop-TestServer $srv
}

Describe 'ライブラリの遊んだ時間：遊んでいる途中で「終了」' {
  $d = New-PlayData 'b'
  $srv = Start-TestServer $d.Data 18792 -ExtraArgs @('-FakeLaunch', '-FakePlaySeconds', '20', '-PlayPollSeconds', '1')
  [void](Invoke-JobWait $srv '/api/library/collect')

  It '「終了」を押したら、そこまで記録して終わる' {
    [void](Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $d.Work })
    Wait-Until { (Get-PlayRow $srv).playSeconds -ge 3 } 20 | Should Be $true
    $q = Invoke-Api $srv 'POST' '/api/quit'
    $q.waiting | Should Be $false
    $srv.Process.WaitForExit(15000) | Should Be $true
    $n = Read-PlayNote $d.Data
    $n.playSeconds | Should BeGreaterThan 2
    $n.playCount | Should Be 1
  }
  Stop-TestServer $srv   # 上で失敗したときに残さない
}

Describe 'ライブラリの目録の書き換え（名前を変えた・消したあと）' {
  $data = Join-Path $TestDrive 'lib-sync'
  $games = Join-Path $TestDrive 'ゲーム-lib-sync'
  $a = Join-Path $games '番号のない作品A'
  $old = Join-Path $games '架空の冒険4 v1.00 [RJ01000080]'; $new = Join-Path $games '架空の冒険4 v1.10 [RJ01000080]'
  foreach ($d in $a, $old, $new) { New-Item -ItemType Directory -Force (Join-Path $d 'www') | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  Set-Content -LiteralPath (Join-Path $a 'readme.txt') '作品番号 RJ01000020 です'
  New-Item -ItemType Directory -Force (Join-Path $old 'www\save') | Out-Null
  [IO.File]::WriteAllText((Join-Path $old 'www\save\file1.rpgsave'), 'old-save')
  New-UpdatesData $data @($games)
  $fake = [ordered]@{ search = [ordered]@{}; titles = [ordered]@{ RJ01000020 = '架空の作品A'; RJ01000080 = '架空の冒険4' } }
  [IO.File]::WriteAllText((Join-Path $data 'fake-dlsite.json'), (ConvertTo-Json -InputObject $fake -Depth 5), (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18794 -ExtraArgs @('-FakeDLsite', '-NoRecycle')
  function Get-Lib { @((Invoke-Api $srv 'GET' '/api/library').items) }
  [void](Invoke-JobWait $srv '/api/library/collect')
  [void](Invoke-Api $srv 'PUT' '/api/library/note' @{ key = ('path:' + $a.ToLowerInvariant()); mark = 'playing'; memo = '序盤' })
  [void](Invoke-Api $srv 'PUT' '/api/library/note' @{ key = 'RJ01000080'; mark = 'later'; memo = '' })

  It '名前を変えると、調べ直さなくてもライブラリが新しい名前・番号になり、印とメモが付いてくる' {
    [void](Invoke-JobWait $srv '/api/rename/collect')
    [void](Invoke-JobWait $srv '/api/rename/titles')
    $r = Invoke-Api $srv 'GET' '/api/rename'
    $ids = @($r.rows | Where-Object { $_.oldName -eq '番号のない作品A' -and $_.state -eq 'ok' } | ForEach-Object id)
    $ids.Count | Should Be 1
    $res = Invoke-Api $srv 'POST' '/api/rename/apply' @{ ids = $ids; gen = $r.gen }
    $res.done | Should Be 1
    $script:SyncLog = $res.log
    $lib = Get-Lib
    $lib.Count | Should Be 3
    @($lib | Where-Object { $_.name -eq '番号のない作品A' }).Count | Should Be 0
    $row = @($lib | Where-Object { $_.code -eq 'RJ01000020' })[0]
    $row.name | Should Match '^RJ01000020 架空の作品A'
    $row.exists | Should Be $true
    $row.mark | Should Be 'playing'
    $row.memo | Should Be '序盤'
  }
  It '戻すと、ライブラリも元の名前に戻り、印とメモも戻る' {
    $u = Invoke-Api $srv 'POST' '/api/rename/undo' @{ log = $script:SyncLog }
    $u.done | Should Be 1
    $row = @(Get-Lib | Where-Object { $_.name -eq '番号のない作品A' })[0]
    $row.path | Should Be $a
    $row.code | Should BeNullOrEmpty
    $row.mark | Should Be 'playing'
    $row.memo | Should Be '序盤'
  }
  It '重なった作品を消すと、ライブラリから外れ、セーブを写した残すほうは数え直される' {
    [void](Invoke-JobWait $srv '/api/dedupe/collect')
    $d = Invoke-Api $srv 'GET' '/api/dedupe'
    $oid = (@($d.groups[0].items | Where-Object { $_.path -eq $old })[0]).id
    $j = Invoke-JobWait $srv '/api/dedupe/delete' @{ deletes = @($oid); hard = 'yes'; gen = $d.gen; saves = 'copy' }
    $j.result.done | Should Be 1
    $j.result.savesCopied | Should Be 1
    $lib = Get-Lib
    $lib.Count | Should Be 2
    @($lib | Where-Object { $_.path -eq $old }).Count | Should Be 0
    $kept = @($lib | Where-Object { $_.path -eq $new })[0]
    $kept.saves.count | Should Be 1
    $kept.mark | Should Be 'later'
  }
  It '目録を書き換えられなくても、名前の変更は失敗にせず、ログに書く' {
    $catPath = Join-Path $data 'owned-library.json'
    Set-ItemProperty -LiteralPath $catPath -Name IsReadOnly -Value $true
    try {
      [void](Invoke-JobWait $srv '/api/rename/collect')
      [void](Invoke-JobWait $srv '/api/rename/titles')
      $r = Invoke-Api $srv 'GET' '/api/rename'
      $ids = @($r.rows | Where-Object { $_.oldName -eq '番号のない作品A' -and $_.state -eq 'ok' } | ForEach-Object id)
      $res = Invoke-Api $srv 'POST' '/api/rename/apply' @{ ids = $ids; gen = $r.gen }
      $res.done | Should Be 1
      Get-Content -LiteralPath (Join-Path $data 'owned-web-error.log') -Raw -Encoding UTF8 | Should Match 'ライブラリの目録を直せませんでした'
    } finally { Set-ItemProperty -LiteralPath $catPath -Name IsReadOnly -Value $false }
  }
  Stop-TestServer $srv
}

Describe 'ライブラリの遊んだ時間：画面を閉じても、遊び終わるまで終わらない' {
  $d = New-PlayData 'c'
  $srv = Start-TestServer $d.Data 18793 -IdleSeconds 2 -ExtraArgs @('-FakeLaunch', '-FakePlaySeconds', '8', '-PlayPollSeconds', '1')
  [void](Invoke-JobWait $srv '/api/library/collect')

  It '合図が途絶えても遊んでいる間は動き、遊び終わったら記録して終わる' {
    [void](Invoke-Api $srv 'GET' '/api/ping')
    [void](Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $d.Work })
    # ここから合図を送らない（画面を閉じたのと同じ）。合図の期限 2 秒を過ぎても終わらない
    $srv.Process.WaitForExit(5000) | Should Be $false
    $srv.Process.WaitForExit(30000) | Should Be $true
    $n = Read-PlayNote $d.Data
    $n.playSeconds | Should BeGreaterThan 4
    $n.playCount | Should Be 1
  }
  Stop-TestServer $srv   # 上で失敗したときに残さない
}
