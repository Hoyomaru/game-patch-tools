# Web の画面のサーバー（owned-web.ps1）のテスト：ライブラリ。サーバーを別の PowerShell で起動して、HTTP で確かめます。
# CI・test.ps1 で並べて回せるよう、サーバーのテストは owned-web-server*.Tests.ps1 の 5 つに分けています。共通の関数は owned-web-server.helpers.ps1。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server-library.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

. (Join-Path $PSScriptRoot 'owned-web-server.helpers.ps1')

Describe 'ライブラリの API' -Tag 'rust' {
  $data = Join-Path $TestDrive 'lib'
  $games = Join-Path $TestDrive 'ゲーム-lib'
  $house = Join-Path $games '[RJ01000060] 架空の館 v1.0'
  $garden = Join-Path $games '番号のない庭'
  $zip = Join-Path $games '[RJ01000061] 包みの話.zip'
  $sky = Join-Path $games 'Steam 1234560 架空の空'
  New-Item -ItemType Directory -Force (Join-Path $house 'www\save'), $garden, $sky | Out-Null
  Set-Content -LiteralPath (Join-Path $sky 'Game.exe') 'x'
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
    $j.result.count | Should Be 4
    $r = Invoke-Api $srv 'GET' '/api/library'
    $r.scannedAt | Should Match '^\d{4}-'
    @($r.items).Count | Should Be 4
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
    $j.result.got | Should Be 2
    $j.result.missing | Should Be 1
    $h = Get-LibRow '[RJ01000060] 架空の館 v1.0'
    $h.title | Should Be '架空の館（DLsite）'
    $h.cover | Should Match '^/covers/RJ01000060\.jpg\?v=\S+$'
    (Get-LibRow '[RJ01000061] 包みの話').cover | Should BeNullOrEmpty
  }
  It 'Steam の番号がフォルダ名にある作品も、お店から表紙を取る' {
    $s = Get-LibRow 'Steam 1234560 架空の空'
    $s.cover | Should Match '^/covers/Steam_1234560\.jpg\?v=\S+$'
    $s.title | Should Be 'Steam 1234560 架空の空'
    (Get-LibRow '番号のない庭').cover | Should BeNullOrEmpty
  }
  It '表紙の画像は合言葉なしの GET で出し、ほかの名前は 404' {
    (Send-Http $srv 'GET' '/covers/RJ01000060.jpg' -NoToken -Origin '').Status | Should Be 200
    (Send-Http $srv 'GET' '/covers/Steam_1234560.jpg' -NoToken -Origin '').Status | Should Be 200
    (Send-Http $srv 'GET' '/covers/RJ01000061.jpg' -NoToken -Origin '').Status | Should Be 404
    (Send-Http $srv 'GET' '/covers/index.json' -NoToken -Origin '').Status | Should Be 404
  }
  Stop-TestServer $srv
}

Describe 'ライブラリの目録の書き換え（名前を変えた・消したあと）' -Tag 'rust' {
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
