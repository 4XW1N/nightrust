; Makes the installer that the animated setup (installer\setup) carries and runs silently.
; Run installer\build.ps1 to make the finished nightline-setup-<version>.exe.
#define Version "3.3.1"
#ifndef Bin
  #define Bin "..\target\release"
#endif

[Setup]
AppId={{6B0C7C52-3C0B-4E0E-9C39-5B0D1B7A7E11}
AppName=Nightline
AppVersion={#Version}
AppPublisher=4XW1N
AppPublisherURL=https://github.com/4XW1N/nightrust
VersionInfoVersion={#Version}
; Installs for the current user only, so no administrator prompt.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\nightrust
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; PrepareToInstall closes the installed copy when updating.
CloseApplications=no
SetupIconFile=nightrust.ico
UninstallDisplayIcon={app}\nightrust.ico
OutputDir=..\target\installer\parts
OutputBaseFilename=nightrust-setup-inner
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Bin}\nightrust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Bin}\nightrust-blood.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vendor\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Bin}\adblock\*"; Excludes: "\_metadata"; DestDir: "{app}\adblock"; Flags: ignoreversion recursesubdirs
Source: "nightrust.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

; 0.1.0 had the music player as a separate app; it is part of nightrust now.
[InstallDelete]
Type: filesandordirs; Name: "{app}\adblock"
Type: files; Name: "{app}\nightrust-music.exe"
Type: files; Name: "{autoprograms}\nightrust YouTube Music.lnk"
; Shortcuts from when the app was called NightRust; made again as Nightline.
Type: files; Name: "{autoprograms}\nightrust.lnk"
Type: files; Name: "{autodesktop}\nightrust.lnk"; Tasks: desktopicon

[Icons]
Name: "{autoprograms}\Nightline"; Filename: "{app}\nightrust.exe"; IconFilename: "{app}\nightrust.ico"
Name: "{autodesktop}\Nightline"; Filename: "{app}\nightrust.exe"; IconFilename: "{app}\nightrust.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\nightrust.exe"; Description: "Open Nightline"; Flags: nowait postinstall skipifsilent
; An update started from nightrust itself opens it again.
Filename: "{app}\nightrust.exe"; Flags: nowait; Check: Reopen

[UninstallRun]
; Only the installed copies are closed, not ones running from another folder.
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -Command ""Get-Process nightrust,nightrust-blood,nightrust-music -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -and (Split-Path $_.Path) -eq '{code:QuotedApp}' } | Stop-Process -Force; Start-Sleep 1"""; Flags: runhidden; RunOnceId: "CloseApps"

; The browser engine adds its own files here.
[UninstallDelete]
Type: filesandordirs; Name: "{app}\adblock"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  WebView2 = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function Reopen: Boolean;
begin
  Result := ExpandConstant('{param:REOPEN|0}') = '1';
end;

function HasWebView2: Boolean;
var
  V: String;
begin
  Result := (RegQueryStringValue(HKLM32, 'SOFTWARE\' + WebView2, 'pv', V) or
    RegQueryStringValue(HKCU, 'Software\' + WebView2, 'pv', V)) and (V <> '') and (V <> '0.0.0.0');
end;

{ The install folder for use inside a quoted PowerShell string. }
function QuotedApp(Param: String): String;
begin
  Result := ExpandConstant('{app}');
  StringChangeEx(Result, '''', '''''', True);
end;

{ nightrust has no ordinary main window, so Windows cannot close it for us. Only copies running from
  the install folder are closed. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\nightrust.exe')) then
    Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
      '-NoProfile -Command "Get-Process nightrust,nightrust-blood,nightrust-music -ErrorAction SilentlyContinue | ' +
      'Where-Object { $_.Path -and (Split-Path $_.Path) -eq ''' + QuotedApp('') + ''' } | Stop-Process -Force; Start-Sleep 1"',
      '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not HasWebView2 then
    SuppressibleMsgBox('Nightline is installed, but its built-in music player also needs the Microsoft Edge WebView2 Runtime, ' +
      'a free download from Microsoft. Lyrics for music playing in other apps work without it.', mbInformation, MB_OK, IDOK);
end;

{ "Start with Windows" is set by the app itself; remove it if it points at this copy. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  V: String;
begin
  if (CurUninstallStep = usUninstall) and RegQueryStringValue(HKCU, RunKey, 'nightrust', V) and
    (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(V)) > 0) then
    RegDeleteValue(HKCU, RunKey, 'nightrust');
end;
