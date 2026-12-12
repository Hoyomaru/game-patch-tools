# Web の画面のサーバー（owned-web.ps1）のテスト：フォルダ名・重なった作品。サーバーを別の PowerShell で起動して、HTTP で確かめます。
# CI・test.ps1 で並べて回せるよう、サーバーのテストは owned-web-server*.Tests.ps1 の 5 つに分けています。共通の関数は owned-web-server.helpers.ps1。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server-folders.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

. (Join-Path $PSScriptRoot 'owned-web-server.helpers.ps1')

Describe 'フォルダ名をそろえる API' -Tag 'rust' {
  $data = Join-Path $TestDrive 'ren'
  $games = Join-Path $TestDrive 'ゲーム6'
  $a = Join-Path $games '番号のない作品A'; $b = Join-Path $games '名前だけの作品B'; $c = Join-Path $games '消える作品C'
  foreach ($d in $a, $b, $c) { New-Item -ItemType Directory -Force $d | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  Set-Content -LiteralPath (Join-Path $a 'readme.txt') '作品番号 RJ01000020 です'
  Set-Content -LiteralPath (Join-Path $c 'readme.txt') '作品番号 RJ01000022 です'
  Set-Content -LiteralPath (Join-Path $b 'SakuhinB.exe') 'x'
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
  It '番号を入れられる行には、調べるための手がかり（フォルダ名・exe の名前。Game は除く）が付く' {
    $w = @((Get-RenRow (Invoke-Api $srv 'GET' '/api/rename') '名前だけの作品B').words)
    @($w | ForEach-Object { "$($_.kind)=$($_.text)" }) -join '|' | Should Be 'フォルダ名=名前だけの作品B|exe=SakuhinB'
    $w[0].term | Should Be '名前だけの作品B'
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
  It '番号を入れると、作品名は裏の処理でその番号だけ取り、その作品も変えられるになる。番号でなければ 400' {
    $b2 = Get-RenRow (Invoke-Api $srv 'GET' '/api/rename') '名前だけの作品B'
    (Send-Http $srv 'POST' "/api/rename/$($b2.id)/code" @{ text = 'なにか'; gen = (Invoke-Api $srv 'GET' '/api/rename').gen }).Status | Should Be 400
    $r = Invoke-Api $srv 'POST' "/api/rename/$($b2.id)/code" @{ text = 'RJ01000021'; gen = (Invoke-Api $srv 'GET' '/api/rename').gen }
    # 番号を入れた要求の中では作品名を取らない（取るまで画面全体が止まるため）
    $r.fetchTitle | Should Be $true
    $r.code | Should Be 'RJ01000021'
    (Get-RenRow $r.list '名前だけの作品B').state | Should Be 'notitle'
    $j = Invoke-JobWait $srv '/api/rename/titles' @{ code = 'RJ01000021' }
    $j.result.fetched | Should Be 1
    $j.result.failed | Should Be 0
    (Get-RenRow (Invoke-Api $srv 'GET' '/api/rename') '名前だけの作品B').state | Should Be 'ok'
    # もう作品名があれば、取りに行かない
    $r2 = Invoke-Api $srv 'POST' "/api/rename/$($b2.id)/code" @{ text = 'RJ01000021'; gen = (Invoke-Api $srv 'GET' '/api/rename').gen }
    $r2.fetchTitle | Should Be $false
    (Get-RenRow $r2.list '名前だけの作品B').state | Should Be 'ok'
  }
  It '作品名を取る処理に、一覧にない番号を送っても、取りに行かない' {
    $j = Invoke-JobWait $srv '/api/rename/titles' @{ code = 'RJ09999999' }
    $j.result.fetched | Should Be 0
    $j.result.failed | Should Be 0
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

Describe 'フォルダ名をそろえる API：DLsite につながらない' -Tag 'rust' {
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

Describe '重なった作品の API' -Tag 'rust' {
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

Describe '重なった作品の API（セーブを守る）' -Tag 'rust' {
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

Describe '裏の処理の後始末（画面が様子を聞かなくても）' -Tag 'rust' {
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

Describe 'レビュー（段階 3）で見つかったこと' -Tag 'rust' {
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

Describe 'フォルダ名をそろえる API：途中で失敗したとき' -Tag 'rust' {
  $data = Join-Path $TestDrive 'ren-fail'
  $games = Join-Path $TestDrive 'ゲーム-ren-fail'
  $a = Join-Path $games '番号のない作品A'; $b = Join-Path $games '番号のない作品B'
  foreach ($d in $a, $b) { New-Item -ItemType Directory -Force $d | Out-Null; Set-Content -LiteralPath (Join-Path $d 'Game.exe') 'x' }
  Set-Content -LiteralPath (Join-Path $a 'readme.txt') '作品番号 RJ01000020 です'
  Set-Content -LiteralPath (Join-Path $b 'readme.txt') '作品番号 RJ01000021 です'
  New-UpdatesData $data @($games)
  $fake = [ordered]@{ search = [ordered]@{}; titles = [ordered]@{ RJ01000020 = '架空の作品A'; RJ01000021 = '架空の作品B' } }
  [IO.File]::WriteAllText((Join-Path $data 'fake-dlsite.json'), (ConvertTo-Json -InputObject $fake -Depth 5), (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18751 -ExtraArgs @('-FakeDLsite')
  [void](Invoke-JobWait $srv '/api/rename/collect')
  [void](Invoke-JobWait $srv '/api/rename/titles')

  It '記録を書けずに失敗しても、選ばなかった行は「変えられる」のまま残る' {
    # 記録のフォルダの場所にファイルを置いて、書けなくする
    Set-Content -LiteralPath (Join-Path $data 'rename-logs') 'x'
    $r = Invoke-Api $srv 'GET' '/api/rename'
    $ra = @($r.rows | Where-Object { $_.oldName -eq '番号のない作品A' })[0]
    (Send-Http $srv 'POST' '/api/rename/apply' @{ ids = @($ra.id); gen = $r.gen }).Status | Should Not Be 200
    Test-Path -LiteralPath $a | Should Be $true
    $after = Invoke-Api $srv 'GET' '/api/rename'
    @($after.rows | Where-Object { $_.state -eq 'ok' }).Count | Should Be 2
    @($after.rows | Where-Object { $_.state -eq 'skip' }).Count | Should Be 0
  }
  It '直せば、もう一度変えられる' {
    Remove-Item -LiteralPath (Join-Path $data 'rename-logs') -Force
    $r = Invoke-Api $srv 'GET' '/api/rename'
    $res = Invoke-Api $srv 'POST' '/api/rename/apply' @{ ids = @($r.rows | Where-Object { $_.state -eq 'ok' } | ForEach-Object id); gen = $r.gen }
    $res.done | Should Be 2
  }
  Stop-TestServer $srv
}
