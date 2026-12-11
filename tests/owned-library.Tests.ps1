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
  It '遊んだ記録があれば、印とメモを消しても残す' {
    $n = @{ k = @{ mark = 'later'; memo = 'x'; exe = ''; playSeconds = 90; lastPlayed = '2026-12-01T10:00:00'; playCount = 1 } }
    Set-LibraryNote $n 'k' '' ''
    $n['k'].playSeconds | Should Be 90
    $n['k'].playCount | Should Be 1
    $n['k'].lastPlayed | Should Be '2026-12-01T10:00:00'
  }
  It '起動する exe を選び直しても、遊んだ記録は消えない' {
    $n = @{ k = @{ mark = 'playing'; memo = ''; exe = 'A.exe'; playSeconds = 90; lastPlayed = '2026-12-01T10:00:00'; playCount = 2 } }
    Set-LibraryExe $n 'k' 'B.exe'
    $n['k'].exe | Should Be 'B.exe'
    $n['k'].playSeconds | Should Be 90
    $n['k'].playCount | Should Be 2
  }
  It '遊んだ記録も保存して読み直せる（前の形のファイルは 0 と空で読む）' {
    $q = Join-Path $TestDrive 'notes2\owned-library-notes.json'
    New-TextFile $q '{ "items": { "RJ01000002": { "mark": "later", "memo": "", "exe": "", "at": "" } } }'
    $n = Read-LibraryNotes $q
    $n['RJ01000002'].playSeconds | Should Be 0
    $n['RJ01000002'].playCount | Should Be 0
    $n['RJ01000002'].lastPlayed | Should Be ''
    $n['RJ01000002'].playSeconds = 3600; $n['RJ01000002'].playCount = 3; $n['RJ01000002'].lastPlayed = '2026-12-02T21:00:00'
    Save-LibraryNotes $q $n
    $m = Read-LibraryNotes $q
    $m['RJ01000002'].playSeconds | Should Be 3600
    $m['RJ01000002'].playCount | Should Be 3
    $m['RJ01000002'].lastPlayed | Should Be '2026-12-02T21:00:00'
    $m['RJ01000002'].mark | Should Be 'later'
  }
}

