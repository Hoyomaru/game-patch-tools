# 所持チェックの「重なった作品を片付ける」処理（画面を触らない部分）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-dedupe.Tests.ps1 -EnableExit"
# 作品名はすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-identify.ps1')
. (Join-Path $root 'owned-stores.ps1')
. (Join-Path $root 'owned-rename.ps1')
. (Join-Path $root 'owned-dedupe.ps1')

# $TestDrive に作品を作って、その行を返す（名前が .zip で終われば アーカイブ）
function New-TestItem([string]$base, [string]$name) {
  $p = Join-Path $base $name
  $isArchive = $name -match '\.(zip|rar|7z|lzh)$'
  if ($isArchive) { New-Item -ItemType Directory -Force -Path $base | Out-Null; [IO.File]::WriteAllText($p, 'x') }
  else { New-Item -ItemType Directory -Force -Path $p | Out-Null }
  New-DedupeItem $p $isArchive
}
function Get-TestGroups([string]$base, [string[]]$names) {
  ,@(Get-DuplicateGroups @($names | ForEach-Object { New-TestItem $base $_ }))
}

Describe 'Get-WorkCode' {
  It 'RJ番号' { Get-WorkCode 'RJ01234567 かくう v1.02' | Should Be 'RJ01234567' }
  It 'Steam' { Get-WorkCode 'Steam 1234560 かくう' | Should Be 'Steam 1234560' }
  It 'FANZA は番号を小文字に' { Get-WorkCode 'FANZA D_123456 かくう' | Should Be 'FANZA d_123456' }
  It 'BOOTH・Getchu・DiGiket（DiGiket は大文字に）' {
    Get-WorkCode 'BOOTH 1234567 かくう' | Should Be 'BOOTH 1234567'
    Get-WorkCode 'Getchu 123456 かくう' | Should Be 'Getchu 123456'
    Get-WorkCode 'DiGiket itm0123456 かくう' | Should Be 'DiGiket ITM0123456'
  }
  It '自分で入れたお店の名前（BOOTH 作品名）は番号にしない' { Get-WorkCode 'BOOTH かくう' | Should Be '' }
  It 'なければ空' { Get-WorkCode 'かくう' | Should Be '' }
}

Describe 'Get-WorkNameKey' {
  It '頭の番号を外して比べる' { Get-WorkNameKey 'RJ01234567 かくうのげーむ v1.02' | Should Be (Get-WorkNameKey 'かくうのげーむ') }
  It 'Steam の番号も外す' { Get-WorkNameKey 'Steam 1234560 かくうのげーむ' | Should Be (Get-WorkNameKey 'かくうのげーむ') }
  It 'BOOTH・Getchu・DiGiket の番号も外す' {
    $k = Get-WorkNameKey 'かくうのげーむ'
    Get-WorkNameKey 'BOOTH 1234567 かくうのげーむ' | Should Be $k
    Get-WorkNameKey 'Getchu 123456 かくうのげーむ' | Should Be $k
    Get-WorkNameKey 'DiGiket ITM0123456 かくうのげーむ' | Should Be $k
  }
  It '短い名前は空' { Get-WorkNameKey 'game' | Should Be '' }
}

Describe 'Test-PatchName' {
  It '翻訳パッチ' { Test-PatchName 'RJ01234567 かくう 翻訳パッチ' | Should Be $true }
  It 'English Patch' { Test-PatchName 'kakuu English Patch' | Should Be $true }
  It '日本語化' { Test-PatchName 'かくう 日本語化' | Should Be $true }
  It 'ふつうの名前' { Test-PatchName 'かくう' | Should Be $false }
  It '単語の途中の patch・update は外さない（Patchwork・Dispatch・Updated）' {
    Test-PatchName 'RJ01000003 Patchwork Girl' | Should Be $false
    Test-PatchName 'RJ01000004 Dispatch Office' | Should Be $false
    Test-PatchName 'RJ01000005 Updated Tale' | Should Be $false
    Test-PatchName 'RJ01000006 Bonusless Quest' | Should Be $false
  }
  It 'よくある書き方のパッチは今までどおり外す（EngPatch・_patch_v2・Update 1.1・patches）' {
    Test-PatchName 'kakuu EngPatch' | Should Be $true
    Test-PatchName 'kakuu_patch_v2' | Should Be $true
    Test-PatchName 'kakuu Update 1.1' | Should Be $true
    Test-PatchName 'kakuu patches' | Should Be $true
    Test-PatchName 'kakuu MTL translation' | Should Be $true
    Test-PatchName 'kakuu Bonus' | Should Be $true
    Test-PatchName 'kakuu Soundtrack' | Should Be $true
  }
}

