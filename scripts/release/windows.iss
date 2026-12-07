; 開発・検収用インストーラ。署名済み正式配布は公開ゲートで別途判定する。
#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef PopplerDir
  #error PopplerDir is required
#endif
#ifndef WebView2Bootstrapper
  #error WebView2Bootstrapper is required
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
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\gfp-app.exe
[Files]
Source: "{#BinaryDir}\gfp-app.exe"; DestDir: "{app}"; Flags: ignoreversion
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
; WebView2 Evergreen Bootstrapper。Runtime が無いときだけ [Code] が {tmp} へ取り出して実行する（インストール先には置かない）
Source: "{#WebView2Bootstrapper}"; Flags: dontcopy
[Icons]
Name: "{group}\GFP"; Filename: "{app}\gfp-app.exe"
[Code]
// WebView2 Runtime の導入（design 13、2026-10-21）。
// 判定は Microsoft の案内どおりレジストリの pv（版）で行う。Bootstrapper は導入済みでも
// エラー扱いの終了コード（0x80040C28）を返すので、成否は実行後にもう一度レジストリを見て決める。
// 導入できなくてもインストールは止めない（gfp-app が起動時に入手先を案内する）。
// /gfpforcewebview2=1 で、導入済みでも Bootstrapper を走らせる（検収・CI で導入の分岐を通すため）。
const
  WebView2Key = 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function WebView2Version(): String;
begin
  Result := '';
  // マシン全体の導入（64bit Windows では WOW6432Node 側）→ ユーザー単位の導入
  if not RegQueryStringValue(HKLM32, WebView2Key, 'pv', Result) then
    RegQueryStringValue(HKCU, WebView2Key, 'pv', Result);
  if Result = '0.0.0.0' then
    Result := '';
end;

procedure InstallWebView2();
var
  Code: Integer;
  Bootstrapper: String;
begin
  WizardForm.StatusLabel.Caption := 'Installing Microsoft Edge WebView2 Runtime...';
  ExtractTemporaryFile('{#ExtractFileName(WebView2Bootstrapper)}');
  Bootstrapper := ExpandConstant('{tmp}\{#ExtractFileName(WebView2Bootstrapper)}');
  if Exec(Bootstrapper, '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Log(Format('WebView2: bootstrapper exit code %d', [Code]))
  else
    Log(Format('WebView2: could not start bootstrapper: %s', [SysErrorMessage(Code)]));
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Force: Boolean;
  Version: String;
begin
  if CurStep <> ssPostInstall then
    exit;
  Force := ExpandConstant('{param:gfpforcewebview2|0}') = '1';
  Version := WebView2Version();
  Log(Format('WebView2: installed version "%s" (force=%d)', [Version, Ord(Force)]));
  if (Version <> '') and not Force then
    exit;
  InstallWebView2();
  Version := WebView2Version();
  if Version <> '' then
    Log(Format('WebView2: available after bootstrapper, version "%s"', [Version]))
  else begin
    Log('WebView2: still missing after bootstrapper');
    SuppressibleMsgBox('Microsoft Edge WebView2 Runtime could not be installed. GFP needs it to show its window. ' +
      'Please install it from https://developer.microsoft.com/microsoft-edge/webview2/ and start GFP again.',
      mbInformation, MB_OK, IDOK);
  end;
end;
