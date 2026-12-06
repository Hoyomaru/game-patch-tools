# 持っている作品のライブラリ（目録・印とメモ・起動する exe・表紙）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-library.Tests.ps1 -EnableExit"
# 作品名・番号・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-identify.ps1')
. (Join-Path $root 'owned-stores.ps1')
. (Join-Path $root 'owned-rename.ps1')
. (Join-Path $root 'owned-dedupe.ps1')
. (Join-Path $root 'owned-library.ps1')

function New-TextFile([string]$path, [string]$text = 'x', [datetime]$when = [datetime]::MinValue) {
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
  [IO.File]::WriteAllText($path, $text)
  if ($when -ne [datetime]::MinValue) { [IO.File]::SetLastWriteTime($path, $when) }
}

Describe 'Get-LibraryItems（作品の単位と RJ番号）' {
  $g = Join-Path $TestDrive 'games'
  New-TextFile (Join-Path $g '[RJ01000001] 架空の冒険 v1.02\Game.exe')
  New-TextFile (Join-Path $g '番号のない迷宮\Game.exe')
  New-TextFile (Join-Path $g 'ブックマークで分かる村\www\index.html')
  New-TextFile (Join-Path $g 'サークル\作品A\Game.exe')
  New-TextFile (Join-Path $g 'サークル\作品B\Game.exe')
  New-TextFile (Join-Path $g '[RJ01000009] 包みの物語 ver2.0.zip')
  $cands = Get-GameCandidates @($g) 3
  # ブックマークの照らし合わせで「持っている」になったもの（Get-OwnedWorks の形）
  $owned = @(
    [pscustomobject]@{ Code = 'RJ01000005'; Path = (Join-Path $g 'ブックマークで分かる村'); Name = 'ブックマークで分かる村'; Version = '' }
    [pscustomobject]@{ Code = 'RJ01000001'; Path = (Join-Path $g '[RJ01000001] 架空の冒険 v1.02'); Name = 'x'; Version = '' }
  )
  $items = @(Get-LibraryItems $cands @($g) $owned)
  $by = @{}; foreach ($i in $items) { $by[$i.Name] = $i }

  It '作品の単位を全部出す（番号のないもの・サークルの中・アーカイブも）' {
    $want = @('[RJ01000001] 架空の冒険 v1.02', '[RJ01000009] 包みの物語 ver2.0', 'ブックマークで分かる村', '作品A', '作品B', '番号のない迷宮') | Sort-Object
    @($items | ForEach-Object Name | Sort-Object) -join '|' | Should Be ($want -join '|')
  }
  It '名前の RJ番号を使う' { $by['[RJ01000001] 架空の冒険 v1.02'].Code | Should Be 'RJ01000001' }
  It '名前に番号がなければ、ブックマークで「持っている」になった番号を使う' { $by['ブックマークで分かる村'].Code | Should Be 'RJ01000005' }
  It 'どちらでもなければ番号は空' { $by['番号のない迷宮'].Code | Should Be '' }
  It 'フォルダ名の版を読む' { $by['[RJ01000001] 架空の冒険 v1.02'].Version | Should Be '1.02'; $by['[RJ01000009] 包みの物語 ver2.0'].Version | Should Be '2.0' }
  It 'アーカイブの印' { $by['[RJ01000009] 包みの物語 ver2.0'].IsArchive | Should Be $true; $by['作品A'].IsArchive | Should Be $false }
  It '更新日を持つ' { $by['作品A'].Modified -is [datetime] | Should Be $true }
}

Describe '目録の保存と読み込み' {
  $p = Join-Path $TestDrive 'owned-library.json'

  It 'ないときは空の目録' {
    $c = Read-LibraryCatalog $p
    $c.ScannedAt | Should Be $null
    @($c.Items).Count | Should Be 0
  }
  It '保存したものを同じ形で読める（セーブ・大きさ・日時）' {
    $items = @(
      [pscustomobject]@{ Path = 'C:\g\作品A'; Name = '作品A'; Code = 'RJ01000001'; Version = '1.0'; IsArchive = $false; Size = [long]1234; Modified = [datetime]'2026-11-01T10:00:00'
        Saves = [pscustomobject]@{ Count = 2; Bytes = [long]10; Latest = [datetime]'2026-11-30T09:00:00' } }
      [pscustomobject]@{ Path = 'C:\g\作品B.zip'; Name = '作品B'; Code = ''; Version = ''; IsArchive = $true; Size = [long]-1; Modified = [datetime]'2026-10-01'; Saves = $null }
    )
    Save-LibraryCatalog $p ([pscustomobject]@{ ScannedAt = '2026-12-07T10:00:00'; MissingDirs = @('D:\none'); Items = $items })
    $c = Read-LibraryCatalog $p
    $c.ScannedAt | Should Be '2026-12-07T10:00:00'
    @($c.MissingDirs) -join '|' | Should Be 'D:\none'
    @($c.Items).Count | Should Be 2
    $a = $c.Items[0]
    $a.Name | Should Be '作品A'; $a.Size | Should Be 1234; $a.Saves.Count | Should Be 2
    $a.Saves.Latest | Should Be ([datetime]'2026-11-30T09:00:00')
    $a.Modified | Should Be ([datetime]'2026-11-01T10:00:00')
    $c.Items[1].Saves | Should Be $null
    $c.Items[1].IsArchive | Should Be $true
  }
  It '壊れていたら横に写しを残して空として読む' {
    $bad = Join-Path $TestDrive 'bad\owned-library.json'
    New-TextFile $bad '{ こわれた'
    @((Read-LibraryCatalog $bad).Items).Count | Should Be 0
    @(Get-ChildItem -LiteralPath (Split-Path $bad) -Filter 'owned-library.broken-*').Count | Should Be 1
  }
}