Describe '遊んだ時間' {
  $game = 'C:\G\[RJ01000001] 架空の冒険'
  $t0 = [datetime]'2026-12-07T20:00:00'
  # 偽のプロセス（Get-ProcessSnapshot の形）
  function P([int]$id, [int]$parent, [string]$path, [datetime]$created) { [pscustomobject]@{ Id = $id; ParentId = $parent; Path = $path; Created = $created } }
  function New-Sessions { $s = @{}; Add-PlaySession $s 'RJ01000001' $game 100 $t0 $t0; $s }

  It '起動したプロセスが動いている間、確かめた間の秒数を足す' {
    $s = New-Sessions
    $launcher = P 100 1 "$game\Game.exe" $t0
    @(Update-PlaySessions $s @($launcher) $t0.AddSeconds(5)).Count | Should Be 0
    @(Update-PlaySessions $s @($launcher) $t0.AddSeconds(10)).Count | Should Be 0
    $s['RJ01000001'].Pending | Should Be 10
    $s['RJ01000001'].LastSeen | Should Be $t0.AddSeconds(10)
  }
  It 'ランチャーがすぐ終わっても、起動から 60 秒以内に生まれた子・孫が動いていれば数え続ける（フォルダの外でも）' {
    $s = New-Sessions
    $child = P 200 100 'C:\Runtime\javaw.exe' $t0.AddSeconds(1)
    $grand = P 300 200 'C:\Runtime\helper.exe' $t0.AddSeconds(2)
    [void](Update-PlaySessions $s @($child) $t0.AddSeconds(5))
    [void](Update-PlaySessions $s @($grand) $t0.AddSeconds(10))
    @(Update-PlaySessions $s @($grand) $t0.AddSeconds(15)).Count | Should Be 0
    $s['RJ01000001'].Pending | Should Be 15
  }
  It '作品のフォルダの中の exe が動いていれば数える（親が分からなくても）' {
    $s = New-Sessions
    $nw = P 400 9999 "$game\nwjs\nw.exe" $t0.AddSeconds(3)
    [void](Update-PlaySessions $s @($nw) $t0.AddSeconds(5))
    [void](Update-PlaySessions $s @($nw) $t0.AddSeconds(10))
    $s['RJ01000001'].Pending | Should Be 10
  }
  It '似た名前のほかのフォルダの exe は数えない' {
    $s = New-Sessions
    $other = P 500 1 "$game 2\Game.exe" $t0
    [void](Update-PlaySessions $s @($other) $t0.AddSeconds(5))
    $s['RJ01000001'].Pending | Should Be 0
  }
  It '起動から 60 秒を過ぎて生まれたフォルダの外の子（ゲームから開いたブラウザなど）は数えない' {
    $s = New-Sessions
    $game1 = P 100 1 "$game\Game.exe" $t0
    $browser = P 600 100 'C:\Browser\browser.exe' $t0.AddSeconds(120)
    [void](Update-PlaySessions $s @($game1) $t0.AddSeconds(5))
    @(Update-PlaySessions $s @($browser) $t0.AddSeconds(125)).Count | Should Be 0
    @(Update-PlaySessions $s @($browser) $t0.AddSeconds(130)).Count | Should Be 1
  }
  It '番号を使い回した別のプロセス（起動したものより前に作られた・作られた時刻が違う）は数えない' {
    $s = New-Sessions
    $reused = P 100 1 'C:\Other\other.exe' $t0.AddSeconds(30)
    $oldChild = P 201 100 'C:\Other\child.exe' $t0.AddSeconds(-30)
    [void](Update-PlaySessions $s @($reused, $oldChild) $t0.AddSeconds(5))
    @(Update-PlaySessions $s @($reused, $oldChild) $t0.AddSeconds(10)).Count | Should Be 1
  }
  It '1 回見つからなくても終わらず、2 回続けて見つからなければ終わる' {
    $s = New-Sessions
    $g1 = P 100 1 "$game\Game.exe" $t0
    [void](Update-PlaySessions $s @($g1) $t0.AddSeconds(5))
    @(Update-PlaySessions $s @() $t0.AddSeconds(10)).Count | Should Be 0
    $ended = @(Update-PlaySessions $s @() $t0.AddSeconds(15))
    $ended.Count | Should Be 1
    $ended[0].Key | Should Be 'RJ01000001'
    $ended[0].Pending | Should Be 5
    $ended[0].LastSeen | Should Be $t0.AddSeconds(5)
    $s.Count | Should Be 0
  }
  It 'スリープなどで確かめる間が 60 秒を超えたら、その間は数えない' {
    $s = New-Sessions
    $g1 = P 100 1 "$game\Game.exe" $t0
    [void](Update-PlaySessions $s @($g1) $t0.AddSeconds(5))
    [void](Update-PlaySessions $s @($g1) $t0.AddSeconds(3605))
    [void](Update-PlaySessions $s @($g1) $t0.AddSeconds(3610))
    $s['RJ01000001'].Pending | Should Be 10
    $s['RJ01000001'].LastSeen | Should Be $t0.AddSeconds(3610)
  }
  It '同じ作品をもう一度起動したら、新しく数え始めず、そのプロセスも見る' {
    $s = New-Sessions
    Add-PlaySession $s 'RJ01000001' $game 700 $t0.AddSeconds(30) $t0.AddSeconds(30)
    $s.Count | Should Be 1
    $second = P 700 1 'C:\Other\launcher2.exe' $t0.AddSeconds(30)
    [void](Update-PlaySessions $s @($second) $t0.AddSeconds(35))
    @(Update-PlaySessions $s @($second) $t0.AddSeconds(40)).Count | Should Be 0
  }

  Context 'Add-LibraryPlay（数えた分を記録に足す）' {
    It '秒数を足し、最後に遊んだ日時を書き、初めて足すときだけ回数を 1 つ増やす' {
      $n = @{ RJ01000001 = @{ mark = 'playing'; memo = 'めも'; exe = 'Game.exe'; at = 'x'; playSeconds = 100; lastPlayed = ''; playCount = 2 } }
      $s = New-Sessions
      $s['RJ01000001'].Pending = 61.5; $s['RJ01000001'].LastSeen = $t0.AddSeconds(61)
      Add-LibraryPlay $n $s['RJ01000001'] | Should Be $true
      $n['RJ01000001'].playSeconds | Should Be 161
      $n['RJ01000001'].playCount | Should Be 3
      $n['RJ01000001'].lastPlayed | Should Be '2026-12-07T20:01:01'
      $n['RJ01000001'].mark | Should Be 'playing'
      $n['RJ01000001'].memo | Should Be 'めも'
      $n['RJ01000001'].exe | Should Be 'Game.exe'
      $s['RJ01000001'].Pending | Should Be 0.5
      $s['RJ01000001'].Pending = 30
      Add-LibraryPlay $n $s['RJ01000001'] | Should Be $true
      $n['RJ01000001'].playSeconds | Should Be 191
      $n['RJ01000001'].playCount | Should Be 3
    }
    It '記録のない作品にも足す' {
      $n = @{}
      $s = New-Sessions
      $s['RJ01000001'].Pending = 5
      Add-LibraryPlay $n $s['RJ01000001'] | Should Be $true
      $n['RJ01000001'].playSeconds | Should Be 5
      $n['RJ01000001'].playCount | Should Be 1
      $n['RJ01000001'].mark | Should Be ''
    }
    It '1 秒に満たなければ何もしない（起動してすぐ落ちたものは回数に入れない）' {
      $n = @{}
      $s = New-Sessions
      $s['RJ01000001'].Pending = 0.4
      Add-LibraryPlay $n $s['RJ01000001'] | Should Be $false
      $n.Count | Should Be 0
    }
  }

  Context 'Step-PlayTracking（区切りで記録に書く）' {
    $p = Join-Path $TestDrive 'play\owned-library-notes.json'
    $g1 = P 100 1 "$game\Game.exe" $t0

    It '1 分たまるまでは書かず、たまったら書く' {
      $s = New-Sessions
      for ($i = 5; $i -le 55; $i += 5) { [void](Step-PlayTracking $s $p @($g1) $t0.AddSeconds($i)) }
      Test-Path -LiteralPath $p | Should Be $false
      [void](Step-PlayTracking $s $p @($g1) $t0.AddSeconds(60))
      (Read-LibraryNotes $p)['RJ01000001'].playSeconds | Should Be 60
      $s['RJ01000001'].Pending | Should Be 0
    }
    It '終わったら残りを書き、数えるのをやめる' {
      $s = New-Sessions
      [void](Step-PlayTracking $s $p @($g1) $t0.AddSeconds(5))
      [void](Step-PlayTracking $s $p @() $t0.AddSeconds(10))
      $ended = @(Step-PlayTracking $s $p @() $t0.AddSeconds(15))
      $ended.Count | Should Be 1
      $s.Count | Should Be 0
      $r = (Read-LibraryNotes $p)['RJ01000001']
      $r.playSeconds | Should Be 65
      $r.playCount | Should Be 2
      $r.lastPlayed | Should Be '2026-12-07T20:00:05'
    }
    It '-Final（終了のとき）は、そこまで数えて全部書き、数えるのをやめる' {
      $s = New-Sessions
      [void](Step-PlayTracking $s $p @($g1) $t0.AddSeconds(5))
      [void](Step-PlayTracking $s $p @($g1) $t0.AddSeconds(8) -Final)
      $s.Count | Should Be 0
      (Read-LibraryNotes $p)['RJ01000001'].playSeconds | Should Be 73
      (Read-LibraryNotes $p)['RJ01000001'].playCount | Should Be 3
    }
    It '書けなかったら、数えた分は次の区切りまで残す' {
      $bad = Join-Path $TestDrive 'play-bad'
      New-Item -ItemType Directory -Force (Join-Path $bad 'owned-library-notes.json') | Out-Null   # ファイルの名前のフォルダがあって書けない
      $s = New-Sessions
      [void](Step-PlayTracking $s (Join-Path $bad 'owned-library-notes.json') @($g1) $t0.AddSeconds(30))
      { Step-PlayTracking $s (Join-Path $bad 'owned-library-notes.json') @($g1) $t0.AddSeconds(60) } | Should Throw
      $s['RJ01000001'].Pending | Should Be 60
      $s['RJ01000001'].Counted | Should Be $false
    }
  }

  Context 'Get-ProcessSnapshot（本物のプロセスの一覧）' {
    It '自分のプロセスが、親の番号・exe のパス・作られた時刻付きで入っている' {
      $me = @(Get-ProcessSnapshot | Where-Object { $_.Id -eq $PID })[0]
      $me | Should Not BeNullOrEmpty
      $me.ParentId | Should BeGreaterThan 0
      $me.Path | Should Match 'powershell(_ise)?\.exe$'
      [Math]::Abs(($me.Created - (Get-Process -Id $PID).StartTime).TotalSeconds) | Should BeLessThan 2
    }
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
    It 'お店の番号は 1 件ずつ取り、Referer を付けて画像を取る。自分で入れた作品名は飛ばす' {
      $d5 = Join-Path $TestDrive 'covers5'
      $script:storeAsked = @(); $script:refs = @()
      $fs = {
        param([string]$c)
        $script:storeAsked += $c
        if ($c -eq 'Steam 1234560') { return @{ Title = '架空の空'; Image = 'https://shared.akamai.steamstatic.com/a/header.jpg'; Referer = 'https://store.steampowered.com/app/1234560/' } }
        if ($c -eq 'FANZA d_000001') { throw 'つながりません' }
        @{ Title = ''; Image = ''; Referer = '' }
      }
      $fb = { param([string]$u, [string]$ref) $script:refs += $ref; @{ Bytes = $jpg; Type = 'image/jpeg' } }
      $codes = @('Steam 1234560', 'FANZA d_000001', 'Getchu 100001', (New-ManualCode 'BOOTH' 'かくう'))
      $r6 = Update-Covers $codes $d5 { param($u) throw 'DLsite には聞かない' } $fb -GapMs 0 -FetchStore $fs
      $r6.Got | Should Be 1; $r6.Missing | Should Be 1; $r6.Failed | Should Be 1
      @($script:storeAsked) -join '|' | Should Be 'Steam 1234560|FANZA d_000001|Getchu 100001'
      $script:refs[0] | Should Be 'https://store.steampowered.com/app/1234560/'
      $idx = Read-CoverIndex $d5
      $idx['Steam 1234560'].file | Should Be 'Steam_1234560.jpg'
      $idx['Steam 1234560'].title | Should Be '架空の空'
      Test-Path (Join-Path $d5 'Steam_1234560.jpg') | Should Be $true
      $idx['Getchu 100001'].missing | Should Be $true
      $idx.ContainsKey('FANZA d_000001') | Should Be $false
    }
  }
}

