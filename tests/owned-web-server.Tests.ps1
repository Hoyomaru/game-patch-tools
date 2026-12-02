# Web の画面のサーバー（owned-web.ps1）のテスト。サーバーを別の PowerShell で起動して、HTTP で確かめます。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-web-server.Tests.ps1 -EnableExit"
# 作品名・パスはすべて架空のものです。Pester 3.4（Windows に最初から入っているもの）で動きます。

$root = Split-Path -Parent $PSScriptRoot
$script:ServerScript = Join-Path $root 'owned-web.ps1'

# サーバーを起動し、lock ができるまで待つ。戻り値: @{ Process; Port; Token; DataDir }
function Start-TestServer([string]$DataDir, [int]$Port, [int]$IdleSeconds = 30) {
  New-Item -ItemType Directory -Force $DataDir | Out-Null
  $p = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList @(
    '-NoProfile', '-ExecutionPolicy', 'Bypass', '-STA', '-File', "`"$script:ServerScript`"",
    '-DataDir', "`"$DataDir`"", '-Port', $Port, '-NoBrowser', '-IdleSeconds', $IdleSeconds)
  $lock = Join-Path $DataDir 'owned-web.lock'
  $until = (Get-Date).AddSeconds(30)
  while ((Get-Date) -lt $until) {
    if (Test-Path -LiteralPath $lock) {
      try { $l = Get-Content -LiteralPath $lock -Raw -Encoding UTF8 | ConvertFrom-Json; return @{ Process = $p; Port = [int]$l.port; Token = [string]$l.token; DataDir = $DataDir } } catch { }
    }
    if ($p.HasExited) { throw "サーバーがすぐ終わりました（終了コード $($p.ExitCode)）" }
    Start-Sleep -Milliseconds 100
  }
  throw 'サーバーが 30 秒で起動しませんでした'
}

# HTTP の要求。戻り値: @{ Status; Body（JSON なら読んだもの、そうでなければ文字） }
function Send-Http($Server, [string]$Method, [string]$Path, $Body = $null, [switch]$NoToken, [string]$HostHeader, [string]$Origin = 'self', [string]$Token) {
  $req = [Net.HttpWebRequest]::Create("http://127.0.0.1:$($Server.Port)$Path")
  $req.Method = $Method
  $req.Timeout = 30000
  if ($HostHeader) { $req.Host = $HostHeader }
  if ($Origin -eq 'self') { $req.Headers.Add('Origin', "http://127.0.0.1:$($Server.Port)") } elseif ($Origin) { $req.Headers.Add('Origin', $Origin) }
  if (-not $NoToken) { $req.Headers.Add('X-Owned-Token', $(if ($Token) { $Token } else { $Server.Token })) }
  if ($null -ne $Body) {
    $bytes = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json -InputObject $Body -Depth 10 -Compress))
    $req.ContentType = 'application/json; charset=utf-8'
    $s = $req.GetRequestStream(); $s.Write($bytes, 0, $bytes.Length); $s.Close()
  } elseif ($Method -ne 'GET') { $req.ContentLength = 0 }
  try { $res = $req.GetResponse() } catch [Net.WebException] { $res = $_.Exception.Response; if (-not $res) { throw } }
  $sr = New-Object IO.StreamReader($res.GetResponseStream(), [Text.Encoding]::UTF8)
  $text = $sr.ReadToEnd(); $sr.Close()
  $status = [int]$res.StatusCode; $type = [string]$res.ContentType; $res.Close()
  $out = if ($type -like 'application/json*' -and $text) { $text | ConvertFrom-Json } else { $text }
  return @{ Status = $status; Body = $out }
}

function Invoke-Api($Server, [string]$Method, [string]$Path, $Body = $null) {
  $r = Send-Http $Server $Method $Path $Body
  if ($r.Status -ne 200) { throw "$Method $Path → $($r.Status) $($r.Body | ConvertTo-Json -Compress)" }
  return $r.Body
}

function Stop-TestServer($Server) {
  try { [void](Send-Http $Server 'POST' '/api/quit') } catch { }
  if (-not $Server.Process.WaitForExit(15000)) { $Server.Process.Kill() }
}

