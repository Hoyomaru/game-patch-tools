# 所持チェックの「新しい版を取り込む」処理（画面を触らない部分）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-import.Tests.ps1 -EnableExit"
# 作品名はすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。
# 展開は本当に動かして確かめます（zip は .NET、7z は 7-Zip か NanaZip があればそれで、なければ Windows の tar.exe で）。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-identify.ps1')
. (Join-Path $root 'owned-stores.ps1')
. (Join-Path $root 'owned-rename.ps1')
. (Join-Path $root 'owned-dedupe.ps1')
. (Join-Path $root 'owned-updates.ps1')
. (Join-Path $root 'owned-web-core.ps1')
. (Join-Path $root 'owned-import.ps1')

Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

# $Files（相対パス → 中身）でフォルダを作る
function New-TestTree([string]$Dir, [hashtable]$Files) {
  New-Item -ItemType Directory -Force -Path $Dir | Out-Null
  foreach ($k in $Files.Keys) {
    $p = Join-Path $Dir $k
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $p) | Out-Null
    [IO.File]::WriteAllText($p, [string]$Files[$k])
  }
}

# $Files から zip を作る（名前は日本語の Windows の zip と同じ CP932）
function New-TestZip([string]$Path, [hashtable]$Files) {
  $src = Join-Path $TestDrive ('zipsrc-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
  New-TestTree $src $Files
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Path) | Out-Null
  [IO.Compression.ZipFile]::CreateFromDirectory($src, $Path, [IO.Compression.CompressionLevel]::Fastest, $false, [Text.Encoding]::GetEncoding(932))
  Remove-Item -LiteralPath $src -Recurse -Force
  $Path
}

function New-TestJob { [hashtable]::Synchronized(@{ Message = ''; Done = 0; Total = 0; CancelRequested = $false }) }

# ♥ は日本語の Windows の文字コード（CP932）にない文字。tar.exe はこれを含む名前を扱えない
$H = [string][char]0x2665

$script:RemoveNow = { param([string]$Path, [bool]$IsArchive, [bool]$Recycle) Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop }

Describe 'Get-ImportArchiveProblem' {
  It 'zip・7z・rar は取り込める' {
    foreach ($n in 'a.zip', 'a.7z', 'a.RAR', 'a.part1.rar', 'a.part01.rar') { Get-ImportArchiveProblem "C:\x\$n" | Should Be '' }
  }
  It '分割の 2 つ目以降は、1 つ目を選ぶよう言う' {
    Get-ImportArchiveProblem 'C:\x\a.part2.rar' | Should Match 'part1'
    Get-ImportArchiveProblem 'C:\x\a.part02.rar' | Should Match 'part1'
  }
  It '.001 などの分割は断る' {
    Get-ImportArchiveProblem 'C:\x\a.7z.001' | Should Match '分割'
    Get-ImportArchiveProblem 'C:\x\a.z01' | Should Match '分割'
  }
  It 'ほかの形は断る' {
    Get-ImportArchiveProblem 'C:\x\a.lzh' | Should Match 'zip'
    Get-ImportArchiveProblem 'C:\x\a.exe' | Should Match 'zip'
  }
}

Describe 'Get-ImportContentRoot' {
  It '中が 1 つのフォルダだけなら、その中' {
    $d = Join-Path $TestDrive 'root1'
    New-TestTree $d @{ 'かくう v2\Game.exe' = 'x' }
    Get-ImportContentRoot $d | Should Be (Join-Path $d 'かくう v2')
  }
  It '__MACOSX と Thumbs.db は数えない' {
    $d = Join-Path $TestDrive 'root2'
    New-TestTree $d @{ 'かくう\Game.exe' = 'x'; '__MACOSX\._Game.exe' = 'x'; 'Thumbs.db' = 'x' }
    Get-ImportContentRoot $d | Should Be (Join-Path $d 'かくう')
  }
  It '二重に包んであれば、ゲームのあるところまで入る' {
    $d = Join-Path $TestDrive 'root3'
    New-TestTree $d @{ 'かくう\かくう v2\Game.exe' = 'x' }
    Get-ImportContentRoot $d | Should Be (Join-Path $d 'かくう\かくう v2')
  }
  It '上にファイルがあれば、そのまま' {
    $d = Join-Path $TestDrive 'root4'
    New-TestTree $d @{ 'Game.exe' = 'x'; 'data\a.txt' = 'x' }
    Get-ImportContentRoot $d | Should Be $d
  }
  It 'www だけのフォルダはゲームなので、そこで止まる' {
    $d = Join-Path $TestDrive 'root5'
    New-TestTree $d @{ 'www\index.html' = 'x' }
    Get-ImportContentRoot $d | Should Be $d
  }
}