Describe 'Get-LibraryCoverKey（表紙を探す鍵）' {
  It 'RJ番号があればそれ' { Get-LibraryCoverKey ([pscustomobject]@{ Code = 'rj01000001'; Name = 'Steam 1 x' }) | Should Be 'RJ01000001' }
  It 'なければ名前の頭のお店の番号' {
    Get-LibraryCoverKey ([pscustomobject]@{ Code = ''; Name = 'Steam 1234560 架空の空' }) | Should Be 'Steam 1234560'
    Get-LibraryCoverKey ([pscustomobject]@{ Code = ''; Name = 'FANZA D_000001 架空' }) | Should Be 'FANZA d_000001'
  }
  It 'どちらもなければ空' { Get-LibraryCoverKey ([pscustomobject]@{ Code = ''; Name = '番号のない庭' }) | Should Be '' }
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
  It '表紙を取った日時があれば、URL の ?v= に付ける（取り直すと URL が変わる）' {
    $c2 = @{ RJ01000001 = @{ title = 'x'; file = 'RJ01000001.jpg'; missing = $false; at = '2026-12-01T10:00:00' } }
    (@(Get-LibraryDtos $items $as $notes $c2))[0].cover | Should Be '/covers/RJ01000001.jpg?v=2026-12-01T10%3A00%3A00'
  }
  It 'あるかないか' { $d[0].exists | Should Be $true; $d[1].exists | Should Be $false }
  It '遊んだ記録がなければ 0・null・遊んでいない' {
    $d[0].playSeconds | Should Be 0; $d[0].playCount | Should Be 0; $d[0].lastPlayed | Should Be $null; $d[0].playing | Should Be $false
  }
  It '遊んだ記録と、数えている途中の分（遊んでいる最中）' {
    $n2 = @{ RJ01000001 = @{ mark = ''; memo = ''; exe = ''; playSeconds = 600; lastPlayed = '2026-12-01T22:00:00'; playCount = 2 }
             ('path:' + (Join-Path $g 'なくなった').ToLowerInvariant()) = @{ mark = ''; memo = ''; exe = ''; playSeconds = 30; lastPlayed = '2026-11-01T08:00:00'; playCount = 1 } }
    $sessions = @{}
    Add-PlaySession $sessions 'RJ01000001' (Join-Path $g '作品A') 100 ([datetime]'2026-12-07T20:00:00') ([datetime]'2026-12-07T20:00:00')
    $sessions['RJ01000001'].Pending = 90.7; $sessions['RJ01000001'].LastSeen = [datetime]'2026-12-07T20:01:30'
    $e = @(Get-LibraryDtos $items $as $n2 $covers $sessions)
    $e[0].playSeconds | Should Be 690
    $e[0].playCount | Should Be 3
    $e[0].lastPlayed | Should Be '2026-12-07T20:01:30'
    $e[0].playing | Should Be $true
    $e[1].playSeconds | Should Be 30; $e[1].playCount | Should Be 1; $e[1].lastPlayed | Should Be '2026-11-01T08:00:00'; $e[1].playing | Should Be $false
  }
}

