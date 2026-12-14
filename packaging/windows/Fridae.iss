; Fridae for Windows as an installer, Fridae-Setup.exe (Inno Setup 6.7 or newer).
;
; Made by packaging/build_installer.py from the same folder Fridae.zip is packed from:
;   python packaging/build_app.py            the program, in <build>\dist\Fridae
;   python packaging/build_installer.py      <build>\Fridae-Setup.exe
;
; It installs for the signed-in Windows account only, with no administrator prompt, into
; %LOCALAPPDATA%\Programs\Fridae. Per account on purpose: the app updates itself by copying a new version over its
; own folder once it has closed (app-rs/src/splash.rs), which a folder under Program Files would refuse.
; Chats, projects, knowledge and settings live in Documents\Fridae Studios and %APPDATA%\Fridae Studios, never in
; the program's folder, so uninstalling keeps them.

#if Ver < EncodeVer(6, 7, 0)
  #error Inno Setup 6.7 or newer is needed (the wizard's dynamic dark mode and hidebevels)
#endif
#ifndef AppVersion
  #error Give the version: ISCC /DAppVersion=3.0.20 (build_installer.py reads it from python/rbxpaths.py)
#endif
#ifndef AppFolder
  #error Give the built program's folder: ISCC /DAppFolder=<build>\dist\Fridae
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
; Never change the AppId: Windows knows an installed Fridae by it, and app-rs/src/win_setup.rs finds its entry with it.
AppId={{2DC0D2D7-5B8A-4761-9DFB-9FC554047217}
AppName=Fridae
AppVersion={#AppVersion}
AppVerName=Fridae {#AppVersion}
AppPublisher=Fridae Studios
AppPublisherURL=https://github.com/aprilfridae/fridae
AppSupportURL=https://github.com/aprilfridae/fridae/issues
AppUpdatesURL=https://github.com/aprilfridae/fridae/releases
VersionInfoVersion={#AppVersion}.0
VersionInfoProductVersion={#AppVersion}.0
VersionInfoProductName=Fridae
VersionInfoDescription=Fridae Setup
VersionInfoCompany=Fridae Studios
PrivilegesRequired=lowest
DefaultDirName={autopf}\Fridae
; one fixed folder: the uninstaller removes it whole, so it must never be a folder holding anything else
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=Fridae-Setup
SetupIconFile=..\..\ui\fridae.ico
UninstallDisplayIcon={app}\Fridae.exe
UninstallDisplayName=Fridae
Compression=lzma2/max
SolidCompression=yes
LZMAUseSeparateProcess=yes
WizardStyle=modern dynamic hidebevels
; the plain size (modern's default is 120 %): one short page needs no more, and the bigger one is mostly blank
WizardSizePercent=100
; the app's own icon in the corner, in both of Windows' modes (dynamic dark mode reads its own directive)
WizardSmallImageFile=small-58.png,small-77.png,small-97.png,small-116.png,small-124.png,small-143.png,small-159.png
WizardSmallImageFileDynamicDark=small-58.png,small-77.png,small-97.png,small-116.png,small-124.png,small-143.png,small-159.png
WizardImageFile=
WizardImageFileDynamicDark=
; a Fridae left open is closed (it may be hiding in the tray, where asking it to close only hides it)
CloseApplications=force
RestartApplications=no
SetupLogging=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Messages]
WizardSelectTasks=Install Fridae
SelectTasksDesc=For your Windows account. No administrator rights needed.
SelectTasksLabel2=Fridae goes in your user folder and updates itself from then on. Your chats, projects and settings stay where they are.
FinishedHeadingLabel=Fridae is ready
FinishedLabelNoIcons=Fridae is installed and will keep itself up to date.
FinishedLabel=Fridae is installed and will keep itself up to date. It is in the Start menu.
ClickFinish=

[Tasks]
Name: "desktopicon"; Description: "Add Fridae to the desktop"; Flags: unchecked

[InstallDelete]
; the program's own folder starts clean, so nothing an older version shipped is left to load
Type: filesandordirs; Name: "{app}\_internal"

[Files]
Source: "{#AppFolder}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Fridae"; Filename: "{app}\Fridae.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Fridae"; Filename: "{app}\Fridae.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\Fridae.exe"; Description: "Open Fridae"; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; what the app's own updates put there after this installer ran (the uninstaller only lists the files it copied)
Type: filesandordirs; Name: "{app}\_internal"
Type: files; Name: "{app}\Fridae.exe"
Type: files; Name: "{app}\fridae-cli.exe"
Type: files; Name: "{app}\WebView2Loader.dll"
Type: dirifempty; Name: "{app}"

[Code]
// Fridae copies that are running: Fridae.exe from the install folder, or from anywhere when AnyFolder (one Fridae
// runs per Windows account, so a copy left open elsewhere would stop the installed one from starting), and the tool
// server fridae-cli.exe from the install folder. Returns how many, with their " /PID n" list for taskkill.
function RunningFridae(const Folder: String; AnyFolder: Boolean; var Pids: String): Integer;
var
  Locator, Service, Found, Item: Variant;
  I, Pid: Integer;
  Name, Path, Dir: String;
begin
  Result := 0;
  Pids := '';
  Dir := Lowercase(AddBackslash(Folder));
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\CIMV2');
    Found := Service.ExecQuery('SELECT ProcessId, Name, ExecutablePath FROM Win32_Process WHERE Name = ''Fridae.exe'' OR Name = ''fridae-cli.exe''');
    for I := 0 to Found.Count - 1 do
    begin
      Item := Found.ItemIndex(I);
      Name := Item.Name;
      Name := Lowercase(Name);
      Path := '';
      if not VarIsNull(Item.ExecutablePath) then
      begin
        Path := Item.ExecutablePath;
        Path := Lowercase(Path);
      end;
      if ((Name = 'fridae.exe') and AnyFolder) or ((Path <> '') and (Pos(Dir, Path) = 1)) then
      begin
        Pid := Item.ProcessId;
        Pids := Pids + ' /PID ' + IntToStr(Pid);
        Result := Result + 1;
      end;
    end;
  except
    Log('Could not list the running programs: ' + GetExceptionMessage);
  end;
end;

// Close them with what they started (/T: the AIs and their tool servers), and give Windows a moment to let go of
// the files.
procedure CloseFridae(const Pids: String);
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /T' + Pids, '', SW_HIDE, ewWaitUntilTerminated, Code);
  Log('taskkill' + Pids + ' ended with ' + IntToStr(Code));
  Sleep(1000);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Pids: String;
begin
  Result := '';
  if RunningFridae(ExpandConstant('{app}'), True, Pids) = 0 then
    Exit;
  if WizardSilent() or (MsgBox('Fridae is open. Setup closes it first, which stops any reply in progress.' + #13#10#13#10 + 'Close Fridae and install?', mbConfirmation, MB_YESNO) = IDYES) then
    CloseFridae(Pids)
  else
    Result := 'Fridae is still open. Quit it (right-click its icon in the taskbar corner, then Quit) and run Setup again.';
end;

function InitializeUninstall(): Boolean;
var
  Pids: String;
begin
  Result := True;
  if RunningFridae(ExpandConstant('{app}'), False, Pids) = 0 then
    Exit;
  if UninstallSilent() or (MsgBox('Fridae is open. Close it and uninstall?', mbConfirmation, MB_YESNO) = IDYES) then
    CloseFridae(Pids)
  else
    Result := False;
end;

// The finished page keeps a column on its left for a picture (WizardImageFile), and Fridae has none: without this its
// words start a third of the way across an empty page. They start where the first page's title does instead.
procedure InitializeWizard();
var
  Edge, Room: Integer;
begin
  Edge := WizardForm.PageNameLabel.Left;
  Room := WizardForm.ClientWidth - 2 * Edge;
  WizardForm.WizardBitmapImage2.Visible := False;
  WizardForm.FinishedHeadingLabel.Left := Edge;
  WizardForm.FinishedHeadingLabel.Width := Room;
  WizardForm.FinishedLabel.Left := Edge;
  WizardForm.FinishedLabel.Width := Room;
  WizardForm.RunList.Left := Edge;
  WizardForm.RunList.Width := Room;
end;

// No Ready page: the choices page's button says Install.
procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall)
  else if CurPageID = wpFinished then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonFinish)
  else
    WizardForm.NextButton.Caption := SetupMessage(msgButtonNext);
end;
