// owned-launcher.cs — 「所持チェック.exe」の元。owned-launcher.ps1 がこの PC で組み立てます（exe は git に入れません）。
// 窓を持たない exe（WindowsApplication）として、隣の owned-web.ps1 を窓なし（CreateNoWindow）の PowerShell で起動して、すぐ終わります。
// .bat や powershell.exe -WindowStyle Hidden で起動すると、既定のターミナルが Windows Terminal のとき窓を隠せず、
// サーバーが動いている間ずっとターミナルが残っていた（microsoft/terminal#12464）。
using System;
using System.Diagnostics;
using System.IO;
using System.Windows.Forms;

public static class OwnedLauncher
{
    [STAThread]
    public static int Main()
    {
        string dir = AppDomain.CurrentDomain.BaseDirectory;
        string script = Path.Combine(dir, "owned-web.ps1");
        if (!File.Exists(script))
        {
            Fail("owned-web.ps1 が見つかりません。\n\n所持チェック.exe は、owned-web.ps1 と同じフォルダに置いてください。\n\n（探した場所：" + dir + "）");
            return 1;
        }
        string ps = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
        if (!File.Exists(ps)) ps = "powershell.exe";
        var psi = new ProcessStartInfo(ps, "-NoProfile -ExecutionPolicy Bypass -STA -File \"" + script + "\"");
        psi.UseShellExecute = false;
        psi.CreateNoWindow = true;
        psi.WorkingDirectory = dir;
        try
        {
            using (Process.Start(psi)) { }
        }
        catch (Exception e)
        {
            Fail("所持チェックを起動できませんでした。\n\n" + e.Message);
            return 1;
        }
        return 0;
    }

    static void Fail(string message)
    {
        MessageBox.Show(message, "所持チェック", MessageBoxButtons.OK, MessageBoxIcon.Error);
    }
}