Describe 'サーバー' {
  $srv = Start-TestServer (Join-Path $TestDrive 'data') 18731

  It '合言葉つきの ping は 200' { (Invoke-Api $srv 'GET' '/api/ping').ok | Should Be $true }
  It '合言葉なしの API は 403' { (Send-Http $srv 'GET' '/api/ping' -NoToken).Status | Should Be 403 }
  It '古い合言葉の API は 403' { (Send-Http $srv 'POST' '/api/as-results' @{ head = @(); rows = @() } -Token ('0' * 64) -Origin 'https://www.anime-sharing.com').Status | Should Be 403 }
  It 'Host が localhost の要求は 403' { (Send-Http $srv 'GET' '/' -HostHeader 'localhost:18731' -NoToken).Status | Should Be 403 }
  It '画面の index.html を返す' { (Send-Http $srv 'GET' '/' -NoToken -Origin '').Body | Should Match '<html' }
  It '知らない API は 404' { (Send-Http $srv 'GET' '/api/nope').Status | Should Be 404 }
  It '知らない job は 404' { (Send-Http $srv 'GET' '/api/jobs/zzz').Status | Should Be 404 }

  It '2 つ目を起動しても待ち受けず、すぐ終わる' {
    $p2 = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList @(
      '-NoProfile', '-ExecutionPolicy', 'Bypass', '-STA', '-File', "`"$script:ServerScript`"", '-DataDir', "`"$($srv.DataDir)`"", '-Port', 18732, '-NoBrowser')
    $p2.WaitForExit(20000) | Should Be $true
    (Get-Content -LiteralPath (Join-Path $srv.DataDir 'owned-web.lock') -Raw | ConvertFrom-Json).pid | Should Be $srv.Process.Id
  }

  It 'quit で終わり、lock が消える' {
    (Invoke-Api $srv 'POST' '/api/quit').ok | Should Be $true
    $srv.Process.WaitForExit(15000) | Should Be $true
    Test-Path -LiteralPath (Join-Path $srv.DataDir 'owned-web.lock') | Should Be $false
  }
}

Describe 'サーバー：合図が途絶えたら終わる' {
  It 'IdleSeconds のあいだ合図がなければ終わる（最初の合図のあと）' {
    $srv = Start-TestServer (Join-Path $TestDrive 'idle') 18733 -IdleSeconds 3
    [void](Invoke-Api $srv 'GET' '/api/ping')
    $srv.Process.WaitForExit(15000) | Should Be $true
  }
}

Describe '設定の API' {
  $data = Join-Path $TestDrive 'settings'
  New-Item -ItemType Directory -Force $data | Out-Null
  # WinForms 版が書いた設定（知らない項目も入っている）
  [IO.File]::WriteAllText((Join-Path $data 'owned-gui-settings.json'), '{"Sources":["C:\\架空\\Bookmarks"],"GameDirs":[],"Depth":3,"Threshold":0.6,"BookmarkFolder":"お気に入りバー / DL","ExtensionReady":true,"Extra":1}', (New-Object Text.UTF8Encoding $false))
  $srv = Start-TestServer $data 18734

  It '今の設定を読める' {
    $s = Invoke-Api $srv 'GET' '/api/settings'
    $s.sources[0] | Should Be 'C:\架空\Bookmarks'
    $s.depth | Should Be 3
    $s.bookmarkFolder | Should Be 'お気に入りバー / DL'
    $s.extensionReady | Should Be $true
  }
  It '設定を保存して読み戻せる（日本語のパス）' {
    $r = Invoke-Api $srv 'PUT' '/api/settings' @{ gameDirs = @('C:\架空\ゲーム', 'D:\架空\未プレイ') }
    $r.gameDirs.Count | Should Be 2
    (Invoke-Api $srv 'GET' '/api/settings').gameDirs[0] | Should Be 'C:\架空\ゲーム'
  }
  It '知らない項目と ExtensionReady はファイルに残る' {
    $o = Get-Content -LiteralPath (Join-Path $data 'owned-gui-settings.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    $o.Extra | Should Be 1
    $o.ExtensionReady | Should Be $true
    $o.Depth | Should Be 3
  }
  It '範囲外の判定の厳しさ・見る深さは 400' {
    (Send-Http $srv 'PUT' '/api/settings' @{ threshold = 2 }).Status | Should Be 400
    (Send-Http $srv 'PUT' '/api/settings' @{ depth = 0 }).Status | Should Be 400
    (Invoke-Api $srv 'GET' '/api/settings').threshold | Should Be 0.6
  }
  It '空の行と重複は外す' {
    (Invoke-Api $srv 'PUT' '/api/settings' @{ gameDirs = @('C:\架空\ゲーム', '', 'C:\架空\ゲーム') }).gameDirs.Count | Should Be 1
  }
  It 'ブックマークのフォルダの一覧' {
    $bm = Join-Path $data 'Bookmarks'
    [IO.File]::WriteAllText($bm, '{"roots":{"bookmark_bar":{"name":"ブックマーク バー","type":"folder","children":[{"name":"架空の棚","type":"folder","children":[]}]}}}', (New-Object Text.UTF8Encoding $false))
    $r = Invoke-Api $srv 'GET' ('/api/bookmark-folders?source=' + [Uri]::EscapeDataString($bm))
    @($r.folders) -contains 'ブックマーク バー / 架空の棚' | Should Be $true
  }
  It 'ないブックマークのファイルは 400' {
    (Send-Http $srv 'GET' ('/api/bookmark-folders?source=' + [Uri]::EscapeDataString('C:\架空\ない'))).Status | Should Be 400
  }

  Stop-TestServer $srv
}
