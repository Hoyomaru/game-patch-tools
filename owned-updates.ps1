# owned-updates.ps1 — 所持チェックの「更新がある作品…」処理（画面なし）。owned-core.ps1・owned-rename.ps1 のあとに読み込みます。
# AS Patch Finder の結果（TSV）のうち、手元より新しい版がある持っている作品を選び、フォルダ名の版を書き換えます。

# 版の文字。1つ目のかっこが前の書き方（v / ver. / Version など）、2つ目が数字の部分（Get-FolderVersion と同じ読み方）
$script:VersionPartRe = '(?i)((?:(?<![a-z0-9])ver(?:sion)?\.?\s*|(?<![a-z0-9])v))(\d+(?:[._\-]\d+)*[a-z]?)(?![\w.])'

# 版の頭の書き方（v / v のあとの空白 / ver. / Version など）
$script:VersionPrefixRe = '^(?i)(?:ver(?:sion)?\.?\s*|v\s*)'

# 比べるための版の形（頭の書き方を除いて小文字に）
function ConvertTo-VersionKey([string]$Ver) { return ($Ver.Trim() -replace $script:VersionPrefixRe, '').ToLowerInvariant() }

# フォルダ名に入れる版の文字。頭の書き方を除いて「v<数字>」にそろえる（v がないと、次に Get-FolderVersion で読めない）。
# 「2023/11/13」の / は - にする
function ConvertTo-FolderVersionText([string]$Ver) {
  $d = ($Ver.Trim() -replace $script:VersionPrefixRe, '') -replace '/', '-'
  $d = ConvertTo-SafeFileName $d
  if (-not $d) { return '' }
  return 'v' + $d
}

# 新しい名前から、次に Get-FolderVersion で $NewVer と同じ版が読めるか（読めない版の文字で名前を変えないため）
function Test-VersionReadBack([string]$NewName, [string]$NewVer, [string]$Extension = '') {
  $base = if ($Extension -and $NewName.EndsWith($Extension, [StringComparison]::OrdinalIgnoreCase)) { $NewName.Substring(0, $NewName.Length - $Extension.Length) } else { $NewName }
  $got = Get-FolderVersion $base
  return [bool]($got -and (ConvertTo-VersionKey $got) -eq (ConvertTo-VersionKey $NewVer))
}

# 名前の版の部分（Get-FolderVersion が読むのと同じ、最初に当たったもの）の数字だけを $NewVer に変える。
# 版がなければ最後に「 $NewVer」を足す。$Extension（アーカイブの拡張子）は最後に付ける
function New-VersionedName([string]$Name, [string]$NewVer, [string]$Extension = '') {
  $digits = $NewVer.Trim() -replace $script:VersionPrefixRe, ''
  $m = [regex]::Match($Name, $script:VersionPartRe)
  if ($m.Success) {
    $g = $m.Groups[2]
    $out = $Name.Substring(0, $g.Index) + $digits + $Name.Substring($g.Index + $g.Length)
  } else {
    $out = "$Name $NewVer"
  }
  return $out + $Extension
}

# 持っている作品（Get-OwnedWorks の戻り値）のうち、AS の結果で「新しい版あり」のものを並べる。
# フォルダ名の版が AS の最新と同じものは Fixed（直した）にして後ろへ。
# （比べたときの手元の版とは比べない。AS Patch Finder で手で入れた版は、フォルダ名と違うことがあるため）
function Get-UpdateRows($Owned, [hashtable]$ASInfo) {
  if (-not $ASInfo) { return @() }
  $rows = foreach ($o in @($Owned)) {
    if (-not $o -or -not $o.Code) { continue }
    $i = $ASInfo[$o.Code]
    if (-not $i -or $i.Cmp -ne '新しい版あり') { continue }
    $isArchive = [bool](Test-Path -LiteralPath $o.Path -PathType Leaf)
    $folderVer = Get-FolderVersion $o.Name
    $fk = ConvertTo-VersionKey $folderVer
    $fixed = [bool]($fk -and $fk -eq (ConvertTo-VersionKey ([string]$i.Version)))
    [pscustomobject]@{
      Code = $o.Code; Path = $o.Path; Name = $o.Name; IsArchive = $isArchive
      Extension = $(if ($isArchive) { [IO.Path]::GetExtension($o.Path) } else { '' })
      FolderVer = $folderVer; LocalVer = [string]$i.LocalVer; Latest = [string]$i.Version
      Url = [string]$i.Url; Title = [string]$i.Title; Fixed = $fixed
    }
  }
  return @(@($rows) | Sort-Object @{ e = { $_.Fixed } }, @{ e = { $_.Code } })
}

# 1つの作品の名前を $NewName（拡張子込み）に変える。記録・owned-links.json の書き換えは Invoke-FolderRename に任せる（「フォルダ名を戻す…」で戻せる）。
# 戻り値: Done / NewPath / Log / Reason（変えなかった・変えられなかった理由）
function Invoke-VersionRename($Row, [string]$NewName, [string]$LogDir, $Links, [string]$LinksPath) {
  $no = { param([string]$why) [pscustomobject]@{ Done = $false; NewPath = ''; Log = ''; Reason = $why } }
  if (-not $Row.Path -or -not (Test-Path -LiteralPath $Row.Path)) { return (& $no '元のフォルダが見つかりません') }
  $oldName = Split-Path -Leaf $Row.Path
  if (-not $NewName -or $NewName -ceq $oldName) { return (& $no '名前が変わりません') }
  $parent = Split-Path -Parent $Row.Path
  $newPath = Join-Path $parent $NewName
  if ($NewName -ine $oldName -and (Test-Path -LiteralPath $newPath)) { return (& $no '同じ名前のものがもうあります') }
  $t = New-RenameTarget $Row.Code $Row.Path $oldName ([bool]$Row.IsArchive) 'version' 'ok' '' $false
  $t.NewName = $NewName; $t.NewPath = $newPath
  $r = Invoke-FolderRename @($t) $LogDir $Links $LinksPath
  if ($r.Done -ne 1) {
    $why = if (@($r.Failed).Count) { [string]$r.Failed[0].Reason } else { '名前を変えられませんでした' }
    return [pscustomobject]@{ Done = $false; NewPath = ''; Log = $r.Log; Reason = $why }
  }
  return [pscustomobject]@{ Done = $true; NewPath = $newPath; Log = $r.Log; Reason = '' }
}
