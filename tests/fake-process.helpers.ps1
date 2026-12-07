# Edge の代わりに「名前で待つ・終わらせる」プロセスを使うテストのための関数（owned-restore・owned-web-server-bookmarks）。
# 名前が *.Tests.ps1 ではないので Pester はこのファイルを直接は回さず、各テストのファイルが . で読み込みます。
#
# ping.exe を、毎回ちがう名前で写して使う。ping そのものを名前で待つ・終わらせると、同時に回るほかのテスト
# （遊んだ時間の作り物のゲームも ping）まで待ったり終わらせたりしてしまう（test.ps1 はファイルを同時に回す）。

# 戻り値: Name（-WaitProcess に渡す名前）/ Path（Start-Process に渡す exe）
function New-FakeWaitExe([string]$Dir) {
  $name = 'fakeedge' + [guid]::NewGuid().ToString('N').Substring(0, 8)
  $path = Join-Path $Dir "$name.exe"
  Copy-Item -LiteralPath (Join-Path $env:SystemRoot 'System32\PING.EXE') -Destination $path
  [pscustomobject]@{ Name = $name; Path = $path }
}

# 写した ping を起動する（$Seconds 秒ほど動く）
function Start-FakeWait($Fake, [int]$Seconds) {
  Start-Process -FilePath $Fake.Path -PassThru -WindowStyle Hidden -ArgumentList '-n', $Seconds, '127.0.0.1'
}
