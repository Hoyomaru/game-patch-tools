# Web の画面のサーバー（owned-web.ps1）のテスト：ライブラリの遊んだ時間。サーバーを別の PowerShell で起動して、HTTP で確かめます。
# CI・test.ps1 で並べて回せるよう、サーバーのテストは owned-web-server*.Tests.ps1 の 5 つに分けています。共通の関数は owned-web-server.helpers.ps1。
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
