# Web の画面のための判定（owned-web-core.ps1）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-core.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-rename.ps1')
. (Join-Path $root 'owned-updates.ps1')
. (Join-Path $root 'owned-web-core.ps1')

function New-Row([string]$Latest = 'v1.10', [string]$Name = '架空の冒険2 v1.02') {
  [pscustomobject]@{
    Code = 'RJ01000001'; Path = "Z:\ゲーム\$Name"; Name = $Name; IsArchive = $false; Extension = ''
    FolderVer = 'v1.02'; LocalVer = 'v1.02'; Latest = $Latest; Url = 'https://example.invalid/t'; Title = '架空の冒険2'; Fixed = $false
  }
}

Describe 'New-WebToken' {
  It '64 文字の 16 進で、毎回違う' {
    $a = New-WebToken; $b = New-WebToken
    $a | Should Match '^[0-9a-f]{64}$'
    $a | Should Not Be $b
  }
}

Describe 'Test-WebRequest' {
  $t = 'abc123'
  It '画面からの API は Host・Origin・合言葉がそろえば通す' {
    (Test-WebRequest '127.0.0.1:8731' 'http://127.0.0.1:8731' $t '/api/state' 'GET' 8731 $t).Ok | Should Be $true
  }
  It 'Origin がない API（同じページからの GET）も合言葉があれば通す' {
    (Test-WebRequest '127.0.0.1:8731' '' $t '/api/state' 'GET' 8731 $t).Ok | Should Be $true
  }
  It 'Host が違えば 403（DNS rebinding）' {
    (Test-WebRequest 'evil.example:8731' '' $t '/api/state' 'GET' 8731 $t).Status | Should Be 403
  }
  It 'localhost の Host も断る' {
    (Test-WebRequest 'localhost:8731' '' $t '/' 'GET' 8731 $t).Ok | Should Be $false
  }
  It '合言葉がない・違う API は 403' {
    (Test-WebRequest '127.0.0.1:8731' 'http://127.0.0.1:8731' 'zzz' '/api/state' 'GET' 8731 $t).Status | Should Be 403
    (Test-WebRequest '127.0.0.1:8731' 'http://127.0.0.1:8731' '' '/api/state' 'GET' 8731 $t).Status | Should Be 403
  }
  It 'ほかのサイトの Origin の API は 403' {
    (Test-WebRequest '127.0.0.1:8731' 'https://www.anime-sharing.com' $t '/api/state' 'GET' 8731 $t).Status | Should Be 403
  }
  It 'AS からの結果は Origin を見ず合言葉で通す' {
    (Test-WebRequest '127.0.0.1:8731' 'https://www.anime-sharing.com' $t '/api/as-results' 'POST' 8731 $t).Ok | Should Be $true
    (Test-WebRequest '127.0.0.1:8731' 'https://www.anime-sharing.com' 'old' '/api/as-results' 'POST' 8731 $t).Status | Should Be 403
  }
  It '静的ファイルは合言葉なしで通す（GET だけ）' {
    (Test-WebRequest '127.0.0.1:8731' '' '' '/app.css' 'GET' 8731 $t).Ok | Should Be $true
    (Test-WebRequest '127.0.0.1:8731' '' '' '/app.css' 'POST' 8731 $t).Ok | Should Be $false
  }
}

Describe 'Resolve-WebFile' {
  $web = Join-Path $TestDrive 'web'
  New-Item -ItemType Directory -Force (Join-Path $web 'lib') | Out-Null
  Set-Content (Join-Path $web 'index.html') '<html></html>'
  Set-Content (Join-Path $web 'lib\format.js') 'export {}'
  Set-Content (Join-Path $TestDrive 'secret.txt') 'x'
  It '/ は index.html' { Resolve-WebFile $web '/' | Should Be (Join-Path $web 'index.html') }
  It 'サブフォルダのファイル' { Resolve-WebFile $web '/lib/format.js' | Should Be (Join-Path $web 'lib\format.js') }
  It '.. で外に出られない' { Resolve-WebFile $web '/../secret.txt' | Should Be $null }
  It '%2e%2e でも外に出られない' { Resolve-WebFile $web '/%2e%2e/secret.txt' | Should Be $null }
  It '\ を使っても外に出られない' { Resolve-WebFile $web '/..%5Csecret.txt' | Should Be $null }
  It 'ないファイルは $null' { Resolve-WebFile $web '/nope.js' | Should Be $null }
  It 'フォルダは $null' { Resolve-WebFile $web '/lib' | Should Be $null }
}

