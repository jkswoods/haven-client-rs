#ifndef HavenVersion
  #error Pass the package version with /DHavenVersion=
#endif

[Setup]
AppId=HavenNative
AppName=Haven Native
AppVersion={#HavenVersion}
AppVerName=Haven Native {#HavenVersion}
AppPublisher=Haven Native contributors
AppPublisherURL=https://github.com/jkswoods/haven-client-rs
AppSupportURL=https://github.com/jkswoods/haven-client-rs/issues
AppUpdatesURL=https://github.com/jkswoods/haven-client-rs/releases
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={localappdata}\Programs\Haven Native
DisableProgramGroupPage=yes
DisableDirPage=auto
DisableWelcomePage=no
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\haven-native.exe
WizardStyle=modern
OutputDir=..\dist
OutputBaseFilename=Haven-Native-Windows-x64-Setup
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts"; Flags: unchecked
Name: "startatlogin"; Description: "Start Haven Native when I sign in"; GroupDescription: "Startup"; Flags: unchecked; Check: OfferStartup

[Files]
Source: "..\target\release\haven-native.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Haven Native"; Filename: "{app}\haven-native.exe"; WorkingDir: "{app}"; AppUserModelID: "org.havenclient.native"; AppUserModelToastActivatorCLSID: "12FD0A2B-B6E5-4B1A-A789-27D8F5F3D627"
Name: "{userdesktop}\Haven Native"; Filename: "{app}\haven-native.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\CLSID\{{12FD0A2B-B6E5-4B1A-A789-27D8F5F3D627}\LocalServer32"; ValueType: string; ValueName: ""; ValueData: """{app}\haven-native.exe"" --notification-activate"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\CLSID\{{12FD0A2B-B6E5-4B1A-A789-27D8F5F3D627}"; Flags: uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Haven Native"; ValueData: """{app}\haven-native.exe"" --start-at-login"; Tasks: startatlogin; Flags: createvalueifdoesntexist; Check: OfferStartup

[Run]
Filename: "{app}\haven-native.exe"; Description: "Open Haven Native"; WorkingDir: "{app}"; Flags: postinstall nowait skipifsilent

[Code]
const
  LoginKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  LoginName = 'Haven Native';
var
  FreshInstall: Boolean;

function InitializeSetup: Boolean;
begin
  { Cache this before the wizard creates any uninstall records. A previous
    task selection must never restore an option turned off in the client. }
  FreshInstall :=
    not RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\HavenNative_is1') and
    not RegValueExists(HKCU, LoginKey, LoginName);
  Result := True;
end;

function OfferStartup: Boolean;
begin
  Result := FreshInstall;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Existing: String;
begin
  { The client can opt in after setup, or switch to a portable copy. }
  if (CurUninstallStep = usUninstall) and
     RegQueryStringValue(HKCU, LoginKey, LoginName, Existing) and
     (CompareText(Existing, ExpandConstant('"{app}\haven-native.exe" --start-at-login')) = 0) then
    RegDeleteValue(HKCU, LoginKey, LoginName);
end;