Describe 'Get-ImportExtractor' {
  It 'zip はいつも .NET で' {
    Get-ImportExtractor 'C:\x\a.ZIP' '' | Should Be 'zip'
    Get-ImportExtractor 'C:\x\a.zip' 'C:\7z.exe' | Should Be 'zip'
  }
  It '7z・rar は 7-Zip があればそれで、なければ tar.exe で' {
    Get-ImportExtractor 'C:\x\a.7z' 'C:\7z.exe' | Should Be '7zip'
    Get-ImportExtractor 'C:\x\a.rar' 'C:\7z.exe' | Should Be '7zip'
    Get-ImportExtractor 'C:\x\a.rar' '' | Should Be 'tar'
  }
}

Describe 'Expand-ImportArchive（zip）' {
  It '日本語の名前の zip を展開し、進み具合を数える' {
    $zip = New-TestZip (Join-Path $TestDrive '落とした\RJ01000001 かくう v2.zip') @{ 'かくうのげーむ v2\Game.exe' = 'x'; 'かくうのげーむ v2\www\save\file1.rpgsave' = 'y' }
    $dest = Join-Path $TestDrive 'ex1'
    $job = New-TestJob
    Expand-ImportArchive $zip $dest $job
    Test-Path -LiteralPath (Join-Path $dest 'かくうのげーむ v2\www\save\file1.rpgsave') | Should Be $true
    $job.Total | Should BeGreaterThan 0
    $job.Done | Should Be $job.Total
  }
  It '名前が UTF-8 の zip も、♥ を含む名前も正しく展開する（アーカイブの名前に ♥ があってもよい）' {
    $src = Join-Path $TestDrive 'u8src'
    New-TestTree $src @{ "かくう${H}げーむ v3\Game.exe" = 'x' }
    $zip = Join-Path $TestDrive "かくう${H}.zip"
    [IO.Compression.ZipFile]::CreateFromDirectory($src, $zip, [IO.Compression.CompressionLevel]::Fastest, $false, [Text.Encoding]::UTF8)
    $dest = Join-Path $TestDrive "ex-u8${H}"
    Expand-ImportArchive $zip $dest (New-TestJob)
    Test-Path -LiteralPath (Join-Path $dest "かくう${H}げーむ v3\Game.exe") | Should Be $true
  }
  It '..・ドライブ名で外へ書き出す名前があれば、何も書き出さずに断る' {
    $base = Join-Path $TestDrive 'slip'
    New-Item -ItemType Directory -Force (Join-Path $base 'out') | Out-Null
    foreach ($bad in '../evil1.txt', '..\evil2.txt', 'C:/evil3.txt') {
      $zip = Join-Path $base ('evil' + [guid]::NewGuid().ToString('N').Substring(0, 6) + '.zip')
      $z = [IO.Compression.ZipFile]::Open($zip, 'Create')
      foreach ($n in 'ok\Game.exe', $bad) { $e = $z.CreateEntry($n); $w = New-Object IO.StreamWriter($e.Open()); $w.Write('x'); $w.Close() }
      $z.Dispose()
      $dest = Join-Path $base 'out\x'
      { Expand-ImportArchive $zip $dest (New-TestJob) } | Should Throw '展開しませんでした'
      Test-Path -LiteralPath $dest | Should Be $false
    }
    @(Get-ChildItem -LiteralPath (Split-Path -Parent $base) -Recurse -Filter 'evil*.txt').Count | Should Be 0
  }
  It '壊れたアーカイブは理由を言い、展開先を残さない' {
    $bad = Join-Path $TestDrive 'bad.zip'
    $zip = New-TestZip (Join-Path $TestDrive 'good.zip') @{ 'a\Game.exe' = 'x' }
    [IO.File]::WriteAllBytes($bad, [IO.File]::ReadAllBytes($zip)[0..40])
    $dest = Join-Path $TestDrive 'ex2'
    { Expand-ImportArchive $bad $dest (New-TestJob) } | Should Throw '壊れているか'
    Test-Path -LiteralPath $dest | Should Be $false
  }
  It 'パスワード付きの zip は、壊れた中身を書き出さずに断る' {
    # 汎用フラグの 1 ビット目（暗号）を立てた zip を作る（中身は暗号でないが、印で断ることを確かめる）
    $zip = New-TestZip (Join-Path $TestDrive 'enc.zip') @{ 'a\Game.exe' = 'x' }
    $b = [IO.File]::ReadAllBytes($zip)
    for ($i = 0; $i -lt $b.Length - 4; $i++) {
      # ローカルヘッダー（PK 3 4）は 6 バイト目、中央ディレクトリ（PK 1 2）は 8 バイト目が汎用フラグ
      if ($b[$i] -eq 0x50 -and $b[$i + 1] -eq 0x4b -and $b[$i + 2] -eq 3 -and $b[$i + 3] -eq 4) { $b[$i + 6] = $b[$i + 6] -bor 1 }
      if ($b[$i] -eq 0x50 -and $b[$i + 1] -eq 0x4b -and $b[$i + 2] -eq 1 -and $b[$i + 3] -eq 2) { $b[$i + 8] = $b[$i + 8] -bor 1 }
    }
    [IO.File]::WriteAllBytes($zip, $b)
    $dest = Join-Path $TestDrive 'ex-enc'
    { Expand-ImportArchive $zip $dest (New-TestJob) } | Should Throw 'パスワード'
    Test-Path -LiteralPath $dest | Should Be $false
  }
  It 'やめると止めて、展開先を残さない' {
    $zip = New-TestZip (Join-Path $TestDrive 'c.zip') @{ 'a\Game.exe' = 'x' }
    $dest = Join-Path $TestDrive 'ex3'
    $job = New-TestJob; $job.CancelRequested = $true
    { Expand-ImportArchive $zip $dest $job } | Should Throw 'cancelled'
    Test-Path -LiteralPath $dest | Should Be $false
  }
  It '展開先がもうあれば触らない' {
    $zip = New-TestZip (Join-Path $TestDrive 'd.zip') @{ 'a\Game.exe' = 'x' }
    $dest = Join-Path $TestDrive 'ex4'
    New-TestTree $dest @{ 'keep.txt' = 'x' }
    { Expand-ImportArchive $zip $dest (New-TestJob) } | Should Throw
    Test-Path -LiteralPath (Join-Path $dest 'keep.txt') | Should Be $true
  }
}

