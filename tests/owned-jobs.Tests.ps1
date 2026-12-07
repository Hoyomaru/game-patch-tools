# 裏の処理（owned-jobs.ps1）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-jobs.Tests.ps1 -EnableExit"
# Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-jobs.ps1')

function Wait-JobDone($h, [string]$id, [int]$Seconds = 10) {
  $until = (Get-Date).AddSeconds($Seconds)
  while ((Get-Date) -lt $until) {
    if ((Get-OwnedJob $h $id).State -ne 'running') { return }
    Start-Sleep -Milliseconds 50
  }
  throw "job $id が $Seconds 秒で終わりませんでした"
}

Describe '裏の処理' {
  $h = New-JobHost @((Join-Path $root 'owned-core.ps1'))

  It '読み込んだスクリプトの関数が使え、進み具合と結果が読める' {
    $id = Start-OwnedJob $h 'test' {
      param($Job, $A)
      foreach ($i in 1..3) { $Job.Message = '数えています'; $Job.Done = $i; $Job.Total = 3; Start-Sleep -Milliseconds 30 }
      Normalize-Title $A.Text
    } @{ Text = 'ＦＩＣＴＩＯＮ' }
    Wait-JobDone $h $id
    $j = Get-OwnedJob $h $id
    $j.State | Should Be 'done'
    $j.Result | Should Be 'fiction'
    $j.Done | Should Be 3
    $j.Total | Should Be 3
    $j.Kind | Should Be 'test'
    $j.EndedAt | Should Not BeNullOrEmpty
  }

  It '動いている間はもう 1 つ始められない' {
    $id = Start-OwnedJob $h 'slow' { param($Job, $A) Start-Sleep -Milliseconds 800 } @{}
    { Start-OwnedJob $h 'other' { param($Job, $A) 1 } @{} } | Should Throw 'ほかの処理が動いています'
    Wait-JobDone $h $id
  }

  It '終わったあとは次を始められる' {
    $id = Start-OwnedJob $h 'next' { param($Job, $A) 42 } @{}
    Wait-JobDone $h $id
    (Get-OwnedJob $h $id).Result | Should Be 42
  }

  It 'やめると cancelled になる' {
    $id = Start-OwnedJob $h 'cancel' {
      param($Job, $A)
      for ($i = 0; $i -lt 200; $i++) { if ($Job.CancelRequested) { throw 'cancelled' }; Start-Sleep -Milliseconds 20 }
      'finished'
    } @{}
    Start-Sleep -Milliseconds 100
    Stop-OwnedJob $h $id
    Wait-JobDone $h $id
    $j = Get-OwnedJob $h $id
    $j.State | Should Be 'cancelled'
    $j.Result | Should Be $null
  }

  It '例外は failed と Error の文言' {
    $id = Start-OwnedJob $h 'fail' { param($Job, $A) throw 'ドライブが見つかりません' } @{}
    Wait-JobDone $h $id
    $j = Get-OwnedJob $h $id
    $j.State | Should Be 'failed'
    $j.Error | Should Be 'ドライブが見つかりません'
  }

  It '知らない id は $null' { Get-OwnedJob $h 'nope' | Should Be $null }

  It 'バグで失敗したら、記録用にスタックを残す（throw の文言なら残さない）' {
    $id = Start-OwnedJob $h 'bug' { param($Job, $A) $x = $null; $x.Foo() } @{}
    Wait-JobDone $h $id
    $j = Get-OwnedJob $h $id
    $j.State | Should Be 'failed'
    $j.ErrorDetail | Should Match 'null'
    $id = Start-OwnedJob $h 'user' { param($Job, $A) throw 'ドライブが見つかりません' } @{}
    Wait-JobDone $h $id
    (Get-OwnedJob $h $id).ErrorDetail | Should BeNullOrEmpty
  }

  It '動いている処理を返し、終わったら $null（画面を読み込み直しても、進み具合を出し直せるように）' {
    Get-CurrentOwnedJob $h | Should Be $null
    $id = Start-OwnedJob $h 'current' {
      param($Job, $A)
      for ($i = 0; $i -lt 200; $i++) { if ($Job.CancelRequested) { throw 'cancelled' }; Start-Sleep -Milliseconds 20 }
    } @{}
    $c = Get-CurrentOwnedJob $h
    $c.Id | Should Be $id
    $c.Kind | Should Be 'current'
    Stop-OwnedJob $h $id
    Wait-JobDone $h $id
    Get-CurrentOwnedJob $h | Should Be $null
  }

  It '終わる前の「やめる」：止まれる処理は cancelled、止まれない処理は最後まで動く' {
    $id = Start-OwnedJob $h 'cancelable' {
      param($Job, $A)
      for ($i = 0; $i -lt 200; $i++) { if ($Job.CancelRequested) { throw 'cancelled' }; Start-Sleep -Milliseconds 20 }
    } @{}
    Request-JobHostStop $h | Should Be $true
    Wait-JobDone $h $id
    (Get-OwnedJob $h $id).State | Should Be 'cancelled'

    $id = Start-OwnedJob $h 'steady' { param($Job, $A) foreach ($i in 1..5) { $Job.Done = $i; Start-Sleep -Milliseconds 100 }; 'all' } @{}
    Request-JobHostStop $h | Should Be $true
    Wait-JobDone $h $id
    (Get-OwnedJob $h $id).State | Should Be 'done'
    (Get-OwnedJob $h $id).Done | Should Be 5
    Request-JobHostStop $h | Should Be $false
  }

  It '後始末のまだの処理を、終わった順に返す（後始末のない種類と、済んだものは入れない）' {
    $a = Start-OwnedJob $h 'fin' { param($Job, $A) 1 } @{}; Wait-JobDone $h $a
    $b = Start-OwnedJob $h 'nofin' { param($Job, $A) 2 } @{}; Wait-JobDone $h $b
    $c = Start-OwnedJob $h 'fin' { param($Job, $A) 3 } @{}; Wait-JobDone $h $c
    (Get-OwnedJob $h $c).Finished = $true
    $ids = @(Get-UnfinishedJobs $h @{ fin = { param($R) $R } } | ForEach-Object { $_.Id })
    $ids -join ',' | Should Be $a
  }

  Close-JobHost $h
}

Describe '終わった処理の片付け（Remove-EndedJobs）' {
  $h = [pscustomobject]@{ Jobs = [hashtable]::Synchronized(@{}); Current = $null }
  $now = Get-Date '2026-12-07T12:00:00'
  $mk = { param([string]$id, [string]$state, $ended) $h.Jobs[$id] = [hashtable]::Synchronized(@{ Id = $id; State = $state; EndedAt = $ended }) }
  & $mk 'old-done' 'done' ($now.AddMinutes(-30).ToString('o'))
  & $mk 'old-failed' 'failed' ($now.AddMinutes(-11).ToString('o'))
  & $mk 'new-done' 'done' ($now.AddMinutes(-2).ToString('o'))
  & $mk 'running' 'running' $null
  & $mk 'current' 'done' ($now.AddMinutes(-60).ToString('o'))
  $h.Current = [pscustomobject]@{ Id = 'current' }

  It '終わって 10 分たったものだけ消す（動いているもの・今の処理・新しいものは残す）' {
    Remove-EndedJobs $h 10 $now | Should Be 2
    (@($h.Jobs.Keys) | Sort-Object) -join ',' | Should Be 'current,new-done,running'
  }
}
