# Web の画面のサーバー（owned-web.ps1）のテスト：ライブラリと遊んだ時間。サーバーを別の PowerShell で起動して、HTTP で確かめます。
# CI で並べて回せるよう、サーバーのテストは owned-web-server*.Tests.ps1 の 3 つに分けています。共通の関数は owned-web-server.helpers.ps1。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server-library.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

. (Join-Path $PSScriptRoot 'owned-web-server.helpers.ps1')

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