Describe 'Expand-ImportArchive（7z・rar）' {
  $sz = Get-SevenZipPath
  # 7z を作る。7-Zip がなければ tar.exe で（作れなければ ''）
  function New-Test7z([string]$Path, [hashtable]$Files, [string]$Password = '') {
    $src = Join-Path $TestDrive ('7zsrc-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-TestTree $src $Files
    if ($sz) {
      $a = @('a', '-t7z', '-bso0', '-bsp0', $Path, (Join-Path $src '*'))
      if ($Password) { $a += @("-p$Password", '-mhe=on') }
      & $sz @a | Out-Null
    } elseif (-not $Password) {
      & (Get-TarPath) -cf $Path --format 7zip -C $src . 2>$null
    }
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $Path)) { return '' }
    $Path
  }

  It '7-Zip（NanaZip）があれば、♥ を含む名前も展開し、進み具合を数える' {
    if (-not $sz) { Set-TestInconclusive '7-Zip も NanaZip もない PC でした'; return }
    $a = New-Test7z (Join-Path $TestDrive "かくう${H}.7z") @{ "かくう${H}\Game.exe" = 'x'; "かくう${H}\www\save\file1.rpgsave" = 'y' }
    $dest = Join-Path $TestDrive 'sz1'
    $job = New-TestJob
    Expand-ImportArchive $a $dest $job
    Test-Path -LiteralPath (Join-Path $dest "かくう${H}\www\save\file1.rpgsave") | Should Be $true
    $job.Total | Should BeGreaterThan 0
    $job.Done | Should Be $job.Total
  }
  It '7-Zip でも、パスワード付きは聞かずに断り、展開先を残さない' {
    if (-not $sz) { Set-TestInconclusive '7-Zip も NanaZip もない PC でした'; return }
    $a = New-Test7z (Join-Path $TestDrive 'pw.7z') @{ 'a\Game.exe' = 'x' } 'secret'
    $dest = Join-Path $TestDrive 'sz2'
    { Expand-ImportArchive $a $dest (New-TestJob) } | Should Throw 'パスワード'
    Test-Path -LiteralPath $dest | Should Be $false
  }
  It '7-Zip が壊れていると言えば、壊れていると言う' {
    if (-not $sz) { Set-TestInconclusive '7-Zip も NanaZip もない PC でした'; return }
    $bad = Join-Path $TestDrive 'bad.7z'
    [IO.File]::WriteAllBytes($bad, [byte[]](1..200))
    $dest = Join-Path $TestDrive 'sz3'
    { Expand-ImportArchive $bad $dest (New-TestJob) } | Should Throw '壊れているか'
    Test-Path -LiteralPath $dest | Should Be $false
  }
  It '7-Zip がなければ tar.exe で展開する' {
    $a = New-Test7z (Join-Path $TestDrive 'tar.7z') @{ 'kakuu\Game.exe' = 'x' }
    if (-not $a) { Set-TestInconclusive '7z を作れませんでした'; return }
    $dest = Join-Path $TestDrive 'sz4'
    $job = New-TestJob
    Expand-ImportArchive $a $dest $job ''
    Test-Path -LiteralPath (Join-Path $dest 'kakuu\Game.exe') | Should Be $true
    $job.Done | Should Be $job.Total
  }
  It 'tar.exe で読めない名前（♥ など）なら、7-Zip を入れるよう言い、展開先を残さない' {
    $a = New-Test7z (Join-Path $TestDrive 'heart.7z') @{ "kakuu${H}\Game.exe" = 'x' }
    if (-not $a) { Set-TestInconclusive '7z を作れませんでした'; return }
    $dest = Join-Path $TestDrive 'sz5'
    { Expand-ImportArchive $a $dest (New-TestJob) '' } | Should Throw '7-Zip'
    Test-Path -LiteralPath $dest | Should Be $false
  }
}

