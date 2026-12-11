# Web の画面のサーバー（owned-web.ps1）のテスト：サーバー本体・設定・更新・照らし合わせ。サーバーを別の PowerShell で起動して、HTTP で確かめます。
# CI・test.ps1 で並べて回せるよう、サーバーのテストは owned-web-server*.Tests.ps1 の 5 つに分けています。共通の関数は owned-web-server.helpers.ps1。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

. (Join-Path $PSScriptRoot 'owned-web-server.helpers.ps1')

Describe 'サーバー' -Tag 'rust' {
  $srv = Start-TestServer (Join-Path $TestDrive 'data') 18731

  It '合言葉つきの ping は 200' { (Invoke-Api $srv 'GET' '/api/ping').ok | Should Be $true }
  It '合言葉なしの API は 403' { (Send-Http $srv 'GET' '/api/ping' -NoToken).Status | Should Be 403 }
  It '古い合言葉の API は 403' { (Send-Http $srv 'POST' '/api/as-results' @{ head = @(); rows = @() } -Token ('0' * 64) -Origin 'https://www.anime-sharing.com').Status | Should Be 403 }
  It 'Host が localhost の要求は 403' { (Send-Http $srv 'GET' '/' -HostHeader 'localhost:18731' -NoToken).Status | Should Be 403 }
  It 'localhost で画面を開くと、JSON でなく開き直す場所を文で返す' {
    $r = Send-Http $srv 'GET' '/' -HostHeader 'localhost:18731' -NoToken
    $r.Body | Should BeOfType [string]
    $r.Body | Should Match 'http://127\.0\.0\.1:18731/ で開いてください'
  }
  It 'API の 403 は理由を JSON で返す（画面が文言を分ける）' { (Send-Http $srv 'GET' '/api/ping' -NoToken).Body.error | Should Be '合言葉が違います' }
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
    $p2 = Start-ServerProcess @('-DataDir', "`"$($srv.DataDir)`"", '-Port', 18732, '-NoBrowser')
    $p2.WaitForExit(20000) | Should Be $true
    (Get-Content -LiteralPath (Join-Path $srv.DataDir 'owned-web.lock') -Raw | ConvertFrom-Json).pid | Should Be $srv.Process.Id
  }

  It 'quit で終わり、lock が消える' {
    (Invoke-Api $srv 'POST' '/api/quit').ok | Should Be $true
    $srv.Process.WaitForExit(15000) | Should Be $true
    Test-Path -LiteralPath (Join-Path $srv.DataDir 'owned-web.lock') | Should Be $false
  }
}

Describe 'サーバー：同時に 2 つ起動しても 1 つだけ動く' -Tag 'rust' {
  It '同じ置き場で同時に起動すると、1 つは待ち受けずに終わり、lock は残ったほうを指す' {
    $data = Join-Path $TestDrive 'twin'
    New-Item -ItemType Directory -Force $data | Out-Null
    $start = { param([int]$port) Start-ServerProcess @('-DataDir', "`"$data`"", '-Port', $port, '-NoBrowser', '-IdleSeconds', 30) }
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

Describe 'サーバー：設定ファイルが壊れていても止まらない' -Tag 'rust' {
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

Describe 'サーバー：合図が途絶えたら終わる' -Tag 'rust' {
  It 'IdleSeconds のあいだ合図がなければ終わる（最初の合図のあと）' {
    $srv = Start-TestServer (Join-Path $TestDrive 'idle') 18733 -IdleSeconds 3
    [void](Invoke-Api $srv 'GET' '/api/ping')
    $srv.Process.WaitForExit(15000) | Should Be $true
  }
}

Describe '設定の API' -Tag 'rust' {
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

Describe '更新の API' -Tag 'rust' {
  $data = Join-Path $TestDrive 'updates'
  $games = Join-Path $TestDrive 'ゲーム'
  New-Item -ItemType Directory -Force (Join-Path $games '架空の冒険2 v1.02 [RJ01000001]') | Out-Null
  New-UpdatesData $data @($games, (Join-Path $TestDrive 'つながっていないドライブ'))
  $srv = Start-TestServer $data 18735

  It '結果がまだないときは hasResults が false で行なし' {
    $u = Invoke-Api $srv 'GET' '/api/updates'
    $u.hasResults | Should Be $false
    @($u.rows).Count | Should Be 0
    (Invoke-Api $srv 'GET' '/api/nav').updates | Should Be 0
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
  It 'メニューの数：新しい版があって、まだ直していない作品の数と、遊んでいる作品の数' {
    $n = Invoke-Api $srv 'GET' '/api/nav'
    $n.updates | Should Be 1
    $n.playing | Should Be 0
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
  It '版を直すと名前が変わり、行は直したになり、戻すと元に戻る' {
    $r = Invoke-Api $srv 'POST' '/api/updates/rename' @{ code = 'RJ01000001'; version = 'v1.10' }
    Test-Path -LiteralPath (Join-Path $games '架空の冒険2 v1.10 [RJ01000001]') | Should Be $true
    $r.row.fixed | Should Be $true
    (Invoke-Api $srv 'GET' '/api/nav').updates | Should Be 0   # 直した作品は数えない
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
  It 'AS の途中の結果はまとめて書く。画面には新しい結果が見え、終了するときに書く' {
    $state = Join-Path $data 'as-results.json'
    # TSV の読み込み（調べ終えたもの）はすぐ書かれている
    (Get-Content -LiteralPath $state -Raw -Encoding UTF8) -match 'v2\.0' | Should Be $true
    foreach ($v in 'v3.0', 'v3.1') {
      [void](Invoke-Api $srv 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000001' $v 'v1.02' '新しい版あり'); done = $false })
    }
    (Invoke-Api $srv 'GET' '/api/updates').rows[0].latest | Should Be 'v3.1'
    (Get-Content -LiteralPath $state -Raw -Encoding UTF8) -match 'v3\.1' | Should Be $false
    Stop-TestServer $srv
    $srv.Process.HasExited | Should Be $true
    (Get-Content -LiteralPath $state -Raw -Encoding UTF8) -match 'v3\.1' | Should Be $true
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

# 更新の画面で版を直したときに、ライブラリの目録も直す。Rust 版は段 5 でライブラリを移してから通す
Describe '更新の API：ライブラリの目録も直す' -Tag 'rust' {
  $data = Join-Path $TestDrive 'updates-lib'
  $games = Join-Path $TestDrive 'ゲーム-updates-lib'
  $work = Join-Path $games '架空の冒険2 v1.02 [RJ01000001]'
  New-Item -ItemType Directory -Force $work | Out-Null
  Set-Content -LiteralPath (Join-Path $work 'Game.exe') 'x'   # ライブラリは exe のあるものを作品にする
  New-UpdatesData $data @($games)
  $srv = Start-TestServer $data 18766

  It '版を直すと、ライブラリの目録の名前と版も変わり、戻すと戻る' {
    [void](Invoke-JobWait $srv '/api/updates/check')
    [void](Invoke-Api $srv 'POST' '/api/as-results' @{ head = $script:Head; rows = @(Row 'RJ01000001' 'v1.10' 'v1.02' '新しい版あり'); done = $true })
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
  Stop-TestServer $srv
}

Describe '更新の API：ゲームフォルダが全部見つからない' -Tag 'rust' {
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

Describe 'レビューで見つかったこと' -Tag 'rust' {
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

Describe '照らし合わせの API' -Tag 'rust' {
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
    # その作品の行だけ比べ直した結果は、全部を比べ直したのと同じ（行の順も同じ）
    [void](Invoke-JobWait $srv '/api/check/run' @{ reuse = $true })
    $full = Invoke-Api $srv 'GET' '/api/check'
    ConvertTo-Json -InputObject @($c.rows) -Depth 5 -Compress | Should Be (ConvertTo-Json -InputObject @($full.rows) -Depth 5 -Compress)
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
  It '覚えたときはその作品の行だけ比べ直すが、全部を比べ直したのと同じ結果になる（行の順も同じ）' {
    $part = Invoke-Api $srv 'GET' '/api/check'
    [void](Invoke-JobWait $srv '/api/check/run' @{ reuse = $true })
    $full = Invoke-Api $srv 'GET' '/api/check'
    ConvertTo-Json -InputObject @($part.rows) -Depth 5 -Compress | Should Be (ConvertTo-Json -InputObject @($full.rows) -Depth 5 -Compress)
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

# 更新の画面（AS の結果・名前の変更）とつながるところ
Describe '照らし合わせの API：更新の画面と合わせる' -Tag 'rust' {
  $data = Join-Path $TestDrive 'check-upd'
  $games = Join-Path $TestDrive 'ゲーム3u'
  foreach ($n in '架空の冒険2 v1.02 [RJ01000001]', '架空の旅路', '夜明けの物語') { New-Item -ItemType Directory -Force (Join-Path $games $n) | Out-Null }
  $bm = Join-Path $TestDrive 'export-upd\Bookmarks'
  New-TestBookmarks $bm
  New-CheckData $data $bm @($games)
  $srv = Start-TestServer $data 18765
  [void](Invoke-JobWait $srv '/api/check/run')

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
  Stop-TestServer $srv
}

Describe 'サーバー：起動できないとき' -Tag 'rust' {
  It 'port がふさがっていれば、ログに理由を書いて 1 で終わる' {
    $data = Join-Path $TestDrive 'busyport'
    New-Item -ItemType Directory -Force $data | Out-Null
    $l = New-Object Net.HttpListener
    $l.Prefixes.Add('http://127.0.0.1:18760/')
    $l.Start()
    try {
      $p = Start-ServerProcess @('-DataDir', "`"$data`"", '-Port', '18760', '-NoBrowser') -Wait
    } finally { $l.Close() }
    $p.ExitCode | Should Be 1
    $log = Join-Path $data 'owned-web-error.log'
    Test-Path -LiteralPath $log | Should Be $true
    Get-Content -LiteralPath $log -Raw -Encoding UTF8 | Should Match 'port'
  }
}
