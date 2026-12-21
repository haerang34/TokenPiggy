; Inno Setup script for the TokenPiggy tray app.
; Built by installer.ps1, which passes AppVersion, SourceExe and OutputDir.

#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef SourceExe
  #error SourceExe is required
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
AppId={{6F0B7C9E-2D1A-4E57-9C3B-7A1E5D4F8B20}
AppName=TokenPiggy
AppVersion={#AppVersion}
AppVerName=TokenPiggy {#AppVersion}
AppPublisher=TokenPiggy
DefaultDirName={autopf}\TokenPiggy
DefaultGroupName=TokenPiggy
DisableProgramGroupPage=yes
DisableDirPage=auto
; Per-user install: no administrator prompt, installs under %LOCALAPPDATA%\Programs.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=TokenPiggy-Windows-x64-Setup
SetupIconFile=..\..\crates\tokenpiggy-app\assets\TokenPiggy.ico
UninstallDisplayIcon={app}\tokenpiggy.exe
UninstallDisplayName=TokenPiggy
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; The tray app ignores polite close requests, so stop it before replacing files.
CloseApplications=force
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
#if FileExists(AddBackslash(CompilerPath) + "Languages\Korean.isl")
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"
#endif

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "tokenpiggy.exe"; Flags: ignoreversion

[Icons]
Name: "{group}\TokenPiggy"; Filename: "{app}\tokenpiggy.exe"
Name: "{group}\{cm:UninstallProgram,TokenPiggy}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\TokenPiggy"; Filename: "{app}\tokenpiggy.exe"; Tasks: desktopicon

[Registry]
; Created by the app's "Launch at Login" item; removed on uninstall so Windows
; does not try to start a deleted program.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "TokenPiggy"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\tokenpiggy.exe"; Description: "{cm:LaunchProgram,TokenPiggy}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM tokenpiggy.exe"; Flags: runhidden; RunOnceId: "StopTokenPiggy"
