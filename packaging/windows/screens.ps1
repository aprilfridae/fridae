# Pictures of Fridae-Setup.exe's pages, in Windows' light and dark modes, for checking how the installer looks.
# Runs the installer by hand the way a person would (it installs Fridae), so use it on a throwaway computer such as
# GitHub's Windows runner: "Build for Windows" with "Take pictures of the installer" ticked.
#
#   powershell -File packaging/windows/screens.ps1 -Setup build-out/Fridae-Setup.exe -Out build-out/installer-screens
# (Windows PowerShell 5.1: it uses .NET Framework's UI Automation to find the window)
param(
  [Parameter(Mandatory)][string]$Setup,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
# Setup's buttons are found by their own text, the way Windows itself keeps them: UI Automation does not show
# Inno Setup's buttons as buttons (its first run here found no "Install" on a page showing one).
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class SetupWindow {
  delegate bool EachChild(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EachChild each, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr h);
  [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, int msg, IntPtr w, IntPtr l);
  static string Text(IntPtr h) { var s = new StringBuilder(512); GetWindowText(h, s, 512); return s.ToString(); }
  static string Class(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  // a shown, usable control whose text (without its & shortcut marks) is this
  public static IntPtr Find(IntPtr window, string text) {
    IntPtr found = IntPtr.Zero;
    EnumChildWindows(window, (h, l) => {
      if (Text(h).Replace("&", "") == text && IsWindowVisible(h) && IsWindowEnabled(h)) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // what the window holds, for the log when something can't be found
  public static List<string> Controls(IntPtr window) {
    var all = new List<string>();
    EnumChildWindows(window, (h, l) => {
      all.Add(String.Format("{0} '{1}' shown={2} usable={3}", Class(h), Text(h), IsWindowVisible(h), IsWindowEnabled(h)));
      return true;
    }, IntPtr.Zero);
    return all;
  }
  // the button's click as its window hears it (WM_COMMAND, BN_CLICKED), posted so a question it raises can't stall us
  public static void Click(IntPtr button) {
    PostMessage(GetParent(button), 0x0111, (IntPtr)(GetDlgCtrlID(button) & 0xFFFF), button);
  }
}
'@
$UIA = [System.Windows.Automation.AutomationElement]
New-Item -ItemType Directory -Force $Out | Out-Null

function Wizard([int]$seconds) {
  $end = (Get-Date).AddSeconds($seconds)
  do {
    foreach ($w in $UIA::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)) {
      if ($w.Current.Name -like 'Setup - Fridae*' -and -not $w.Current.IsOffscreen) { return $w }
    }
    Start-Sleep -Milliseconds 400
  } while ((Get-Date) -lt $end)
  throw 'The Setup window did not appear'
}
function Button($win, [string]$name, [int]$seconds) {
  $h = [IntPtr]$win.Current.NativeWindowHandle
  $end = (Get-Date).AddSeconds($seconds)
  do {
    $b = [SetupWindow]::Find($h, $name)
    if ($b -ne [IntPtr]::Zero) { return $b }
    Start-Sleep -Milliseconds 400
  } while ((Get-Date) -lt $end)
  Write-Host "No '$name' on the Setup window. It holds:"
  [SetupWindow]::Controls($h) | ForEach-Object { Write-Host "  $_" }
  throw "No '$name' on the Setup window"
}
function Press($win, [string]$name, [int]$seconds = 20) {
  [SetupWindow]::Click((Button $win $name $seconds))
  Write-Host "pressed $name"
}
function Shot($win, [string]$name) {
  try { $win.SetFocus() } catch {}
  Start-Sleep -Milliseconds 1200
  $r = $win.Current.BoundingRectangle
  $bmp = New-Object System.Drawing.Bitmap ([int]$r.Width), ([int]$r.Height)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen([int]$r.X, [int]$r.Y, 0, 0, $bmp.Size)
  $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
  Write-Host "saved $name.png"
}
function Mode([int]$light) {
  $k = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
  if (-not (Test-Path $k)) { New-Item $k -Force | Out-Null }
  Set-ItemProperty $k AppsUseLightTheme $light -Type DWord
  Set-ItemProperty $k SystemUsesLightTheme $light -Type DWord
}
function CloseFridae {
  Get-Process Fridae, fridae-cli -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}

try {
  foreach ($look in @(@{ Name = 'light'; Light = 1 }, @{ Name = 'dark'; Light = 0 })) {
    Mode $look.Light
    CloseFridae
    $p = Start-Process $Setup -PassThru
    $w = Wizard 60
    Shot $w "1-choices-$($look.Name)"
    Press $w 'Install'
    # the last page is up once its Finish button is (installing takes a minute or two)
    Button $w 'Finish' 600 | Out-Null
    $w = Wizard 5
    Shot $w "2-finished-$($look.Name)"
    # Finish opens Fridae ("Open Fridae" is ticked); it is closed again before the next pass
    Press $w 'Finish'
    $p.WaitForExit(60000) | Out-Null
    Start-Sleep -Seconds 4
    CloseFridae
  }
} finally {
  Mode 1
}
