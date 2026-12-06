# 重なった作品を片付けるときに、セーブを見つけて退避し、残すほうへ写す処理のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-saves.Tests.ps1 -EnableExit"
# 作品名はすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-identify.ps1')
. (Join-Path $root 'owned-stores.ps1')
. (Join-Path $root 'owned-rename.ps1')
. (Join-Path $root 'owned-dedupe.ps1')

function New-TextFile([string]$path, [string]$text, [datetime]$when = [datetime]::MinValue) {
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
  [IO.File]::WriteAllText($path, $text)
  if ($when -ne [datetime]::MinValue) { [IO.File]::SetLastWriteTime($path, $when) }
}
function Get-SaveRels($info) { if (-not $info) { return @() }; @($info.Files | Sort-Object) }

Describe 'Get-ItemScansMany（大きさとセーブ）' {
  $b = Join-Path $TestDrive 'scan'
  # ツクール MV：www\save
  $mv = Join-Path $b 'mv'
  New-TextFile (Join-Path $mv 'Game.exe') 'exe'
  New-TextFile (Join-Path $mv 'www\save\file1.rpgsave') 'aaaa' ([datetime]'2026-11-01')
  New-TextFile (Join-Path $mv 'www\save\global.rpgsave') 'bb' ([datetime]'2026-11-30')
  New-TextFile (Join-Path $mv 'www\img\pictures\save.png') 'png'
  # ツクール MZ：直下の save。大文字の Saves・その下のフォルダ。ティラノなど：savedata の中のファイルは拡張子を問わない
  # （Windows はフォルダ名の大文字・小文字を区別しないので、save と Save を同じ所には作れない）
  $mz = Join-Path $b 'mz'
  New-TextFile (Join-Path $mz 'save\file1.rmmzsave') 'x'
  New-TextFile (Join-Path $mz 'Saves\sub\SaveData01.dat') 'x'
  New-TextFile (Join-Path $mz 'savedata\slot.bin') 'x'
  New-TextFile (Join-Path $mz 'game\saves\1-1-LT1.save') 'x'
  # セーブ用のフォルダの外にあるもの：.sav はどこでも、ツクールの古い形は Save数字 の名前だけ
  $loose = Join-Path $b 'loose'
  New-TextFile (Join-Path $loose 'Save01.rvdata2') 'x'
  New-TextFile (Join-Path $loose 'Save1.lsd') 'x'
  New-TextFile (Join-Path $loose 'Data\Map001.rvdata2') 'x'
  New-TextFile (Join-Path $loose 'bin\progress.sav') 'x'
  New-TextFile (Join-Path $loose 'saveicon.png') 'x'
  # セーブのないもの・アーカイブ
  $none = Join-Path $b 'none'
  New-TextFile (Join-Path $none 'Game.exe') 'exe'
  $zip = Join-Path $b 'z.zip'
  New-TextFile $zip '12345'
  # つなぎの先は見ない
  $far = Join-Path $b 'far'
  New-TextFile (Join-Path $far 'save\file9.rpgsave') 'x'
  $linked = Join-Path $b 'linked'
  New-Item -ItemType Directory -Force $linked | Out-Null
  New-Item -ItemType Junction -Path (Join-Path $linked 'www') -Target $far | Out-Null

  $r = Get-ItemScansMany @($mv, $mz, $loose, $none, $zip, $linked)

  It '大きさはフォルダの中を全部足す（セーブも含む）' { $r[$mv].Size | Should Be 12 }
  It 'MV の www\save の中だけをセーブとみなす（画像の save.png は入れない）' {
    (Get-SaveRels $r[$mv].Saves) -join '|' | Should Be 'www\save\file1.rpgsave|www\save\global.rpgsave'
  }
  It 'セーブの数・大きさ・最後に書いた日' {
    $r[$mv].Saves.Count | Should Be 2
    $r[$mv].Saves.Bytes | Should Be 6
    $r[$mv].Saves.Latest | Should Be ([datetime]'2026-11-30')
    $r[$mv].Saves.TooBig | Should Be $false
  }
  It 'save・Saves・savedata・game\saves のフォルダの中は、拡張子を問わずセーブ（下のフォルダも）' {
    $rels = Get-SaveRels $r[$mz].Saves
    $rels.Count | Should Be 4
    foreach ($x in 'game\saves\1-1-LT1.save', 'Saves\sub\SaveData01.dat', 'save\file1.rmmzsave', 'savedata\slot.bin') { $rels -contains $x | Should Be $true }
  }
  It 'フォルダの外では .sav と Save数字 の名前だけ（Data の rvdata2 や saveicon は入れない）' {
    (Get-SaveRels $r[$loose].Saves) -join '|' | Should Be 'bin\progress.sav|Save01.rvdata2|Save1.lsd'
  }
  It 'セーブがなければ Saves は空' { $r[$none].Saves | Should BeNullOrEmpty }
  It 'アーカイブは大きさだけで、中は見ない' { $r[$zip].Size | Should Be 5; $r[$zip].Saves | Should BeNullOrEmpty }
  It 'つなぎ（ジャンクション）の先のセーブは数えない' { $r[$linked].Saves | Should BeNullOrEmpty }

  It '上限を超えると TooBig' {
    $old = $script:SaveMaxBytes
    try {
      $script:SaveMaxBytes = 5
      (Get-ItemScansMany @($mv))[$mv].Saves.TooBig | Should Be $true
    } finally { $script:SaveMaxBytes = $old }
  }
}

