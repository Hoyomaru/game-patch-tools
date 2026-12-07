# owned-launcher.ps1 — 「所持チェック.bat」から呼ばれます。窓を持たない「所持チェック.exe」を組み立てて、それで起動します。
# ・exe がない、または元（owned-launcher.cs）より古いときだけ組み立てる（Windows に入っている .NET Framework のコンパイラを使う）
# ・初めて組み立てたときは、デスクトップに「所持チェック」のショートカットを置いて、そのことを知らせる
# ・組み立てられなかったときは、ここから窓なしの PowerShell で起動する（.bat の窓が一瞬出るだけ）
# .bat や powershell.exe -WindowStyle Hidden での起動は、既定のターミナルが Windows Terminal のとき窓を隠せず、
# サーバーが動いている間ずっとターミナルが最小化で残っていた（microsoft/terminal#12464）。exe からは窓なしで起動する。
param(
  [string]$Dir = $PSScriptRoot,                                  # owned-web.ps1・owned-launcher.cs・exe の置き場
  [string]$Desktop = [Environment]::GetFolderPath('Desktop'),    # ショートカットを置く場所（空なら置かない）
  [switch]$Quiet                                                 # 知らせの窓を出さない（テスト用）
)
$ErrorActionPreference = 'Stop'
$LauncherName = '所持チェック'

function Get-LauncherPaths([string]$Dir) {
  [pscustomobject]@{
    Source = Join-Path $Dir 'owned-launcher.cs'
    Exe    = Join-Path $Dir "$LauncherName.exe"
    Script = Join-Path $Dir 'owned-web.ps1'
  }
}

# exe を組み立て直すか（ない、または元のほうが新しい）
function Test-LauncherStale([string]$Source, [string]$Exe) {
  if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { return $true }
  (Get-Item -LiteralPath $Exe).LastWriteTimeUtc -lt (Get-Item -LiteralPath $Source).LastWriteTimeUtc
}

# 窓を持たない exe（WindowsApplication）に組み立てる。一時ファイルに作ってから置き換えるので、失敗しても前の exe は残る
function Build-Launcher([string]$Source, [string]$Exe) {
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ('owned-launcher-' + [guid]::NewGuid().ToString('N') + '.exe')
  try {
    $code = Get-Content -LiteralPath $Source -Raw -Encoding UTF8
    Add-Type -TypeDefinition $code -Language CSharp -OutputAssembly $tmp -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms
    Move-Item -LiteralPath $tmp -Destination $Exe -Force
  } finally {
    Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
  }
}

# ショートカットは IShellLinkW（Unicode）で作る。WScript.Shell はパスを地域設定の文字コードに変換するので、
# 日本語でない Windows では「所持チェック」が化けて作れない（日本語の Windows でも é などは e に化ける）
$ShellLinkCode = @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Text;

namespace OwnedLauncherShell
{
    [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellLinkW
    {
        void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszFile, int cch, IntPtr pfd, uint fFlags);
        void GetIDList(out IntPtr ppidl);
        void SetIDList(IntPtr pidl);
        void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszName, int cch);
        void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string pszName);
        void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszDir, int cch);
        void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string pszDir);
        void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszArgs, int cch);
        void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string pszArgs);
        void GetHotkey(out short pwHotkey);
        void SetHotkey(short wHotkey);
        void GetShowCmd(out int piShowCmd);
        void SetShowCmd(int iShowCmd);
        void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszIconPath, int cch, out int piIcon);
        void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string pszIconPath, int iIcon);
        void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string pszPathRel, uint dwReserved);
        void Resolve(IntPtr hwnd, uint fFlags);
        void SetPath([MarshalAs(UnmanagedType.LPWStr)] string pszFile);
    }

    [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
    class CShellLink { }

    public static class ShellLink
    {
        public static void Create(string path, string target, string workingDirectory, string description)
        {
            var link = (IShellLinkW)new CShellLink();
            try
            {
                link.SetPath(target);
                link.SetWorkingDirectory(workingDirectory);
                link.SetDescription(description);
                ((IPersistFile)link).Save(path, true);
            }
            finally { Marshal.FinalReleaseComObject(link); }
        }

        public static string GetTarget(string path)
        {
            var link = (IShellLinkW)new CShellLink();
            try
            {
                ((IPersistFile)link).Load(path, 0);
                var sb = new StringBuilder(32768);
                link.GetPath(sb, sb.Capacity, IntPtr.Zero, 4); // SLGP_RAWPATH
                return sb.ToString();
            }
            finally { Marshal.FinalReleaseComObject(link); }
        }
    }
}
'@