Describe 'Get-DuplicateGroups' {
  It '番号と名前で1組にまとまる' {
    $g = Get-TestGroups (Join-Path $TestDrive 'a') @('RJ00000001 かくうのえー v1.00', 'RJ00000001 かくうのえー v1.02', 'かくうのえー.zip')
    $g.Count | Should Be 1
    $g[0].Items.Count | Should Be 3
    $g[0].How | Should Be 'code'
  }
  It '違う番号の両方に名前で当たるものはどこにも入れない' {
    (Get-TestGroups (Join-Path $TestDrive 'b') @('RJ00000001 かくうのえっくす', 'RJ00000002 かくうのえっくす', 'かくうのえっくす')).Count | Should Be 0
  }
  It 'パッチは組から外す' {
    (Get-TestGroups (Join-Path $TestDrive 'c') @('RJ00000001 かくうのわい', 'RJ00000001 かくうのわい 翻訳パッチ.zip')).Count | Should Be 0
  }
  It '番号がなくても名前が同じなら組（How = name）' {
    $g = Get-TestGroups (Join-Path $TestDrive 'd') @('かくうのぼうけん', 'かくうのぼうけん.zip')
    $g.Count | Should Be 1
    $g[0].How | Should Be 'name'
  }
  It 'Steam の番号と番号なしの名前' {
    (Get-TestGroups (Join-Path $TestDrive 'e') @('Steam 1234560 かくうのぜっと', 'かくうのぜっと')).Count | Should Be 1
  }
  It '短い名前は組にしない' {
    (Get-TestGroups (Join-Path $TestDrive 'f') @('game', 'game.zip')).Count | Should Be 0
  }
  It '違う番号どうしは名前が同じでも組にしない' {
    (Get-TestGroups (Join-Path $TestDrive 'g') @('RJ00000001 かくうのおなじ', 'RJ00000002 かくうのおなじ')).Count | Should Be 0
  }
}

Describe 'Compare-WorkVersion' {
  It '1.10 は 1.9 より新しい' { Compare-WorkVersion '1.10' '1.9' | Should Be 1 }
  It '1.0 と 1.0.0 は同じ' { Compare-WorkVersion '1.0' '1.0.0' | Should Be 0 }
  It '日付版どうしは日付で比べる' { Compare-WorkVersion '23.11.13' '2023-11-12' | Should Be 1 }
  It '番号と日付版は比べられない' { Compare-WorkVersion '1.02' '23.11.13' | Should Be $null }
  It '空は比べられない' { Compare-WorkVersion '' '1.0' | Should Be $null }
  It '数が同じなら末尾の英字で比べる' { Compare-WorkVersion '1.02a' '1.02' | Should Be 1 }
  It '古いほうは -1' { Compare-WorkVersion '1.00' '1.02' | Should Be -1 }
  It '頭が 2 桁でも、月・日が 2 桁でなければ番号（10.2.5 は 9.9.9 より新しい）' { Compare-WorkVersion '10.2.5' '9.9.9' | Should Be 1 }
  It '番号の 10.2.31 は 10.2.30 より新しい（日を丸めない）' { Compare-WorkVersion '10.2.31' '10.2.30' | Should Be 1 }
  It 'ない日付（23.02.30）は日付とみなさない' { Compare-WorkVersion '23.02.30' '23.02.29' | Should Be 1 }
  It '4 桁の年なら月・日は 1 桁でも日付' { Compare-WorkVersion '2023.1.5' '23.01.04' | Should Be 1 }
}

