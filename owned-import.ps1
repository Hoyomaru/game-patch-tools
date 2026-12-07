# owned-import.ps1 — 所持チェックの「新しい版を取り込む」処理（画面なし）。
# owned-core.ps1・owned-identify.ps1・owned-rename.ps1・owned-dedupe.ps1・owned-updates.ps1・owned-web-core.ps1 のあとに読み込みます。
# 落としたアーカイブを古い版の横に展開し、セーブを引き継いで古い版を片付け、フォルダ名の版を新しくします。ネットには何も送りません。
# 展開のしかた：
#   ・zip は .NET で読む（追加のインストールなし。名前は UTF-8 の印があれば UTF-8、なければ日本語の Windows の CP932）
#   ・7z・rar は 7-Zip か NanaZip があればそれで（♥ などを含む名前も、パスワード付きの判定も確か）、
#     なければ Windows に入っている tar.exe（libarchive）で。tar.exe は PC の文字コード（日本語の Windows なら CP932）で
#     表せない文字（♥ など）を含む名前・パスを扱えないので、そのときは理由を出して 7-Zip を入れるか展開したフォルダを選んでもらう

# 展開の途中に置く作業用のフォルダの名前の頭（古い版と同じフォルダに作る。最後は名前を変えるだけで済むように）
$script:ImportTempPrefix = '.gpt-import-'

# アーカイブの中で数えないもの（Mac の付けるもの、エクスプローラーの付けるもの）
$script:ImportJunkDirs = @('__MACOSX')
$script:ImportJunkFiles = @('desktop.ini', 'Thumbs.db', '.DS_Store')

Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

# Windows に入っている tar.exe（bsdtar）。Git などの GNU tar を拾わないよう、場所を決めて使う。なければ ''
function Get-TarPath {
  $p = Join-Path $env:SystemRoot 'System32\tar.exe'
  if ([IO.File]::Exists($p)) { return $p }
  return ''
}

# 7-Zip（7z.exe）か NanaZip（NanaZipC.exe）。なければ ''
function Get-SevenZipPath {
  foreach ($pf in @($env:ProgramW6432, $env:ProgramFiles, ${env:ProgramFiles(x86)})) {
    if (-not $pf) { continue }
    $p = Join-Path $pf '7-Zip\7z.exe'
    if ([IO.File]::Exists($p)) { return $p }
  }
  # NanaZip（ストアのアプリ）は WindowsApps の実行エイリアスで呼べる
  if ($env:LOCALAPPDATA) {
    $n = Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\NanaZipC.exe'
    if (Test-Path -LiteralPath $n) { return $n }
  }
  return ''
}

# アーカイブを何で展開するか：'zip'（.NET）/ '7zip' / 'tar' / ''（展開できるものがない）
function Get-ImportExtractor([string]$Archive, $SevenZip = 'auto') {
  if ($Archive -match '(?i)\.zip$') { return 'zip' }
  $sz = if ($SevenZip -eq 'auto') { Get-SevenZipPath } else { [string]$SevenZip }
  if ($sz) { return '7zip' }
  if (Get-TarPath) { return 'tar' }
  return ''
}

# 取り込めるアーカイブの名前か。だめなら理由、よければ ''
function Get-ImportArchiveProblem([string]$Path) {
  $name = [IO.Path]::GetFileName($Path)
  if ($name -match '(?i)\.part0*(\d+)\.rar$' -and [int]$Matches[1] -gt 1) {
    return '分割したアーカイブの 2 つ目以降です。1 つ目（.part1.rar など）を選んでください。'
  }
  if ($name -match '(?i)\.(\d{3}|z\d{2}|r\d{2})$') {
    return '分割したアーカイブ（.001・.z01 など）は展開できません。ほかのツールで展開して、「展開したフォルダを選ぶ」で選んでください。'
  }
  if ($name -notmatch '(?i)\.(zip|7z|rar)$') { return '取り込めるのは zip・7z・rar のアーカイブか、展開したフォルダです。' }
  return ''
}