Describe 'ConvertTo-ImportExpandError' {
  It 'パスワード付き' {
    ConvertTo-ImportExpandError "tar.exe: Couldn't read passphrase: No such file or directory" | Should Match 'パスワード'
    ConvertTo-ImportExpandError 'tar.exe: The archive header is encrypted, but currently not supported' | Should Match 'パスワード'
    ConvertTo-ImportExpandError 'ERROR: Data Error in encrypted file. Wrong password? : a\Game.exe' | Should Match 'パスワード'
    ConvertTo-ImportExpandError 'ERROR: C:\x\a.7z : Cannot open encrypted archive. Wrong password?' | Should Match 'パスワード'
  }
  It '壊れている・読めない形式' {
    ConvertTo-ImportExpandError 'tar.exe: Truncated ZIP file header' | Should Match '壊れているか'
    ConvertTo-ImportExpandError 'tar.exe: Unrecognized archive format' | Should Match '壊れているか'
    ConvertTo-ImportExpandError 'ERROR: C:\x\a.7z : Cannot open the file as archive' | Should Match '壊れているか'
    ConvertTo-ImportExpandError 'ERROR: C:\x\a.7z : Is not archive' | Should Match '壊れているか'
  }
  It 'PC の文字コードで表せない名前（tar.exe）は、7-Zip を入れるよう言う' {
    ConvertTo-ImportExpandError 'tar.exe: Archive entry has empty or unreadable filename ... skipping.' | Should Match '7-Zip か NanaZip を入れる'
    ConvertTo-ImportExpandError "tar.exe: Error opening archive: Failed to open 'C:\x\a?.7z'" | Should Match '7-Zip か NanaZip を入れる'
  }
  It 'ほかは最後の行を添える' {
    ConvertTo-ImportExpandError "a`ntar.exe: Something odd" | Should Match 'Something odd'
  }
}

