# 所持チェックの「DLsite 以外のお店」の処理（画面なし）のテスト。
# 実行: powershell.exe -NoProfile -Command "Invoke-Pester -Script tests/owned-stores.Tests.ps1 -EnableExit"
# 作品名・番号はすべて架空のものです。Pester 3.4 で動きます。

$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'owned-core.ps1')
. (Join-Path $root 'owned-identify.ps1')
. (Join-Path $root 'owned-stores.ps1')
. (Join-Path $root 'owned-rename.ps1')

Describe 'ConvertTo-StoreCode' {
  It 'Steam の URL（作品名・?l= 付き）' { ConvertTo-StoreCode 'https://store.steampowered.com/app/1234560/Kakuu_Game/?l=japanese' | Should Be 'Steam 1234560' }
  It 'steam と番号' { ConvertTo-StoreCode 'steam 1234560' | Should Be 'Steam 1234560' }
  It 'FANZA 同人の URL' { ConvertTo-StoreCode 'https://www.dmm.co.jp/dc/doujin/-/detail/=/cid=d_123456/' | Should Be 'FANZA d_123456' }
  It 'FANZA GAMES の URL' { ConvertTo-StoreCode 'https://dlsoft.dmm.co.jp/detail/kakuu_0001/' | Should Be 'FANZA kakuu_0001' }
  It 'd_ の番号だけ（小文字にそろえる）' { ConvertTo-StoreCode 'D_123456' | Should Be 'FANZA d_123456' }
  It 'DLsite の URL は RJ番号' { ConvertTo-StoreCode 'https://www.dlsite.com/maniax/work/=/product_id/RJ01234567.html' | Should Be 'RJ01234567' }
  It 'RJ番号を含むものは RJ番号を先に見る' { ConvertTo-StoreCode 'https://store.steampowered.com/app/1234560/?x=RJ01234567' | Should Be 'RJ01234567' }
  It 'どれでもなければ空' { ConvertTo-StoreCode 'https://example.com/app/123' | Should Be '' }
  It '見直し：入っている「FANZA 番号」をそのまま OK しても読める' { ConvertTo-StoreCode 'FANZA d_123456' | Should Be 'FANZA d_123456'; ConvertTo-StoreCode 'fanza Kakuu_0001' | Should Be 'FANZA kakuu_0001' }
  It '見直し：Steam の年齢確認の URL も読む' { ConvertTo-StoreCode 'https://store.steampowered.com/agecheck/app/1234560/' | Should Be 'Steam 1234560' }
  It 'BOOTH の URL（言語付き・ショップのページ）' {
    ConvertTo-StoreCode 'https://booth.pm/ja/items/1234567' | Should Be 'BOOTH 1234567'
    ConvertTo-StoreCode 'https://kakuu.booth.pm/items/1234567?x=1' | Should Be 'BOOTH 1234567'
    ConvertTo-StoreCode 'booth 1234567' | Should Be 'BOOTH 1234567'
  }
  It 'Getchu の URL（soft.phtml と item）' {
    ConvertTo-StoreCode 'https://www.getchu.com/soft.phtml?id=123456' | Should Be 'Getchu 123456'
    ConvertTo-StoreCode 'https://www.getchu.com/soft.phtml?gc=gc&id=123456' | Should Be 'Getchu 123456'
    ConvertTo-StoreCode 'https://www.getchu.com/item/123456/' | Should Be 'Getchu 123456'
    ConvertTo-StoreCode 'Getchu 123456' | Should Be 'Getchu 123456'
  }
  It 'DiGiket の URL と ITM の番号（大文字にそろえる）' {
    ConvertTo-StoreCode 'https://www.digiket.com/work/show/_data/ID=ITM0123456/' | Should Be 'DiGiket ITM0123456'
    ConvertTo-StoreCode 'itm0123456' | Should Be 'DiGiket ITM0123456'
    ConvertTo-StoreCode 'DiGiket ITM0123456' | Should Be 'DiGiket ITM0123456'
  }
  It 'お店の名前だけ・番号の形が違うものは読まない' {
    ConvertTo-StoreCode 'https://booth.pm/ja/browse/game' | Should Be ''
    ConvertTo-StoreCode 'booth かくう' | Should Be ''
  }
}

Describe 'Test-StoreCode' {
  It 'お店から作品名を取る Code' {
    foreach ($c in @('Steam 1', 'FANZA d_1', 'BOOTH 1', 'Getchu 1', 'DiGiket ITM0000001')) { Test-StoreCode $c | Should Be $true }
  }
  It 'RJ番号・自分で入れたもの・空は違う' {
    foreach ($c in @('RJ01234567', (New-ManualCode 'BOOTH' 'かくう'), '')) { Test-StoreCode $c | Should Be $false }
  }
}