# 展開のエラーの文（tar.exe・7-Zip）を、することがわかる文にする
function ConvertTo-ImportExpandError([string]$Err) {
  $tool = 'ほかのツール（7-Zip など）で展開して、「展開したフォルダを選ぶ」で選んでください。'
  if ($Err -match '(?i)passphrase|encrypt|wrong password') { return "パスワード付きのアーカイブは展開できません。$tool" }
  if ($Err -match '(?i)no space|disk full|not enough space') { return 'ドライブの空きが足りないので、展開できませんでした。古い版と同じドライブの空きを増やしてください。' }
  if ($Err -match '(?i)unreadable filename|failed to open') {
    return "名前に、この PC の文字コードで表せない文字（♥ など）があるので、Windows の機能では展開できませんでした。7-Zip か NanaZip を入れると展開できます。または、$tool"
  }
  if ($Err -match '(?i)unrecognized archive format|truncated|damaged|corrupt|invalid|bad .* header|unsupported|can ?not open the file as archive|is not archive|unexpected end|data error|crc failed|headers error') {
    return "アーカイブが壊れているか、読めない形式です。落とし直すか、$tool"
  }
  $last = @($Err -split "`r?`n" | Where-Object { $_.Trim() } | Where-Object { $_ -notmatch 'Error exit delayed' }) | Select-Object -Last 1
  return "展開できませんでした（$(([string]$last).Trim())）。$tool"
}

# 展開のコマンドを動かす。標準出力・標準エラーの行のうち $ProgressRe に当たるものを数えて $Job.Done を進める。
# $Job.CancelRequested が立ったら止めて throw 'cancelled'。
# 戻り値: ExitCode / OutCount（進み具合でない標準出力の空でない行の数）/ Err（標準エラーの行。最後の 30 行まで）
function Invoke-ExtractProcess([string]$Exe, [string[]]$Arguments, $Job = $null, [string]$ProgressRe = '') {
  $quoted = @($Arguments | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } })
  $psi = New-Object Diagnostics.ProcessStartInfo $Exe, ($quoted -join ' ')
  $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
  $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
  $p = [Diagnostics.Process]::Start($psi)
  try {
    # パスワードを聞かれても答えない（パスワード付きはすぐ失敗にする）
    $p.StandardInput.Close()
    $errs = New-Object System.Collections.Generic.List[string]
    $outCount = 0
    $readers = @($p.StandardOutput, $p.StandardError)
    $tasks = @($readers[0].ReadLineAsync(), $readers[1].ReadLineAsync())
    $open = 2
    while ($open -gt 0) {
      if ($Job -and $Job.CancelRequested) {
        try { $p.Kill() } catch { }
        [void]$p.WaitForExit(10000)
        throw 'cancelled'
      }
      $i = [Threading.Tasks.Task]::WaitAny([Threading.Tasks.Task[]]@($tasks | Where-Object { $_ }), 250)
      if ($i -lt 0) { continue }
      for ($k = 0; $k -lt 2; $k++) {
        $t = $tasks[$k]
        if (-not $t -or -not $t.IsCompleted) { continue }
        $line = $t.Result
        if ($null -eq $line) { $tasks[$k] = $null; $open--; continue }
        if ($ProgressRe -and $line -match $ProgressRe) { if ($Job) { $Job.Done = [int]$Job.Done + 1 } }
        elseif ($k -eq 1) { $errs.Add($line); if ($errs.Count -gt 30) { $errs.RemoveAt(0) } }
        elseif ($line.Trim()) { $outCount++ }
        $tasks[$k] = $readers[$k].ReadLineAsync()
      }
    }
    $p.WaitForExit()
    return [pscustomobject]@{ ExitCode = $p.ExitCode; OutCount = $outCount; Err = ($errs -join "`n") }
  } finally { $p.Dispose() }
}

# 作業用に作ったフォルダを消す（作ったものなので、ごみ箱には送らない）。消せなくても止まらない
function Remove-ImportTemp([string]$Dir) {
  if (-not $Dir -or -not [IO.Directory]::Exists($Dir)) { return }
  try { Remove-Item -LiteralPath $Dir -Recurse -Force -ErrorAction Stop } catch { }
}

