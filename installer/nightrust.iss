; Builds nightrust-setup-<version>.exe from the release build:
;   cargo build --release --bins
;   ISCC installer\nightrust.iss
#define Version "0.1.0"
#ifndef Bin
  #define Bin "..\target\release"
#endif

[Setup]
AppId={{6B0C7C52-3C0B-4E0E-9C39-5B0D1B7A7E11}
AppName=nightrust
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
OutputDir=..\target\installer
OutputBaseFilename=nightrust-setup-{#Version}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Bin}\nightrust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Bin}\nightrust-music.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vendor\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "nightrust.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\nightrust"; Filename: "{app}\nightrust.exe"; IconFilename: "{app}\nightrust.ico"
Name: "{autoprograms}\nightrust YouTube Music"; Filename: "{app}\nightrust-music.exe"; IconFilename: "{app}\nightrust.ico"
Name: "{autodesktop}\nightrust"; Filename: "{app}\nightrust.exe"; IconFilename: "{app}\nightrust.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\nightrust.exe"; Description: "Open nightrust"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Only the installed copies are closed, not ones running from another folder.
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -Command ""Get-Process nightrust,nightrust-music -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -and (Split-Path $_.Path) -eq '{app}' } | Stop-Process -Force; Start-Sleep 1"""; Flags: runhidden; RunOnceId: "CloseApps"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  WebView2 = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function HasWebView2: Boolean;
var
  V: String;
begin
  Result := (RegQueryStringValue(HKLM32, 'SOFTWARE\' + WebView2, 'pv', V) or
    RegQueryStringValue(HKCU, 'Software\' + WebView2, 'pv', V)) and (V <> '') and (V <> '0.0.0.0');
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
      '-NoProfile -Command "Get-Process nightrust,nightrust-music -ErrorAction SilentlyContinue | ' +
      'Where-Object { $_.Path -and (Split-Path $_.Path) -eq ''' + ExpandConstant('{app}') + ''' } | Stop-Process -Force; Start-Sleep 1"',
      '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not HasWebView2 then
    SuppressibleMsgBox('nightrust is installed, but its YouTube Music player also needs the Microsoft Edge WebView2 Runtime, ' +
      'a free download from Microsoft. Lyrics for other players work without it.', mbInformation, MB_OK, IDOK);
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