function Import-ShellLink {
  if (-not ('OwnedLauncherShell.ShellLink' -as [type])) { Add-Type -TypeDefinition $ShellLinkCode -Language CSharp }
}

function New-LauncherShortcut([string]$Exe, [string]$Path) {
  Import-ShellLink
  [OwnedLauncherShell.ShellLink]::Create($Path, $Exe, (Split-Path -Parent $Exe), '所持チェックを開く')
}

# ショートカットの行き先（テストで確かめる用）
function Get-LauncherShortcutTarget([string]$Path) {
  Import-ShellLink
  [OwnedLauncherShell.ShellLink]::GetTarget($Path)
}

# owned-launcher.cs と同じ起動（窓なしの PowerShell）。exe を作れなかったときに使う
function Start-HiddenServer([string]$Script, [string]$Dir) {
  $ps = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
  $psi = New-Object Diagnostics.ProcessStartInfo $ps, "-NoProfile -ExecutionPolicy Bypass -STA -File `"$Script`""
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  $psi.WorkingDirectory = $Dir
  [Diagnostics.Process]::Start($psi).Dispose()
}

function Show-LauncherNotice([string]$Text, [string]$Icon = 'Information') {
  if ($Quiet) { return }
  try {
    Add-Type -AssemblyName System.Windows.Forms
    # 手前に出す（ほかの窓の後ろに隠れると気づかれない）
    $owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
    try { [void][System.Windows.Forms.MessageBox]::Show($owner, $Text, '所持チェック', 'OK', $Icon) } finally { $owner.Dispose() }
  } catch { }
}

# 組み立て（必要なら）→ 初回はショートカット → 起動。戻り値は起動のしかた（exe / fallback）
function Start-OwnedLauncher([string]$Dir, [string]$Desktop) {
  $p = Get-LauncherPaths $Dir
  $first = -not (Test-Path -LiteralPath $p.Exe -PathType Leaf)
  if (Test-LauncherStale $p.Source $p.Exe) {
    try {
      Build-Launcher $p.Source $p.Exe
    } catch {
      $why = $_.Exception.Message
      if (-not (Test-Path -LiteralPath $p.Exe -PathType Leaf)) {
        # exe がないので、ここから窓なしで起動する（exe と同じ起動。.bat の窓が一瞬出るだけ）
        Write-Warning "$LauncherName.exe を作れなかったので、.bat から起動します（$why）"
        Start-HiddenServer $p.Script $Dir
        return 'fallback'
      }
      # 前の exe があるので、それで起動する
    }
  }
  $notice = $null
  if ($first -and $Desktop) {
    $lnk = Join-Path $Desktop "$LauncherName.lnk"
    if (-not (Test-Path -LiteralPath $lnk)) {
      try {
        New-LauncherShortcut $p.Exe $lnk
        $notice = "デスクトップに「$LauncherName」を置きました。`n`n次からはそこ（またはこのフォルダの $LauncherName.exe）から開くと、ターミナルの窓が出ません。"
      } catch {
        Write-Warning "デスクトップにショートカットを作れませんでした（$($_.Exception.Message)）"
        $notice = "次からはこのフォルダの $LauncherName.exe から開くと、ターミナルの窓が出ません。"
      }
    }
  }
  $psi = New-Object Diagnostics.ProcessStartInfo $p.Exe
  $psi.UseShellExecute = $false
  $psi.WorkingDirectory = $Dir
  [Diagnostics.Process]::Start($psi).Dispose()
  # 知らせは起動のあと（閉じるのを待たずに開く）
  if ($notice) { Show-LauncherNotice $notice }
  'exe'
}

if ($MyInvocation.InvocationName -ne '.') { [void](Start-OwnedLauncher $Dir $Desktop) }