Describe '名前を変えた・消したあと（目録と記録を直す）' {
  $g = 'C:\G'
  function Item([string]$name, [string]$code = '', [switch]$Archive) {
    $leaf = [IO.Path]::GetFileName($name)
    [pscustomobject]@{ Path = "$g\$name"; Name = $(if ($Archive) { [IO.Path]::GetFileNameWithoutExtension($leaf) } else { $leaf }); Code = $code
      Version = (Get-FolderVersion $name); IsArchive = [bool]$Archive; Size = [long]100; Modified = [datetime]'2026-11-01'; Saves = $null }
  }
  function NewCatalog { [pscustomobject]@{ ScannedAt = '2026-12-07T10:00:00'; MissingDirs = @(); Items = @($args) } }
  function Note([string]$mark = '', [string]$memo = '', [string]$exe = '', [long]$sec = 0, [int]$count = 0, [string]$last = '') {
    @{ mark = $mark; memo = $memo; exe = $exe; at = ''; playSeconds = $sec; lastPlayed = $last; playCount = $count }
  }
  $pk = { param([string]$name) 'path:' + "$g\$name".ToLowerInvariant() }

  Context 'Merge-LibraryNote' {
    It '移す先に記録がなければ、そのまま移す' {
      $n = @{ a = (Note 'playing' 'めも' 'Game.exe' 60 1 '2026-12-01T10:00:00') }
      Merge-LibraryNote $n 'a' 'b'
      $n.ContainsKey('a') | Should Be $false
      $n['b'].mark | Should Be 'playing'; $n['b'].memo | Should Be 'めも'; $n['b'].exe | Should Be 'Game.exe'; $n['b'].playSeconds | Should Be 60
    }
    It '両方にあれば、時間と回数は足し、最後に遊んだ日は新しいほう、印・exe は移す先を先に、メモは違えば「 / 」でつなぐ' {
      $n = @{ a = (Note 'dropped' '古いメモ' 'Old.exe' 60 1 '2026-12-05T10:00:00'); b = (Note 'playing' '新しいメモ' '' 600 2 '2026-12-01T10:00:00') }
      Merge-LibraryNote $n 'a' 'b'
      $n.ContainsKey('a') | Should Be $false
      $b = $n['b']
      $b.mark | Should Be 'playing'
      $b.exe | Should Be 'Old.exe'
      $b.memo | Should Be '新しいメモ / 古いメモ'
      $b.playSeconds | Should Be 660
      $b.playCount | Should Be 3
      $b.lastPlayed | Should Be '2026-12-05T10:00:00'
    }
    It '同じメモは 1 つにし、つないで 500 字を超えるときは移す先のメモだけにする' {
      $n = @{ a = (Note '' 'おなじ'); b = (Note '' 'おなじ') }
      Merge-LibraryNote $n 'a' 'b'
      $n['b'].memo | Should Be 'おなじ'
      $n = @{ a = (Note '' ('い' * 300)); b = (Note '' ('ろ' * 300)) }
      Merge-LibraryNote $n 'a' 'b'
      $n['b'].memo | Should Be ('ろ' * 300)
    }
    It '同じ鍵・移すものがないときは何もしない' {
      $n = @{ a = (Note 'later') }
      Merge-LibraryNote $n 'a' 'a'
      Merge-LibraryNote $n 'x' 'a'
      $n.Count | Should Be 1
      $n['a'].mark | Should Be 'later'
    }
  }

  Context 'Move-LibraryPaths（名前を変えた）' {
    It '番号のない作品の名前を変えると、パス・名前・版が新しくなり、記録も新しいパスの鍵へ移る' {
      $c = NewCatalog (Item '番号のない島 v1.0')
      $n = @{ (& $pk '番号のない島 v1.0') = (Note 'playing' 'めも' '' 120 1 '2026-12-01T10:00:00') }
      Move-LibraryPaths $c $n @(, @("$g\番号のない島 v1.0", "$g\番号のない島 v1.1")) | Should Be $true
      $c.Items[0].Path | Should Be "$g\番号のない島 v1.1"
      $c.Items[0].Name | Should Be '番号のない島 v1.1'
      $c.Items[0].Version | Should Be '1.1'
      $n.ContainsKey((& $pk '番号のない島 v1.0')) | Should Be $false
      $n[(& $pk '番号のない島 v1.1')].playSeconds | Should Be 120
    }
    It '名前に番号が入ると、番号を付け、記録を番号の鍵へ移す' {
      $c = NewCatalog (Item '番号のない作品A')
      $n = @{ (& $pk '番号のない作品A') = (Note 'cleared') }
      [void](Move-LibraryPaths $c $n @(, @("$g\番号のない作品A", "$g\RJ01000020 架空の作品A")))
      $c.Items[0].Code | Should Be 'RJ01000020'
      $n['RJ01000020'].mark | Should Be 'cleared'
      $n.Count | Should Be 1
    }
    It '名前を戻して番号が消えたら、記録をパスの鍵へ戻す（前に付いていた番号は名前から読んだもの）' {
      $c = NewCatalog (Item 'RJ01000020 架空の作品A' 'RJ01000020')
      $n = @{ RJ01000020 = (Note 'cleared') }
      [void](Move-LibraryPaths $c $n @(, @("$g\RJ01000020 架空の作品A", "$g\番号のない作品A")))
      $c.Items[0].Code | Should Be ''
      $n[(& $pk '番号のない作品A')].mark | Should Be 'cleared'
      $n.ContainsKey('RJ01000020') | Should Be $false
    }
    It '名前に番号がなくても、ブックマークで付いた番号（名前から読んだのではない番号）は保つ' {
      $c = NewCatalog (Item 'ブックマークで分かる村' 'RJ01000005')
      $n = @{ RJ01000005 = (Note 'later') }
      [void](Move-LibraryPaths $c $n @(, @("$g\ブックマークで分かる村", "$g\ブックマークで分かる村 v2.0")))
      $c.Items[0].Code | Should Be 'RJ01000005'
      $c.Items[0].Version | Should Be '2.0'
      $n['RJ01000005'].mark | Should Be 'later'
    }
    It '入れ子：外側の名前を変えると、中の作品のパスも直る（記録も移る）' {
      $c = NewCatalog (Item 'サークル\作品A') (Item 'サークル\作品B')
      $n = @{ (& $pk 'サークル\作品A') = (Note 'later') }
      [void](Move-LibraryPaths $c $n @(, @("$g\サークル", "$g\サークル（改名）")))
      $c.Items[0].Path | Should Be "$g\サークル（改名）\作品A"
      $c.Items[0].Name | Should Be '作品A'
      $c.Items[1].Path | Should Be "$g\サークル（改名）\作品B"
      $n[(& $pk 'サークル（改名）\作品A')].mark | Should Be 'later'
    }
    It '内側→外側の順に変えても（記録の順）、両方が当たる' {
      $c = NewCatalog (Item 'サークル\作品A')
      [void](Move-LibraryPaths $c @{} @(@("$g\サークル\作品A", "$g\サークル\作品A v1.0"), @("$g\サークル", "$g\サークル2")))
      $c.Items[0].Path | Should Be "$g\サークル2\作品A v1.0"
    }
    It 'アーカイブは拡張子を除いた名前にする。大文字小文字だけ違うパスも当たる' {
      $c = NewCatalog (Item '包みの話.zip' -Archive)
      [void](Move-LibraryPaths $c @{} @(, @("$g\包みの話.ZIP", "$g\RJ01000009 包みの話 v2.0.zip")))
      $c.Items[0].Name | Should Be 'RJ01000009 包みの話 v2.0'
      $c.Items[0].Code | Should Be 'RJ01000009'
      $c.Items[0].Version | Should Be '2.0'
    }
    It 'アーカイブから取り込んだフォルダへ移すと、アーカイブでなくなり、名前の版の「.1」を拡張子として削らない' {
      $dir = Join-Path $TestDrive 'RJ01000009 包みの話 v2.1'
      New-Item -ItemType Directory -Force $dir | Out-Null
      $zip = Join-Path $TestDrive 'RJ01000009 包みの話 v2.0.zip'
      $it = [pscustomobject]@{ Path = $zip; Name = 'RJ01000009 包みの話 v2.0'; Code = 'RJ01000009'; Version = '2.0'; IsArchive = $true; Size = [long]1; Modified = [datetime]'2026-11-01'; Saves = $null }
      $c = [pscustomobject]@{ ScannedAt = ''; MissingDirs = @(); Items = @($it) }
      Move-LibraryPaths $c @{} @(, @($zip, $dir)) | Should Be $true
      $c.Items[0].IsArchive | Should Be $false
      $c.Items[0].Name | Should Be 'RJ01000009 包みの話 v2.1'
      $c.Items[0].Version | Should Be '2.1'
    }
    It '似た名前のほかのフォルダ（先頭だけ同じ）は動かさない。当たるものがなければ偽' {
      $c = NewCatalog (Item '作品 2')
      Move-LibraryPaths $c @{} @(, @("$g\作品", "$g\作品X")) | Should Be $false
      $c.Items[0].Path | Should Be "$g\作品 2"
    }
    It '同じ鍵の作品がまだ目録にあるときは、記録を動かさない' {
      $c = NewCatalog (Item '架空の冒険 v1.0 [RJ01000030]' 'RJ01000030') (Item '架空の冒険 v1.1 [RJ01000030]' 'RJ01000030')
      $n = @{ RJ01000030 = (Note 'playing') }
      [void](Move-LibraryPaths $c $n @(, @("$g\架空の冒険 v1.0 [RJ01000030]", "$g\別の名前 v1.0")))
      $n['RJ01000030'].mark | Should Be 'playing'
      $n.Count | Should Be 1
    }
  }

  Context 'Remove-LibraryPaths（重なった作品を消した）' {
    It '消したものを目録から外し、番号のない作品の記録は残すほうへまとめる' {
      $c = NewCatalog (Item '番号のない塔 v1.0') (Item '番号のない塔 v1.1')
      $n = @{ (& $pk '番号のない塔 v1.0') = (Note 'playing' '' '' 3600 4 '2026-12-02T10:00:00'); (& $pk '番号のない塔 v1.1') = (Note '' '' '' 60 1 '2026-12-06T10:00:00') }
      Remove-LibraryPaths $c $n @(, @("$g\番号のない塔 v1.0", "$g\番号のない塔 v1.1")) | Should Be $true
      @($c.Items).Count | Should Be 1
      $c.Items[0].Name | Should Be '番号のない塔 v1.1'
      $n.ContainsKey((& $pk '番号のない塔 v1.0')) | Should Be $false
      $k = $n[(& $pk '番号のない塔 v1.1')]
      $k.mark | Should Be 'playing'; $k.playSeconds | Should Be 3660; $k.playCount | Should Be 5; $k.lastPlayed | Should Be '2026-12-06T10:00:00'
    }
    It '同じ番号の版違いを消したときは、番号の記録はそのまま' {
      $c = NewCatalog (Item '架空の冒険 v1.0 [RJ01000030]' 'RJ01000030') (Item '架空の冒険 v1.1 [RJ01000030]' 'RJ01000030')
      $n = @{ RJ01000030 = (Note 'playing' '' '' 100 1) }
      [void](Remove-LibraryPaths $c $n @(, @("$g\架空の冒険 v1.0 [RJ01000030]", "$g\架空の冒険 v1.1 [RJ01000030]")))
      @($c.Items).Count | Should Be 1
      $n['RJ01000030'].playSeconds | Should Be 100
      $n.Count | Should Be 1
    }
    It '残すほうが目録にないときは、残すほうのパス（名前に番号があれば番号）の鍵へまとめる' {
      $c = NewCatalog (Item '古い名前')
      $n = @{ (& $pk '古い名前') = (Note 'later') }
      [void](Remove-LibraryPaths $c $n @(, @("$g\古い名前", "$g\RJ01000040 新しい名前")))
      @($c.Items).Count | Should Be 0
      $n['RJ01000040'].mark | Should Be 'later'
    }
    It '中の作品ごと消えたものも外す。当たるものがなければ偽' {
      $c = NewCatalog (Item 'まとめ\作品A') (Item '残る作品')
      Remove-LibraryPaths $c @{} @(, @("$g\まとめ", "$g\残る作品")) | Should Be $true
      @($c.Items | ForEach-Object Name) -join '|' | Should Be '残る作品'
      Remove-LibraryPaths $c @{} @(, @("$g\ない", "$g\残る作品")) | Should Be $false
    }
  }
}

