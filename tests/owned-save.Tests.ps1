# 所持チェックの「保存」まわり（壊さずに書く・読めなかったファイルを残す）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-save.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-rename.ps1')
. (Join-Path $root 'owned-identify.ps1')

Describe 'Write-TextFileSafely' {
  It '無いファイルを作る（UTF-8・BOM なし）' {
    $p = Join-Path $TestDrive 'new.json'
    Write-TextFileSafely $p '{"a":"あ"}'
    [IO.File]::ReadAllText($p) | Should BeExactly '{"a":"あ"}'
    $bytes = [IO.File]::ReadAllBytes($p)
    $bytes[0] | Should Not Be 0xEF
    Test-Path -LiteralPath "$p.tmp" | Should Be $false
  }
  It 'あるファイルを差し替え、一時ファイルを残さない' {
    $p = Join-Path $TestDrive 'old.json'
    [IO.File]::WriteAllText($p, 'old')
    Write-TextFileSafely $p 'new'
    [IO.File]::ReadAllText($p) | Should BeExactly 'new'
    Test-Path -LiteralPath "$p.tmp" | Should Be $false
  }
  It '書けないときは例外を投げ、元のファイルはそのまま' {
    $p = Join-Path $TestDrive 'locked.json'
    [IO.File]::WriteAllText($p, 'keep')
    $fs = [IO.File]::Open($p, 'Open', 'Read', 'None')
    try {
      $threw = $false
      try { Write-TextFileSafely $p 'new' } catch { $threw = $true }
      $threw | Should Be $true
    } finally { $fs.Dispose() }
    [IO.File]::ReadAllText($p) | Should BeExactly 'keep'
    Test-Path -LiteralPath "$p.tmp" | Should Be $false
  }
  It '書き込み先のフォルダが無いときも例外を投げる（待っても直らないので、やり直さずにすぐ）' {
    $p = Join-Path $TestDrive 'no-such-dir\x.json'
    $threw = $false
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try { Write-TextFileSafely $p 'x' } catch { $threw = $true }
    $sw.Stop()
    $threw | Should Be $true
    $sw.ElapsedMilliseconds -lt 1000 | Should Be $true
  }
  It 'ほかが一瞬開いていても、離されたら書ける（ウイルス対策ソフトなどとぶつかったとき）' {
    $p = Join-Path $TestDrive 'busy.json'
    [IO.File]::WriteAllText($p, 'old')
    # 「消してよい」の許可なしで開いておき、別の流れで 400ms 後に閉じる
    $fs = [IO.File]::Open($p, 'Open', 'Read', 'ReadWrite')
    $ps = [powershell]::Create().AddScript({ param($f) Start-Sleep -Milliseconds 400; $f.Dispose() }).AddArgument($fs)
    $h = $ps.BeginInvoke()
    try {
      Write-TextFileSafely $p 'new'
    } finally { $ps.EndInvoke($h); $ps.Dispose(); $fs.Dispose() }
    [IO.File]::ReadAllText($p) | Should BeExactly 'new'
    Test-Path -LiteralPath "$p.tmp" | Should Be $false
  }
  It 'ほかが開いたまま離さなければ、何回かやり直したあと例外を投げ、元のファイルはそのまま' {
    $p = Join-Path $TestDrive 'busy2.json'
    [IO.File]::WriteAllText($p, 'keep')
    $fs = [IO.File]::Open($p, 'Open', 'Read', 'ReadWrite')
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try {
      $threw = $false
      try { Write-TextFileSafely $p 'new' } catch { $threw = $true }
    } finally { $fs.Dispose() }
    $sw.Stop()
    $threw | Should Be $true
    $sw.ElapsedMilliseconds -ge 2000 | Should Be $true
    [IO.File]::ReadAllText($p) | Should BeExactly 'keep'
    Test-Path -LiteralPath "$p.tmp" | Should Be $false
  }
}

Describe 'Save-OwnedLinks は壊さずに書く' {
  It '保存したものを読み戻せる（前の中身は残らない）' {
    $p = Join-Path $TestDrive 'links.json'
    Save-OwnedLinks $p @{ Same = @{ 'RJ01000001' = 'C:\g\a' }; Diff = @{ 'RJ01000002' = @('C:\g\b') } }
    Save-OwnedLinks $p @{ Same = @{ 'RJ01000003' = 'C:\g\c' }; Diff = @{} }
    $r = Read-OwnedLinks $p
    $r.Same['RJ01000003'] | Should Be 'C:\g\c'
    $r.Same.ContainsKey('RJ01000001') | Should Be $false
    $r.Diff.Count | Should Be 0
    Test-Path -LiteralPath "$p.tmp" | Should Be $false
  }
}