Describe 'Set-DefaultKeep' {
  function New-KeepGroup([string]$base, [object[]]$spec) {
    # $spec: @(名前, 更新日時) の並び
    $items = foreach ($s in $spec) {
      $it = New-TestItem $base $s[0]
      $it.Modified = [datetime]$s[1]
      $it
    }
    $g = [pscustomobject]@{ Key = 'k'; How = 'code'; Items = @($items) }
    Set-DefaultKeep $g
    $g
  }
  function Get-Kept($g) { ,@($g.Items | Where-Object { $_.Keep }) }
  function Get-Checked($g) { ,@($g.Items | Where-Object { $_.Delete } | ForEach-Object Name) }

  It '版の新しいフォルダを残す' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k1') @(@('RJ00000001 かくう v1.02', '2024-01-01'), @('RJ00000001 かくう v1.00', '2025-01-01'))
    (Get-Kept $g).Count | Should Be 1
    (Get-Kept $g)[0].Name | Should Be 'RJ00000001 かくう v1.02'
  }
  It '版が先：新しい版の zip を残す' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k2') @(@('RJ00000001 かくう v1.02.zip', '2024-01-01'), @('RJ00000001 かくう v1.00', '2025-01-01'))
    (Get-Kept $g)[0].IsArchive | Should Be $true
  }
  It '片方にしか版がなければ版で比べず、フォルダを残す' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k3') @(@('RJ00000001 かくう', '2024-01-01'), @('RJ00000001 かくう v1.00.zip', '2025-01-01'))
    (Get-Kept $g)[0].Name | Should Be 'RJ00000001 かくう'
  }
  It '同じ版のフォルダなら更新日時の新しいほう' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k4') @(@('RJ00000001 かくう v1.00', '2024-01-01'), @('かくう v1.00', '2025-01-01'))
    (Get-Kept $g)[0].Name | Should Be 'かくう v1.00'
  }
  It '残すのは必ず1つ' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k5') @(@('RJ00000001 かくう v1.00', '2024-01-01'), @('RJ00000001 かくう v1.0', '2024-01-01'), @('RJ00000001 かくう.zip', '2024-01-01'))
    (Get-Kept $g).Count | Should Be 1
    @($g.Items | Where-Object { $_.Keep -and $_.Delete }).Count | Should Be 0
  }
  It '同じ番号・同じ名前のものだけ最初から「消す」' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k6') @(@('RJ00000001 かくう v1.02', '2024-01-01'), @('RJ00000001 かくう v1.00', '2024-01-01'))
    (Get-Checked $g) -join ',' | Should Be 'RJ00000001 かくう v1.00'
  }
  It '番号のないもの（名前で入ったもの）には最初から「消す」を付けない' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k7') @(@('RJ00000001 かくう v1.02', '2024-01-01'), @('かくう v1.00', '2024-01-01'))
    (Get-Checked $g).Count | Should Be 0
  }
  It '同じ番号でも名前が違うもの（特典など）には最初から「消す」を付けない' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k8') @(@('RJ00000001 かくう.zip', '2024-01-01'), @('RJ00000001 かくう べつのなまえ.zip', '2025-01-01'))
    (Get-Checked $g).Count | Should Be 0
  }
  It '体験版のフォルダと製品版の zip：製品版を残し、どちらにも最初から「消す」を付けない' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k10') @(@('RJ00000001 かくうのぼうけん 体験版', '2025-01-01'), @('RJ00000001 かくうのぼうけん.zip', '2024-01-01'))
    (Get-Kept $g)[0].Name | Should Be 'RJ00000001 かくうのぼうけん'
    (Get-Checked $g).Count | Should Be 0
  }
  It '体験版の版が新しくても、製品版を残す' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k11') @(@('RJ00000001 かくうのぼうけん trial v2.0', '2025-01-01'), @('RJ00000001 かくうのぼうけん v1.0.zip', '2024-01-01'))
    (Get-Kept $g)[0].Name | Should Be 'RJ00000001 かくうのぼうけん v1.0'
    (Get-Checked $g).Count | Should Be 0
  }
  It '言語の違うもの（English など）には最初から「消す」を付けない' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k12') @(@('RJ00000001 かくうのぼうけん English', '2025-01-01'), @('RJ00000001 かくうのぼうけん.zip', '2024-01-01'))
    (Get-Checked $g).Count | Should Be 0
  }
  It '版を比べられないときは、どちらにも最初から「消す」を付けない' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k13') @(@('RJ00000001 かくうのぼうけん v1.02', '2025-01-01'), @('RJ00000001 かくうのぼうけん Ver.23.11.13.zip', '2024-01-01'))
    (Get-Checked $g).Count | Should Be 0
  }
  It '片方にしか版がないときも、最初から「消す」を付けない' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k14') @(@('RJ00000001 かくうのぼうけん', '2024-01-01'), @('RJ00000001 かくうのぼうけん v1.00.zip', '2025-01-01'))
    (Get-Checked $g).Count | Should Be 0
  }
  It 'v10.2.5 は v9.9.9 より新しい（日付とみなさない）' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k15') @(@('RJ00000001 かくうのぼうけん v9.9.9', '2025-01-01'), @('RJ00000001 かくうのぼうけん v10.2.5.zip', '2024-01-01'))
    (Get-Kept $g)[0].Name | Should Be 'RJ00000001 かくうのぼうけん v10.2.5'
    (Get-Checked $g) -join ',' | Should Be 'RJ00000001 かくうのぼうけん v9.9.9'
  }
  It '版のない同じ名前のフォルダと zip は、zip に最初から「消す」' {
    $g = New-KeepGroup (Join-Path $TestDrive 'k16') @(@('RJ00000001 かくうのぼうけん', '2024-01-01'), @('RJ00000001 かくうのぼうけん.zip', '2025-01-01'))
    (Get-Kept $g)[0].IsArchive | Should Be $false
    (Get-Checked $g) -join ',' | Should Be 'RJ00000001 かくうのぼうけん'
    @($g.Items | Where-Object { $_.Delete })[0].IsArchive | Should Be $true
  }
  It '名前だけの組は最初どれにも「消す」を付けない' {
    $items = @('かくうのぼうけん (前編)', 'かくうのぼうけん (後編)') | ForEach-Object { New-TestItem (Join-Path $TestDrive 'k9') $_ }
    $g = [pscustomobject]@{ Key = 'k'; How = 'name'; Items = $items }
    Set-DefaultKeep $g
    (Get-Kept $g).Count | Should Be 1
    (Get-Checked $g).Count | Should Be 0
  }
}

