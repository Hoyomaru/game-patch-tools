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
