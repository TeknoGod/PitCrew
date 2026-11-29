; Builds Pitcrew-Setup-<version>.exe. The release workflow runs: ISCC /DAppVersion=<version> installer\pitcrew.iss
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{C9C9B29C-7528-4AD1-B56D-A1D930279C3D}
AppName=Pitcrew
AppVersion={#AppVersion}
AppVerName=Pitcrew {#AppVersion}
AppPublisher=TeknoGod
AppPublisherURL=https://github.com/TeknoGod/PitCrew
AppSupportURL=https://github.com/TeknoGod/PitCrew/issues
; Per-user by default (C:\Users\<you>\AppData\Local\Programs\Pitcrew) so Pitcrew can update itself without admin.
; The setup dialog offers "all users" (C:\Program Files\Pitcrew).
DefaultDirName={autopf}\Pitcrew
DefaultGroupName=Pitcrew
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\target\installer
OutputBaseFilename=Pitcrew-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\assets\pitcrew.ico
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\pitcrew.exe
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"
Name: "runasadmin"; Description: "Always start Pitcrew as administrator (needed for tweaks, driver installs and frame capture; Windows will ask each time)"; Flags: unchecked

[Files]
Source: "..\target\release\pitcrew.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Pitcrew"; Filename: "{app}\pitcrew.exe"; IconFilename: "{app}\pitcrew.exe"
Name: "{autodesktop}\Pitcrew"; Filename: "{app}\pitcrew.exe"; IconFilename: "{app}\pitcrew.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"; ValueType: string; ValueName: "{app}\pitcrew.exe"; ValueData: "~ RUNASADMIN"; Flags: uninsdeletevalue; Tasks: runasadmin

[Run]
Filename: "{app}\pitcrew.exe"; Description: "Start Pitcrew"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\pitcrew.old.exe"