Describe 'Resolve-CoverFile（表紙の画像）' {
  $covers = Join-Path $TestDrive 'covers'
  New-Item -ItemType Directory -Force $covers | Out-Null
  Set-Content (Join-Path $covers 'RJ01000001.jpg') 'x'
  Set-Content (Join-Path $covers 'index.json') '{}'
  Set-Content (Join-Path $TestDrive 'RJ01000002.jpg') 'x'
  It 'RJ番号.jpg はそのファイル' { Resolve-CoverFile $covers '/covers/RJ01000001.jpg' | Should Be (Join-Path $covers 'RJ01000001.jpg') }
  It 'ないものは $null' { Resolve-CoverFile $covers '/covers/RJ01000009.jpg' | Should Be $null }
  It 'お店の番号の名前（Steam_1234560.jpg など）も出す' {
    Set-Content (Join-Path $covers 'Steam_1234560.jpg') 'x'
    Set-Content (Join-Path $covers 'FANZA_d_000001.png') 'x'
    Resolve-CoverFile $covers '/covers/Steam_1234560.jpg' | Should Be (Join-Path $covers 'Steam_1234560.jpg')
    Resolve-CoverFile $covers '/covers/FANZA_d_000001.png' | Should Be (Join-Path $covers 'FANZA_d_000001.png')
    Resolve-CoverFile $covers '/covers/Steam_x.jpg' | Should Be $null
  }
  It '番号の形でない名前は $null（index.json も出さない）' { Resolve-CoverFile $covers '/covers/index.json' | Should Be $null }
  It '外に出られない' {
    Resolve-CoverFile $covers '/covers/../RJ01000002.jpg' | Should Be $null
    Resolve-CoverFile $covers '/covers/%2e%2e%5cRJ01000002.jpg' | Should Be $null
  }
  It '/covers/ 以外は $null' { Resolve-CoverFile $covers '/RJ01000001.jpg' | Should Be $null }
}

Describe 'Get-WebContentType' {
  It '画像（表紙）' {
    Get-WebContentType 'a.jpg' | Should Be 'image/jpeg'
    Get-WebContentType 'a.webp' | Should Be 'image/webp'
  }
  It '拡張子ごと' {
    Get-WebContentType 'a.html' | Should Be 'text/html; charset=utf-8'
    Get-WebContentType 'a.js' | Should Be 'text/javascript; charset=utf-8'
    Get-WebContentType 'a.css' | Should Be 'text/css; charset=utf-8'
    Get-WebContentType 'a.svg' | Should Be 'image/svg+xml'
    Get-WebContentType 'a.bin' | Should Be 'application/octet-stream'
  }
}

Describe 'Test-PathUnderDirs' {
  It '中なら true・大文字小文字は区別しない' { Test-PathUnderDirs 'z:\GAME\架空の冒険2' @('Z:\game') | Should Be $true }
  It 'ゲームフォルダそのものは false（中だけ）' { Test-PathUnderDirs 'Z:\game' @('Z:\game') | Should Be $false }
  It '名前が前方一致するだけの別フォルダは false' { Test-PathUnderDirs 'Z:\game2\x' @('Z:\game') | Should Be $false }
  It '.. で外に出るものは false' { Test-PathUnderDirs 'Z:\game\..\other' @('Z:\game') | Should Be $false }
  It '空のパスは false' { Test-PathUnderDirs '' @('Z:\game') | Should Be $false }
}

Describe 'Read-WebState / Save-WebState' {
  It 'ないときは空の形' {
    $s = Read-WebState (Join-Path $TestDrive 'none.json')
    @($s.Rows).Count | Should Be 0
    @($s.Owned).Count | Should Be 0
    $s.ReceivedAt | Should Be $null
  }
  It '保存して読み戻せる（日本語のパス・行が 1 つ）' {
    $p = Join-Path $TestDrive 'state.json'
    $s = Read-WebState $p
    $s.Head = @('作品コード', '種類')
    $s.Rows = @(, @('RJ01000001', 'スレッド'))
    $s.Owned = @([pscustomobject]@{ Code = 'RJ01000001'; Path = 'Z:\ゲーム\架空の冒険2 v1.02'; Name = '架空の冒険2 v1.02'; Version = 'v1.02' })
    $s.ReceivedAt = '2026-12-02T21:10:00'
    Save-WebState $p $s
    $r = Read-WebState $p
    $r.Owned[0].Path | Should Be 'Z:\ゲーム\架空の冒険2 v1.02'
    @($r.Rows).Count | Should Be 1
    @($r.Rows[0]).Count | Should Be 2
    $r.Rows[0][1] | Should Be 'スレッド'
    $r.ReceivedAt | Should Be '2026-12-02T21:10:00'
  }
  It '壊れていれば横に残して空の形' {
    $d = Join-Path $TestDrive 'broken'; New-Item -ItemType Directory $d | Out-Null
    $p = Join-Path $d 'as-results.json'
    Set-Content -LiteralPath $p 'not json'
    $r = Read-WebState $p
    @($r.Rows).Count | Should Be 0
    @(Get-ChildItem $d -Filter 'as-results.broken-*').Count | Should Be 1
  }
}

Describe 'AS の途中結果のまとめ書き（Save-ASPending）' {
  function New-PendingFile([string]$Name) {
    $p = Join-Path $TestDrive $Name
    $s = New-WebState
    $s.Head = @('作品コード'); $s.Rows = @(, @('RJ01000001')); $s.ReceivedAt = '2026-12-01T10:00:00'
    $s.Owned = @([pscustomobject]@{ Code = 'RJ01000001'; Path = 'C:\g\a'; Name = 'a'; Version = 'v1' })
    Save-WebState $p $s
    $script:ASPending = $null
    return $p
  }

  It '時間がたつ前は書かない。読む側（Read-WebStateNow）には新しい結果が見える' {
    $p = New-PendingFile 'wait.json'
    $script:ASSavedAt = Get-Date
    Set-ASPending @('作品コード') @(@('RJ01000002'), @('RJ01000003')) '2026-12-01T10:05:00'
    Save-ASPending $p | Should Be $false
    @((Read-WebState $p).Rows).Count | Should Be 1
    $now = Read-WebStateNow $p
    @($now.Rows).Count | Should Be 2
    $now.Rows[1][0] | Should Be 'RJ01000003'
    $now.ReceivedAt | Should Be '2026-12-01T10:05:00'
    @($now.Owned).Count | Should Be 1
  }
  It '時間がたてば書き、書いたら途中結果を消す（ほかの項目はファイルのまま）' {
    $p = New-PendingFile 'due.json'
    $script:ASSavedAt = (Get-Date).AddSeconds(-$script:ASSaveSeconds - 1)
    Set-ASPending @('作品コード') @(, @('RJ01000002')) '2026-12-01T10:05:00'
    Save-ASPending $p | Should Be $true
    $script:ASPending | Should Be $null
    $r = Read-WebState $p
    @($r.Rows).Count | Should Be 1
    $r.Rows[0][0] | Should Be 'RJ01000002'
    $r.ReceivedAt | Should Be '2026-12-01T10:05:00'
    $r.Owned[0].Path | Should Be 'C:\g\a'
  }
  It '-Force なら時間を待たずに書く。途中結果がなければ何もしない' {
    $p = New-PendingFile 'force.json'
    Save-ASPending $p -Force | Should Be $false
    $script:ASSavedAt = Get-Date
    Set-ASPending @('作品コード') @(, @('RJ01000002')) '2026-12-01T10:05:00'
    Save-ASPending $p -Force | Should Be $true
    (Read-WebState $p).Rows[0][0] | Should Be 'RJ01000002'
  }
  It '書けないときは途中結果を残して例外を投げ、あとで書ける' {
    $p = New-PendingFile 'locked.json'
    Set-ASPending @('作品コード') @(, @('RJ01000002')) '2026-12-01T10:05:00'
    # 読めるが「消してよい」の許可なしで開いている（ウイルス対策ソフトなどと同じ）
    $fs = [IO.File]::Open($p, 'Open', 'Read', 'ReadWrite')
    try {
      $threw = $false
      try { Save-ASPending $p -Force } catch { $threw = $true }
      $threw | Should Be $true
    } finally { $fs.Dispose() }
    $script:ASPending | Should Not Be $null
    Save-ASPending $p | Should Be $false   # すぐには試し直さない（次は ASSaveSeconds 後）
    Save-ASPending $p -Force | Should Be $true
    (Read-WebState $p).Rows[0][0] | Should Be 'RJ01000002'
  }
}

Describe 'Get-ASInfo（読んだ AS の結果の使い回し）' {
  $head = @('作品コード', '種類', '見つけ方', '最新', 'バージョン', 'URL')
  function New-ASFile([string]$Name, $Rows, [string]$At = '2026-12-01T10:00:00') {
    $p = Join-Path $TestDrive $Name
    $s = New-WebState
    $s.Head = $head; $s.Rows = $Rows; $s.ReceivedAt = $At
    Save-WebState $p $s
    $script:ASPending = $null
    return $p
  }
  $r1 = @(, @('RJ01000001', 'スレッド', 'コード', '★', 'v1.0', 'https://example.invalid/1'))
  $r2 = @(@('RJ01000001', 'スレッド', 'コード', '★', 'v1.0', 'https://example.invalid/1'), @('RJ01000002', 'なし', '', '', '', ''))

  It '同じファイルを読み直しても、前に読んだものを返す' {
    $p = New-ASFile 'same.json' $r1
    $a = Get-ASInfo (Read-WebStateNow $p)
    $b = Get-ASInfo (Read-WebStateNow $p)
    $a['RJ01000001'].Version | Should Be 'v1.0'
    [object]::ReferenceEquals($a, $b) | Should Be $true
  }
  It 'ファイルが書き換わったら読み直す' {
    $p = New-ASFile 'changed.json' $r1
    $a = Get-ASInfo (Read-WebStateNow $p)
    [void](New-ASFile 'changed.json' $r2 '2026-12-01T10:05:00')
    $b = Get-ASInfo (Read-WebStateNow $p)
    [object]::ReferenceEquals($a, $b) | Should Be $false
    $b['RJ01000002'].Kind | Should Be 'なし'
  }
  It 'メモリの途中結果があればそれを読み、置き直すたびに読み直す' {
    $p = New-ASFile 'pending.json' $r1
    Set-ASPending $head $r2 '2026-12-01T10:05:00'
    $a = Get-ASInfo (Read-WebStateNow $p)
    $a.Count | Should Be 2
    [object]::ReferenceEquals((Get-ASInfo (Read-WebStateNow $p)), $a) | Should Be $true
    Set-ASPending $head $r1 '2026-12-01T10:05:00'
    (Get-ASInfo (Read-WebStateNow $p)).Count | Should Be 1
    $script:ASPending = $null
  }
  It 'Set-ASInfoCache で覚えたものは、同じ途中結果なら読み直さずに返す' {
    $p = New-ASFile 'seed.json' $r1
    Set-ASPending $head $r2 '2026-12-01T10:06:00'
    $seed = @{ 'RJ09999999' = 'しるし' }
    Set-ASInfoCache $seed
    [object]::ReferenceEquals((Get-ASInfo (Read-WebStateNow $p)), $seed) | Should Be $true
    $script:ASPending = $null
  }
  It '気になるの結果（-Wish）は別に覚える' {
    $p = Join-Path $TestDrive 'wish.json'
    $s = New-WebState
    $s.Head = $head; $s.Rows = $r1; $s.ReceivedAt = '2026-12-01T10:00:00'
    $s.WishHead = $head; $s.WishRows = $r2; $s.WishReceivedAt = '2026-12-01T11:00:00'
    Save-WebState $p $s
    $script:ASPending = $null
    $st = Read-WebStateNow $p
    (Get-ASInfo $st).Count | Should Be 1
    (Get-ASInfo $st -Wish).Count | Should Be 2
    (Get-ASInfo $st).Count | Should Be 1
  }
  It 'ファイルがないときは覚えない（毎回読む）' {
    $st = New-WebState
    $st.Head = $head; $st.Rows = $r1
    $a = Get-ASInfo $st
    [object]::ReferenceEquals($a, (Get-ASInfo $st)) | Should Be $false
  }
}

Describe 'ConvertTo-UpdateDto' {
  It '提案の版は v つきの形' { (ConvertTo-UpdateDto (New-Row -Latest '1.10')).suggested | Should Be 'v1.10' }
  It '日付の版の / は - に' { (ConvertTo-UpdateDto (New-Row -Latest '2026/11/20')).suggested | Should Be 'v2026-11-20' }
  It '項目がそろう' {
    $d = ConvertTo-UpdateDto (New-Row)
    $d.code | Should Be 'RJ01000001'
    $d.title | Should Be '架空の冒険2'
    $d.localVer | Should Be 'v1.02'
    $d.latest | Should Be 'v1.10'
    $d.fixed | Should Be $false
    $d.isArchive | Should Be $false
  }
}

Describe 'ConvertTo-UpdateDto のスレッドの URL' {
  It 'https 以外の URL は渡さない（javascript: など）' {
    $r = New-Row; $r.Url = 'javascript:alert(1)'
    (ConvertTo-UpdateDto $r).url | Should Be ''
    $r.Url = 'https://www.anime-sharing.com/threads/x.1/'
    (ConvertTo-UpdateDto $r).url | Should Be 'https://www.anime-sharing.com/threads/x.1/'
  }
}

Describe '要求の値を型どおりに読む' {
  It '整数：JSON の整数と数字だけの文字は読む' {
    ConvertTo-StrictInt ('{"v":3}' | ConvertFrom-Json).v 'v' | Should Be 3
    ConvertTo-StrictInt '12' 'v' | Should Be 12
  }
  It '整数：ない・小数・数字でない・真偽は断る（0 にしない）' {
    { ConvertTo-StrictInt $null 'step' } | Should Throw 'step'
    { ConvertTo-StrictInt 1.5 'step' } | Should Throw 'step'
    { ConvertTo-StrictInt 'abc' 'step' } | Should Throw 'step'
    { ConvertTo-StrictInt $true 'step' } | Should Throw 'step'
  }
  It '整数の並び：ないときは空、1 つでも整数でなければ断る（@(0) にしない）' {
    $none = ConvertTo-StrictIntList $null 'ids'
    $none.Count | Should Be 0
    ,$none | Should BeOfType [int[]]
    (ConvertTo-StrictIntList ('{"v":[0,2]}' | ConvertFrom-Json).v 'ids') -join ',' | Should Be '0,2'
    { ConvertTo-StrictIntList @(1, 'x') 'ids' } | Should Throw 'ids'
    { ConvertTo-StrictIntList @($null) 'ids' } | Should Throw 'ids'
  }
  It '真偽：JSON の true・false だけ読み、文字の "false" を真にしない' {
    ConvertTo-StrictBool ('{"v":false}' | ConvertFrom-Json).v 'same' | Should Be $false
    ConvertTo-StrictBool $true 'same' | Should Be $true
    { ConvertTo-StrictBool 'false' 'same' } | Should Throw 'same'
    { ConvertTo-StrictBool $null 'same' } | Should Throw 'same'
    ConvertTo-StrictBool $null 'reuse' -Default $false | Should Be $false
  }
}

Describe 'Test-UserError（利用者向けの文言か、バグか）' {
  It 'throw の文言は利用者向け' {
    try { throw 'その作品は見つかりません' } catch { Test-UserError $_ | Should Be $true }
    $n = '架空'; try { throw "「$n」は見つかりません" } catch { Test-UserError $_ | Should Be $true }
  }
  It 'null のメソッド・型の変換・コマンドの失敗はバグ（500 と記録）' {
    try { $x = $null; $x.Foo() } catch { Test-UserError $_ | Should Be $false }
    try { [void][int]'abc' } catch { Test-UserError $_ | Should Be $false }
    try { Get-Item -LiteralPath (Join-Path $TestDrive 'nope') -ErrorAction Stop } catch { Test-UserError $_ | Should Be $false }
  }
}

Describe 'Write-OwnedLog' {
  It '日時を付けて足し、大きくなったら .1 に回す' {
    $d = Join-Path $TestDrive 'log'
    New-Item -ItemType Directory -Force $d | Out-Null
    Write-OwnedLog $d '1 回目' -MaxBytes 200
    Write-OwnedLog $d '2 回目' -MaxBytes 200
    $log = Join-Path $d 'owned-web-error.log'
    (Get-Content -LiteralPath $log -Raw -Encoding UTF8) | Should Match '(?s)^\d{4}-\d{2}-\d{2}T[\d:]+  1 回目.*2 回目'
    Write-OwnedLog $d ('x' * 300) -MaxBytes 200
    Write-OwnedLog $d '回したあと' -MaxBytes 200
    (Get-Content -LiteralPath (Join-Path $d 'owned-web-error.1.log') -Raw -Encoding UTF8) | Should Match 'x{300}'
    (Get-Content -LiteralPath $log -Raw -Encoding UTF8) | Should Match '回したあと'
    (Get-Content -LiteralPath $log -Raw -Encoding UTF8) | Should Not Match '1 回目'
  }
  It '書けなくても例外にしない（記録のせいで画面の操作を失敗させない）' {
    { Write-OwnedLog (Join-Path $TestDrive 'no\such\dir:bad') 'x' } | Should Not Throw
  }
}

Describe 'Format-ErrorDetail' {
  It '例外の種類・文言・スクリプトの場所' {
    try { $x = $null; $x.Foo() } catch { $d = Format-ErrorDetail $_ }
    $d | Should Match 'RuntimeException'
    $d | Should Match 'null'
    $d | Should Match 'owned-web-core\.Tests\.ps1'
  }
}

Describe 'Update-IdleClock（スリープから戻ったとき）' {
  $t0 = [datetime]'2026-12-04T10:00:00'
  It 'ふつうは合図の時刻をそのまま返す' {
    Update-IdleClock $t0 $t0.AddSeconds(100) $t0.AddSeconds(100.2) | Should Be $t0
  }
  It 'ループの間が大きく空いた（スリープ・休止から戻った）ら、今を合図の時刻にする' {
    $now = $t0.AddHours(2)
    Update-IdleClock $t0 $t0.AddSeconds(100) $now | Should Be $now
  }
  It '空きの基準は変えられる' {
    Update-IdleClock $t0 $t0 $t0.AddSeconds(20) -GapSeconds 10 | Should Be $t0.AddSeconds(20)
  }
}

Describe 'Test-NotModified（表紙の 304）' {
  $mod = [datetime]::SpecifyKind((Get-Date '2026-12-07T03:04:05.678'), 'Utc')
  It '同じ秒なら変わっていない' { Test-NotModified 'Mon, 07 Dec 2026 03:04:05 GMT' $mod | Should Be $true }
  It 'あとの日時でも変わっていない' { Test-NotModified 'Mon, 07 Dec 2026 04:00:00 GMT' $mod | Should Be $true }
  It '前の日時なら変わった' { Test-NotModified 'Mon, 07 Dec 2026 03:04:04 GMT' $mod | Should Be $false }
  It 'ない・読めないときは全部返す' {
    Test-NotModified '' $mod | Should Be $false
    Test-NotModified 'きのう' $mod | Should Be $false
  }
}
