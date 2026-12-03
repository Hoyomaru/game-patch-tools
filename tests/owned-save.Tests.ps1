# 所持チェックの「保存」まわり（壊さずに書く・読めなかったファイルを残す）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-save.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-rename.ps1')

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
  It '書き込み先のフォルダが無いときも例外を投げる' {
    $p = Join-Path $TestDrive 'no-such-dir\x.json'
    $threw = $false
    try { Write-TextFileSafely $p 'x' } catch { $threw = $true }
    $threw | Should Be $true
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
  It '壊れた owned-links.json は Read-OwnedLinks が例外にする（GUI はこれを受けて写しを残す）' {
    $p = Join-Path $TestDrive 'bad-links.json'
    [IO.File]::WriteAllText($p, '{ 壊れた')
    $threw = $false
    try { Read-OwnedLinks $p } catch { $threw = $true }
    $threw | Should Be $true
  }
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
