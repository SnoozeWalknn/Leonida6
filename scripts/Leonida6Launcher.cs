using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

[assembly: AssemblyTitle("Leonida 6")]
[assembly: AssemblyDescription("Launches Leonida 6 (Xbox Series X)")]
[assembly: AssemblyProduct("Leonida 6")]
[assembly: AssemblyCompany("Leonida 6")]
[assembly: AssemblyVersion("1.0.0.0")]

internal static class Program
{
    private static readonly string AppDir = AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\');
    private static readonly string LaunchScript = Path.Combine(AppDir, "scripts", "launch.ps1");
    private static readonly string IconFile = Path.Combine(AppDir, "leonida6.ico");

    private const uint IMAGE_ICON = 1;
    private const uint LR_LOADFROMFILE = 0x00000010;
    private const uint WM_GETICON = 0x007F;
    private const uint WM_SETICON = 0x0080;
    private const uint SMTO_ABORTIFHUNG = 0x0002;
    private const int ICON_SMALL = 0;
    private const int ICON_BIG = 1;
    private const int SM_CXSMICON = 49;
    private const int SM_CYSMICON = 50;

    private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr LoadImage(IntPtr hInst, string lpszName, uint uType, int cxDesired, int cyDesired, uint fuLoad);

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern uint ExtractIconEx(string lpszFile, int nIconIndex, IntPtr[] phiconLarge, IntPtr[] phiconSmall, uint nIcons);

    [DllImport("user32.dll")]
    private static extern bool DestroyIcon(IntPtr hIcon);

    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll")]
    private static extern IntPtr SendMessageTimeout(
        IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam,
        uint fuFlags, uint uTimeout, out IntPtr lpdwResult);

    [DllImport("user32.dll")]
    private static extern int GetSystemMetrics(int nIndex);

    private static void LoadLauncherIcons(out IntPtr hBig, out IntPtr hSmall)
    {
        hBig = IntPtr.Zero;
        hSmall = IntPtr.Zero;

        int smW = GetSystemMetrics(SM_CXSMICON);
        int smH = GetSystemMetrics(SM_CYSMICON);
        if (smW <= 0) smW = 16;
        if (smH <= 0) smH = 16;

        if (File.Exists(IconFile))
        {
            hBig = LoadImage(IntPtr.Zero, IconFile, IMAGE_ICON, 64, 64, LR_LOADFROMFILE);
            if (hBig == IntPtr.Zero)
                hBig = LoadImage(IntPtr.Zero, IconFile, IMAGE_ICON, 48, 48, LR_LOADFROMFILE);
            hSmall = LoadImage(IntPtr.Zero, IconFile, IMAGE_ICON, smW, smH, LR_LOADFROMFILE);
        }

        if (hBig == IntPtr.Zero || hSmall == IntPtr.Zero)
        {
            string self = Assembly.GetExecutingAssembly().Location;
            var lg = new IntPtr[1];
            var sm = new IntPtr[1];
            ExtractIconEx(self, 0, lg, sm, 1);
            if (hBig == IntPtr.Zero) hBig = lg[0];
            else if (lg[0] != IntPtr.Zero) DestroyIcon(lg[0]);
            if (hSmall == IntPtr.Zero) hSmall = sm[0];
            else if (sm[0] != IntPtr.Zero) DestroyIcon(sm[0]);
        }
    }

    private static bool ApplyIconToWindow(IntPtr hwnd, IntPtr hBig, IntPtr hSmall)
    {
        if (hwnd == IntPtr.Zero) return false;
        IntPtr curBig;
        SendMessageTimeout(hwnd, WM_GETICON, (IntPtr)ICON_BIG, IntPtr.Zero, SMTO_ABORTIFHUNG, 500, out curBig);
        if (curBig != IntPtr.Zero && curBig == hBig) return true;

        IntPtr res;
        bool ok = false;
        if (hBig != IntPtr.Zero)
        {
            if (SendMessageTimeout(hwnd, WM_SETICON, (IntPtr)ICON_BIG, hBig, SMTO_ABORTIFHUNG, 500, out res) != IntPtr.Zero)
                ok = true;
        }
        if (hSmall != IntPtr.Zero)
        {
            SendMessageTimeout(hwnd, WM_SETICON, (IntPtr)ICON_SMALL, hSmall, SMTO_ABORTIFHUNG, 500, out res);
        }
        return ok;
    }