Describe 'Get-DuplicateGroups（別の中身を組にしない）' {
  It '分割アーカイブは組にしない' {
    (Get-TestGroups (Join-Path $TestDrive 's1') @('RJ01000001.part2.rar', 'RJ01000001.part3.rar')).Count | Should Be 0
  }
  It '特典・アップデート・サントラは組から外す' {
    foreach ($n in 'RJ01000002 かくう 特典.zip', 'RJ01000002_update_v1.1.zip', 'RJ01000002 かくう OST.zip', 'RJ01000002 かくう おまけ.zip', 'RJ01000002 かくう bonus.zip', 'RJ01000002 かくう DLC.zip') {
      Test-PatchName ([IO.Path]::GetFileNameWithoutExtension($n)) | Should Be $true
    }
  }
  It '単語の途中の ost は外さない' { Test-PatchName 'RJ01000002 ghost story' | Should Be $false }
}

function New-SizedFile([string]$path, [int]$bytes) {
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
  [IO.File]::WriteAllBytes($path, (New-Object byte[] $bytes))
}

Describe 'Test-RecycleAvailable' {
  It 'UNC はごみ箱なし' { Test-RecycleAvailable '\server\share\x' | Should Be $false }
  It 'TestDrive（固定ドライブ）はごみ箱あり' { Test-RecycleAvailable $TestDrive | Should Be $true }
}

Describe 'Update-LinksAfterDelete' {
  It '消したところを指す Same は残したほうへ、Diff からは取り除く' {
    $l = @{ Same = @{ RJ00000001 = 'D:\g\del\sub'; RJ00000003 = 'D:\g\other' }; Diff = @{ RJ00000002 = @('D:\g\DEL', 'D:\g\other') } }
    Update-LinksAfterDelete $l 'D:\g\del' 'D:\g\kept'
    $l.Same.RJ00000001 | Should Be 'D:\g\kept'
    $l.Same.RJ00000003 | Should Be 'D:\g\other'
    @($l.Diff.RJ00000002) -join ',' | Should Be 'D:\g\other'
  }
}