Describe 'Set-LibraryScans（大きさとセーブ）' {
  It '走査の結果を埋める（なければ -1 と $null）' {
    $items = @([pscustomobject]@{ Path = 'a'; Size = [long]-1; Saves = $null }, [pscustomobject]@{ Path = 'b'; Size = [long]-1; Saves = $null })
    $scans = @{ a = @{ Size = [long]50; Saves = [pscustomobject]@{ Count = 1; Bytes = [long]5; Latest = [datetime]'2026-01-01'; Files = @('save\1'); TooBig = $false } } }
    Set-LibraryScans $items $scans
    $items[0].Size | Should Be 50
    $items[0].Saves.Count | Should Be 1
    $items[1].Size | Should Be -1
    $items[1].Saves | Should Be $null
  }
}

Describe '印とメモ' {
  $p = Join-Path $TestDrive 'notes\owned-library-notes.json'

  It '鍵は RJ番号、なければ小文字のパス' {
    Get-LibraryKey 'RJ01000001' 'C:\G\作品' | Should Be 'RJ01000001'
    Get-LibraryKey '' 'C:\G\作品X\' | Should Be 'path:c:\g\作品x'
  }
  It '付けて保存し、読み直せる' {
    $n = Read-LibraryNotes $p
    Set-LibraryNote $n 'RJ01000001' 'playing' '  2 章の途中  '
    Save-LibraryNotes $p $n
    $m = Read-LibraryNotes $p
    $m['RJ01000001'].mark | Should Be 'playing'
    $m['RJ01000001'].memo | Should Be '2 章の途中'
  }
  It 'メモの改行は空白にする' {
    $n = @{}
    Set-LibraryNote $n 'k' '' "一行目`r`n二行目"
    $n['k'].memo | Should Be '一行目 二行目'
  }
  It '知らない印は断る' { { Set-LibraryNote @{} 'k' 'favorite' '' } | Should Throw '印' }
  It '500 字を超えるメモは断る' { { Set-LibraryNote @{} 'k' '' ('あ' * 501) } | Should Throw '500' }
  It '印もメモも空にすると消す（起動する exe を覚えていなければ）' {
    $n = @{}
    Set-LibraryNote $n 'k' 'cleared' 'x'
    Set-LibraryNote $n 'k' '' ''
    $n.ContainsKey('k') | Should Be $false
  }
  It '起動する exe を覚えていれば、印とメモを消しても残す' {
    $n = @{ k = @{ mark = 'later'; memo = ''; exe = 'Game.exe' } }
    Set-LibraryNote $n 'k' '' ''
    $n['k'].exe | Should Be 'Game.exe'
  }
}