    private static bool ApplyIconToGameWindows(IntPtr hBig, IntPtr hSmall)
    {
        var pids = new HashSet<uint>();
        try
        {
            foreach (var p in Process.GetProcessesByName("leonida6"))
            {
                try { pids.Add((uint)p.Id); }
                finally { p.Dispose(); }
            }
        }
        catch { return false; }

        if (pids.Count == 0) return false;

        bool applied = false;
        EnumWindows((hwnd, lParam) =>
        {
            if (!IsWindowVisible(hwnd)) return true;
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pids.Contains(pid))
            {
                if (ApplyIconToWindow(hwnd, hBig, hSmall))
                    applied = true;
            }
            return true;
        }, IntPtr.Zero);

        return applied;
    }

    [STAThread]
    private static int Main(string[] args)
    {
        if (!File.Exists(LaunchScript))
        {
            MessageBox.Show(
                "Launcher script not found:\n" + LaunchScript,
                "Leonida 6",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error);
            return 1;
        }

        if (args.Length == 1 && string.Equals(args[0], "--verify-launcher", StringComparison.OrdinalIgnoreCase))
        {
            IntPtr tb, ts;
            LoadLauncherIcons(out tb, out ts);
            bool ok = tb != IntPtr.Zero && ts != IntPtr.Zero;
            if (tb != IntPtr.Zero) DestroyIcon(tb);
            if (ts != IntPtr.Zero) DestroyIcon(ts);
            return ok ? 0 : 2;
        }

        var argBuilder = new StringBuilder();
        argBuilder.Append("-NoProfile -ExecutionPolicy Bypass -File \"");
        argBuilder.Append(LaunchScript);
        argBuilder.Append("\"");

        foreach (string a in args)
        {
            argBuilder.Append(' ');
            argBuilder.Append(QuoteArg(a));
        }

        IntPtr hBig, hSmall;
        LoadLauncherIcons(out hBig, out hSmall);

        var stopEvent = new ManualResetEventSlim(false);
        Thread iconThread = null;
        if (hBig != IntPtr.Zero || hSmall != IntPtr.Zero)
        {
            iconThread = new Thread(() =>
            {
                bool foundOnce = false;
                while (!stopEvent.IsSet)
                {
                    if (ApplyIconToGameWindows(hBig, hSmall))
                        foundOnce = true;
                    stopEvent.Wait(foundOnce ? 1500 : 300);
                }
            })
            {
                IsBackground = true
            };
            iconThread.Start();
        }

        var output = new StringBuilder();
        var psi = new ProcessStartInfo
        {
            FileName = "powershell.exe",
            Arguments = argBuilder.ToString(),
            WorkingDirectory = AppDir,
            UseShellExecute = false,
            CreateNoWindow = true,
            WindowStyle = ProcessWindowStyle.Hidden,
            RedirectStandardOutput = true,
            RedirectStandardError = true
        };

        try
        {
            using (var proc = new Process { StartInfo = psi })
            {
                object sync = new object();
                proc.OutputDataReceived += (s, e) =>
                {
                    if (e.Data != null)
                    {
                        lock (sync) { output.AppendLine(e.Data); }
                    }
                };
                proc.ErrorDataReceived += (s, e) =>
                {
                    if (e.Data != null)
                    {
                        lock (sync) { output.AppendLine(e.Data); }
                    }
                };

                proc.Start();
                proc.BeginOutputReadLine();
                proc.BeginErrorReadLine();
                proc.WaitForExit();

                if (proc.ExitCode != 0)
                {
                    string details;
                    lock (sync) { details = output.ToString().Trim(); }
                    if (details.Length > 1500)
                    {
                        details = details.Substring(details.Length - 1500);
                    }
                    MessageBox.Show(
                        "Leonida 6 exited with code " + proc.ExitCode +
                        (string.IsNullOrEmpty(details) ? "" : "\n\n" + details),
                        "Leonida 6",
                        MessageBoxButtons.OK,
                        MessageBoxIcon.Warning);
                }

                return proc.ExitCode;
            }
        }
        catch (Exception ex)
        {
            MessageBox.Show(
                "Failed to start Leonida 6:\n" + ex.Message,
                "Leonida 6",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error);
            return 1;
        }
        finally
        {
            stopEvent.Set();
            if (iconThread != null) iconThread.Join(1000);
            stopEvent.Dispose();
            if (hBig != IntPtr.Zero) DestroyIcon(hBig);
            if (hSmall != IntPtr.Zero) DestroyIcon(hSmall);
        }
    }

    private static string QuoteArg(string arg)
    {
        if (string.IsNullOrEmpty(arg)) return "\"\"";
        if (arg.IndexOfAny(new[] { ' ', '\t', '"' }) < 0) return arg;
        return "\"" + arg.Replace("\"", "\\\"") + "\"";
    }
}
