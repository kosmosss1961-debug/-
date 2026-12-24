# Проверка диалога настроек: окно должно СОЗДАТЬСЯ, БЫТЬ ВИДИМЫМ и
# ОТВЕЧАТЬ. Регрессия: раньше create_dialog не делал ShowWindow —
# диалог оставался скрытым, владелец блокировался — «не отвечает».
param([Parameter(Mandatory=$true)][int]$ProcessId)

Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public class StrizhSmoke {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessageTimeout(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")]
    public static extern IntPtr PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern int GetClassName(IntPtr h, StringBuilder s, int max);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern int GetWindowText(IntPtr h, StringBuilder s, int max);

    public static IntPtr FindInProcess(uint wantPid, string cls) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            if (pid == wantPid) {
                var c = new StringBuilder(256);
                GetClassName(h, c, 256);
                if (c.ToString() == cls) { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static List<string> ListWindows(uint wantPid) {
        var result = new List<string>();
        EnumWindows((h, l) => {
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            if (pid == wantPid) {
                var cls = new StringBuilder(256);
                GetClassName(h, cls, 256);
                var txt = new StringBuilder(512);
                GetWindowText(h, txt, 512);
                result.Add(h + " cls=" + cls + " vis=" + IsWindowVisible(h) + " title=" + txt);
            }
            return true;
        }, IntPtr.Zero);
        return result;
    }
}
"@

[uint32]$pid32 = $ProcessId
$main = [StrizhSmoke]::FindInProcess($pid32, "StrizhMain")
if ($main -eq [IntPtr]::Zero) {
    Write-Output "main_window=not_found"
    foreach ($line in [StrizhSmoke]::ListWindows($pid32)) { Write-Output "win: $line" }
    exit 1
}

$r = [IntPtr]::Zero
# WM_COMMAND / CMD_SETTINGS = 18 (синхронно уходит в dispatch -> run_modal)
[void][StrizhSmoke]::SendMessageTimeout($main, 0x0111, [IntPtr]18, [IntPtr]::Zero, 2, 3000, [ref]$r)
Start-Sleep -Seconds 3

$dlg = [StrizhSmoke]::FindInProcess($pid32, "StrizhSettings")
$visible = ($dlg -ne [IntPtr]::Zero) -and [StrizhSmoke]::IsWindowVisible($dlg)

$responds = $false
if ($dlg -ne [IntPtr]::Zero) {
    $r2 = [IntPtr]::Zero
    # WM_NULL: живое окно отвечает мгновенно
    $responds = [StrizhSmoke]::SendMessageTimeout($dlg, 0, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$r2) -ne [IntPtr]::Zero
}

# WM_CLOSE — закрыть диалог, владелец должен снова отвечать
if ($dlg -ne [IntPtr]::Zero) {
    [void][StrizhSmoke]::PostMessage($dlg, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
}
Start-Sleep -Seconds 2
$r3 = [IntPtr]::Zero
$mainOk = [StrizhSmoke]::SendMessageTimeout($main, 0, [IntPtr]::Zero, [IntPtr]::Zero, 2, 2000, [ref]$r3) -ne [IntPtr]::Zero

Write-Output "dialog_visible=$visible dialog_responds=$responds main_responds=$mainOk"
if ($visible -and $responds -and $mainOk) { exit 0 } else { exit 1 }