Describe 'Get-ImportPlan' {
  $games = Join-Path $TestDrive 'Games'
  $old = Join-Path $games 'RJ01000001 かくうのげーむ v1.00'
  New-TestTree $old @{ 'Game.exe' = 'x'; 'www\save\file1.rpgsave' = 's' }
  $zip = New-TestZip (Join-Path $TestDrive 'dl\new.zip') @{ 'x\Game.exe' = 'x' }
  $owned = [pscustomobject]@{ Code = 'RJ01000001'; Path = $old; Name = 'RJ01000001 かくうのげーむ v1.00' }

  It 'アーカイブ：古い版の横に、版を変えた名前で' {
    $p = Get-ImportPlan $owned $zip '1.10' @($games)
    $p.NewName | Should Be 'RJ01000001 かくうのげーむ v1.10'
    $p.NewPath | Should Be (Join-Path $games 'RJ01000001 かくうのげーむ v1.10')
    $p.SourceIsArchive | Should Be $true
    $p.OldSaves.Count | Should Be 1
    $p.OldCanRecycle | Should Be $true
  }
  It '版のない名前は最後に足す' {
    $o2 = Join-Path $games 'RJ01000002 なまえだけ'
    New-TestTree $o2 @{ 'Game.exe' = 'x' }
    $p = Get-ImportPlan ([pscustomobject]@{ Code = 'RJ01000002'; Path = $o2 }) $zip 'Ver.2.0' @($games)
    $p.NewName | Should Be 'RJ01000002 なまえだけ v2.0'
  }
  It '古い版がアーカイブなら、拡張子のないフォルダ名' {
    $o3 = Join-Path $games 'RJ01000003 あーかいぶ v1.0.zip'
    [IO.File]::WriteAllText($o3, 'x')
    $p = Get-ImportPlan ([pscustomobject]@{ Code = 'RJ01000003'; Path = $o3 }) $zip '1.1' @($games)
    $p.NewName | Should Be 'RJ01000003 あーかいぶ v1.1'
    $p.OldIsArchive | Should Be $true
    $p.OldSaves | Should Be $null
  }
  It '同じ名前のものがあれば止める' {
    New-Item -ItemType Directory -Force (Join-Path $games 'RJ01000001 かくうのげーむ v1.20') | Out-Null
    { Get-ImportPlan $owned $zip '1.20' @($games) } | Should Throw '同じ名前'
  }
  It '古い版と同じ名前になるなら止める' {
    { Get-ImportPlan $owned $zip '1.00' @($games) } | Should Throw '同じ名前'
  }
  It '読めない版は止める' {
    { Get-ImportPlan $owned $zip '' @($games) } | Should Throw '版を入れて'
    { Get-ImportPlan $owned $zip 'あ' @($games) } | Should Throw '読めない'
  }
  It '古い版がなければ止める' {
    { Get-ImportPlan ([pscustomobject]@{ Code = 'RJ01000009'; Path = (Join-Path $games 'nai') }) $zip '1.1' @($games) } | Should Throw '古い版が見つかりません'
  }
  It 'ゲームフォルダの外の古い版は止める' {
    $out = Join-Path $TestDrive 'outside\RJ01000004 そと v1'
    New-TestTree $out @{ 'Game.exe' = 'x' }
    { Get-ImportPlan ([pscustomobject]@{ Code = 'RJ01000004'; Path = $out }) $zip '2' @($games) } | Should Throw 'ゲームフォルダの中'
  }
  It '選んだものがなければ止める' {
    { Get-ImportPlan $owned (Join-Path $TestDrive 'nai.zip') '1.1' @($games) } | Should Throw '見つかりません'
    { Get-ImportPlan $owned '' '1.1' @($games) } | Should Throw '選んでください'
  }
  It '取り込めない形のアーカイブは止める' {
    $lzh = Join-Path $TestDrive 'dl\a.lzh'; [IO.File]::WriteAllText($lzh, 'x')
    { Get-ImportPlan $owned $lzh '1.1' @($games) } | Should Throw 'zip'
  }
  It 'フォルダ：古い版とその中、古い版を含むもの、ゲームフォルダは選べない' {
    { Get-ImportPlan $owned $old '1.1' @($games) } | Should Throw '古い版'
    { Get-ImportPlan $owned (Join-Path $old 'www') '1.1' @($games) } | Should Throw '古い版'
    { Get-ImportPlan $owned $games '1.1' @($games) } | Should Throw '古い版'
    { Get-ImportPlan $owned $TestDrive '1.1' @($games) } | Should Throw '古い版'
  }
  It 'フォルダ：ゲームがなければ止める' {
    $f = Join-Path $TestDrive 'dl\empty-game'
    New-TestTree $f @{ 'readme.txt' = 'x' }
    { Get-ImportPlan $owned $f '1.1' @($games) } | Should Throw 'ゲームが見つかりません'
  }
  It 'フォルダ：ゲームがあれば取り込める' {
    $f = Join-Path $TestDrive 'dl\new-folder'
    New-TestTree $f @{ 'Game.exe' = 'x' }
    $p = Get-ImportPlan $owned $f '1.1' @($games)
    $p.SourceIsArchive | Should Be $false
    $p.Source | Should Be $f
  }
  It 'フォルダ：もう新しい名前で古い版の横にあれば、それを使う' {
    $f = Join-Path $games 'RJ01000001 かくうのげーむ v1.30'
    New-TestTree $f @{ 'Game.exe' = 'x' }
    $p = Get-ImportPlan $owned $f '1.30' @($games)
    $p.NewPath | Should Be $f
  }
}

