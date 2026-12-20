; FrameShelf Inno Setup installer script.
; Built by scripts/package-release.ps1 (per-user install so self-update needs no UAC).

#ifndef MyAppVersion
  #define MyAppVersion "1.0"
#endif
#ifndef MyAppDir
  #define MyAppDir "..\dist\FrameShelf"
#endif
#ifndef OutputDir
  #define OutputDir "..\publish"
#endif
#ifndef MyIcon
  #define MyIcon "..\crates\frameshelf-app\assets\FrameShelf.ico"
#endif

[Setup]
AppId={{8E3B2F6C-6E0D-4C5E-9A14-1F2B3C4D5E6F}
AppName=FrameShelf
AppVersion={#MyAppVersion}
AppVerName=FrameShelf {#MyAppVersion}
AppPublisher=FrameShelf contributors
DefaultDirName={localappdata}\Programs\FrameShelf
DefaultGroupName=FrameShelf
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename=FrameShelf-{#MyAppVersion}-win64-setup
SetupIconFile={#MyIcon}
UninstallDisplayIcon={app}\frameshelf.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加任务"; Flags: unchecked

[Files]
Source: "{#MyAppDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\FrameShelf"; Filename: "{app}\frameshelf.exe"
Name: "{group}\卸载 FrameShelf"; Filename: "{uninstallexe}"
Name: "{autodesktop}\FrameShelf"; Filename: "{app}\frameshelf.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\frameshelf.exe"; Description: "运行 FrameShelf"; Flags: nowait postinstall skipifsilent
