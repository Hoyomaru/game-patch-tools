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
  It '所持チェック.bat は Web の画面（owned-web.ps1）を起動する' {
    Get-Content -LiteralPath (Join-Path $root '所持チェック.bat') -Raw | Should Match 'owned-web\.ps1'
  }
  It 'WinForms 版（owned-gui.ps1）と、試し用の起動ファイルはもうない' {
    Test-Path -LiteralPath (Join-Path $root 'owned-gui.ps1') | Should Be $false
    Test-Path -LiteralPath (Join-Path $root '所持チェック（新しい画面）.bat') | Should Be $false
  }
  It 'もうないファイルを案内しているところがない（docs の記録は除く）' {
    $self = Join-Path $root 'tests\owned-repo.Tests.ps1'
    $hits = @(Get-ChildItem -LiteralPath $root -Recurse -File -Include *.ps1, *.bat, *.js, *.md, *.html, *.css, *.json |
      Where-Object { $_.FullName -notmatch '\\(docs|\.superpowers|\.impeccable|node_modules|bookmark-backups|rename-logs)\\' -and $_.FullName -ne $self } |
      Where-Object { (Get-Content -LiteralPath $_.FullName -Raw -Encoding UTF8) -match 'owned-gui\.ps1|新しい画面）\.bat|WinForms' } |
      ForEach-Object { $_.FullName.Substring($root.Length + 1) })
    $hits -join ', ' | Should Be ''
  }
}