Describe 'Invoke-VersionImport' {
  # 毎回まっさらな場所で
  function New-Case([string]$Name, [hashtable]$OldFiles = @{ 'Game.exe' = 'x'; 'www\save\file1.rpgsave' = 'old-save' }) {
    $base = Join-Path $TestDrive $Name
    $games = Join-Path $base 'Games'
    $old = Join-Path $games 'RJ01000001 かくうのげーむ v1.00'
    New-TestTree $old $OldFiles
    [pscustomobject]@{
      Base = $base; Games = $games; Old = $old; LogDir = (Join-Path $base 'logs'); SaveDir = (Join-Path $base 'save-backups')
      Owned = [pscustomobject]@{ Code = 'RJ01000001'; Path = $old }
    }
  }
  function New-Links { [pscustomobject]@{ Same = @{}; Diff = @{} } }

  It 'アーカイブ・古い版を消す：展開してセーブを写し、古い版を消す' {
    $c = New-Case 'a1'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'かくうのげーむ v1.10\Game.exe' = 'new'; 'かくうのげーむ v1.10\www\img.png' = 'p' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $links = New-Links; $links.Same['かくうのげーむ'] = $c.Old
    $job = New-TestJob
    $r = Invoke-VersionImport $plan 'recycle' $false 'keep' $c.LogDir $links '' $c.SaveDir $job $script:RemoveNow
    $new = Join-Path $c.Games 'RJ01000001 かくうのげーむ v1.10'
    $r.NewPath | Should Be $new
    [IO.File]::ReadAllText((Join-Path $new 'Game.exe')) | Should Be 'new'
    [IO.File]::ReadAllText((Join-Path $new 'www\save\file1.rpgsave')) | Should Be 'old-save'
    Test-Path -LiteralPath $c.Old | Should Be $false
    $r.OldRemoved | Should Be $true
    $r.OldRecycled | Should Be $true
    $r.SavesBackedUp | Should Be 1
    $r.SavesCopied | Should Be 1
    Test-Path -LiteralPath $r.SaveBackupDir | Should Be $true
    Test-Path -LiteralPath $r.Log | Should Be $true
    $links.Same['かくうのげーむ'] | Should Be $new
    @(Get-ChildItem -LiteralPath $c.Games -Force | ForEach-Object Name) | Should Be @('RJ01000001 かくうのげーむ v1.10')
    Test-Path -LiteralPath $zip | Should Be $true
  }
  It 'アーカイブの上にファイルがあれば、そのまま新しいフォルダにする' {
    $c = New-Case 'a2'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'Game.exe' = 'new'; 'readme.txt' = 'r' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $r = Invoke-VersionImport $plan 'recycle' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow
    Test-Path -LiteralPath (Join-Path $r.NewPath 'readme.txt') | Should Be $true
  }
  It 'ゲームがないアーカイブは、古い版に触らず止め、展開したものを残さない' {
    $c = New-Case 'a3'
    $zip = New-TestZip (Join-Path $c.Base 'dl\patch.zip') @{ 'patch\readme.txt' = 'x' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    { Invoke-VersionImport $plan 'recycle' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow } | Should Throw 'ゲームが見つかりません'
    Test-Path -LiteralPath $c.Old | Should Be $true
    @(Get-ChildItem -LiteralPath $c.Games -Force).Count | Should Be 1
  }
  It 'やめたときも、古い版に触らず、展開したものを残さない' {
    $c = New-Case 'a4'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'a\Game.exe' = 'x' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $job = New-TestJob; $job.CancelRequested = $true
    { Invoke-VersionImport $plan 'recycle' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir $job $script:RemoveNow } | Should Throw 'cancelled'
    Test-Path -LiteralPath $c.Old | Should Be $true
    @(Get-ChildItem -LiteralPath $c.Games -Force).Count | Should Be 1
  }
  It '古い版を残す：セーブを写すだけ' {
    $c = New-Case 'a5'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'a\Game.exe' = 'new' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $r = Invoke-VersionImport $plan 'keep' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow
    Test-Path -LiteralPath $c.Old | Should Be $true
    $r.OldRemoved | Should Be $false
    $r.SavesCopied | Should Be 1
    $r.SavesBackedUp | Should Be 0
    [IO.File]::ReadAllText((Join-Path $r.NewPath 'www\save\file1.rpgsave')) | Should Be 'old-save'
  }
  It '新しい版にもうセーブがあれば写さずに知らせる（古い版を残すとき）' {
    $c = New-Case 'a6'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'a\Game.exe' = 'new'; 'a\www\save\file1.rpgsave' = 'new-save' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $r = Invoke-VersionImport $plan 'keep' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow
    $r.SavesCopied | Should Be 0
    [IO.File]::ReadAllText((Join-Path $r.NewPath 'www\save\file1.rpgsave')) | Should Be 'new-save'
    ($r.Notes -join ' ') | Should Match 'セーブがある'
  }
  It 'セーブの位置をゲームの本体にそろえる（古い版が二重に展開してあっても）' {
    $c = New-Case 'a7' @{ 'かくう\Game.exe' = 'x'; 'かくう\www\save\file1.rpgsave' = 'old-save' }
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'Game.exe' = 'new'; 'www\index.html' = 'i' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $r = Invoke-VersionImport $plan 'recycle' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow
    [IO.File]::ReadAllText((Join-Path $r.NewPath 'www\save\file1.rpgsave')) | Should Be 'old-save'
  }
  It 'フォルダ：古い版の横へ移す' {
    $c = New-Case 'a8'
    $f = Join-Path $c.Base 'dl\展開した'
    New-TestTree $f @{ 'Game.exe' = 'new' }
    $plan = Get-ImportPlan $c.Owned $f '1.10' @($c.Games)
    $r = Invoke-VersionImport $plan 'recycle' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow
    Test-Path -LiteralPath $f | Should Be $false
    [IO.File]::ReadAllText((Join-Path $r.NewPath 'Game.exe')) | Should Be 'new'
    Test-Path -LiteralPath $c.Old | Should Be $false
  }
  It 'アーカイブをごみ箱へ：全部うまくいったら送る' {
    $c = New-Case 'a9'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'a\Game.exe' = 'new' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $r = Invoke-VersionImport $plan 'recycle' $false 'recycle' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow
    $r.ArchiveRemoved | Should Be $true
    Test-Path -LiteralPath $zip | Should Be $false
  }
  It 'アーカイブをごみ箱へ：古い版を消せなかったら残す' {
    $c = New-Case 'a10'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'a\Game.exe' = 'new' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $fail = { param([string]$Path, [bool]$IsArchive, [bool]$Recycle) if ($Path -like '*.zip') { Remove-Item -LiteralPath $Path -Force } else { throw '使用中です' } }
    $r = Invoke-VersionImport $plan 'recycle' $false 'recycle' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $fail
    $r.OldRemoved | Should Be $false
    $r.ArchiveRemoved | Should Be $false
    Test-Path -LiteralPath $zip | Should Be $true
    Test-Path -LiteralPath $r.NewPath | Should Be $true
    ($r.Notes -join ' ') | Should Match '使用中です'
  }
  It 'ごみ箱が使えない古い版は、確かめの印がなければ何もしない' {
    $c = New-Case 'a11'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'a\Game.exe' = 'new' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    $plan.OldCanRecycle = $false
    { Invoke-VersionImport $plan 'recycle' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow } | Should Throw '元に戻せません'
    @(Get-ChildItem -LiteralPath $c.Games -Force).Count | Should Be 1
    $r = Invoke-VersionImport $plan 'recycle' $true 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow
    $r.OldRemoved | Should Be $true
    $r.OldRecycled | Should Be $false
  }
  It '計画のあとで同じ名前のものができていたら止める' {
    $c = New-Case 'a12'
    $zip = New-TestZip (Join-Path $c.Base 'dl\new.zip') @{ 'a\Game.exe' = 'new' }
    $plan = Get-ImportPlan $c.Owned $zip '1.10' @($c.Games)
    New-Item -ItemType Directory -Force $plan.NewPath | Out-Null
    { Invoke-VersionImport $plan 'recycle' $false 'keep' $c.LogDir (New-Links) '' $c.SaveDir (New-TestJob) $script:RemoveNow } | Should Throw '同じ名前'
    Test-Path -LiteralPath $c.Old | Should Be $true
  }
}