Describe 'Get-GameExes（起動できる exe）' {
  $g = Join-Path $TestDrive 'exe'
  New-TextFile (Join-Path $g 'mv\Game.exe')
  New-TextFile (Join-Path $g 'mv\unins000.exe')
  New-TextFile (Join-Path $g 'mv\www\index.html')
  New-TextFile (Join-Path $g 'unity\作品.exe')
  New-TextFile (Join-Path $g 'unity\UnityCrashHandler64.exe')
  New-TextFile (Join-Path $g 'unity\作品_Data\x.dat')
  New-TextFile (Join-Path $g 'two\Game.exe')
  New-TextFile (Join-Path $g 'two\Config.exe')
  New-TextFile (Join-Path $g 'deep\作品\Game.exe')
  New-TextFile (Join-Path $g 'none\readme.txt')

  It 'アンインストーラーなどを除く' { @(Get-GameExes (Join-Path $g 'mv')) -join '|' | Should Be 'Game.exe' }
  It 'Unity のクラッシュの道具を除く' { @(Get-GameExes (Join-Path $g 'unity')) -join '|' | Should Be '作品.exe' }
  It '2 つ以上ならみな返す（名前順）' { @(Get-GameExes (Join-Path $g 'two')) -join '|' | Should Be 'Config.exe|Game.exe' }
  It '本体が下の階層にあれば、そこからの相対パス' { @(Get-GameExes (Join-Path $g 'deep')) -join '|' | Should Be '作品\Game.exe' }
  It 'なければ空' { @(Get-GameExes (Join-Path $g 'none')).Count | Should Be 0 }
  It 'アーカイブ・ないパスは空' {
    New-TextFile (Join-Path $g 'a.zip')
    @(Get-GameExes (Join-Path $g 'a.zip')).Count | Should Be 0
    @(Get-GameExes (Join-Path $g 'nothing')).Count | Should Be 0
  }

  Context 'Resolve-LaunchTarget' {
    It '1 つだけならそれを起動する' {
      $r = Resolve-LaunchTarget (Join-Path $g 'mv') '' ''
      $r.File | Should Be (Join-Path $g 'mv\Game.exe')
      $r.Dir | Should Be (Join-Path $g 'mv')
      $r.Rel | Should Be 'Game.exe'
    }
    It '2 つ以上で選んでいなければ、選ばせる' {
      $r = Resolve-LaunchTarget (Join-Path $g 'two') '' ''
      $r.File | Should Be $null
      @($r.Choose) -join '|' | Should Be 'Config.exe|Game.exe'
    }
    It '選んだものを起動する（覚えたものより先）' {
      (Resolve-LaunchTarget (Join-Path $g 'two') 'Game.exe' 'Config.exe').Rel | Should Be 'Game.exe'
    }
    It '覚えたものがあればそれを起動する' {
      (Resolve-LaunchTarget (Join-Path $g 'two') '' 'Config.exe').Rel | Should Be 'Config.exe'
    }
    It '覚えたものがもうなければ、選ばせる' {
      @((Resolve-LaunchTarget (Join-Path $g 'two') '' 'Old.exe').Choose).Count | Should Be 2
    }
    It '一覧にない exe は断る（作品の外を指すものも）' {
      { Resolve-LaunchTarget (Join-Path $g 'two') '..\mv\Game.exe' '' } | Should Throw '起動できる exe'
      { Resolve-LaunchTarget (Join-Path $g 'two') 'unins000.exe' '' } | Should Throw '起動できる exe'
    }
    It 'exe がなければ断る' { { Resolve-LaunchTarget (Join-Path $g 'none') '' '' } | Should Throw '起動できる exe が見つかりません' }
  }
}

Describe '表紙' {
  It 'DLsite の作品情報から作品名と画像の場所を読む（img.dlsite.jp だけ、https にする）' {
    $json = '{"RJ01000001":{"work_name":"架空の冒険","work_image":"\/\/img.dlsite.jp\/modpub\/images2\/work\/doujin\/RJ01001000\/RJ01000001_img_main.jpg"},' +
      '"RJ01000002":{"work_name":"よその画像","work_image":"https:\/\/example.com\/a.jpg"},"rj01000003":{"work_name":"小文字"}}'
    $i = ConvertFrom-DLsiteInfo $json
    $i['RJ01000001'].Title | Should Be '架空の冒険'
    $i['RJ01000001'].Image | Should Be 'https://img.dlsite.jp/modpub/images2/work/doujin/RJ01001000/RJ01000001_img_main.jpg'
    $i['RJ01000002'].Image | Should Be ''
    $i['RJ01000003'].Title | Should Be '小文字'
  }
  It '空・壊れた答えは空' {
    (ConvertFrom-DLsiteInfo '[]').Count | Should Be 0
    { ConvertFrom-DLsiteInfo '{ こわれた' } | Should Throw
  }

  Context 'Update-Covers' {
    $dir = Join-Path $TestDrive 'covers'
    $jpg = [byte[]](0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3)
    $script:asked = @()
    $fetchText = {
      param([string]$url)
      $script:asked += $url
      '{"RJ01000001":{"work_name":"架空の冒険","work_image":"\/\/img.dlsite.jp\/a\/RJ01000001_img_main.jpg"},"RJ01000002":{"work_name":"画像のない作品"}}'
    }
    $fetchBytes = { param([string]$url) @{ Bytes = $jpg; Type = 'image/jpeg' } }
    $r = Update-Covers @('RJ01000001', 'RJ01000002', 'RJ01000003') $dir $fetchText $fetchBytes -GapMs 0

    It '取れた数・見つからない数を返す' { $r.Got | Should Be 1; $r.Missing | Should Be 2; $r.Failed | Should Be 0 }
    It '画像を covers に保存し、作品名を覚える' {
      [IO.File]::ReadAllBytes((Join-Path $dir 'RJ01000001.jpg')).Length | Should Be 7
      $idx = Read-CoverIndex $dir
      $idx['RJ01000001'].file | Should Be 'RJ01000001.jpg'
      $idx['RJ01000001'].title | Should Be '架空の冒険'
      $idx['RJ01000002'].title | Should Be '画像のない作品'
      $idx['RJ01000002'].missing | Should Be $true
      $idx['RJ01000003'].missing | Should Be $true
    }
    It '送るのは RJ番号だけ' { $script:asked[0] | Should Match 'product_id=RJ01000001,RJ01000002,RJ01000003$' }
    It '2 回目は、覚えた作品を飛ばす' {
      $script:asked = @()
      $r2 = Update-Covers @('RJ01000001', 'RJ01000002', 'RJ01000004') $dir $fetchText $fetchBytes -GapMs 0
      $script:asked[0] | Should Match 'product_id=RJ01000004$'
      $r2.Missing | Should Be 1
    }
    It '画像でない・大きすぎるものは保存しない' {
      $d2 = Join-Path $TestDrive 'covers2'
      $r3 = Update-Covers @('RJ01000001') $d2 $fetchText { param($u) @{ Bytes = [byte[]](1, 2); Type = 'text/html' } } -GapMs 0
      $r3.Failed | Should Be 1
      Test-Path (Join-Path $d2 'RJ01000001.jpg') | Should Be $false
      $d3 = Join-Path $TestDrive 'covers3'
      $r4 = Update-Covers @('RJ01000001') $d3 $fetchText { param($u) @{ Bytes = (New-Object byte[] (2MB + 1)); Type = 'image/jpeg' } } -GapMs 0
      $r4.Failed | Should Be 1
    }
    It 'つながらないときは理由を返し、次に取り直せるよう覚えない' {
      $d4 = Join-Path $TestDrive 'covers4'
      $r5 = Update-Covers @('RJ01000001') $d4 { param($u) throw 'つながりません' } $fetchBytes -GapMs 0
      $r5.Failed | Should Be 1
      $r5.Error | Should Match 'つながりません'
      (Read-CoverIndex $d4).Count | Should Be 0
    }
  }
}

