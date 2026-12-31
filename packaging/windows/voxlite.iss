; Inno Setup installer for voxlite (per-user, no admin needed).
; Build: iscc /DAppVersion=1.0.0 packaging\windows\voxlite.iss
; Expects the built binary at target\release\voxlite.exe

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef AppArch
  #define AppArch "x86_64"
#endif
#ifndef ExePath
  #define ExePath "..\..\target\release\voxlite.exe"
#endif

[Setup]
AppId={{8F3B2A41-7C5D-4E9A-B6F1-2D4A9C7E5B30}
AppName=voxlite
AppVersion={#AppVersion}
AppPublisher=mer30hamid
DefaultDirName={localappdata}\Programs\voxlite
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\..\dist
OutputBaseFilename=voxlite-{#AppVersion}-windows-{#AppArch}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
#if AppArch == "x86_64"
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
UninstallDisplayName=voxlite
SetupIconFile=voxlite.ico

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; Flags: ignoreversion
Source: "voxlite.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Voxlite"; Filename: "{app}\voxlite.exe"; Parameters: "--settings"; IconFilename: "{app}\voxlite.ico"; Comment: "تنظیمات Voxlite"
Name: "{autodesktop}\Voxlite"; Filename: "{app}\voxlite.exe"; Parameters: "--settings"; IconFilename: "{app}\voxlite.ico"; Comment: "تنظیمات Voxlite"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "ساختن آیکن روی دسکتاپ"; Flags: unchecked

[Registry]
; Autostart at login, hidden in the background.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; \
  ValueType: string; ValueName: "voxlite"; \
  ValueData: """{app}\voxlite.exe"" --tray"; \
  Flags: uninsdeletevalue

[Run]
; Start it right away (hidden); single-instance guard makes this safe
; even if an older copy is still running on the port.
Filename: "{app}\voxlite.exe"; Parameters: "--tray"; \
  Flags: nowait runhidden; Description: "Start voxlite"

[UninstallRun]
Filename: "taskkill.exe"; Parameters: "/IM voxlite.exe /F"; \
  Flags: runhidden; RunOnceId: "StopTinyAsr"
