# owned-web-server*.Tests.ps1 で共通に使う関数（サーバーの起動・HTTP・テスト用のデータ）。
# 名前が *.Tests.ps1 ではないので Pester はこのファイルを直接は回さず、各テストのファイルが . で読み込みます。

$root = Split-Path -Parent $PSScriptRoot
$script:ServerScript = Join-Path $root 'owned-web.ps1'
# Rust 版のサーバー（server\）で回すときは、環境変数 OWNED_WEB_EXE に exe のパスを入れる。
# 入れなければ今の owned-web.ps1 を Windows PowerShell で起動する（引数はどちらも同じ）
$script:ServerExe = $env:OWNED_WEB_EXE

# サーバーのプロセスを起動する。$ServerArgs は owned-web.ps1 の引数（-DataDir など）
function Start-ServerProcess([string[]]$ServerArgs, [switch]$Wait) {
  if ($script:ServerExe) { $file = $script:ServerExe; $list = $ServerArgs }
  else { $file = 'powershell.exe'; $list = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-STA', '-File', "`"$script:ServerScript`"") + $ServerArgs }
  Start-Process -FilePath $file -PassThru -Wait:$Wait -WindowStyle Hidden -ArgumentList $list
}

# サーバーを起動し、lock ができるまで待つ。戻り値: @{ Process; Port; Token; DataDir }
function Start-TestServer([string]$DataDir, [int]$Port, [int]$IdleSeconds = 30, [string[]]$ExtraArgs = @()) {
  New-Item -ItemType Directory -Force $DataDir | Out-Null
  $p = Start-ServerProcess (@('-DataDir', "`"$DataDir`"", '-Port', $Port, '-NoBrowser', '-IdleSeconds', $IdleSeconds) + $ExtraArgs)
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

$script:Head = @("作品コード`t種類`t見つけ方`t最新`tバージョン`tパッチ/翻訳`t新着/更新`tURL`tタイトル`t印`tリスト`t手元の版`t手元と比べて" -split "`t")
function Row([string]$code, [string]$ver, [string]$local, [string]$cmp) {
  , @("$code`tスレッド`tコード`t★`t$ver`t`t`thttps://example.invalid/$code`tタイトル $code`t`t持っている`t$local`t$cmp" -split "`t")
}
function Invoke-JobWait($Server, [string]$Path, $Body = @{}) {
  $id = (Invoke-Api $Server 'POST' $Path $Body).id
  $until = (Get-Date).AddSeconds(60)
  while ((Get-Date) -lt $until) {
    $j = Invoke-Api $Server 'GET' "/api/jobs/$id"
    if ($j.state -ne 'running') { return $j }
    Start-Sleep -Milliseconds 200
  }
  throw "job が 60 秒で終わりませんでした"
}
function New-UpdatesData([string]$Dir, [string[]]$GameDirs) {
  New-Item -ItemType Directory -Force $Dir | Out-Null
  $o = [ordered]@{ Sources = @(); GameDirs = $GameDirs; Depth = 2; Threshold = 0.6; BookmarkFolder = ''; ExtensionReady = $false }
  [IO.File]::WriteAllText((Join-Path $Dir 'owned-gui-settings.json'), (ConvertTo-Json -InputObject $o), (New-Object Text.UTF8Encoding $false))
}

# 架空の Bookmarks（フォルダ「ブックマーク バー / 架空の棚」に DLsite の作品 4 つ）
function New-TestBookmarks([string]$Path, [switch]$Synced) {
  New-Item -ItemType Directory -Force (Split-Path -Parent $Path) | Out-Null
  $u = { param($code, $name) [ordered]@{ type = 'url'; name = "$name | DLsite"; url = "https://www.dlsite.com/maniax/work/=/product_id/$code.html" } }
  $o = [ordered]@{
    roots = [ordered]@{
      bookmark_bar = [ordered]@{ name = 'ブックマーク バー'; type = 'folder'; children = @(
        [ordered]@{ name = '架空の棚'; type = 'folder'; children = @(
          (& $u 'RJ01000001' '架空の冒険2'), (& $u 'RJ01000006' '架空の旅路'), (& $u 'RJ01000007' '夜明けの物語 外伝の章'), (& $u 'RJ01000009' 'どこにもない作品')) }) }
      other = [ordered]@{ name = 'その他のブックマーク'; type = 'folder'; children = @() }
    }
    version = 1
  }
  if ($Synced) { $o['sync_metadata'] = 'abc' }
  [IO.File]::WriteAllText($Path, (ConvertTo-Json -InputObject $o -Depth 20), (New-Object Text.UTF8Encoding $false))
}
function New-CheckData([string]$Dir, [string]$Bookmarks, [string[]]$GameDirs, [bool]$ExtensionReady = $false) {
  New-Item -ItemType Directory -Force $Dir | Out-Null
  $o = [ordered]@{ Sources = @($Bookmarks); GameDirs = $GameDirs; Depth = 2; Threshold = 0.6; BookmarkFolder = 'ブックマーク バー / 架空の棚'; ExtensionReady = $ExtensionReady }
  [IO.File]::WriteAllText((Join-Path $Dir 'owned-gui-settings.json'), (ConvertTo-Json -InputObject $o), (New-Object Text.UTF8Encoding $false))
}
function Get-Row($Check, [string]$Code) { @($Check.rows | Where-Object { $_.code -eq $Code })[0] }

# 遊んだ時間：-FakeLaunch -FakePlaySeconds N で、すぐ終わるランチャー（powershell）が N 秒動くもの（ping）を起動する（ランチャー型のゲームと同じ形）
function New-PlayData([string]$Name) {
  $data = Join-Path $TestDrive "play-$Name"
  $games = Join-Path $TestDrive "ゲーム-play-$Name"
  $work = Join-Path $games '[RJ01000070] 架空の遊び場'
  New-Item -ItemType Directory -Force $work | Out-Null
  Set-Content -LiteralPath (Join-Path $work 'Game.exe') 'x'
  New-UpdatesData $data @($games)
  @{ Data = $data; Work = $work }
}
function Get-PlayRow($Server) { @((Invoke-Api $Server 'GET' '/api/library').items | Where-Object { $_.code -eq 'RJ01000070' })[0] }
function Read-PlayNote([string]$Data) {
  $p = Join-Path $Data 'owned-library-notes.json'
  if (-not (Test-Path -LiteralPath $p)) { return $null }
  (Get-Content -LiteralPath $p -Raw -Encoding UTF8 | ConvertFrom-Json).items.RJ01000070
}
function Wait-Until([scriptblock]$Cond, [int]$Seconds = 30) {
  $until = (Get-Date).AddSeconds($Seconds)
  while ((Get-Date) -lt $until) { if (& $Cond) { return $true }; Start-Sleep -Milliseconds 300 }
  return $false
}
