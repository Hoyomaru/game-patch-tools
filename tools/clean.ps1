<#
  手元の作業フォルダを片付ける。リポジトリの中身と個人のデータ（設定・目録・表紙・bookmark-backups など）には触らない。

  1. 手元だけに残ったブランチ（GitHub でマージして消えたもの）を消す
  2. server\target（Rust の組み立て結果）の大きさを出す。-MaxGB を超えていたら -Full を勧める。-Full なら全部消す
     （cargo は古い版の組み立て結果を自分では消さないので、たまっていく。古い物だけを消す cargo-sweep は、
       cargo 1.100 の target の並べ方（debug\build\<クレート>\<番号>）を読めず、何も消せなかったので使わない）
  3. .gitignore で隠れている物のうち、個人のデータと組み立て結果を除いた物を一覧に出す（消さない。要らなければ手で消す）

  使い方（リポジトリの根で）：
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\clean.ps1            # 片付ける
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\clean.ps1 -DryRun    # 消さずに、消す物を出すだけ
    -Full     : server\target を全部消す（cargo clean。次の組み立てはゼロからで、数分〜十数分かかる）
    -MaxGB 20 : server\target がこれを超えたら -Full を勧める（ふだんは 15）
#>
param(
    [switch]$DryRun,
    [switch]$Full,
    [int]$MaxGB = 15
)
$ErrorActionPreference = 'Stop'

# 個人のデータ・組み立て結果（.gitignore にあり、3 の一覧に出さない物）。根からの / 区切りで、フォルダは / で終わる
$personal = @(
    'data/',
    # 前に根へ直接置いていたときの名前（Ludifolio を起動すると data\ へ移す）
    'owned-gui-settings.json', 'owned-links.json', 'owned-library.json', 'owned-library-notes.json',
    'as-results.json', 'dlsite-search-cache.json', 'owned-first-run.done', 'owned-web.lock',
    'restore-status.json', 'restore-status.json.cancel',
    'bookmark-backups/', 'rename-logs/', 'save-backups/', 'covers/', 'server/target/'
)

function Write-Step([string]$text) { Write-Host ''; Write-Host "== $text" -ForegroundColor Cyan }

function Get-Size([string]$path) {
    $item = Get-Item -LiteralPath $path -Force
    if (-not $item.PSIsContainer) { return [long]$item.Length }
    $sum = (Get-ChildItem -LiteralPath $path -Recurse -File -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
    if ($null -eq $sum) { return [long]0 }
    return [long]$sum
}

function Format-Size([long]$bytes) {
    if ($bytes -ge 1GB) { return ('{0:N1} GB' -f ($bytes / 1GB)) }
    if ($bytes -ge 1MB) { return ('{0:N1} MB' -f ($bytes / 1MB)) }
    return ('{0:N0} KB' -f [math]::Ceiling($bytes / 1KB))
}

$root = Split-Path -Parent $PSScriptRoot
$oldEncoding = [Console]::OutputEncoding
Push-Location -LiteralPath $root
try {
    # git の出力（日本語のパス・ブランチ名）を UTF-8 で読む
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    if ($DryRun) { Write-Host '（-DryRun：何も消さず、消す物を出すだけ）' -ForegroundColor Yellow }

    # ---------- 1. ブランチ ----------
    Write-Step '手元だけに残ったブランチ'
    git fetch --prune --quiet
    if ($LASTEXITCODE -ne 0) { Write-Warning 'git fetch に失敗しました。前に取り込んだ状態で判断します' }
    $current = git rev-parse --abbrev-ref HEAD
    $gone = New-Object System.Collections.Generic.List[string]
    # ブランチ名にタブは使えないので、タブで区切る
    foreach ($line in @(git for-each-ref '--format=%(refname:short)%09%(upstream:track)' refs/heads)) {
        $parts = $line.Split("`t")
        if ($parts.Count -eq 2 -and $parts[1] -eq '[gone]') { $gone.Add($parts[0]) }
    }
    if ($gone.Count -eq 0) { Write-Host 'ありません' }
    foreach ($name in $gone) {
        if ($name -eq $current) {
            Write-Warning "$name は今いるブランチなので消しません（main に移ってから、もう一度回す）"
        } elseif ($DryRun) {
            Write-Host "消す：$name"
        } else {
            git branch -D $name
            if ($LASTEXITCODE -ne 0) { Write-Warning "$name を消せませんでした" }
        }
    }

    # ---------- 2. 組み立て結果 ----------
    Write-Step 'server\target（Rust の組み立て結果）'
    if (-not (Test-Path -LiteralPath 'server\target')) {
        Write-Host 'ありません'
    } else {
        $size = Get-Size 'server\target'
        Write-Host "大きさ：$(Format-Size $size)"
        if ($Full) {
            if (Get-Command cargo -ErrorAction SilentlyContinue) {
                $cargoArgs = @('clean', '--manifest-path', 'server\Cargo.toml')
                if ($DryRun) { $cargoArgs += '--dry-run' }
                cargo @cargoArgs
                if ($LASTEXITCODE -ne 0) { Write-Warning 'cargo clean に失敗しました（組み立ての途中や、exe が動いていないか確かめる）' }
            } else {
                Write-Warning 'cargo がないので消せません'
            }
        } elseif ($size -gt [long]$MaxGB * 1GB) {
            Write-Host "$MaxGB GB を超えています。-Full を付けて回すと全部消せます（次の組み立てはゼロから）" -ForegroundColor Yellow
        } else {
            Write-Host "$MaxGB GB 以下なので、そのままにします"
        }
    }

    # ---------- 3. 隠れている物の一覧 ----------
    Write-Step '.gitignore で隠れている物（個人のデータと組み立て結果を除く。消さない）'
    $found = 0
    foreach ($line in @(git -c core.quotePath=false status --porcelain --ignored)) {
        if (-not $line.StartsWith('!! ')) { continue }
        $path = $line.Substring(3).Trim('"')
        if ($personal -contains $path) { continue }
        # 起動用の exe（Ludifolio.exe）と、起動できなかったときの記録
        if ($path -match '^[^/]+\.exe$' -or $path -match '^owned-web-error(\.\d+)?\.log$') { continue }
        $item = Get-Item -LiteralPath $path -Force
        '{0}  {1,10}  {2}' -f $item.LastWriteTime.ToString('yyyy-MM-dd'), (Format-Size (Get-Size $path)), $path
        $found++
    }
    if ($found -eq 0) { Write-Host 'ありません' } else { Write-Host '（使っていなければ手で消す。ごみ箱に送ると戻せる）' }
} finally {
    [Console]::OutputEncoding = $oldEncoding
    Pop-Location
}
