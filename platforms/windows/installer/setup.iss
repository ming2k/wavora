; Compiled from scripts/package.py with the exact same payload as the ZIP.
[Setup]
AppId=com.hihusky.wavora
AppName=Wavora
AppVersion={#AppVersion}
AppPublisher=Wavora contributors
AppPublisherURL=https://github.com/ming2k/wavora
VersionInfoVersion={#AppVersion}.0
DefaultDirName={localappdata}\Programs\Wavora
DefaultGroupName=Wavora
DisableProgramGroupPage=yes
AllowNoIcons=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#AllowedArch}
ArchitecturesInstallIn64BitMode={#AllowedArch}
MinVersion=10.0.22000
SetupIconFile=..\wavora.ico
UninstallDisplayIcon={app}\bin\wavora.exe
WizardStyle=modern
ChangesAssociations=yes
Compression=lzma2/fast
SolidCompression=yes
OutputBaseFilename=Wavora-{#AppVersion}-{#PackageArch}-Setup
CloseApplications=yes
RestartApplications=no
#ifdef SignedBuild
SignTool=wavora
SignedUninstaller=yes
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zh"; MessagesFile: "{#ChineseMessages}"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"

[CustomMessages]
en.WavoraPlay=Play with Wavora
en.WavoraEnqueue=Add to Wavora queue
zh.WavoraPlay=使用 Wavora 播放
zh.WavoraEnqueue=添加到 Wavora 播放队列
ja.WavoraPlay=Wavora で再生
ja.WavoraEnqueue=Wavora の再生キューに追加

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Wavora"; Filename: "{app}\bin\wavora.exe"; AppUserModelID: "com.hihusky.wavora"
Name: "{autodesktop}\Wavora"; Filename: "{app}\bin\wavora.exe"; Tasks: desktopicon; AppUserModelID: "com.hihusky.wavora"

[Registry]
; Offer Open With without overwriting UserChoice or taking the default.
Root: HKCU; Subkey: "Software\Classes\com.hihusky.wavora.Audio"; ValueType: string; ValueData: "Wavora Audio"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\com.hihusky.wavora.Audio\DefaultIcon"; ValueType: string; ValueData: """{app}\bin\wavora.exe"",0"
Root: HKCU; Subkey: "Software\Classes\com.hihusky.wavora.Audio\shell\open\command"; ValueType: string; ValueData: """{app}\bin\wavora.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Wavora\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Wavora"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Wavora\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Wavora Music Player"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "com.hihusky.wavora"; ValueData: "Software\Wavora\Capabilities"; Flags: uninsdeletevalue
#include Associations

[Run]
Filename: "{app}\bin\wavora.exe"; Description: "{cm:LaunchProgram,Wavora}"; Flags: postinstall nowait skipifsilent unchecked
