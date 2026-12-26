; GPUI ネイティブ版 Windows インストーラー定義（Direct3D 11 ネイティブ描画のため WebView2 同梱不要）。
#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef BinaryDir
  #error BinaryDir is required
#endif
#ifndef OutputDir
  #error OutputDir is required
#endif
#ifndef PopplerDir
  #error PopplerDir is required
#endif
[Setup]
AppId={{6D73C568-B79A-4267-8133-3D963E6F6952}
AppName=GFP
AppVersion={#AppVersion}
AppPublisher=Anycreative Inc.
DefaultDirName={localappdata}\Programs\GFP
DefaultGroupName=GFP
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename=GFP-{#AppVersion}-x86_64-pc-windows-msvc
SetupIconFile=..\..\apps\desktop\native\assets\icon.ico
UninstallDisplayIcon={app}\gfp-gpui.exe
Compression=lzma2
SolidCompression=yes
[Languages]
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
[InstallDelete]
; 旧 WebView 版 (v0.5.1 以前) から上書き更新した際に古い gfp-app.exe が残らないよう削除する
Type: files; Name: "{app}\gfp-app.exe"
[Files]
Source: "{#BinaryDir}\gfp-gpui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinaryDir}\gfp-estimate.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinaryDir}\gfp-plan.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinaryDir}\gfp-law.exe"; DestDir: "{app}"; Flags: ignoreversion
; Apache-2.0 第 4 条（LICENSE / NOTICE / 第三者表示の同梱）および建築・積算・法規ドメイン免責書
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\DISCLAIMER.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
; cad-pdf::process が探す <インストール先>\poppler\bin\（DLL と ..\share\poppler の CMap も一緒に）
Source: "{#PopplerDir}\*"; DestDir: "{app}\poppler"; Flags: ignoreversion recursesubdirs createallsubdirs
[Icons]
Name: "{group}\GFP"; Filename: "{app}\gfp-gpui.exe"
Name: "{autodesktop}\GFP"; Filename: "{app}\gfp-gpui.exe"; Tasks: desktopicon
[Run]
Filename: "{app}\gfp-gpui.exe"; Description: "{cm:LaunchProgram,GFP}"; Flags: nowait postinstall skipifsilent
