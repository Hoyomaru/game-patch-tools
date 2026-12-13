# Web の画面のサーバー（Rust 版の exe。tests/server-exe.helpers.ps1）のテスト：ライブラリの遊んだ時間。サーバーを別のプロセスで起動して、HTTP で確かめます。
# CI・test.ps1 で並べて回せるよう、サーバーのテストは owned-web-server*.Tests.ps1 のいくつかに分けています（移し終えたものは server/crates/app/tests の Rust のテスト）。共通の関数は owned-web-server.helpers.ps1。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server-playtime.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

. (Join-Path $PSScriptRoot 'owned-web-server.helpers.ps1')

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

Describe '遊んでいる途中の作品は、消す・名前を変えるを断る' {
  $data = Join-Path $TestDrive 'play-guard'
  $games = Join-Path $TestDrive 'ゲーム-play-guard'
  $old = Join-Path $games '架空の冒険2 v1.02 [RJ01000030]'; $new = Join-Path $games '架空の冒険2 v1.10 [RJ01000030]'
  $a = Join-Path $games '番号のない作品A'
  foreach ($d in $old, $new, $a) { New-Item -ItemType Directory -Force $d | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  Set-Content -LiteralPath (Join-Path $a 'readme.txt') '作品番号 RJ01000020 です'
  New-UpdatesData $data @($games)
  $fake = [ordered]@{ search = [ordered]@{}; titles = [ordered]@{ RJ01000020 = '架空の作品A'; RJ01000030 = '架空の冒険2' } }
  [IO.File]::WriteAllText((Join-Path $data 'fake-dlsite.json'), (ConvertTo-Json -InputObject $fake -Depth 5), (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18795 -ExtraArgs @('-FakeLaunch', '-FakePlaySeconds', '120', '-PlayPollSeconds', '1', '-FakeDLsite', '-NoRecycle')
  [void](Invoke-JobWait $srv '/api/library/collect')

  It '遊んでいる古い版は、重なった作品として消せない（400 で理由）' {
    (Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $old }).launched | Should Be $true
    [void](Invoke-JobWait $srv '/api/dedupe/collect')
    $d = Invoke-Api $srv 'GET' '/api/dedupe'
    $oid = (@($d.groups[0].items | Where-Object { $_.path -eq $old })[0]).id
    $r = Send-Http $srv 'POST' '/api/dedupe/delete' @{ deletes = @($oid); hard = 'yes'; gen = $d.gen; saves = 'backup' }
    $r.Status | Should Be 400
    $r.Body.error | Should Match '遊んでいる途中'
    Test-Path -LiteralPath $old | Should Be $true
  }
  It 'セーブを写すときは、写し先（残すほう）を遊んでいても断る' {
    $d = Invoke-Api $srv 'GET' '/api/dedupe'
    # 遊んでいるのは古い版。新しい版を消して古い版を残し、セーブを古い版へ写す、は断る
    $nid = (@($d.groups[0].items | Where-Object { $_.path -eq $new })[0]).id
    (Send-Http $srv 'POST' '/api/dedupe/delete' @{ deletes = @($nid); hard = 'yes'; gen = $d.gen; saves = 'copy' }).Status | Should Be 400
    Test-Path -LiteralPath $new | Should Be $true
  }
  It '遊んでいる作品のフォルダ名は変えない（400 で理由）' {
    (Invoke-Api $srv 'POST' '/api/library/launch' @{ path = $a }).launched | Should Be $true
    [void](Invoke-JobWait $srv '/api/rename/collect')
    [void](Invoke-JobWait $srv '/api/rename/titles')
    $r = Invoke-Api $srv 'GET' '/api/rename'
    $row = @($r.rows | Where-Object { $_.oldName -eq '番号のない作品A' })[0]
    $row.state | Should Be 'ok'
    $res = Send-Http $srv 'POST' '/api/rename/apply' @{ ids = @($row.id); gen = $r.gen }
    $res.Status | Should Be 400
    $res.Body.error | Should Match '遊んでいる途中'
    Test-Path -LiteralPath $a | Should Be $true
  }
  Stop-TestServer $srv
}

Describe '表紙の画像：変わっていなければ 304' {
  $d = New-PlayData 'cover'
  $covers = Join-Path $d.Data 'covers'
  New-Item -ItemType Directory -Force $covers | Out-Null
  [IO.File]::WriteAllBytes((Join-Path $covers 'RJ01000070.jpg'), [byte[]](1, 2, 3, 4))
  $srv = Start-TestServer $d.Data 18796
  function Get-Cover([string]$Since, [string]$Query = '') {
    $req = [Net.HttpWebRequest]::Create("http://127.0.0.1:$($srv.Port)/covers/RJ01000070.jpg$Query")
    if ($Since) { $req.IfModifiedSince = [datetime]::Parse($Since) }
    try { $res = $req.GetResponse() } catch [Net.WebException] { $res = $_.Exception.Response; if (-not $res) { throw } }
    $out = @{ Status = [int]$res.StatusCode; LastModified = [string]$res.Headers['Last-Modified']; Length = $res.ContentLength; Cache = [string]$res.Headers['Cache-Control'] }
    $res.Close()
    $out
  }

  It '初めは中身と Last-Modified を返す' {
    $r = Get-Cover ''
    $r.Status | Should Be 200
    $r.Length | Should Be 4
    $r.LastModified | Should Match 'GMT$'
    $r.Cache | Should Be 'no-cache'
    $script:lm = $r.LastModified
  }
  It '?v=（取った日時）付きなら、ブラウザがずっと覚えてよい' {
    $r = Get-Cover '' '?v=2026-12-01T10%3A00%3A00'
    $r.Status | Should Be 200
    $r.Length | Should Be 4
    $r.Cache | Should Match 'max-age=31536000'
  }
  It '同じ日時を送ると 304' { (Get-Cover $script:lm).Status | Should Be 304 }
  It '取り直して変わったら 200' {
    [IO.File]::SetLastWriteTimeUtc((Join-Path $covers 'RJ01000070.jpg'), [datetime]::UtcNow.AddMinutes(5))
    (Get-Cover $script:lm).Status | Should Be 200
  }
  Stop-TestServer $srv
}
