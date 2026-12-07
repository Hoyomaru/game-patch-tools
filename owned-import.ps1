# owned-import.ps1 — 所持チェックの「新しい版を取り込む」処理（画面なし）。
# owned-core.ps1・owned-identify.ps1・owned-rename.ps1・owned-dedupe.ps1・owned-updates.ps1・owned-web-core.ps1 のあとに読み込みます。
# 落としたアーカイブ（zip・7z・rar）を Windows に入っている tar.exe（libarchive）で古い版の横に展開し、
# セーブを引き継いで古い版を片付け、フォルダ名の版を新しくします。ネットには何も送りません。

# 展開の途中に置く作業用のフォルダの名前の頭（古い版と同じフォルダに作る。最後は名前を変えるだけで済むように）
$script:ImportTempPrefix = '.gpt-import-'

# アーカイブの中で数えないもの（Mac の付けるもの、エクスプローラーの付けるもの）
$script:ImportJunkDirs = @('__MACOSX')
$script:ImportJunkFiles = @('desktop.ini', 'Thumbs.db', '.DS_Store')

# Windows に入っている tar.exe（bsdtar）。Git などの GNU tar を拾わないよう、場所を決めて使う
function Get-TarPath {
  $p = Join-Path $env:SystemRoot 'System32\tar.exe'
  if (-not [IO.File]::Exists($p)) { throw 'この Windows にはアーカイブを展開する tar.exe がありません。ほかのツールで展開して、「展開したフォルダを選ぶ」で選んでください。' }
  return $p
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

# tar.exe のエラーの文を、することがわかる文にする
function ConvertTo-ImportExpandError([string]$Err) {
  $tool = 'ほかのツール（7-Zip など）で展開して、「展開したフォルダを選ぶ」で選んでください。'
  if ($Err -match '(?i)passphrase|encrypt') { return "パスワード付きのアーカイブは展開できません。$tool" }
  if ($Err -match '(?i)no space|disk full|not enough space') { return 'ドライブの空きが足りないので、展開できませんでした。古い版と同じドライブの空きを増やしてください。' }
  if ($Err -match '(?i)unrecognized archive format|truncated|damaged|corrupt|invalid|bad .* header|unsupported') {
    return "アーカイブが壊れているか、読めない形式です。落とし直すか、$tool"
  }
  $last = @($Err -split "`r?`n" | Where-Object { $_.Trim() } | Where-Object { $_ -notmatch 'Error exit delayed' }) | Select-Object -Last 1
  return "展開できませんでした（$(([string]$last).Trim())）。$tool"
}

# tar.exe を動かす。-v の展開なら、標準エラーの「x 名前」の行を数えて $Job.Done を進める。
# $Job.CancelRequested が立ったら止めて throw 'cancelled'。戻り値: ExitCode / Out / Err（エラーの行。最後の 30 行まで）
function Invoke-TarProcess([string]$TarPath, [string[]]$Arguments, $Job = $null) {
  $quoted = @($Arguments | ForEach-Object { if ($_.StartsWith('-')) { $_ } else { '"' + $_.TrimEnd('\') + '"' } })
  $psi = New-Object Diagnostics.ProcessStartInfo $TarPath, ($quoted -join ' ')
  $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
  $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
  $p = [Diagnostics.Process]::Start($psi)
  try {
    # パスワードを聞かれても答えない（パスワード付きはすぐ失敗にする）
    $p.StandardInput.Close()
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errs = New-Object System.Collections.Generic.List[string]
    $lineTask = $p.StandardError.ReadLineAsync()
    while ($true) {
      if ($Job -and $Job.CancelRequested) {
        try { $p.Kill() } catch { }
        [void]$p.WaitForExit(10000)
        throw 'cancelled'
      }
      if (-not $lineTask.Wait(250)) { continue }
      $line = $lineTask.Result
      if ($null -eq $line) { break }
      if ($line.StartsWith('x ')) { if ($Job) { $Job.Done = [int]$Job.Done + 1 } }
      else { $errs.Add($line); if ($errs.Count -gt 30) { $errs.RemoveAt(0) } }
      $lineTask = $p.StandardError.ReadLineAsync()
    }
    $p.WaitForExit()
    return [pscustomobject]@{ ExitCode = $p.ExitCode; Out = $outTask.Result; Err = ($errs -join "`n") }
  } finally { $p.Dispose() }
}

# 作業用に作ったフォルダを消す（作ったものなので、ごみ箱には送らない）。消せなくても止まらない
function Remove-ImportTemp([string]$Dir) {
  if (-not $Dir -or -not [IO.Directory]::Exists($Dir)) { return }
  try { Remove-Item -LiteralPath $Dir -Recurse -Force -ErrorAction Stop } catch { }
}

# $Archive を $Dest（まだないこと）へ展開する。$Job があれば進み具合（Done / Total）と「やめる」を見る。
# 失敗した・やめたときは $Dest を消してから throw（やめたときは 'cancelled'）
function Expand-ImportArchive([string]$Archive, [string]$Dest, $Job = $null, [string]$TarPath = '') {
  if (-not $TarPath) { $TarPath = Get-TarPath }
  if ([IO.Directory]::Exists($Dest) -or [IO.File]::Exists($Dest)) { throw "展開先がもうあります: $Dest" }
  # zip の名前：UTF-8 の印のないものは、日本語の Windows で作った zip と同じ CP932 で読む（PC の文字コードの設定に頼らない）。
  # 印のあるものは UTF-8 のまま。zip 以外には効かない
  $charset = @('--options', 'zip:hdrcharset=CP932')
  try {
    $list = Invoke-TarProcess $TarPath (@('-tf', $Archive) + $charset) $Job
    if ($list.ExitCode -ne 0) { throw (ConvertTo-ImportExpandError $list.Err) }
    if ($Job) { $Job.Total = @(([string]$list.Out) -split "`r?`n" | Where-Object { $_.Trim() }).Count; $Job.Done = 0 }
    [void][IO.Directory]::CreateDirectory($Dest)
    $r = Invoke-TarProcess $TarPath (@('-xvf', $Archive, '-C', $Dest) + $charset) $Job
    if ($r.ExitCode -ne 0) { throw (ConvertTo-ImportExpandError $r.Err) }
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
    [string]$SaveBackupDir, $Job = $null, [scriptblock]$Remover = $null, [string]$TarPath = '') {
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
    Expand-ImportArchive $Plan.Source $tmp $Job $TarPath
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
