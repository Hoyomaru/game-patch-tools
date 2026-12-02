# 作品名を比べるための形（Normalize-Title）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-normalize.Tests.ps1 -EnableExit"
# 作品名はすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')

Describe 'Normalize-Title のローマ数字' {
  It 'Ⅱ・II・ＩＩ・2 を同じ形にする' {
    $want = Normalize-Title '架空の冒険2'
    Normalize-Title '架空の冒険Ⅱ' | Should BeExactly $want
    Normalize-Title '架空の冒険II' | Should BeExactly $want
    Normalize-Title '架空の冒険ＩＩ' | Should BeExactly $want
    Normalize-Title '架空の冒険 ii' | Should BeExactly $want
  }
  It 'III から IX まで' {
    @('III', 'IV', 'VI', 'VII', 'VIII', 'IX') | ForEach-Object -Begin { $n = @(3, 4, 6, 7, 8, 9); $i = 0 } -Process {
      Normalize-Title "架空の物語$_" | Should BeExactly (Normalize-Title "架空の物語$($n[$i])")
      $i++
    }
    Normalize-Title '架空の物語Ⅳ' | Should BeExactly (Normalize-Title '架空の物語4')
  }
  It '続編どうしは別のまま（II と III）' {
    Normalize-Title '架空の冒険II' | Should Not Be (Normalize-Title '架空の冒険III')
  }
  It '英単語の一部は変えない' {
    Normalize-Title 'Fictional Mix' | Should BeExactly 'fictionalmix'
    Normalize-Title 'Via Fiction' | Should BeExactly 'viafiction'
    Normalize-Title 'Diving Story' | Should BeExactly 'divingstory'
    Normalize-Title 'Civil Tale' | Should BeExactly 'civiltale'
  }
  It 'I・V・X だけの語は変えない' {
    Normalize-Title 'I Am Fiction' | Should BeExactly 'iamfiction'
    Normalize-Title 'Fiction X' | Should BeExactly 'fictionx'
  }
  It '[サークル名]・版・体験版を外すのは今までどおり' {
    Normalize-Title '[架空サークル] 架空の冒険II ver1.02 体験版' | Should BeExactly (Normalize-Title '架空の冒険2')
  }
}

Describe 'Normalize-Title の今までの寄せ' {
  It '全角半角・大文字小文字・丸数字・記号' {
    Normalize-Title 'ＦＩＣＴＩＯＮ　Ｔａｌｅ' | Should BeExactly 'fictiontale'
    Normalize-Title '架空①' | Should BeExactly (Normalize-Title '架空1')
    Normalize-Title '架空〜物語～' | Should BeExactly '架空物語'
  }
  It '空は空' {
    Normalize-Title '' | Should BeExactly ''
    Normalize-Title $null | Should BeExactly ''
  }
}