Describe 'Remove-LibraryGone（所持チェックの外で消した作品）' {
  $g = Join-Path $TestDrive 'gone-games'
  New-TextFile (Join-Path $g '[RJ01000001] 残っている作品\Game.exe')
  New-TextFile (Join-Path $g '[RJ01000002] 包み.zip')
  $offline = Join-Path $TestDrive 'unplugged'
  function Row([string]$path) { [pscustomobject]@{ Path = $path; Name = [IO.Path]::GetFileName($path); Code = ''; Version = ''; IsArchive = $false; Size = [long]1; Modified = [datetime]'2026-11-01'; Saves = $null } }

  It 'ゲームフォルダは開けるのに見つからない作品だけ外し、外した数を返す' {
    $cat = [pscustomobject]@{ ScannedAt = '2026-12-07T10:00:00'; MissingDirs = @(); Items = @(
        (Row (Join-Path $g '[RJ01000001] 残っている作品')), (Row (Join-Path $g '[RJ01000002] 包み.zip')),
        (Row (Join-Path $g '消した作品')), (Row (Join-Path $g 'サークル\二重\二重')) ) }
    Remove-LibraryGone $cat @($g) | Should Be 2
    @($cat.Items).Count | Should Be 2
    @($cat.Items | Where-Object { $_.Path -like '*消した作品' }).Count | Should Be 0
  }
  It 'ゲームフォルダごと見つからないとき・ゲームフォルダの外のものは外さない' {
    $cat = [pscustomobject]@{ ScannedAt = $null; MissingDirs = @(); Items = @((Row (Join-Path $offline '抜いたUSBの作品')), (Row (Join-Path $TestDrive 'よそ\作品'))) }
    Remove-LibraryGone $cat @($g, $offline) | Should Be 0
    @($cat.Items).Count | Should Be 2
  }
  It 'ゲームフォルダが 1 つも開けないときは何もしない' {
    $cat = [pscustomobject]@{ ScannedAt = $null; MissingDirs = @(); Items = @((Row (Join-Path $offline 'x'))) }
    Remove-LibraryGone $cat @($offline) | Should Be 0
    @($cat.Items).Count | Should Be 1
  }
}