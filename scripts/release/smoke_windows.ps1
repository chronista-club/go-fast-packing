# Windows GPUI インストーラーのスモーク検証（design 13 / design 50）。
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts/release/smoke_windows.ps1
#   pwsh scripts/release/smoke_windows.ps1 -Installer <path>
#
# 一時ディレクトリへ無言インストール（開発 PC のデスクトップ/スタートメニューを汚さないよう /NOICONS 指定）
# → 旧 gfp-app.exe 掃除・4 バイナリ・PE 内 RT_GROUP_ICON 実数・同梱 Poppler（和文 PDF 読取/描画・CMap 無エラー）を確認 → アンインストール。
param(
    [string]$Installer,
    # 和文 PDF の fixture（同梱 Poppler の CJK 読取・描画スモーク検証用）
    [string]$Fixture
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

if (-not $Installer) {
    $Installer = (Get-ChildItem (Join-Path $repo 'dist/desktop/GFP-*.exe') -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1).FullName
}
if (-not $Installer -or -not (Test-Path $Installer)) { throw "installer が見つかりません: $Installer" }
if (-not $Fixture) {
    $Fixture = (Join-Path $repo 'sample/fixtures/pdf/sample-drawing-ja.pdf')
}

# PowerShell 5.1 と pwsh 7+ (.NET 8+) の双方で動作し、既定アイコンへのフォールバック無しで
# PE 内の実際の RT_GROUP_ICON リソース数を返す Win32 ExtractIconExW を使う。
if (-not ('GfpSmoke.Win32Icon' -as [type])) {
    Add-Type -MemberDefinition '[DllImport("shell32.dll", CharSet=CharSet.Unicode)] public static extern uint ExtractIconExW(string lpszFile, int nIconIndex, IntPtr phiconLarge, IntPtr phiconSmall, uint nIcons);' -Name Win32Icon -Namespace GfpSmoke
}

$installerIcons = [GfpSmoke.Win32Icon]::ExtractIconExW($Installer, -1, [IntPtr]::Zero, [IntPtr]::Zero, 0)
if ($installerIcons -lt 1) { throw "Installer exe is missing embedded SetupIconFile resource: $Installer" }

$work = Join-Path ([IO.Path]::GetTempPath()) ("gfp-smoke-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$installDir = Join-Path $work 'app'
$installLog = Join-Path $work 'install.log'
New-Item -ItemType Directory -Force $installDir | Out-Null
# 旧 WebView 版の残骸 gfp-app.exe を置いておき、[InstallDelete] で確実に掃除されることも検証する
Set-Content -Path (Join-Path $installDir 'gfp-app.exe') -Value 'legacy' -Encoding Ascii

Write-Host "installer: $Installer (icon groups: $installerIcons)"
Write-Host "install to: $installDir"

function Step($name) { Write-Host "--- $name" }

$installed = $false
try {
    Step 'install'
    $args = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOICONS /MERGETASKS=`"!desktopicon`" /DIR=`"$installDir`" /LOG=`"$installLog`""
    $result = Start-Process $Installer -ArgumentList $args -Wait -PassThru
    if ($result.ExitCode -ne 0) { throw "Installer failed: $($result.ExitCode)" }
    $installed = $true

    Step 'binaries & legacy cleanup'
    if (Test-Path (Join-Path $installDir 'gfp-app.exe')) {
        throw 'Legacy gfp-app.exe remained after GPUI upgrade install'
    }
    foreach ($name in @('gfp-gpui.exe', 'gfp-estimate.exe', 'gfp-plan.exe', 'gfp-law.exe')) {
        if (-not (Test-Path (Join-Path $installDir $name))) { throw "Missing installed binary: $name" }
    }
    foreach ($legal in @('LICENSE', 'NOTICE', 'DISCLAIMER.md', 'THIRD-PARTY-NOTICES.md')) {
        if (-not (Test-Path (Join-Path $installDir $legal))) { throw "Missing installed legal document: $legal" }
    }

    $appIcons = [GfpSmoke.Win32Icon]::ExtractIconExW((Join-Path $installDir 'gfp-gpui.exe'), -1, [IntPtr]::Zero, [IntPtr]::Zero, 0)
    if ($appIcons -lt 1) { throw 'gfp-gpui.exe is missing embedded Win32 icon resource (RT_GROUP_ICON)' }
    Write-Host "gfp-gpui.exe embedded icon groups: $appIcons"

    & (Join-Path $installDir 'gfp-estimate.exe') --version
    if ($LASTEXITCODE -ne 0) { throw 'Installed gfp-estimate backend does not start' }

    Step 'bundled Poppler (CJK CMap & rendering)'
    foreach ($name in @('pdfinfo.exe', 'pdftotext.exe', 'pdftoppm.exe')) {
        $tool = Join-Path $installDir "poppler\Library\bin\$name"
        if (-not (Test-Path $tool)) { throw "Missing bundled Poppler: $name" }
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        & $tool -v 2>&1 | Out-Null
        $toolExit = $LASTEXITCODE
        $ErrorActionPreference = $prevEap
        if ($toolExit -ne 0) { throw "Bundled Poppler does not start: $name (exit $toolExit)" }
    }
    if (-not (Test-Path (Join-Path $installDir 'poppler\share\poppler\cMap\Adobe-Japan1'))) { throw 'Missing Japanese CMap data' }
    if (-not (Test-Path (Join-Path $installDir 'poppler\THIRD-PARTY-NOTICES.txt'))) { throw 'Missing third-party notices' }

    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $bboxOut = (& (Join-Path $installDir 'poppler\Library\bin\pdftotext.exe') -bbox -f 1 -l 1 $Fixture - 2>&1 | Out-String)
    $bboxExit = $LASTEXITCODE
    $ErrorActionPreference = $prevEap

    if ($bboxExit -ne 0) { throw "Bundled pdftotext failed (exit $bboxExit): $bboxOut" }
    if ($bboxOut -match 'Missing language pack') {
        throw "Bundled Poppler could not locate Adobe-Japan1 CMap (../../share/poppler): $bboxOut"
    }
    $wordMatches = [regex]::Matches($bboxOut, '<word\b')
    if ($wordMatches.Count -lt 10 -or $bboxOut -notmatch '平面図') {
        throw "Bundled pdftotext did not extract Japanese words from fixture (count=$($wordMatches.Count)): $bboxOut"
    }
    Write-Host "pdftotext: $($wordMatches.Count) words (Japanese CMap verified)"

    $png = Join-Path $work 'page'
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $ppmOut = (& (Join-Path $installDir 'poppler\Library\bin\pdftoppm.exe') -png -singlefile -r 50 -f 1 -l 1 $Fixture $png 2>&1 | Out-String)
    $ppmExit = $LASTEXITCODE
    $ErrorActionPreference = $prevEap
    if ($ppmExit -ne 0 -or -not (Test-Path "$png.png")) {
        throw "Bundled pdftoppm could not render the fixture (exit $ppmExit): $ppmOut"
    }
}
finally {
    if ($installed) {
        Step 'uninstall'
        $result = Start-Process (Join-Path $installDir 'unins000.exe') -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -Wait -PassThru
        Start-Sleep -Seconds 3
        if ($result.ExitCode -ne 0) { throw "Uninstall failed: $($result.ExitCode)" }
        if (Test-Path (Join-Path $installDir 'gfp-gpui.exe')) { throw 'Application remained after uninstall' }
        if (Test-Path (Join-Path $installDir 'poppler')) { throw 'Bundled Poppler remained after uninstall' }
    }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
Write-Host 'smoke: OK'