Describe '自分で入れた名前の Code' {
  It 'お店と作品名を前後の空白を取って入れる' {
    $c = New-ManualCode ' BOOTH ' ' かくう '
    Get-CodePrefix $c | Should Be 'BOOTH'
    Get-ManualTitle $c | Should Be 'かくう'
  }
  It 'お店が空なら頭も空' { Get-CodePrefix (New-ManualCode '' 'かくう') | Should Be '' }
  It 'RJ・Steam・FANZA は Code そのものが頭' {
    Get-CodePrefix 'RJ01234567' | Should Be 'RJ01234567'
    Get-CodePrefix 'Steam 1234560' | Should Be 'Steam 1234560'
    Get-CodePrefix 'FANZA d_123456' | Should Be 'FANZA d_123456'
    Get-ManualTitle 'Steam 1234560' | Should Be ''
  }
}

Describe 'Get-StorePageUrl' {
  It 'DLsite' { Get-StorePageUrl 'RJ01234567' | Should Be 'https://www.dlsite.com/maniax/work/=/product_id/RJ01234567.html' }
  It 'Steam' { Get-StorePageUrl 'Steam 1234560' | Should Be 'https://store.steampowered.com/app/1234560/' }
  It 'FANZA 同人' { Get-StorePageUrl 'FANZA d_123456' | Should Be 'https://www.dmm.co.jp/dc/doujin/-/detail/=/cid=d_123456/' }
  It 'FANZA GAMES' { Get-StorePageUrl 'FANZA kakuu_0001' | Should Be 'https://dlsoft.dmm.co.jp/detail/kakuu_0001/' }
  It 'BOOTH' { Get-StorePageUrl 'BOOTH 1234567' | Should Be 'https://booth.pm/ja/items/1234567' }
  It 'Getchu' { Get-StorePageUrl 'Getchu 123456' | Should Be 'https://www.getchu.com/soft.phtml?id=123456' }
  It 'DiGiket' { Get-StorePageUrl 'DiGiket ITM0123456' | Should Be 'https://www.digiket.com/work/show/_data/ID=ITM0123456/' }
  It '自分で入れたものは空' { Get-StorePageUrl (New-ManualCode 'BOOTH' 'かくう') | Should Be '' }
}

Describe '作品名の読み取り（保存した見本で）' {
  $steam = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'fixtures\steam-appdetails-sample.json'), [Text.Encoding]::UTF8)
  $fanza = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'fixtures\fanza-page-sample.html'), [Text.Encoding]::UTF8)
  It 'Steam の name' { ConvertFrom-SteamAppDetails $steam '1234560' | Should Be '架空のゲーム' }
  It 'Steam の appid が違えば空' { ConvertFrom-SteamAppDetails $steam '7654321' | Should Be '' }
  It 'Steam の success が偽なら空' { ConvertFrom-SteamAppDetails '{"1234560":{"success":false}}' '1234560' | Should Be '' }
  It 'Steam の返事が壊れていれば空' { ConvertFrom-SteamAppDetails 'not json' '1234560' | Should Be '' }
  It 'FANZA は見出し（h1）を使う（og:title は長いと途中で切れるため。中のタグと &amp; を戻す）' { ConvertFrom-FanzaPage $fanza | Should Be '架空の同人ゲーム & 体験 〜長い副題の続き〜' }
  It '見直し：作品名の見出しでない h1（年齢認証など）は使わず og:title' { ConvertFrom-FanzaPage '<h1 class="logo">年齢認証</h1><meta property="og:title" content="架空の作品">' | Should Be '架空の作品' }
  It '見直し：productTitle の h1 は og:title が切れていても使う' { ConvertFrom-FanzaPage '<h1>サイトの名前</h1><h1 class="productTitle__txt">架空の作品 〜続き〜</h1><meta property="og:title" content="架空の...">' | Should Be '架空の作品 〜続き〜' }
  It '見直し：og:title と同じ書き出しの h1 は使う（切れた og:title の続きを取る）' { ConvertFrom-FanzaPage '<h1>架空の作品 〜長い副題の続き〜</h1><meta property="og:title" content="架空の作品 〜長い...">' | Should Be '架空の作品 〜長い副題の続き〜' }
  It '見直し：作品名らしい h1 も og:title もなければ空' { ConvertFrom-FanzaPage '<h1>年齢認証</h1>' | Should Be '' }
  It 'FANZA の見出しがなければ og:title' { ConvertFrom-FanzaPage '<meta property="og:title" content="架空 &amp; 作品">' | Should Be '架空 & 作品' }
  It 'FANZA の og:title がなければ空（年齢確認のページなど）' { ConvertFrom-FanzaPage '<html><head><title>年齢認証</title></head></html>' | Should Be '' }

  $booth = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'fixtures\booth-item-sample.json'), [Text.Encoding]::UTF8)
  $getchu = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'fixtures\getchu-page-sample.html'), [Text.Encoding]::UTF8)
  $digiket = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'fixtures\digiket-page-sample.html'), [Text.Encoding]::UTF8)
  It 'BOOTH の name（前後の空白を取る）' { ConvertFrom-BoothItemJson $booth | Should Be '架空のゲーム -完全版-' }
  It 'BOOTH の返事が壊れている・name がなければ空' {
    ConvertFrom-BoothItemJson 'not json' | Should Be ''
    ConvertFrom-BoothItemJson '{"id":1}' | Should Be ''
  }
  It 'Getchu は見出し（soft-title）を使う（中のタグと &amp; を戻し、関連商品のリンクは外す）' { ConvertFrom-GetchuPage $getchu | Should Be '架空のゲーム & 体験 〜副題〜' }
  It 'Getchu の見出しがなければ og:title からブランドを外す' { ConvertFrom-GetchuPage '<meta property="og:title" content="架空の作品  | 架空ブランド">' | Should Be '架空の作品' }
  It 'Getchu のどちらもなければ空（年齢確認のページなど）' { ConvertFrom-GetchuPage '<html><title>年齢認証</title></html>' | Should Be '' }
  It 'DiGiket は見出し（works-page-title）を使う' { ConvertFrom-DiGiketPage $digiket | Should Be '架空の作品(2)' }
  It 'DiGiket の見出しがなければ og:title からサークルとお店の名前を外す' { ConvertFrom-DiGiketPage '<meta property="og:title" content="架空の作品 [架空サークル] | DiGiket" />' | Should Be '架空の作品' }
  It 'DiGiket の作品ページでなければ空' { ConvertFrom-DiGiketPage '<meta property="og:title" content="DiGiket">' | Should Be '' }
}

