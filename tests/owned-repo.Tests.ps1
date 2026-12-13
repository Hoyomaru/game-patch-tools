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
  It '前の PowerShell 版のサーバーと処理、コマンド版はもうない（サーバーは Rust 版の exe だけ）' {
    $left = @(Get-ChildItem -LiteralPath $root -Filter *.ps1 -File | ForEach-Object Name | Sort-Object)
    $left -join ', ' | Should Be 'owned-start.ps1, test.ps1'
  }
  It 'WinForms 版（owned-gui.ps1）と、試し用の起動ファイルはもうない' {
    Test-Path -LiteralPath (Join-Path $root 'owned-gui.ps1') | Should Be $false
    Test-Path -LiteralPath (Join-Path $root '所持チェック（新しい画面）.bat') | Should Be $false
  }
  It 'もうないファイルを案内しているところがない（docs の記録は除く）' {
    $self = Join-Path $root 'tests\owned-repo.Tests.ps1'
    $gone = 'owned-gui\.ps1|新しい画面）\.bat|WinForms|owned-launcher\.(cs|ps1)|check-owned\.ps1|owned-restore\.ps1|' +
      'owned-(web|web-core|web-routes|web-tools|web-library|jobs|core|identify|rename|stores|dedupe|updates|import|library)\.ps1'
    # -LiteralPath と -Include を一緒に使うと、5.1 では -Include が効かない（全部のファイルを読む）ので、拡張子は Where-Object で見る。
    # Rust のコメント（*.rs）は前の版の名前を「元にしたもの」として書くので見ない
    $hits = @(Get-ChildItem -LiteralPath $root -Recurse -File |
      Where-Object { @('.ps1', '.bat', '.js', '.md', '.html', '.css', '.json') -contains $_.Extension.ToLowerInvariant() } |
      Where-Object { $_.FullName -notmatch '\\(docs|\.claude|\.superpowers|\.impeccable|node_modules|bookmark-backups|rename-logs|target)\\' -and $_.FullName -ne $self } |
      Where-Object { (Get-Content -LiteralPath $_.FullName -Raw -Encoding UTF8) -match $gone } |
      ForEach-Object { $_.FullName.Substring($root.Length + 1) })
    $hits -join ', ' | Should Be ''
  }
}
