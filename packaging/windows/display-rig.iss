; Inno Setup script for Display Rig (Windows installer)
; CI usage:  iscc /DMyAppVersion=<ver> packaging\windows\display-rig.iss
; Local use: iscc packaging\windows\display-rig.iss

#define MyAppName "Display Rig"
#define MyAppPublisher "jiozhaoyue"
#define MyAppExeName "display-rig.exe"
#define MyAppURL "https://github.com/jiozhaoyue/Display-preset"

#ifndef MyAppVersion
#define MyAppVersion "0.3.2"
#endif

[Setup]
AppId={{A7C2E5F1-9B3D-4E6A-8C1F-2D4B6E8A0C31}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
LicenseFile=..\..\LICENSE
OutputDir=..\..\dist
OutputBaseFilename=DisplayRig-v{#MyAppVersion}-windows-x86_64-setup
SetupIconFile=..\..\assets\display-rig.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
UninstallDisplayIcon={app}\{#MyAppExeName}

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\..\target\release\display-rig.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\docs\build.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent
