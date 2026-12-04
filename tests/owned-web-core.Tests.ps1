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

Describe 'Get-WebContentType' {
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
