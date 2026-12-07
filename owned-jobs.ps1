# owned-jobs.ps1 — 所持チェックの Web の画面の「裏の処理」。時間のかかる処理を別の runspace で 1 つずつ回します。
# 画面は進み具合（Message・Done・Total）を何度も聞き、「やめる」は CancelRequested を立てるだけです。
# 処理（$Body）は param($Job, $Arguments) を受け、$Job.Message・$Job.Done・$Job.Total に書き、
# $Job.CancelRequested を見て区切りのよいところで throw 'cancelled' します。戻り値が Result になります。

# runspace を 1 つ作り、$Scripts（owned-*.ps1 など）を読み込んでおく
function New-JobHost([string[]]$Scripts) {
  $rs = [runspacefactory]::CreateRunspace()
  $rs.ThreadOptions = 'ReuseThread'
  $rs.Open()
  foreach ($s in @($Scripts)) {
    if (-not $s) { continue }
    $ps = [powershell]::Create()
    $ps.Runspace = $rs
    try {
      [void]$ps.AddScript(". '$($s.Replace("'", "''"))'")
      [void]$ps.Invoke()
      if ($ps.Streams.Error.Count) { throw "$s を読み込めません: $($ps.Streams.Error[0])" }
    } finally { $ps.Dispose() }
  }
  [pscustomobject]@{ Runspace = $rs; Jobs = [hashtable]::Synchronized(@{}); Current = $null }
}

# 前の処理が終わっていれば片付ける。まだ動いていれば $true
function Test-JobBusy($JobHost) {
  $c = $JobHost.Current
  if (-not $c) { return $false }
  if (-not $c.Async.IsCompleted) { return $true }
  try { [void]$c.PowerShell.EndInvoke($c.Async) } catch { }
  $c.PowerShell.Dispose()
  $JobHost.Current = $null
  return $false
}

$script:JobWrapper = {
  param([string]$Body, $Job, $Arguments)
  try {
    $r = & ([scriptblock]::Create($Body)) $Job $Arguments
    $Job.Result = $r
    $Job.State = 'done'
  } catch {
    if ($Job.CancelRequested -and $_.Exception.Message -eq 'cancelled') { $Job.State = 'cancelled' }
    else {
      $Job.Error = $_.Exception.Message
      # throw '文言' でないもの（バグ）は、サーバーが記録に書けるように中身を残す
      if ([string]$_.FullyQualifiedErrorId -ne [string]$_.Exception.Message) {
        $Job.ErrorDetail = "$($_.Exception.GetType().FullName): $($_.Exception.Message)`n$($_.ScriptStackTrace)"
      }
      $Job.State = 'failed'
    }
  } finally {
    $Job.EndedAt = (Get-Date).ToString('o')
  }
}

# 終わってから $KeepMinutes 分たった処理を消す（結果に大きな一覧を持つものがあるので、ずっと持ち続けない）。
# 画面が様子を聞くのは動いている処理だけなので、終わって時間のたったものは誰も聞かない。後始末（Finishers）は終わってすぐ済む
function Remove-EndedJobs($JobHost, [int]$KeepMinutes = 10, [datetime]$Now = (Get-Date)) {
  $old = @(@($JobHost.Jobs.Values) | Where-Object {
      $_.State -ne 'running' -and $_.EndedAt -and ($Now - [datetime]::Parse([string]$_.EndedAt)).TotalMinutes -ge $KeepMinutes -and
      -not ($JobHost.Current -and $JobHost.Current.Id -eq $_.Id)
    })
  foreach ($j in $old) { $JobHost.Jobs.Remove($j.Id) }
  return $old.Count
}

# 処理を始めて id を返す。動いているものがあれば止まる
function Start-OwnedJob($JobHost, [string]$Kind, [scriptblock]$Body, [hashtable]$Arguments) {
  if (Test-JobBusy $JobHost) { throw 'ほかの処理が動いています。終わるのを待ってください。' }
  [void](Remove-EndedJobs $JobHost)
  $id = [guid]::NewGuid().ToString('N').Substring(0, 12)
  $job = [hashtable]::Synchronized(@{
    Id = $id; Kind = $Kind; State = 'running'; Message = ''; Done = 0; Total = 0
    Result = $null; Error = ''; ErrorDetail = ''; CancelRequested = $false; StartedAt = (Get-Date).ToString('o'); EndedAt = $null
  })
  $JobHost.Jobs[$id] = $job
  $ps = [powershell]::Create()
  $ps.Runspace = $JobHost.Runspace
  # scriptblock は作った runspace に結び付くので、文字にして渡し、向こうで作り直す
  [void]$ps.AddScript($script:JobWrapper.ToString()).AddArgument($Body.ToString()).AddArgument($job).AddArgument($(if ($Arguments) { $Arguments } else { @{} }))
  $JobHost.Current = [pscustomobject]@{ Id = $id; PowerShell = $ps; Async = $ps.BeginInvoke() }
  return $id
}

# 処理の様子（知らない id は $null）
function Get-OwnedJob($JobHost, [string]$Id) {
  [void](Test-JobBusy $JobHost)
  $j = $JobHost.Jobs[$Id]
  if (-not $j) { return $null }
  return $j
}

# 今動いている処理（なければ $null）。画面を読み込み直したときに、進み具合と「やめる」を出し直すのに使う
function Get-CurrentOwnedJob($JobHost) {
  if (-not (Test-JobBusy $JobHost)) { return $null }
  $j = $JobHost.Jobs[$JobHost.Current.Id]
  if (-not $j -or $j.State -ne 'running') { return $null }
  return $j
}

function Stop-OwnedJob($JobHost, [string]$Id) {
  $j = $JobHost.Jobs[$Id]
  if ($j) { $j.CancelRequested = $true }
}

# 終わる前に、動いている処理に「やめる」を頼む（区切りのよいところで止まる。止まれない処理は最後まで動く）。
# 動いている処理があれば $true。止まるのを待つのは呼ぶ側（サーバーは待つ間も要求に答える）
function Request-JobHostStop($JobHost) {
  if (-not (Test-JobBusy $JobHost)) { return $false }
  $j = $JobHost.Jobs[$JobHost.Current.Id]
  if ($j) { $j.CancelRequested = $true }
  return $true
}

# 終わった（done）のに、まだ後始末（$Finishers[処理の種類]）をしていない処理。古い順
function Get-UnfinishedJobs($JobHost, [hashtable]$Finishers) {
  [void](Test-JobBusy $JobHost)
  @(@($JobHost.Jobs.Values) | Where-Object { $_.State -eq 'done' -and -not $_.Finished -and $Finishers[$_.Kind] } | Sort-Object { $_.EndedAt })
}

function Close-JobHost($JobHost) {
  $c = $JobHost.Current
  if ($c) { try { $c.PowerShell.Stop() } catch { }; $c.PowerShell.Dispose(); $JobHost.Current = $null }
  $JobHost.Runspace.Close()
  $JobHost.Runspace.Dispose()
}