Describe 'Save-BrokenCopy' {
  It '中身をそのまま <名前>.broken-<日時>.<拡張子> に写し、元は残す' {
    $p = Join-Path $TestDrive 'owned-links.json'
    [IO.File]::WriteAllText($p, '{ 壊れた')
    $kept = Save-BrokenCopy $p
    (Split-Path -Leaf $kept) | Should Match '^owned-links\.broken-\d{8}-\d{6}-\d{3}\.json$'
    [IO.File]::ReadAllText($kept) | Should BeExactly '{ 壊れた'
    Test-Path -LiteralPath $p | Should Be $true
  }
  It '元のファイルが無ければ $null' {
    Save-BrokenCopy (Join-Path $TestDrive 'none.json') | Should Be $null
  }
  It '壊れた owned-links.json は、横に写しを残して空として読む（照らし合わせなどが止まらない）' {
    $d = Join-Path $TestDrive 'bad-links'
    New-Item -ItemType Directory -Force $d | Out-Null
    $p = Join-Path $d 'owned-links.json'
    [IO.File]::WriteAllText($p, '{ 壊れた')
    $r = Read-OwnedLinks $p 3>$null
    $r.Same.Count | Should Be 0
    $r.Diff.Count | Should Be 0
    $kept = @(Get-ChildItem -LiteralPath $d -Filter 'owned-links.broken-*.json')
    $kept.Count | Should Be 1
    [IO.File]::ReadAllText($kept[0].FullName) | Should BeExactly '{ 壊れた'
  }
  It '壊れた owned-links.json を書き換えても、写しは残る（次の保存で失われない）' {
    $d = Join-Path $TestDrive 'bad-links2'
    New-Item -ItemType Directory -Force $d | Out-Null
    $p = Join-Path $d 'owned-links.json'
    [IO.File]::WriteAllText($p, '{ 壊れた')
    [void](Update-OwnedLinks $p { param($L) $L.Same['RJ01000009'] = 'C:\g\i' } 3>$null)
    (Read-OwnedLinks $p).Same['RJ01000009'] | Should Be 'C:\g\i'
    @(Get-ChildItem -LiteralPath $d -Filter 'owned-links.broken-*.json').Count | Should Be 1
  }
  It '壊れた検索の記録も、写しを残して空として読む（前は黙って空になり、次の保存で全部消えていた）' {
    $d = Join-Path $TestDrive 'bad-cache'
    New-Item -ItemType Directory -Force $d | Out-Null
    $p = Join-Path $d 'dlsite-search-cache.json'
    [IO.File]::WriteAllText($p, '{ 壊れた')
    (Read-SearchCache $p 3>$null).Count | Should Be 0
    @(Get-ChildItem -LiteralPath $d -Filter 'dlsite-search-cache.broken-*.json').Count | Should Be 1
  }
}

Describe 'Get-BrokenCopies（起動してからできた写し）' {
  It '起動した時刻より後の写しだけを、元の名前と組にして返す' {
    $d = Join-Path $TestDrive 'copies'
    New-Item -ItemType Directory -Force $d | Out-Null
    foreach ($n in 'owned-links.broken-20261204-100000-000.json', 'owned-gui-settings.broken-20261204-090000-000.json', 'other.json') { [IO.File]::WriteAllText((Join-Path $d $n), 'x') }
    $r = @(Get-BrokenCopies $d ([datetime]'2026-12-04T09:30:00'))
    $r.Count | Should Be 1
    $r[0].file | Should Be 'owned-links.json'
    $r[0].copy | Should Be 'owned-links.broken-20261204-100000-000.json'
  }
  It '置き場がなければ空' { @(Get-BrokenCopies (Join-Path $TestDrive 'none') (Get-Date)).Count | Should Be 0 }
}

Describe '記録・結果・ブックマークは壊さずに書く' {
  It 'WriteAllText で直接書くのは、一時ファイル（.tmp・貼り付けの写し）と、作り直せるレポートだけ' {
    # 書いている途中で止まると、名前を戻す記録・消した記録・検索結果・ブラウザのブックマークが壊れるので、
    # Write-TextFileSafely（横の .tmp に書いてから差し替える）を使う
    $allow = 'WriteAllText\(\$tmp,|WriteAllText\(\$OutPath,'
    $hits = @(Get-ChildItem -LiteralPath $root -Filter *.ps1 -File | ForEach-Object {
        $f = $_; $n = 0
        foreach ($line in [IO.File]::ReadAllLines($f.FullName)) {
          $n++
          if ($line -match 'WriteAllText\(' -and $line -notmatch '^\s*#' -and $line -notmatch $allow) { "$($f.Name):$n" }
        }
      })
    $hits -join ', ' | Should Be ''
  }
  It '名前を変えた記録を書いても、一時ファイルを残さない' {
    $p = Join-Path $TestDrive 'rename-test.json'
    Write-RenameLog $p @([pscustomobject]@{ old = 'C:\a'; new = 'C:\b'; done = $true })
    Write-RenameLog $p @([pscustomobject]@{ old = 'C:\a'; new = 'C:\b'; done = $false })
    (Get-Content -LiteralPath $p -Raw -Encoding UTF8 | ConvertFrom-Json).entries[0].done | Should Be $false
    Test-Path -LiteralPath "$p.tmp" | Should Be $false
  }
}