Describe 'Invoke-DedupeDelete' {
  function New-DelCase([string]$base) {
    foreach ($n in 'RJ00000001 かくう v1.02', 'RJ00000001 かくう v1.00', 'RJ00000002 べつ v2', 'RJ00000002 べつ v1') { New-SizedFile (Join-Path $base "$n\g.bin") 10 }
    $items = @(Get-ChildItem -LiteralPath $base -Directory | ForEach-Object { New-DedupeItem $_.FullName $false })
    $groups = @(Get-DuplicateGroups $items)
    foreach ($g in $groups) { Set-DefaultKeep $g; foreach ($it in $g.Items) { $it.Size = 10 } }
    $logs = Join-Path $base '..\logs'
    $lp = Join-Path $base '..\links.json'
    $links = @{ Same = @{ RJ00000001 = (Join-Path $base 'RJ00000001 かくう v1.00') }; Diff = @{} }
    Save-OwnedLinks $lp $links
    @{ Groups = $groups; Logs = $logs; LinksPath = $lp; Links = $links }
  }
  $script:Removed = @()
  $fake = { param([string]$Path, [bool]$IsArchive, [bool]$Recycle)
    $script:Removed += [pscustomobject]@{ Path = $Path; Recycle = $Recycle }
    Remove-Item -LiteralPath $Path -Recurse -Force }

  It '消すものを消し、残すものは残す。記録は全件 done、空いた容量は合計' {
    $b = Join-Path $TestDrive 'd1\g'; $c = New-DelCase $b
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $c.Links $c.LinksPath $fake
    $r.Done | Should Be 2
    $r.Freed | Should Be 20
    Test-Path -LiteralPath (Join-Path $b 'RJ00000001 かくう v1.02') | Should Be $true
    Test-Path -LiteralPath (Join-Path $b 'RJ00000001 かくう v1.00') | Should Be $false
    @((Get-Content -LiteralPath $r.Log -Raw -Encoding UTF8 | ConvertFrom-Json).entries | Where-Object { -not $_.done }).Count | Should Be 0
    $c.Links.Same.RJ00000001 | Should Be (Join-Path $b 'RJ00000001 かくう v1.02')
    Test-Path -LiteralPath ($r.Log -replace '\.json$', '.links.json') | Should Be $true
  }
  It '消せなかったものは飛ばし、ほかは消す。links は書き換えない' {
    $b = Join-Path $TestDrive 'd2\g'; $c = New-DelCase $b
    $bad = Join-Path $b 'RJ00000001 かくう v1.00'
    $f2 = { param([string]$Path, [bool]$IsArchive, [bool]$Recycle) if ($Path -eq $bad) { throw '使用中' }; Remove-Item -LiteralPath $Path -Recurse -Force }.GetNewClosure()
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $c.Links $c.LinksPath $f2
    $r.Done | Should Be 1
    @($r.Failed).Count | Should Be 1
    Test-Path -LiteralPath (Join-Path $b 'RJ00000002 べつ v1') | Should Be $false
    $c.Links.Same.RJ00000001 | Should Be $bad
  }
  It '残すものがもうない組は消さない' {
    $b = Join-Path $TestDrive 'd3\g'; $c = New-DelCase $b
    Remove-Item -LiteralPath (Join-Path $b 'RJ00000001 かくう v1.02') -Recurse -Force
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $c.Links $c.LinksPath $fake
    Test-Path -LiteralPath (Join-Path $b 'RJ00000001 かくう v1.00') | Should Be $true
    @($r.Failed).Count | Should Be 1
    $r.Done | Should Be 1
  }
  It '消している間にほかで覚えた対応は、終わりの保存で消えない' {
    $b = Join-Path $TestDrive 'd5\g'; $c = New-DelCase $b
    $other = Join-Path $TestDrive 'd5\べつの作品'
    $lp = $c.LinksPath
    # 1 件目を消すときに、画面の操作で対応を覚えたことにする
    $f3 = { param([string]$Path, [bool]$IsArchive, [bool]$Recycle)
      [void](Update-OwnedLinks $lp { param($l, $p) Set-OwnedLink $l 'RJ00000099' $p $true } @($other))
      Remove-Item -LiteralPath $Path -Recurse -Force }
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $c.Links $c.LinksPath $f3
    $r.Done | Should Be 2
    $saved = Read-OwnedLinks $lp
    $saved.Same.RJ00000099 | Should Be $other
    $saved.Same.RJ00000001 | Should Be (Join-Path $b 'RJ00000001 かくう v1.02')
  }
  Context 'ファイルの番号が取れないとき' {
    It '同じ場所かどうか確かめられないときは、ごみ箱が使えないものを消さない（ごみ箱に送れるものは消す）' {
      $b = Join-Path $TestDrive 'd6\g'; $c = New-DelCase $b
      foreach ($g in $c.Groups) { foreach ($it in $g.Items) { if ($it.Name -like 'RJ00000002*') { $it.CanRecycle = $false } } }
      # NAS をドライブ文字と \nas\… の 2 通りで登録しているときなど、ファイルの番号が取れないことがある
      Mock Get-FileIdentity { '' }
      $r = Invoke-DedupeDelete $c.Groups $c.Logs $c.Links $c.LinksPath $fake
      Test-Path -LiteralPath (Join-Path $b 'RJ00000002 べつ v1') | Should Be $true
      Test-Path -LiteralPath (Join-Path $b 'RJ00000001 かくう v1.00') | Should Be $false
      $r.Done | Should Be 1
      @($r.Failed | Where-Object { $_.Reason -match '確かめられず' }).Count | Should Be 1
    }
  }
  It 'ごみ箱を使わずに消しても、中のジャンクションの先は消さない' {
    $b = Join-Path $TestDrive 'd7'
    $target = Join-Path $b 'ほかの場所'; $work = Join-Path $b 'RJ00000003 かくう v1.00'
    New-Item -ItemType Directory -Force $target, $work | Out-Null
    Set-Content -LiteralPath (Join-Path $target 'だいじ.txt') 'x'
    New-Item -ItemType Junction -Path (Join-Path $work 'つなぎ') -Target $target | Out-Null
    & $script:DefaultRemover $work $false $false
    Test-Path -LiteralPath $work | Should Be $false
    Test-Path -LiteralPath (Join-Path $target 'だいじ.txt') | Should Be $true
  }
  It 'ごみ箱に送るかは、その行の CanRecycle と同じ' {
    $b = Join-Path $TestDrive 'd4\g'; $c = New-DelCase $b
    foreach ($g in $c.Groups) { foreach ($it in $g.Items) { if ($it.Name -like 'RJ00000002*') { $it.CanRecycle = $false } } }
    $script:Removed = @()
    [void](Invoke-DedupeDelete $c.Groups $c.Logs $c.Links $c.LinksPath $fake)
    ($script:Removed | Where-Object { $_.Path -like '*RJ00000002*' }).Recycle | Should Be $false
    ($script:Removed | Where-Object { $_.Path -like '*RJ00000001*' }).Recycle | Should Be $true
  }
}