Describe 'Get-GameRoot（ゲームの本体の場所）' {
  $b = Join-Path $TestDrive 'roots'
  New-TextFile (Join-Path $b 'flat\Game.exe') 'x'
  New-TextFile (Join-Path $b 'twice\inner\Game.exe') 'x'
  New-TextFile (Join-Path $b 'mvonly\Game\www\index.html') 'x'
  New-TextFile (Join-Path $b 'plain\readme.txt') 'x'
  It '直下に印があればそのフォルダ' { Get-GameRoot (Join-Path $b 'flat') | Should Be (Join-Path $b 'flat') }
  It '二重に展開したものは中のフォルダ' { Get-GameRoot (Join-Path $b 'twice') | Should Be (Join-Path $b 'twice\inner') }
  It 'www のあるフォルダ' { Get-GameRoot (Join-Path $b 'mvonly') | Should Be (Join-Path $b 'mvonly\Game') }
  It '印がなければそのフォルダ' { Get-GameRoot (Join-Path $b 'plain') | Should Be (Join-Path $b 'plain') }
}

Describe 'Invoke-DedupeDelete とセーブ' {
  # $base に、古い版（セーブあり）と新しい版を作り、組を返す。$Extra で手を加える
  function New-SaveCase([string]$base, [scriptblock]$Extra = $null) {
    $old = Join-Path $base 'RJ00000001 かくう v1.00'
    $new = Join-Path $base 'RJ00000001 かくう v1.02'
    New-TextFile (Join-Path $old 'Game.exe') 'exe'
    New-TextFile (Join-Path $old 'www\save\file1.rpgsave') 'old-file1' ([datetime]'2026-11-01')
    New-TextFile (Join-Path $old 'www\save\global.rpgsave') 'old-global' ([datetime]'2026-11-02')
    New-TextFile (Join-Path $new 'Game.exe') 'exe'
    New-TextFile (Join-Path $new 'www\index.html') 'x'
    if ($Extra) { & $Extra $base }
    $items = @(Get-ChildItem -LiteralPath $base | ForEach-Object { New-DedupeItem $_.FullName (-not $_.PSIsContainer) })
    $groups = @(Get-DuplicateGroups $items)
    foreach ($g in $groups) { Set-DefaultKeep $g }
    Set-DedupeScans $groups
    @{ Groups = $groups; Old = $old; New = $new; Logs = (Join-Path $base '..\logs'); Saves = (Join-Path $base '..\save-backups') }
  }
  $plain = { param([string]$Path, [bool]$IsArchive, [bool]$Recycle) Remove-Item -LiteralPath $Path -Recurse -Force }
  $links = @{ Same = @{}; Diff = @{} }

  It '集めたとき、古いほうにセーブの数が付く' {
    $c = New-SaveCase (Join-Path $TestDrive 's0\g')
    $o = @($c.Groups[0].Items | Where-Object { $_.Path -eq $c.Old })[0]
    $o.Saves.Count | Should Be 2
    $o.Delete | Should Be $true
  }
  It '写してから消す：退避し、残すほうへ同じ場所に写し、古いほうを消す' {
    $c = New-SaveCase (Join-Path $TestDrive 's1\g')
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'copy' $c.Saves
    $r.Done | Should Be 1
    Test-Path -LiteralPath $c.Old | Should Be $false
    Get-Content -LiteralPath (Join-Path $c.New 'www\save\file1.rpgsave') -Raw | Should Be 'old-file1'
    Get-Content -LiteralPath (Join-Path $c.New 'www\save\global.rpgsave') -Raw | Should Be 'old-global'
    $r.SavesBackedUp | Should Be 1
    $r.SavesCopied | Should Be 2
    $bk = Join-Path $r.SaveBackupDir 'RJ00000001\RJ00000001 かくう v1.00\www\save\file1.rpgsave'
    Get-Content -LiteralPath $bk -Raw | Should Be 'old-file1'
    $e = @((Get-Content -LiteralPath $r.Log -Raw -Encoding UTF8 | ConvertFrom-Json).entries)[0]
    $e.saveBackup | Should Be (Join-Path $r.SaveBackupDir 'RJ00000001\RJ00000001 かくう v1.00')
    $e.savesCopied | Should Be 2
    $e.done | Should Be $true
  }
  It '退避だけして消す：残すほうには写さない' {
    $c = New-SaveCase (Join-Path $TestDrive 's2\g')
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'backup' $c.Saves
    $r.Done | Should Be 1
    Test-Path -LiteralPath (Join-Path $c.New 'www\save') | Should Be $false
    $r.SavesBackedUp | Should Be 1
    $r.SavesCopied | Should Be 0
    Test-Path -LiteralPath (Join-Path $r.SaveBackupDir 'RJ00000001\RJ00000001 かくう v1.00\www\save\global.rpgsave') | Should Be $true
  }
  It '残すほうにもうセーブがあれば、写さずに退避だけして知らせる（混ぜない）' {
    $c = New-SaveCase (Join-Path $TestDrive 's3\g') { param($b) New-TextFile (Join-Path $b 'RJ00000001 かくう v1.02\www\save\file1.rpgsave') 'new-file1' }
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'copy' $c.Saves
    $r.Done | Should Be 1
    Get-Content -LiteralPath (Join-Path $c.New 'www\save\file1.rpgsave') -Raw | Should Be 'new-file1'
    Test-Path -LiteralPath (Join-Path $c.New 'www\save\global.rpgsave') | Should Be $false
    $r.SavesCopied | Should Be 0
    @($r.SaveNotes | Where-Object { $_ -match '残すほうにもセーブ' }).Count | Should Be 1
  }
  It '残すほうが二重に展開してあっても、ゲームの本体の位置をそろえて写す' {
    $c = New-SaveCase (Join-Path $TestDrive 's4\g') {
      param($b)
      $n = Join-Path $b 'RJ00000001 かくう v1.02'
      Remove-Item -LiteralPath $n -Recurse -Force
      New-TextFile (Join-Path $n 'かくう\Game.exe') 'exe'
      New-TextFile (Join-Path $n 'かくう\www\index.html') 'x'
    }
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'copy' $c.Saves
    $r.SavesCopied | Should Be 2
    Get-Content -LiteralPath (Join-Path $c.New 'かくう\www\save\file1.rpgsave') -Raw | Should Be 'old-file1'
  }
  It '消すものが 2 つともセーブを持つとき、最後に書いたのが新しいほうだけを写す（両方とも退避する）' {
    $c = New-SaveCase (Join-Path $TestDrive 's5\g') {
      param($b)
      $mid = Join-Path $b 'RJ00000001 かくう v1.01'
      New-TextFile (Join-Path $mid 'Game.exe') 'exe'
      New-TextFile (Join-Path $mid 'www\save\file1.rpgsave') 'mid-file1' ([datetime]'2026-11-20')
    }
    foreach ($it in $c.Groups[0].Items) { $it.Delete = $it.Path -ne $c.New }
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'copy' $c.Saves
    $r.Done | Should Be 2
    $r.SavesBackedUp | Should Be 2
    $r.SavesCopied | Should Be 1
    Get-Content -LiteralPath (Join-Path $c.New 'www\save\file1.rpgsave') -Raw | Should Be 'mid-file1'
    Test-Path -LiteralPath (Join-Path $c.New 'www\save\global.rpgsave') | Should Be $false
  }
  It '残すほうがアーカイブなら、写さずに退避だけして知らせる' {
    $c = New-SaveCase (Join-Path $TestDrive 's6\g') {
      param($b)
      Remove-Item -LiteralPath (Join-Path $b 'RJ00000001 かくう v1.02') -Recurse -Force
      New-TextFile (Join-Path $b 'RJ00000001 かくう v1.02.zip') 'zip'
    }
    foreach ($it in $c.Groups[0].Items) { $it.Keep = $it.IsArchive; $it.Delete = -not $it.IsArchive }
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'copy' $c.Saves
    $r.Done | Should Be 1
    $r.SavesBackedUp | Should Be 1
    $r.SavesCopied | Should Be 0
    @($r.SaveNotes | Where-Object { $_ -match 'アーカイブ' }).Count | Should Be 1
  }
  It 'セーブが上限を超えるものは消さない' {
    $c = New-SaveCase (Join-Path $TestDrive 's7\g')
    $old = $script:SaveMaxBytes
    try {
      $script:SaveMaxBytes = 5
      $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'copy' $c.Saves
    } finally { $script:SaveMaxBytes = $old }
    $r.Done | Should Be 0
    Test-Path -LiteralPath $c.Old | Should Be $true
    @($r.Failed | Where-Object { $_.Reason -match '1 GB' }).Count | Should Be 1
  }
  It '退避できなければ消さない' {
    $c = New-SaveCase (Join-Path $TestDrive 's8\g')
    $blocker = Join-Path $TestDrive 's8\file-not-dir'
    New-TextFile $blocker 'x'
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'copy' $blocker
    $r.Done | Should Be 0
    Test-Path -LiteralPath $c.Old | Should Be $true
    @($r.Failed | Where-Object { $_.Reason -match '退避できなかった' }).Count | Should Be 1
  }
  It '退避先を渡さないときは、セーブのあるものを消さない' {
    $c = New-SaveCase (Join-Path $TestDrive 's9\g')
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain
    $r.Done | Should Be 0
    Test-Path -LiteralPath $c.Old | Should Be $true
  }
  It '集めたあとで遊んで増えたセーブも、消すときに見つけて退避する' {
    $c = New-SaveCase (Join-Path $TestDrive 's10\g')
    New-TextFile (Join-Path $c.Old 'www\save\file2.rpgsave') 'played-later'
    $r = Invoke-DedupeDelete $c.Groups $c.Logs $links '' $plain 'backup' $c.Saves
    Get-Content -LiteralPath (Join-Path $r.SaveBackupDir 'RJ00000001\RJ00000001 かくう v1.00\www\save\file2.rpgsave') -Raw | Should Be 'played-later'
  }
  It 'セーブのない組は今までどおり（退避のフォルダを作らない）' {
    $base = Join-Path $TestDrive 's11\g'
    foreach ($n in 'RJ00000002 べつ v1', 'RJ00000002 べつ v2') { New-TextFile (Join-Path $base "$n\Game.exe") 'exe' }
    $items = @(Get-ChildItem -LiteralPath $base -Directory | ForEach-Object { New-DedupeItem $_.FullName $false })
    $groups = @(Get-DuplicateGroups $items); foreach ($g in $groups) { Set-DefaultKeep $g }; Set-DedupeScans $groups
    $sv = Join-Path $TestDrive 's11\save-backups'
    $r = Invoke-DedupeDelete $groups (Join-Path $TestDrive 's11\logs') $links '' $plain 'copy' $sv
    $r.Done | Should Be 1
    $r.SaveBackupDir | Should Be ''
    Test-Path -LiteralPath $sv | Should Be $false
  }
}
