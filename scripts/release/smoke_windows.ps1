# Windows installer のスモーク検証（design 13、2026-10-21）。
#
# アプリの配布物は手元の PC でビルドする方針なので、以前 CI だけで回していた確認をここに切り出した。
# 手動実行の CI（.github/workflows/desktop-build.yml）も同じスクリプトを呼ぶ。
#
#   pwsh scripts/release/smoke_windows.ps1                       # dist/desktop の GFP-*.exe を検証
#   pwsh scripts/release/smoke_windows.ps1 -Installer <path>
#
# 一時ディレクトリへ無言インストール → 起動・同梱 Poppler・WebView2 を確かめる → アンインストール。
# 失敗したら例外で止まる（終了コード 1）。途中で止まってもアンインストールは試みる。
param(
    [string]$Installer,
    # 和文 PDF の fixture（同梱 Poppler の CJK 読取・描画スモーク検証用）
    [string]$Fixture,
    # 導入済みでも WebView2 Bootstrapper を走らせ、導入の分岐を毎回通す
    [bool]$ForceWebView2 = $true
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

if (-not $Installer) {
    # dist/desktop には同梱用の MicrosoftEdgeWebview2Setup.exe も並ぶので、installer は名前で選ぶ
    $Installer = (Get-ChildItem (Join-Path $repo 'dist/desktop/GFP-*.exe') | Sort-Object LastWriteTime | Select-Object -Last 1).FullName
}
if (-not $Installer -or -not (Test-Path $Installer)) { throw "installer が見つかりません: $Installer" }
if (-not $Fixture) {
    $Fixture = (Join-Path $repo 'sample/fixtures/pdf/sample-drawing-ja.pdf')
}
$work = Join-Path ([IO.Path]::GetTempPath()) ("gfp-smoke-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$installDir = Join-Path $work 'app'
$installLog = Join-Path $work 'install.log'
New-Item -ItemType Directory -Force $work | Out-Null
Write-Host "installer: $Installer"
Write-Host "install to: $installDir"

function Step($name) { Write-Host "--- $name" }

$installed = $false
try {
    Step 'install'
    $force = if ($ForceWebView2) { ' /gfpforcewebview2=1' } else { '' }
    $result = Start-Process $Installer -ArgumentList "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=`"$installDir`" /LOG=`"$installLog`"$force" -Wait -PassThru
    if ($result.ExitCode -ne 0) { throw "Installer failed: $($result.ExitCode)" }
    $installed = $true

    Step 'WebView2'
    Select-String -Path $installLog -Pattern 'WebView2' | ForEach-Object { Write-Host $_.Line }
    # 導入を試みた結果が「まだ無い」なら失敗。導入を試みなかった（導入済み）か、試みて使えるようになったなら成功
    if (Select-String -Path $installLog -Pattern 'WebView2: still missing after bootstrapper' -Quiet) {
        throw 'WebView2 Runtime is still missing after the bootstrapper'
    }
    if (-not (Select-String -Path $installLog -Pattern 'WebView2: (available after bootstrapper|installed version "[0-9])' -Quiet)) {
        throw 'WebView2 Runtime is not available after the installer'
    }
    if (Test-Path (Join-Path $installDir 'MicrosoftEdgeWebview2Setup.exe')) { throw 'WebView2 bootstrapper was left in the install directory' }

    Step 'binaries'
    foreach ($name in @('gfp-app.exe', 'gfp-estimate.exe', 'gfp-plan.exe', 'gfp-law.exe')) {
        if (-not (Test-Path (Join-Path $installDir $name))) { throw "Missing installed binary: $name" }
    }
    foreach ($legal in @('LICENSE', 'NOTICE', 'DISCLAIMER.md', 'THIRD-PARTY-NOTICES.md')) {
        if (-not (Test-Path (Join-Path $installDir $legal))) { throw "Missing installed legal document: $legal" }
    }
    & (Join-Path $installDir 'gfp-estimate.exe') --version
    if ($LASTEXITCODE -ne 0) { throw 'Installed backend does not start' }

    Step 'bundled Poppler'
    # cad-pdf::process が探す poppler\bin\ が DLL ごと起動できる
    foreach ($name in @('pdfinfo.exe', 'pdftotext.exe', 'pdftoppm.exe')) {
        $tool = Join-Path $installDir "poppler\bin\$name"
        if (-not (Test-Path $tool)) { throw "Missing bundled Poppler: $name" }
        & $tool -v 2>&1 | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Bundled Poppler does not start: $name" }
    }
    if (-not (Test-Path (Join-Path $installDir 'poppler\share\poppler\cMap\Adobe-Japan1'))) { throw 'Missing Japanese CMap data' }
    if (-not (Test-Path (Join-Path $installDir 'poppler\THIRD-PARTY-NOTICES.txt'))) { throw 'Missing third-party notices' }
    # 絞った DLL 一式で実際に読める・描ける（和文 PDF、cad-pdf と同じ -bbox / -png）
    $words = & (Join-Path $installDir 'poppler\bin\pdftotext.exe') -bbox -f 1 -l 1 $Fixture - | Select-String '<word'
    if ($LASTEXITCODE -ne 0 -or $words.Count -eq 0) { throw "Bundled pdftotext could not read the fixture: $Fixture" }
    Write-Host "pdftotext: $($words.Count) words"
    $png = Join-Path $work 'page'
    & (Join-Path $installDir 'poppler\bin\pdftoppm.exe') -png -singlefile -r 50 -f 1 -l 1 $Fixture $png
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path "$png.png")) { throw 'Bundled pdftoppm could not render the fixture' }
}
finally {
    if ($installed) {
        Step 'uninstall'
        $result = Start-Process (Join-Path $installDir 'unins000.exe') -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
        # アンインストーラは自分のコピーを消すために少し遅れて終わる
        Start-Sleep -Seconds 3
        if ($result.ExitCode -ne 0) { throw "Uninstall failed: $($result.ExitCode)" }
        if (Test-Path (Join-Path $installDir 'gfp-app.exe')) { throw 'Application remained after uninstall' }
        if (Test-Path (Join-Path $installDir 'poppler')) { throw 'Bundled Poppler remained after uninstall' }
    }
}
Write-Host 'smoke: OK'
