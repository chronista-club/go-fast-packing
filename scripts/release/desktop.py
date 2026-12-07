#!/usr/bin/env python3
"""両 OS の配布物を組み立てる。公開・版付けは行わない。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tomllib
import urllib.request
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mac_poppler import default_prefix, mach_o_files, stage_poppler_mac  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
# 両 OS で同じ 4 本: デスクトップ、積算 MCP、図面 MCP、法令 MCP（gfp-app が隣を探す）
MAC_BINARIES = ('gfp-app', 'gfp-estimate', 'gfp-plan', 'gfp-law')
WINDOWS_BINARIES = ('gfp-app.exe', 'gfp-estimate.exe', 'gfp-plan.exe', 'gfp-law.exe')
# Apache-2.0 第 4 条（ライセンス本文・NOTICE・第三者表示の同梱）および建築・積算・法規ドメイン免責書の配布物同梱
LEGAL_FILES = ('LICENSE', 'NOTICE', 'DISCLAIMER.md', 'THIRD-PARTY-NOTICES.md')

# Windows に同梱する Poppler（design 13、2026-10-20）。版と sha256 を固定し、照合できない zip は使わない。
# 開発 PC の scoop と同じ配布物だが、scoop は Library/ しか展開しないので日本語の CMap（share/poppler）が欠ける。
POPPLER_VERSION = '26.07.0-0'
POPPLER_URL = ('https://github.com/oschwartz10612/poppler-windows/releases/download/'
               f'v{POPPLER_VERSION}/Release-{POPPLER_VERSION}.zip')
POPPLER_SHA256 = 'a711b0563b06edc488583d28198b6734c5a494afbbd1b9d87d3d2866062fb7e2'
# 配る bin の一式 = GFP が使う 3 本（pdfinfo / pdftotext / pdftoppm）と、それらが読み込む DLL の閉包。
# zip の bin は 122 DLL（86 MB）あるが、GLib / Cairo / Kerberos 等は 3 本から辿れない。配る範囲を絞ると
# サイズとライセンス表示の範囲が減る。POPPLER_VERSION を上げたら scripts/release/poppler_closure.py で出し直す。
POPPLER_BIN_FILES = (
    'pdfinfo.exe', 'pdftotext.exe', 'pdftoppm.exe', 'poppler.dll',
    'deflate.dll', 'freetype.dll', 'icudt78.dll', 'icuuc78.dll', 'jpeg8.dll', 'lcms2.dll', 'lerc.dll',
    'libcrypto-3-x64.dll', 'libcurl.dll', 'liblzma.dll', 'libpng16.dll', 'libssh2.dll', 'openjp2.dll',
    'psl-5.dll', 'tiff.dll', 'zlib.dll', 'zstd.dll',
    'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll',
)
# api-ms-win-crt-*.dll（UCRT の API set 転送用）は配らない。Windows 10 以降は OS が API set を自前で解決し、
# アプリの隣のファイルを使わない（conda-forge の ucrt パッケージ自身が「Windows 10 より前だけ必要」と明記）。
# GFP の対象は Windows 10 以降（WebView2 の前提）。抜いた一式で cad-pdf の Poppler 依存テストが通ることを確認済み。

# 配る bin の各ファイルが属する部品とライセンス（GPL 対応、2026-10-21）。
# 版は DLL の版情報から読んだもの。読めなかったもの（estimated=True）は Poppler のビルド日（2026-09-04）時点の
# conda-forge 最新版と推定した。ライセンス文書は conda-forge の各パッケージの info/licenses/ を
# scripts/release/poppler_licenses.py で取り出して LICENSES_DIR に置いている。
POPPLER_COMPONENTS = (
    dict(name='Poppler', package='poppler', version='26.07.0', estimated=False, license='GPL-2.0-or-later',
         files=('pdfinfo.exe', 'pdftotext.exe', 'pdftoppm.exe', 'poppler.dll'),
         source='https://poppler.freedesktop.org/poppler-26.07.0.tar.xz'),
    dict(name='libdeflate', package='libdeflate', version='1.26', estimated=True, license='MIT',
         files=('deflate.dll',), source='https://github.com/ebiggers/libdeflate'),
    dict(name='FreeType', package='freetype', version='2.14.3', estimated=False, license='FTL OR GPL-2.0-only',
         files=('freetype.dll',), source='https://freetype.org/'),
    dict(name='ICU', package='icu', version='78.3', estimated=False, license='Unicode-3.0 (MIT 互換)',
         files=('icudt78.dll', 'icuuc78.dll'), source='https://github.com/unicode-org/icu'),
    dict(name='libjpeg-turbo', package='libjpeg-turbo', version='3.2.0', estimated=False,
         license='IJG AND BSD-3-Clause AND Zlib', files=('jpeg8.dll',),
         source='https://github.com/libjpeg-turbo/libjpeg-turbo'),
    dict(name='Little CMS', package='lcms2', version='2.19', estimated=False, license='MIT',
         files=('lcms2.dll',), source='https://github.com/mm2/Little-CMS'),
    dict(name='LERC', package='lerc', version='4.2.0', estimated=True, license='Apache-2.0',
         files=('lerc.dll',), source='https://github.com/Esri/lerc'),
    dict(name='OpenSSL', package='openssl', version='3.6.4', estimated=False, license='Apache-2.0',
         files=('libcrypto-3-x64.dll',), source='https://www.openssl.org/source/'),
    dict(name='curl', package='libcurl', version='8.22.0', estimated=False, license='curl',
         files=('libcurl.dll',), source='https://curl.se/'),
    dict(name='XZ Utils (liblzma)', package='liblzma', version='5.8.3', estimated=False, license='0BSD',
         files=('liblzma.dll',), source='https://tukaani.org/xz/'),
    dict(name='libpng', package='libpng', version='1.6.58', estimated=True, license='libpng-2.0',
         files=('libpng16.dll',), source='http://www.libpng.org/pub/png/libpng.html'),
    dict(name='libssh2', package='libssh2', version='1.11.1', estimated=False, license='BSD-3-Clause',
         files=('libssh2.dll',), source='https://libssh2.org/'),
    dict(name='OpenJPEG', package='openjpeg', version='2.5.4', estimated=True, license='BSD-2-Clause',
         files=('openjp2.dll',), source='https://github.com/uclouvain/openjpeg'),
    dict(name='libpsl', package='libpsl', version='0.23.1', estimated=True, license='MIT',
         files=('psl-5.dll',), source='https://github.com/rockdaboot/libpsl'),
    dict(name='LibTIFF', package='libtiff', version='4.7.2', estimated=False, license='libtiff (HPND)',
         files=('tiff.dll',), source='https://libtiff.gitlab.io/libtiff/'),
    dict(name='zlib', package='libzlib', version='1.3.2', estimated=False, license='Zlib',
         files=('zlib.dll',), source='https://zlib.net/'),
    dict(name='Zstandard', package='zstd', version='1.5.7', estimated=False, license='BSD-3-Clause',
         files=('zstd.dll',), source='https://github.com/facebook/zstd'),
    dict(name='Microsoft Visual C++ 2015-2022 Runtime', package='vc14_runtime', version='14.51.36247',
         estimated=False, license='Microsoft Software License Terms（再頒布可）',
         files=('msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll'),
         source='https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist'),
)
LICENSES_DIR = ROOT / 'scripts/release/poppler-licenses'

# WebView2 Evergreen Bootstrapper（design 13、2026-10-21）。Runtime が無い PC では installer がこれで導入する。
# Microsoft が随時更新するファイルなので sha256 を固定せず、Microsoft の Authenticode 署名で照合する。
# installer の [Code] が ExtractTemporaryFile で取り出すので、名前を固定する。
WEBVIEW2_BOOTSTRAPPER_URL = 'https://go.microsoft.com/fwlink/p/?LinkId=2124703'
WEBVIEW2_BOOTSTRAPPER_NAME = 'MicrosoftEdgeWebview2Setup.exe'


def check_microsoft_signature(path, runner=subprocess.run):
    """Authenticode 署名が有効で、署名者が Microsoft Corporation であることを確かめる（Windows の PowerShell で）。"""
    script = ("$s = Get-AuthenticodeSignature -LiteralPath $env:GFP_SIG_PATH; "
              "@{Status = $s.Status.ToString(); Subject = [string]$s.SignerCertificate.Subject} | ConvertTo-Json")
    # PowerShell 7 から起動されると PSModulePath が PS7 のモジュールを指し、Windows PowerShell 5.1 が
    # Microsoft.PowerShell.Security を読み込めずに失敗する。5.1 には自分の既定を使わせる。
    env = {k: v for k, v in os.environ.items() if k.upper() != 'PSMODULEPATH'}
    env['GFP_SIG_PATH'] = str(path)
    proc = runner(['powershell', '-NoProfile', '-NonInteractive', '-Command', script],
                  capture_output=True, text=True, check=True, env=env)
    info = json.loads(proc.stdout)
    if info.get('Status') != 'Valid' or 'O=Microsoft Corporation' not in (info.get('Subject') or ''):
        raise ValueError(f'WebView2 Bootstrapper の署名が想定と違います: {info}')


def prepare_webview2_bootstrapper(source, output, check=None):
    """Bootstrapper を output に固定の名前で置き、署名を確かめる。source が None なら取得する。"""
    output.mkdir(parents=True, exist_ok=True)
    path = output / WEBVIEW2_BOOTSTRAPPER_NAME
    if source is None:
        urllib.request.urlretrieve(WEBVIEW2_BOOTSTRAPPER_URL, path)
    elif Path(source).resolve() != path.resolve():
        shutil.copy2(source, path)
    (check or check_microsoft_signature)(path)  # 呼んだ時点で引く（テストで差し替えられるように）
    return path


def license_dir(component):
    """LICENSES_DIR 内の部品ごとのディレクトリ名（`<conda パッケージ名>-<版>`）。"""
    return f"{component['package']}-{component['version']}"


def write_notices(dest, digest):
    """同梱 Poppler の第三者ソフトウェア表示（どのファイルが何の何版で、何のライセンスか）。"""
    lines = [
        'GFP に同梱した Poppler（pdfinfo / pdftotext / pdftoppm）と、それが使うライブラリの一覧です。',
        'これらは GFP 本体とは別のソフトウェアで、それぞれのライセンスに従って再頒布しています。',
        'ライセンス本文は licenses/ に、poppler-data（share/poppler）のライセンスは share/poppler/COPYING* にあります。',
        '',
        f'入手元: {POPPLER_URL}',
        f'sha256: {digest}',
        'Windows 向けビルドの構成: https://github.com/oschwartz10612/poppler-windows（conda-forge のパッケージから構成）',
        '',
    ]
    for c in POPPLER_COMPONENTS:
        version = c['version'] + ('（推定: DLL に版情報が無く、ビルド日時点の conda-forge 最新版）' if c['estimated'] else '')
        lines += [
            f"■ {c['name']} {version}",
            f"  ライセンス: {c['license']}",
            f"  ファイル: {', '.join(c['files'])}",
            f"  ソース: {c['source']}",
            f"  conda-forge: https://github.com/conda-forge/{c['package']}-feedstock",
            f"  ライセンス本文: licenses/{license_dir(c)}/",
            '',
        ]
    lines += [
        'This software is based in part on the work of the Independent JPEG Group.',
        '（libjpeg-turbo の IJG ライセンスが求める表示）',
        '',
    ]
    (dest / 'THIRD-PARTY-NOTICES.txt').write_text('\n'.join(lines), encoding='utf-8')


def run(*args):
    subprocess.run([str(a) for a in args], check=True, cwd=ROOT)


def stage_poppler(archive, dest, expected_sha256):
    """Release zip を照合して `dest/bin`（exe + DLL）と `dest/share/poppler`（CMap 等）に並べる。

    cad-pdf::process は `<exe隣>/poppler/bin/` を探し、Poppler は DLL の場所から `../share/poppler` を引く。
    照合に失敗したら何も置かない。
    """
    digest = hashlib.sha256(Path(archive).read_bytes()).hexdigest()
    if digest != expected_sha256:
        raise ValueError(f'Poppler の zip が想定と違います: sha256={digest}')
    if dest.exists():
        raise FileExistsError(f'既存の成果物を上書きしません: {dest}')
    wanted = set(POPPLER_BIN_FILES)
    with zipfile.ZipFile(archive) as z:
        # 先に全部を振り分けてから書く（欠け・不正なパスで途中まで置かない）
        plan = []
        for info in z.infolist():
            parts = Path(info.filename).parts
            if info.is_dir() or len(parts) < 3:
                continue
            # 展開先の外へ書かせない（照合済みでも念のため）
            if '..' in parts or Path(info.filename).is_absolute():
                raise ValueError(f'不正なパスを含む zip です: {info.filename}')
            # <top>/Library/bin/<一式> → bin/、<top>/share/poppler/* → share/poppler/*
            if parts[1:3] == ('Library', 'bin') and len(parts) == 4 and parts[3].lower() in wanted:
                plan.append((info, dest / 'bin' / parts[3]))
                wanted.discard(parts[3].lower())
            elif parts[1:3] == ('share', 'poppler'):
                plan.append((info, dest / 'share' / 'poppler' / Path(*parts[3:])))
        if wanted:
            raise FileNotFoundError(f'Poppler の zip に必要なファイルがありません: {sorted(wanted)}')
        for info, target in plan:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(z.read(info))
    for c in POPPLER_COMPONENTS:
        shutil.copytree(LICENSES_DIR / license_dir(c), dest / 'licenses' / license_dir(c))
    write_notices(dest, digest)
    return dest


def fetch_poppler(output):
    """固定した版の Release zip を取得する（照合は stage_poppler が行う）。"""
    archive = output / f'poppler-{POPPLER_VERSION}.zip'
    if not archive.exists():
        urllib.request.urlretrieve(POPPLER_URL, archive)
    return archive


def assemble_mac(binaries, output, version, icon, poppler_prefix=None, runner=subprocess.run):
    """3 本と（`poppler_prefix` があれば）同梱 Poppler を `.app` に並べる。"""
    for name in MAC_BINARIES:
        if not (binaries / name).is_file():
            raise FileNotFoundError(binaries / name)
    for legal_name in LEGAL_FILES:
        if not (ROOT / legal_name).is_file():
            raise FileNotFoundError(ROOT / legal_name)
    app = output / 'GFP.app'
    if app.exists():
        raise FileExistsError(f'既存の成果物を上書きしません: {app}')
    macos = app / 'Contents/MacOS'
    resources = app / 'Contents/Resources'
    macos.mkdir(parents=True)
    resources.mkdir()
    for name in MAC_BINARIES:
        shutil.copy2(binaries / name, macos / name)
        (macos / name).chmod(0o755)
    for legal_name in LEGAL_FILES:
        shutil.copy2(ROOT / legal_name, resources / legal_name)
    if poppler_prefix:
        stage_poppler_mac(poppler_prefix, resources / 'poppler', runner)
    info = dict(CFBundleName='GFP', CFBundleDisplayName='GFP',
                CFBundleIdentifier='works.gfp.app', CFBundleExecutable='gfp-app',
                CFBundleVersion=version, CFBundleShortVersionString=version,
                CFBundlePackageType='APPL', LSMinimumSystemVersion='12.0',
                NSHighResolutionCapable=True)
    if icon:
        shutil.copy2(icon, resources / 'icon.icns')
        info['CFBundleIconFile'] = 'icon'
    (app / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
    return app


def sign_mac(app, identity):
    """内側から外へ署名する: 同梱 Poppler（dylib → 実行ファイル）→ 自前の 3 本 → bundle。最後に全体を検証する。"""
    poppler = app / 'Contents/Resources/poppler'
    targets = (mach_o_files(poppler) if poppler.is_dir() else []) + [app / 'Contents/MacOS' / n for n in MAC_BINARIES]
    for target in targets:
        run('codesign', '--force', '--options', 'runtime', '--timestamp', '--sign', identity, target)
    run('codesign', '--force', '--options', 'runtime', '--timestamp', '--sign', identity, app)
    run('codesign', '--verify', '--deep', '--strict', app)


def mac_poppler_info(app):
    """同梱 Poppler の版と部品（manifest 用）。同梱していなければ None。"""
    components = app / 'Contents/Resources/poppler/components.json'
    if not components.is_file():
        return None
    info = json.loads(components.read_text(encoding='utf-8'))
    return dict(version=info.get('version'), components=[f"{c['name']} {c['version']}" for c in info.get('components', [])])


def binary_revision(revision_file):
    revision = (revision_file.read_text(encoding='utf-8').strip() if revision_file else
                subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip())
    if not re.fullmatch(r'[0-9a-f]{40}', revision):
        raise ValueError('ビルド元の完全な Git commit ID が必要です')
    return revision


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binaries', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--target', choices=['aarch64-apple-darwin', 'x86_64-pc-windows-msvc'], required=True)
    parser.add_argument('--notary-profile', help='macOS Keychain の notarytool profile。指定時だけ公証する')
    parser.add_argument('--revision-file', type=Path, help='CI成果物に添付された revision.txt。手元ビルドでは省略')
    parser.add_argument('--poppler-zip', type=Path,
                        help='Windows: 同梱する Poppler の Release zip。省略時は固定した版を取得する')
    parser.add_argument('--webview2-bootstrapper', type=Path,
                        help='Windows: 同梱する WebView2 Evergreen Bootstrapper。省略時は Microsoft から取得する')
    parser.add_argument('--poppler-prefix', type=Path,
                        help='Mac: 同梱する Poppler の Homebrew prefix（既定 /opt/homebrew/opt/poppler）')
    parser.add_argument('--no-poppler', action='store_true', help='Mac: Poppler を同梱しない（開発用）')
    args = parser.parse_args()
    binaries, output = args.binaries.resolve(), args.output.resolve()
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text(encoding='utf-8'))['workspace']['package']['version']
    revision = binary_revision(args.revision_file)
    output.mkdir(parents=True, exist_ok=True)
    stem = f'GFP-{version}-{args.target}'
    signed = notarized = False
    poppler = webview2_bootstrapper = None
    if sys.platform == 'darwin' and args.target == 'aarch64-apple-darwin':
        identity = os.environ.get('GFP_CODESIGN_IDENTITY')
        if not identity or not identity.startswith('Developer ID Application:'):
            parser.error('GFP_CODESIGN_IDENTITY に Developer ID Application 証明書を指定してください')
        prefix = None if args.no_poppler else (args.poppler_prefix or default_prefix())
        if prefix is None and not args.no_poppler:
            parser.error('Homebrew の poppler が見つかりません（brew install poppler）。--poppler-prefix か --no-poppler を指定してください')
        app = assemble_mac(binaries, output, version, ROOT / 'apps/desktop/native/assets/icon.icns', poppler_prefix=prefix)
        sign_mac(app, identity)
        signed = True
        poppler = mac_poppler_info(app)
        # Applications への drag-install。staging は各実行の専用 output 内だけを使う。
        stage = output / 'dmg-staging'
        stage.mkdir()
        shutil.copytree(app, stage / 'GFP.app')
        (stage / 'Applications').symlink_to('/Applications')
        artifact = output / f'{stem}.dmg'
        size_mb = max(512, sum(p.stat().st_size for p in stage.rglob('*') if p.is_file()) // (1024 * 1024) * 4 + 100)
        run('hdiutil', 'create', '-size', f'{size_mb}m', '-volname', 'GFP', '-srcfolder', stage, '-format', 'UDZO', artifact)
        run('codesign', '--timestamp', '--sign', identity, artifact)
        if args.notary_profile:
            run('xcrun', 'notarytool', 'submit', artifact, '--keychain-profile', args.notary_profile, '--wait')
            run('xcrun', 'stapler', 'staple', artifact)
            run('xcrun', 'stapler', 'validate', artifact)
            run('spctl', '--assess', '--type', 'open', '--context', 'context:primary-signature', artifact)
            notarized = True
    elif sys.platform == 'win32' and args.target == 'x86_64-pc-windows-msvc':
        for name in WINDOWS_BINARIES:
            if not (binaries / name).is_file():
                raise FileNotFoundError(binaries / name)
        archive = args.poppler_zip.resolve() if args.poppler_zip else fetch_poppler(output)
        poppler_dir = stage_poppler(archive, output / 'poppler', POPPLER_SHA256)
        poppler = dict(version=POPPLER_VERSION, sha256=POPPLER_SHA256)
        wv2 = prepare_webview2_bootstrapper(
            args.webview2_bootstrapper.resolve() if args.webview2_bootstrapper else None, output)
        webview2_bootstrapper = hashlib.sha256(wv2.read_bytes()).hexdigest()
        # Inno Setup は per-user install。WebView2 Runtime が無ければ installer が Bootstrapper で導入する。
        run('iscc', f'/DAppVersion={version}', f'/DBinaryDir={binaries}', f'/DOutputDir={output}',
            f'/DPopplerDir={poppler_dir}', f'/DWebView2Bootstrapper={wv2}', ROOT / 'scripts/release/windows.iss')
        artifact = output / f'{stem}.exe'
    else:
        parser.error('target と実行 OS が一致しません')
    digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
    (output / f'{artifact.name}.sha256').write_text(f'{digest}  {artifact.name}\n', encoding='utf-8')
    manifest = dict(version=version, revision=revision, target=args.target,
                    artifact=artifact.name, sha256=digest, signed=signed, notarized=notarized,
                    poppler=poppler, webview2_bootstrapper=webview2_bootstrapper, ready_for_publication=False,
                    pending=['clean-machine-pdf-test', 'real-agent-smoke-test'])
    (output / f'{stem}.json').write_text(json.dumps(manifest, indent=2) + '\n', encoding='utf-8')
    print(json.dumps(manifest, indent=2))


if __name__ == '__main__':
    main()
