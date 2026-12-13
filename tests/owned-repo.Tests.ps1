# リポジトリの形のテスト（入れ忘れ・起動ファイル）。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-repo.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot

Describe 'リポジトリに入れるファイル' {
  It '画面（web）のファイルは、どれも .gitignore に当たらない' {
    # Windows の git は大文字・小文字を区別しないので、「Bookmarks*」が bookmarks.js に当たったことがある
    $files = @(Get-ChildItem -LiteralPath (Join-Path $root 'web') -Recurse -File | ForEach-Object { $_.FullName.Substring($root.Length + 1) })
    $files.Count -gt 0 | Should Be $true
    $ignored = @($files | Where-Object { git -C $root check-ignore -q -- $_; $LASTEXITCODE -eq 0 })
    $ignored -join ', ' | Should Be ''
  }
}

Describe '起動ファイル' {
  It '所持チェック.bat は owned-start.ps1 を呼ぶ（日本語の名前は .bat に書かない。日本語でない Windows で化ける）' {
    $bytes = [IO.File]::ReadAllBytes((Join-Path $root '所持チェック.bat'))
    @($bytes | Where-Object { $_ -gt 0x7f }).Count | Should Be 0
    [Text.Encoding]::ASCII.GetString($bytes) | Should Match 'owned-start\.ps1'
  }
  It '所持チェック.exe（Rust 版を組み立てた物か Release の物）と、初回の印は git に入れない' {
    foreach ($f in @('所持チェック.exe', 'owned-first-run.done')) {
      git -C $root check-ignore -q -- $f
      $LASTEXITCODE | Should Be 0
    }
  }
  It 'C# の起動役（owned-launcher.cs・owned-launcher.ps1）はもうない' {
    Test-Path -LiteralPath (Join-Path $root 'owned-launcher.cs') | Should Be $false
    Test-Path -LiteralPath (Join-Path $root 'owned-launcher.ps1') | Should Be $false
  }
  It 'WinForms 版（owned-gui.ps1）と、試し用の起動ファイルはもうない' {
    Test-Path -LiteralPath (Join-Path $root 'owned-gui.ps1') | Should Be $false
    Test-Path -LiteralPath (Join-Path $root '所持チェック（新しい画面）.bat') | Should Be $false
  }
  It 'もうないファイルを案内しているところがない（docs の記録は除く）' {
    $self = Join-Path $root 'tests\owned-repo.Tests.ps1'
    $hits = @(Get-ChildItem -LiteralPath $root -Recurse -File -Include *.ps1, *.bat, *.js, *.md, *.html, *.css, *.json |
      Where-Object { $_.FullName -notmatch '\\(docs|\.claude|\.superpowers|\.impeccable|node_modules|bookmark-backups|rename-logs)\\' -and $_.FullName -ne $self } |
      Where-Object { (Get-Content -LiteralPath $_.FullName -Raw -Encoding UTF8) -match 'owned-gui\.ps1|新しい画面）\.bat|WinForms|owned-launcher\.(cs|ps1)' } |
      ForEach-Object { $_.FullName.Substring($root.Length + 1) })
    $hits -join ', ' | Should Be ''
  }
}

Describe '書き込みの決まり' {
  # 本体のスクリプト（tests の中は除く）の中で、$Pattern に当たる行（コメントは除く）を「ファイル:行」で返す
  function Find-CodeLine([string]$Pattern, [string[]]$Allow = @()) {
    @(Get-ChildItem -LiteralPath $root -Filter *.ps1 -File | ForEach-Object {
        $f = $_; $n = 0
        foreach ($line in [IO.File]::ReadAllLines($f.FullName)) {
          $n++
          $code = ($line -replace '^\s*#.*$', '')
          if ($code -match $Pattern -and -not @($Allow | Where-Object { $code -match $_ }).Count) { "$($f.Name):$n" }
        }
      })
  }
  It '要求の値を [int]・[bool] でそのまま型に変えない（ConvertTo-Strict* で読む）' {
    # [int]$null は 0、[bool]'false' は真になり、型の違う値が黙って通ってしまう
    (Find-CodeLine '\[(int|long|double|bool)\]\$Req\.|\$Req\.Body\.\w+\s*\|\s*ForEach-Object\s*\{\s*\[(int|long|bool)\]') -join ', ' | Should Be ''
  }
  It 'owned-links.json は Update-OwnedLinks で読み直してから書く（Save-OwnedLinks を直接呼ばない）' {
    # 前に読んだ中身を丸ごと書き戻すと、その間にほかで覚えた対応が消える
    (Find-CodeLine '\bSave-OwnedLinks\b' @('^function Save-OwnedLinks', 'Save-OwnedLinks \$Path \$ulLinks$')) -join ', ' | Should Be ''
  }
}
