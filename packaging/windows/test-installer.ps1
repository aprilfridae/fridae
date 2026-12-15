# Tries Fridae-Setup.exe on a Windows computer that has no Fridae installed (GitHub's Windows runner in "Build for
# Windows"): a fresh install, the installed program, an upgrade while Fridae is open, the app's own update copying
# itself into the installed folder, and an uninstall while Fridae is open. Stops at the first thing that is wrong.
#
#   pwsh -File packaging/windows/test-installer.ps1 -Setup build-out/Fridae-Setup.exe -Version 3.0.21
param(
  [Parameter(Mandatory)][string]$Setup,
  [Parameter(Mandatory)][string]$Version
)
$ErrorActionPreference = 'Stop'
$Setup = (Resolve-Path $Setup).Path
$app = Join-Path $env:LOCALAPPDATA 'Programs\Fridae'
$exe = Join-Path $app 'Fridae.exe'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{2DC0D2D7-5B8A-4761-9DFB-9FC554047217}_is1'
$menu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Fridae.lnk'
# where Fridae keeps your things: %USERPROFILE%\Documents\Fridae Studios (app-rs/src/paths.rs)
$work = Join-Path $env:USERPROFILE 'Documents\Fridae Studios\work'
$logs = Join-Path (Split-Path $Setup) 'installer-test'
New-Item -ItemType Directory -Force $logs | Out-Null

function Check([bool]$ok, [string]$what) {
  if (-not $ok) { throw "FAILED: $what" }
  Write-Host "ok   $what"
}
function Install([string]$name) {
  $log = Join-Path $logs "$name.log"
  $p = Start-Process $Setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$log`"" -Wait -PassThru
  if ($p.ExitCode -ne 0) { Get-Content $log -Tail 80 | Write-Host; throw "FAILED: Setup ($name) ended with $($p.ExitCode)" }
  Write-Host "ok   Setup ($name) ended with 0"
}
function Running { @(Get-CimInstance Win32_Process -Filter "Name = 'Fridae.exe'" | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($app, 'OrdinalIgnoreCase') }) }
function WaitFor([scriptblock]$until, [int]$seconds) {
  $end = (Get-Date).AddSeconds($seconds)
  while (-not (& $until) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 500 }
  & $until
}
function StartFridae {
  $p = Start-Process $exe -WorkingDirectory $app -PassThru
  Check (WaitFor { $p.HasExited -or (Running).Count -gt 0 } 30) 'Fridae started'
  Start-Sleep -Seconds 12
  Check (-not $p.HasExited) "Fridae is still running 12 s after it started (exit code $(if ($p.HasExited) { $p.ExitCode }))"
  $p
}

Check (-not (Test-Path $app)) "nothing is installed in $app before the test"

# 1. a fresh install
Install 'install'
foreach ($f in 'Fridae.exe', 'fridae-cli.exe', 'WebView2Loader.dll', '_internal\ui\index.html', 'unins000.exe') {
  Check (Test-Path (Join-Path $app $f)) "installed $f"
}
Check (Test-Path $menu) 'a Start menu shortcut'
$lnk = (New-Object -ComObject WScript.Shell).CreateShortcut($menu)
Check ($lnk.TargetPath -ieq $exe) "the shortcut opens $($lnk.TargetPath)"
Check (-not (Test-Path (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Fridae.lnk'))) 'no desktop shortcut unless asked for'
$entry = Get-ItemProperty $key
Check ($entry.DisplayName -eq 'Fridae') "the Settings > Apps entry is named $($entry.DisplayName)"
Check ($entry.DisplayVersion -eq $Version) "the Settings > Apps entry says $($entry.DisplayVersion)"
Check ($entry.InstallLocation.TrimEnd('\') -ieq $app) "the entry's install folder is $($entry.InstallLocation)"

# 2. the installed program runs
Remove-Item (Join-Path $work 'version.txt') -ErrorAction SilentlyContinue
Start-Process $exe -ArgumentList '--version' -Wait
Check ((Get-Content (Join-Path $work 'version.txt') -Raw).Trim() -eq $Version) "Fridae.exe --version says $Version"

# 3. started as usual, an installed Fridae puts the version that runs in its Settings > Apps entry (its own updates
#    happen behind the installer's back)
Set-ItemProperty $key DisplayVersion '0.0.1'
$first = StartFridae
Check (WaitFor { (Get-ItemProperty $key).DisplayVersion -eq $Version } 30) "Fridae set its entry back to $Version from 0.0.1"

# 4. installing again (an upgrade) while Fridae is open closes it first
Install 'upgrade-while-open'
Check (WaitFor { $first.HasExited } 10) 'the open Fridae was closed for the upgrade'
Check ((Running).Count -eq 0) 'no Fridae left running from the install folder'
Check (Test-Path $exe) 'Fridae.exe is in place after the upgrade'
$entries = @(Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' | Where-Object { (Get-ItemProperty $_.PSPath).DisplayName -eq 'Fridae' })
Check ($entries.Count -eq 1) "one Fridae entry in Settings > Apps ($($entries.Count))"

# 5. the app's own update: the downloaded copy copies itself over the installed folder (app-rs/src/splash.rs)
$staged = Join-Path $env:TEMP 'fridae-installer-test-update'
Remove-Item $staged -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item $app $staged -Recurse
Remove-Item (Join-Path $staged 'unins000.*') -Force
Set-Content (Join-Path $staged '_internal\installer-test-update.txt') 'carried by the update'
$u = Start-Process (Join-Path $staged 'Fridae.exe') -ArgumentList '--apply-update', '0', "`"$app`"", $Version -Wait -PassThru
Check (Test-Path (Join-Path $app '_internal\installer-test-update.txt')) "the update copied itself into the installed folder (exit code $($u.ExitCode))"
Check (Test-Path (Join-Path $app 'unins000.exe')) 'the uninstaller survives an update'
Remove-Item $staged -Recurse -Force

# 6. uninstalling while Fridae is open closes it, removes the program and keeps your things
$second = StartFridae
$p = Start-Process (Join-Path $app 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
Write-Host "     the uninstaller ended with $($p.ExitCode)"
# it runs on from a copy of itself in the temporary folder, so wait for its work to show
Check (WaitFor { -not (Test-Path $app) } 120) "the program's folder is gone ($app)"
Check ($second.HasExited) 'the open Fridae was closed for the uninstall'
Check (-not (Test-Path $key)) 'the Settings > Apps entry is gone'
Check (-not (Test-Path $menu)) 'the Start menu shortcut is gone'
Check (Test-Path $work) "your Fridae Studios folder is kept ($work)"
Write-Host 'The installer passed every check.'