# zip を .NET で展開する。先に全部の名前を確かめ、外へ書き出す名前（..\・ドライブ名など）があれば何も書かない
function Expand-ZipArchive([string]$Archive, [string]$Dest, $Job = $null) {
  $broken = 'パスワード付きか、壊れているか、読めない形式のアーカイブです。落とし直すか、ほかのツール（7-Zip など）で展開して、「展開したフォルダを選ぶ」で選んでください。'
  $root = [IO.Path]::GetFullPath($Dest).TrimEnd('\') + '\'
  try { $zip = [IO.Compression.ZipFile]::Open($Archive, [IO.Compression.ZipArchiveMode]::Read, [Text.Encoding]::GetEncoding(932)) }
  catch [IO.InvalidDataException] { throw $broken }
  # .NET はパスワード付きの中身を確かめずに（壊れた中身のまま）書き出すので、先に暗号の印（汎用フラグの 1 ビット目）を見る
  $flag = [IO.Compression.ZipArchiveEntry].GetField('_generalPurposeBitFlag', [Reflection.BindingFlags]'NonPublic,Instance')
  try {
    if ($flag) {
      foreach ($e in $zip.Entries) {
        if ([int]$flag.GetValue($e) -band 1) { throw 'パスワード付きのアーカイブは展開できません。ほかのツール（7-Zip など）で展開して、「展開したフォルダを選ぶ」で選んでください。' }
      }
    }
    $todo = New-Object System.Collections.Generic.List[object]
    foreach ($e in $zip.Entries) {
      $rel = $e.FullName.Replace('/', '\')
      if (-not $rel.Trim('\')) { continue }
      try { $full = [IO.Path]::GetFullPath([IO.Path]::Combine($root, $rel)) }
      catch { throw "アーカイブの中に Windows で使えない名前があるので、展開しませんでした（$rel）。" }
      if (-not $full.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw 'アーカイブの中に外へ書き出す名前（..\ など）があるので、展開しませんでした。' }
      $todo.Add(@($e, $full, ($rel.EndsWith('\'))))
    }
    if ($Job) { $Job.Total = $todo.Count; $Job.Done = 0 }
    [void][IO.Directory]::CreateDirectory($Dest)
    foreach ($x in $todo) {
      if ($Job -and $Job.CancelRequested) { throw 'cancelled' }
      if ($x[2]) { [void][IO.Directory]::CreateDirectory($x[1]) }
      else {
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($x[1]))
        try { [IO.Compression.ZipFileExtensions]::ExtractToFile($x[0], $x[1], $true) }
        catch [IO.InvalidDataException] { throw $broken }
      }
      if ($Job) { $Job.Done = [int]$Job.Done + 1 }
    }
  } finally { $zip.Dispose() }
}

# 7-Zip（NanaZip）で展開する。-p に違う文字を渡しておき、パスワード付きは聞かずに失敗させる
function Expand-SevenZipArchive([string]$Exe, [string]$Archive, [string]$Dest, $Job = $null) {
  $list = Invoke-ExtractProcess $Exe @('l', '-ba', '-pX', $Archive) $Job
  if ($list.ExitCode -ne 0) { throw (ConvertTo-ImportExpandError $list.Err) }
  if ($Job) { $Job.Total = $list.OutCount; $Job.Done = 0 }
  [void][IO.Directory]::CreateDirectory($Dest)
  $r = Invoke-ExtractProcess $Exe @('x', '-y', '-bb1', '-bsp0', '-pX', "-o$Dest", $Archive) $Job '^- '
  if ($r.ExitCode -ne 0) { throw (ConvertTo-ImportExpandError $r.Err) }
}

# Windows の tar.exe で展開する（7-Zip がないとき）。-v の「x 名前」の行で進み具合を数える
function Expand-TarArchive([string]$Exe, [string]$Archive, [string]$Dest, $Job = $null) {
  $list = Invoke-ExtractProcess $Exe @('-tf', $Archive) $Job
  if ($list.ExitCode -ne 0) { throw (ConvertTo-ImportExpandError $list.Err) }
  if ($Job) { $Job.Total = $list.OutCount; $Job.Done = 0 }
  [void][IO.Directory]::CreateDirectory($Dest)
  $r = Invoke-ExtractProcess $Exe @('-xvf', $Archive, '-C', $Dest) $Job '^x '
  if ($r.ExitCode -ne 0) { throw (ConvertTo-ImportExpandError $r.Err) }
}

# $Archive を $Dest（まだないこと）へ展開する。$Job があれば進み具合（Done / Total）と「やめる」を見る。
# $SevenZip: 'auto'（探す）か 7-Zip の場所か ''（使わない）。失敗した・やめたときは $Dest を消してから throw（やめたときは 'cancelled'）
function Expand-ImportArchive([string]$Archive, [string]$Dest, $Job = $null, $SevenZip = 'auto') {
  if ([IO.Directory]::Exists($Dest) -or [IO.File]::Exists($Dest)) { throw "展開先がもうあります: $Dest" }
  $sz = if ($SevenZip -eq 'auto') { Get-SevenZipPath } else { [string]$SevenZip }
  try {
    switch (Get-ImportExtractor $Archive $sz) {
      'zip'  { Expand-ZipArchive $Archive $Dest $Job }
      '7zip' { Expand-SevenZipArchive $sz $Archive $Dest $Job }
      'tar'  { Expand-TarArchive (Get-TarPath) $Archive $Dest $Job }
      default { throw '7z・rar を展開できるものがありません。7-Zip か NanaZip を入れるか、ほかのツールで展開して、「展開したフォルダを選ぶ」で選んでください。' }
    }
    if ($Job) { $Job.Done = $Job.Total }
  } catch {
    Remove-ImportTemp $Dest
    throw
  }
}


# 展開したものの中身の場所：中が 1 つのフォルダだけ（数えないものは除く）で、そこがゲームの印のあるフォルダでなければ、その中へ入る（3 階層まで）。
# 「作品.zip の中の 作品\Game.exe」を「新しい名前\作品\Game.exe」にしないため
function Get-ImportContentRoot([string]$Dir) {
  $cur = $Dir
  for ($i = 0; $i -lt 3; $i++) {
    if (Test-GameFolder $cur) { break }
    $files = @([IO.Directory]::GetFiles($cur) | Where-Object { $script:ImportJunkFiles -notcontains [IO.Path]::GetFileName($_) })
    $dirs = @([IO.Directory]::GetDirectories($cur) | Where-Object { $script:ImportJunkDirs -notcontains [IO.Path]::GetFileName($_) })
    if ($files.Count -or $dirs.Count -ne 1) { break }
    $cur = $dirs[0]
  }
  return $cur
}

# 3 階層下までにゲームの印のあるフォルダがあるか
function Test-ImportHasGame([string]$Dir) { return [bool](Test-GameFolder (Get-GameRoot $Dir)) }

# $Path が $Base と同じか、その中か（大文字小文字は区別しない）
function Test-SameOrUnder([string]$Path, [string]$Base) {
  $p = $Path.TrimEnd('\'); $b = $Base.TrimEnd('\')
  return ($p -ieq $b) -or $p.StartsWith($b + '\', [StringComparison]::OrdinalIgnoreCase)
}

# 取り込みの計画。$Owned は持っている作品の 1 件（Code / Path）。$Source は落としたアーカイブか、展開したフォルダ。
# だめなら throw（することがわかる文）。
# 戻り値: Code / OldPath / OldIsArchive / OldSaves（ConvertTo-SaveInfo の形か $null）/ OldCanRecycle /
#   Source / SourceIsArchive / SourceCanRecycle / Version / NewName / NewPath
function Get-ImportPlan($Owned, [string]$Source, [string]$Version, [string[]]$GameDirs) {
  $old = if ($Owned -and $Owned.Path) { ([string]$Owned.Path).TrimEnd('\') } else { '' }
  if (-not $old -or -not (Test-Path -LiteralPath $old)) { throw '古い版が見つかりません。「AS で更新を調べる」をやり直してください。' }
  if (-not (Test-PathUnderDirs $old $GameDirs)) { throw '古い版が設定のゲームフォルダの中にないので、取り込めません。' }
  $Source = ([string]$Source).Trim()
  if (-not $Source) { throw '取り込むアーカイブか、展開したフォルダを選んでください。' }
  try { $Source = [IO.Path]::GetFullPath($Source).TrimEnd('\') } catch { throw "その場所は使えません: $Source" }
  $isFile = [IO.File]::Exists($Source)
  if (-not $isFile -and -not [IO.Directory]::Exists($Source)) { throw "見つかりません: $Source" }

  $oldIsArchive = [IO.File]::Exists($old)
  $parent = Split-Path -Parent $old
  $readable = '数字と . - _ で入れてください（1.10 / v1.10 / 2023-11-13 など）。'
  $ver = ConvertTo-FolderVersionText $Version
  if (-not $ver) { throw "新しい版を入れてください。$readable" }
  $oldName = if ($oldIsArchive) { [IO.Path]::GetFileNameWithoutExtension($old) } else { Split-Path -Leaf $old }
  $newName = New-VersionedName $oldName $ver ''
  if (-not (Test-VersionReadBack $newName $ver '')) { throw "「$ver」はフォルダ名の版として読めない形です。$readable" }
  $newPath = Join-Path $parent $newName
  if ($newPath -ieq $old) { throw '古い版と同じ名前になります。新しい版を入れてください。' }

  if ($isFile) {
    $why = Get-ImportArchiveProblem $Source
    if ($why) { throw $why }
  } else {
    if ((Test-SameOrUnder $Source $old) -or (Test-SameOrUnder $old $Source)) { throw '古い版のフォルダ（とその中・それを含むフォルダ）は選べません。新しい版を展開したフォルダを選んでください。' }
    foreach ($g in @($GameDirs)) { if ($g -and (Test-SameOrUnder $g $Source)) { throw 'ゲームフォルダそのもの（とそれを含むフォルダ）は選べません。' } }
    if ([IO.Path]::GetPathRoot($Source) -ine [IO.Path]::GetPathRoot($old)) {
      throw '古い版と別のドライブのフォルダは取り込めません。アーカイブを選ぶか、フォルダを古い版と同じドライブへ移してから選んでください。'
    }
    if (-not (Test-ImportHasGame $Source)) { throw 'そのフォルダにはゲームが見つかりません（.exe・www などがありません）。' }
  }
  # 展開したフォルダが、もう新しい名前で古い版の横にあるときは、それを使う
  $inPlace = (-not $isFile) -and ($Source -ieq $newPath)
  if (-not $inPlace -and (Test-Path -LiteralPath $newPath)) { throw "同じ名前のものがもうあります: $newName" }

  [pscustomobject]@{
    Code = [string]$Owned.Code; OldPath = $old; OldIsArchive = $oldIsArchive
    OldSaves = $(if ($oldIsArchive) { $null } else { ConvertTo-SaveInfo ([OwnedScan]::Of($old)) })
    OldCanRecycle = (Test-RecycleAvailable $old)
    Source = $Source; SourceIsArchive = $isFile; SourceCanRecycle = $(if ($isFile) { Test-RecycleAvailable $Source } else { $false })
    Version = $ver; NewName = $newName; NewPath = $newPath
  }
}

# 取り込む。$Plan は Get-ImportPlan の戻り値。
#   $OldMode: 'recycle'（重なった作品と同じく、セーブを退避して新しい版へ写し、古い版を消す）/ 'keep'（新しい版にセーブを写すだけ）
#   $HardOk: ごみ箱が使えない場所の古い版も消してよいか（元に戻せない）
#   $ArchiveMode: 'keep' / 'recycle'（全部うまくいったときだけ、落としたアーカイブをごみ箱へ。ごみ箱が使えない場所なら送らずに知らせる）
#   $Remover: 消し方（Invoke-DedupeDelete と同じ形。省略でごみ箱へ）
# 新しい版を置く前の失敗・やめたときは、古い版に触らずに throw する。置いたあとの失敗（古い版を消せないなど）は Notes で知らせる。
# 戻り値: NewPath / OldPath / OldRemoved / OldRecycled（ごみ箱へ送った）/ SavesBackedUp / SavesCopied / SaveBackupDir / Log（消した記録。なければ ''）/ ArchiveRemoved / Notes
function Invoke-VersionImport($Plan, [string]$OldMode, [bool]$HardOk, [string]$ArchiveMode, [string]$LogDir, $Links, [string]$LinksPath,
    [string]$SaveBackupDir, $Job = $null, [scriptblock]$Remover = $null, $SevenZip = 'auto') {
  if (-not $Remover) { $Remover = $script:DefaultRemover }
  $old = $Plan.OldPath; $new = $Plan.NewPath
  $notes = New-Object System.Collections.Generic.List[string]
  $say = { param([string]$m) if ($Job) { $Job.Message = $m } }

  # ---- 始める前に確かめ直す ----
  if (-not (Test-Path -LiteralPath $old)) { throw '古い版が見つかりません。' }
  $inPlace = (-not $Plan.SourceIsArchive) -and ($Plan.Source -ieq $new)
  if (-not $inPlace -and (Test-Path -LiteralPath $new)) { throw "同じ名前のものがもうあります: $($Plan.NewName)" }
  if (-not (Test-Path -LiteralPath $Plan.Source)) { throw "見つかりません: $($Plan.Source)" }
  if ($OldMode -eq 'recycle' -and -not $Plan.OldCanRecycle -and -not $HardOk) {
    throw '古い版はごみ箱が使えない場所（USB メモリやネットワークのドライブなど）にあり、消すと元に戻せません。消してよいか確かめてから、もう一度押してください。'
  }

  # ---- 1. 新しい版を古い版の横に置く ----
  if ($Plan.SourceIsArchive) {
    $tmp = Join-Path (Split-Path -Parent $old) ($script:ImportTempPrefix + (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
    & $say '展開しています…'
    Expand-ImportArchive $Plan.Source $tmp $Job $SevenZip
    try {
      $content = Get-ImportContentRoot $tmp
      if (-not (Test-ImportHasGame $content)) {
        throw 'アーカイブの中にゲームが見つかりませんでした（.exe・www などがありません）。パッチだけのアーカイブかもしれません。古い版はそのままです。'
      }
      if ($Job -and $Job.CancelRequested) { throw 'cancelled' }
      if (Test-Path -LiteralPath $new) { throw "同じ名前のものがもうあります: $($Plan.NewName)" }
      [IO.Directory]::Move($content, $new)
    } finally {
      Remove-ImportTemp $tmp
    }
  } elseif (-not $inPlace) {
    & $say 'フォルダを移しています…'
    try { [IO.Directory]::Move($Plan.Source, $new) }
    catch { throw "展開したフォルダを移せませんでした（$($_.Exception.InnerException.Message)$($_.Exception.Message)）。そのフォルダを開いているアプリを閉じてください。" }
  }
  # ここから先は「やめる」を見ない（新しい版はもう置いたので、終わりまで進める）

  # ---- 2. セーブと古い版 ----
  $oldRemoved = $false; $backedUp = 0; $copied = 0; $saveDir = ''; $log = ''
  if ($OldMode -eq 'recycle') {
    & $say '古い版のセーブを退避して、古い版を消しています…'
    $keep = New-DedupeItem $new $false
    $del = New-DedupeItem $old ([bool]$Plan.OldIsArchive)
    $del.Delete = $true
    $del.CanRecycle = [bool]$Plan.OldCanRecycle
    try { $del.Size = if ($Plan.OldIsArchive) { (New-Object IO.FileInfo $old).Length } else { [long]([OwnedScan]::Of($old)).Size } } catch { }
    $group = [pscustomobject]@{ Key = $Plan.NewName; How = 'code'; Items = @($keep, $del) }
    $r = Invoke-DedupeDelete @($group) $LogDir $Links $LinksPath $Remover 'copy' $SaveBackupDir
    $oldRemoved = ($r.Done -ge 1)
    $backedUp = [int]$r.SavesBackedUp; $copied = [int]$r.SavesCopied; $saveDir = [string]$r.SaveBackupDir; $log = [string]$r.Log
    foreach ($n in @($r.SaveNotes)) { $notes.Add([string]$n) }
    foreach ($f in @($r.Failed)) { $notes.Add("古い版を消せませんでした（$($f.Reason)）。新しい版は置いてあります。古い版は「重なった作品」で消せます。") }
  } elseif (-not $Plan.OldIsArchive) {
    $saves = ConvertTo-SaveInfo ([OwnedScan]::Of($old))
    if ($saves) {
      if ($saves.TooBig) { $notes.Add('古い版のセーブらしいものが 1 GB を超える（か多すぎる）ので、写していません。') }
      elseif (ConvertTo-SaveInfo ([OwnedScan]::Of($new))) { $notes.Add('新しい版にもうセーブがあるので、古い版のセーブは写していません（混ぜると、片方のセーブが見えなくなることがあるため）。古い版は残してあります。') }
      else {
        & $say 'セーブを写しています…'
        try {
          $c = Copy-SaveFiles $old $saves.Files $new @(Get-SaveTargetRels $old $saves.Files $new)
          $copied = [int]$c.Copied
        } catch { $notes.Add("セーブを写せませんでした（$($_.Exception.Message)）。古い版に残っています。") }
      }
    }
  }

  # ---- 3. 落としたアーカイブ ----
  $archiveRemoved = $false
  if ($ArchiveMode -eq 'recycle' -and $Plan.SourceIsArchive -and (Test-Path -LiteralPath $Plan.Source)) {
    if ($OldMode -eq 'recycle' -and -not $oldRemoved) { $notes.Add('古い版を消せなかったので、落としたアーカイブは残しました。') }
    elseif (-not $Plan.SourceCanRecycle) { $notes.Add('落としたアーカイブはごみ箱が使えない場所にあるので、残しました。') }
    else {
      try { & $Remover ([string]$Plan.Source) $true $true; $archiveRemoved = $true }
      catch { $notes.Add("落としたアーカイブをごみ箱へ送れませんでした（$($_.Exception.Message)）。") }
    }
  }

  [pscustomobject]@{
    NewPath = $new; OldPath = $old; OldRemoved = $oldRemoved; OldRecycled = [bool]($oldRemoved -and $Plan.OldCanRecycle); SavesBackedUp = $backedUp; SavesCopied = $copied
    SaveBackupDir = $saveDir; Log = $log; ArchiveRemoved = $archiveRemoved; Notes = $notes.ToArray()
  }
}