Describe 'Get-LibraryDtos（画面に渡す形）' {
  $g = Join-Path $TestDrive 'dto'
  New-TextFile (Join-Path $g '作品A\Game.exe')
  $items = @(
    [pscustomobject]@{ Path = (Join-Path $g '作品A'); Name = '作品A'; Code = 'RJ01000001'; Version = '1.0'; IsArchive = $false; Size = [long]100; Modified = [datetime]'2026-11-01'
      Saves = [pscustomobject]@{ Count = 2; Bytes = [long]10; Latest = [datetime]'2026-11-30T09:00:00' } }
    [pscustomobject]@{ Path = (Join-Path $g 'なくなった'); Name = 'なくなった'; Code = ''; Version = ''; IsArchive = $false; Size = [long]-1; Modified = [datetime]'2026-10-01'; Saves = $null }
  )
  $as = @{ RJ01000001 = [pscustomobject]@{ Found = $true; Kind = '見つかった'; Version = '1.1'; Url = 'https://www.anime-sharing.com/threads/x'; Title = 'AS の題'; Cmp = '新しい版あり'; Patch = $true } }
  $notes = @{ RJ01000001 = @{ mark = 'playing'; memo = 'めも'; exe = 'Game.exe' } }
  $covers = @{ RJ01000001 = @{ title = 'DLsite の作品名'; file = 'RJ01000001.jpg'; missing = $false } }
  $d = @(Get-LibraryDtos $items $as $notes $covers)

  It '作品名は DLsite の作品名、なければフォルダ名' { $d[0].title | Should Be 'DLsite の作品名'; $d[1].title | Should Be 'なくなった' }
  It '鍵・番号・版・大きさ' { $d[0].key | Should Be 'RJ01000001'; $d[0].version | Should Be '1.0'; $d[0].size | Should Be 100; $d[1].key | Should Match '^path:' }
  It 'AS の結果を付ける（なければ null）' {
    $d[0].as.cmp | Should Be '新しい版あり'; $d[0].as.latest | Should Be '1.1'; $d[0].as.patch | Should Be $true; $d[0].as.found | Should Be $true
    $d[1].as | Should Be $null
  }
  It 'セーブ（数と日時）' { $d[0].saves.count | Should Be 2; $d[0].saves.latest | Should Be '2026-11-30T09:00:00'; $d[1].saves | Should Be $null }
  It '印・メモ・覚えた exe' { $d[0].mark | Should Be 'playing'; $d[0].memo | Should Be 'めも'; $d[0].exe | Should Be 'Game.exe'; $d[1].mark | Should Be '' }
  It '表紙はローカルの /covers/' { $d[0].cover | Should Be '/covers/RJ01000001.jpg'; $d[1].cover | Should Be $null }
  It 'あるかないか' { $d[0].exists | Should Be $true; $d[1].exists | Should Be $false }
}
