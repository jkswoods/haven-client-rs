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

[Files]
Source: "..\target\release\haven-native.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Haven Native"; Filename: "{app}\haven-native.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\Haven Native"; Filename: "{app}\haven-native.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\haven-native.exe"; Description: "Open Haven Native"; WorkingDir: "{app}"; Flags: postinstall nowait skipifsilent