Describe '表紙の画像の URL の読み取り' {
  It 'Steam は header_image' {
    $j = '{"1234560":{"success":true,"data":{"name":"x","header_image":"https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1234560/header.jpg?t=1"}}}'
    Get-StoreSourceCover 'Steam 1234560' $j | Should Be 'https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1234560/header.jpg?t=1'
    Get-StoreSourceCover 'Steam 1234560' '{"1234560":{"success":false}}' | Should Be ''
    Get-StoreSourceCover 'Steam 1234560' 'not json' | Should Be ''
  }
  It 'BOOTH は最初の画像' {
    Get-StoreSourceCover 'BOOTH 1000001' '{"name":"x","images":[{"original":"https://booth.pximg.net/a/i/1000001/a_base_resized.jpg"},{"original":"https://booth.pximg.net/b.jpg"}]}' | Should Be 'https://booth.pximg.net/a/i/1000001/a_base_resized.jpg'
    Get-StoreSourceCover 'BOOTH 1000001' '{"name":"x","images":[]}' | Should Be ''
  }
  It 'Getchu の og:image は作品ページから見た URL にする' {
    Get-StoreSourceCover 'Getchu 100001' '<meta property="og:image" content="/brandnew/100001/c100001package.jpg">' | Should Be 'https://www.getchu.com/brandnew/100001/c100001package.jpg'
  }
  It 'FANZA・DiGiket の og:image' {
    Get-StoreSourceCover 'FANZA d_000001' '<meta property="og:image" content="https://doujin-assets.dmm.co.jp/digital/game/d_000001/d_000001pr.jpg">' | Should Be 'https://doujin-assets.dmm.co.jp/digital/game/d_000001/d_000001pr.jpg'
    Get-StoreSourceCover 'DiGiket ITM0000001' '<meta property="og:image" content="https://img.digiket.net/cg/1/ITM0000001_1.jpg" />' | Should Be 'https://img.digiket.net/cg/1/ITM0000001_1.jpg'
  }
  It 'お店の所でない・https でない画像は使わない' {
    Get-StoreSourceCover 'FANZA d_000001' '<meta property="og:image" content="https://example.com/x.jpg">' | Should Be ''
    Get-StoreSourceCover 'FANZA d_000001' '<meta property="og:image" content="https://evildmm.co.jp/x.jpg">' | Should Be ''
    Get-StoreSourceCover 'DiGiket ITM0000001' '<meta property="og:image" content="http://img.digiket.net/x.jpg">' | Should Be ''
    Get-StoreSourceCover 'Getchu 100001' '<html></html>' | Should Be ''
  }
}

Describe 'Get-StoreTitles' {
  It '自分で入れた作品名はネットに出ずに返す' {
    $c = New-ManualCode 'BOOTH' 'かくう'
    $r = Get-StoreTitles @($c)
    $r[$c] | Should Be 'かくう'
    $script:StoreFailedCount | Should Be 0
  }
}