Describe '同じ場所を2つの道すじで見ている' {
  $b = Join-Path $TestDrive 'link\games'
  New-SizedFile (Join-Path $b 'real\RJ01000009 かくう\Game.exe') 10
  New-SizedFile (Join-Path $b 'other\RJ01000010 べつ\Game.exe') 10
  New-SizedFile (Join-Path $b 'real\RJ01000011 さん\Game.exe') 10
  [void](cmd /c mklink /J "$(Join-Path $b 'alias')" "$(Join-Path $b 'real')")
  $real = Join-Path $b 'real\RJ01000009 かくう'
  $alias = Join-Path $b 'alias\RJ01000009 かくう'

  It 'ゲームフォルダの中でつなぎ（ジャンクション）の先にあるものは除く' {
    $units = @(Get-WorkUnits (Get-GameCandidates @($b) 3) @($b))
    $paths = @(Remove-LinkedUnits $units @($b) | ForEach-Object Path)
    $paths -contains $real | Should Be $true
    $paths -contains $alias | Should Be $false
  }
  It 'ゲームフォルダそのものがつなぎでも除かない' {
    $paths = @(Remove-LinkedUnits @([pscustomobject]@{ Path = $alias; Name = 'x'; IsArchive = $false }) @((Join-Path $b 'alias')) | ForEach-Object Path)
    $paths -contains $alias | Should Be $true
  }
  It 'つなぎと先は同じもの、別のフォルダは別のもの' {
    Get-FileIdentity $alias | Should Be (Get-FileIdentity $real)
    Get-FileIdentity $real | Should Not Be ''
    Get-FileIdentity (Join-Path $b 'other\RJ01000010 べつ') | Should Not Be (Get-FileIdentity $real)
  }
  It '残すものと同じ実体のものは消さない' {
    $k = New-DedupeItem $real $false; $k.Keep = $true
    $d = New-DedupeItem $alias $false; $d.Delete = $true
    $g = [pscustomobject]@{ Key = 'RJ01000009'; How = 'code'; Items = @($k, $d) }
    $called = @{ n = 0 }
    $f = { param([string]$Path, [bool]$IsArchive, [bool]$Recycle) $called.n++ }.GetNewClosure()
    $r = Invoke-DedupeDelete @($g) (Join-Path $TestDrive 'link\logs') @{ Same = @{}; Diff = @{} } '' $f
    $called.n | Should Be 0
    @($r.Failed).Count | Should Be 1
    Test-Path -LiteralPath (Join-Path $real 'Game.exe') | Should Be $true
  }
}

Describe 'ごみ箱へ送る方法' {
  It '元に戻せないときは知らせる（黙って消さない）' {
    $f = [OwnedRecycle]::Flags
    ($f -band 0x40) | Should Be 0x40      # FOF_ALLOWUNDO（ごみ箱へ）
    ($f -band 0x4000) | Should Be 0x4000  # FOF_WANTNUKEWARNING（ごみ箱に入らないときは知らせる）
    ($f -band 0x4) | Should Be 0          # FOF_SILENT は使わない
  }
}
