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

Describe 'Normalize-Title で続き物・単語を消しすぎない' {
  It '【前編】と【後編】は別の名前' {
    Normalize-Title '架空の冒険【前編】' | Should Not Be (Normalize-Title '架空の冒険【後編】')
  }
  It '括弧の中の 上巻・第2章・Part 2・Vol.3 は残す' {
    Normalize-Title '架空の冒険（上巻）' | Should BeExactly (Normalize-Title '架空の冒険 上巻')
    Normalize-Title '架空の冒険【第2章】' | Should BeExactly (Normalize-Title '架空の冒険 第2章')
    Normalize-Title 'Fiction Tale (Part 2)' | Should BeExactly 'fictiontalepart2'
    Normalize-Title 'Fiction Tale [Vol.3]' | Should BeExactly 'fictiontalevol3'
    Normalize-Title '架空の冒険【第1章】' | Should Not Be (Normalize-Title '架空の冒険【第2章】')
  }
  It '続き物の印のない括弧は今までどおり外す' {
    Normalize-Title '[架空サークル] 架空の冒険 (体験版) 【簡体中文版】' | Should BeExactly (Normalize-Title '架空の冒険')
  }
  It '英語の除く語は単語のときだけ外す' {
    Normalize-Title 'Demon Castle' | Should BeExactly 'demoncastle'
    Normalize-Title 'Patchwork Girl' | Should BeExactly 'patchworkgirl'
    Normalize-Title 'Fiction Tale Demo' | Should BeExactly 'fictiontale'
    Normalize-Title 'Fiction Tale English Patch' | Should BeExactly 'fictiontale'
    Normalize-Title 'Fiction Tale_trial' | Should BeExactly 'fictiontale'
  }
}

Describe 'Compare-Owned で続き物を「持っている」にしない' {
  It '手元に【前編】しかなければ、【後編】は「持っている」にならない' {
    $n = Normalize-Title '架空の冒険【前編】'
    $cands = @([pscustomobject]@{ Name = '架空の冒険【前編】'; Path = 'C:\Games\架空の冒険【前編】'; Norm = $n; Bigrams = (Get-Bigrams $n); Code = $null })
    $wish = @([pscustomobject]@{ Code = 'RJ00000002'; Url = ''; Title = '架空の冒険【後編】' })
    (Compare-Owned $wish $cands 0.6).Status | Should Not Be 'owned'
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
