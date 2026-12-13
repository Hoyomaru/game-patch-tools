# サーバー（Rust 版の exe）を動かすテストで、exe の場所を決める（owned-web-server*.Tests.ps1・owned-restore.Tests.ps1）。
# 環境変数 OWNED_WEB_EXE に exe のパスがあればそれを、なければ server\target\release\owned-web.exe を使う。
# exe がなければ、組み立て方を書いて止まる（cargo build --release --manifest-path server\Cargo.toml）。

$script:ServerExe = $env:OWNED_WEB_EXE
if (-not $script:ServerExe) { $script:ServerExe = Join-Path (Split-Path -Parent $PSScriptRoot) 'server\target\release\owned-web.exe' }
if (-not (Test-Path -LiteralPath $script:ServerExe -PathType Leaf)) {
  throw "サーバーの exe がありません（$script:ServerExe）。先に cargo build --release --manifest-path server\Cargo.toml で組み立ててください"
}
