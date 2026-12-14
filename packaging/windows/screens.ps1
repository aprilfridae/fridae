# Pictures of Fridae-Setup.exe's pages, in Windows' light and dark modes, for checking how the installer looks.
# Runs the installer by hand the way a person would (it installs Fridae), so use it on a throwaway computer such as
# GitHub's Windows runner: "Build for Windows" with "Take pictures of the installer" ticked.
#
#   powershell -File packaging/windows/screens.ps1 -Setup build-out/Fridae-Setup.exe -Out build-out/installer-screens
# (Windows PowerShell 5.1: it uses .NET Framework's UI Automation)
param(
  [Parameter(Mandatory)][string]$Setup,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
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
function Control($win, $type, [string]$name, [int]$seconds) {
  $cond = New-Object System.Windows.Automation.PropertyCondition($UIA::ControlTypeProperty, $type)
  $end = (Get-Date).AddSeconds($seconds)
  do {
    foreach ($c in $win.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)) {
      if (($c.Current.Name -replace '&', '') -eq $name -and $c.Current.IsEnabled -and -not $c.Current.IsOffscreen) { return $c }
    }
    Start-Sleep -Milliseconds 400
  } while ((Get-Date) -lt $end)
  throw "No '$name' on the Setup window"
}
function Press($win, [string]$name, [int]$seconds = 20) {
  (Control $win ([System.Windows.Automation.ControlType]::Button) $name $seconds).GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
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

foreach ($look in @(@{ Name = 'light'; Light = 1 }, @{ Name = 'dark'; Light = 0 })) {
  Mode $look.Light
  $p = Start-Process $Setup -PassThru
  $w = Wizard 60
  Shot $w "1-choices-$($look.Name)"
  Press $w 'Install'
  # the last page is up once its Finish button is (installing takes a minute or two)
  Control $w ([System.Windows.Automation.ControlType]::Button) 'Finish' 600 | Out-Null
  $w = Wizard 5
  Shot $w "2-finished-$($look.Name)"
  # leave Fridae closed: untick "Open Fridae", then Finish
  $open = Control $w ([System.Windows.Automation.ControlType]::CheckBox) 'Open Fridae' 5
  if ($open.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState -eq 'On') {
    $open.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
  }
  Press $w 'Finish'
  $p.WaitForExit(30000) | Out-Null
}
Mode 1
