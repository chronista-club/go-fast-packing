#!/usr/bin/env python3
"""ローカル Mac の .app 生成と配置。配布用 assembler / 署名処理を共有する。"""
import argparse
from datetime import datetime
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import uuid

from desktop import LEGAL_FILES, MAC_BINARIES, ROOT, assemble_mac, sign_mac
from mac_poppler import POPPLER_TOOLS, default_prefix


def run(*args):
    subprocess.run([str(a) for a in args], cwd=ROOT, check=True)


def validate_app(app):
    info = plistlib.loads((app / 'Contents/Info.plist').read_bytes())
    if info.get('CFBundleIdentifier') != 'works.gfp.app' or info.get('CFBundleExecutable') != 'gfp-app':
        raise ValueError(f'GFP のアプリではありません: {app}')
    for name in MAC_BINARIES:
        if not (app / 'Contents/MacOS' / name).is_file():
            raise FileNotFoundError(app / 'Contents/MacOS' / name)
    for legal_name in LEGAL_FILES:
        if not (app / 'Contents/Resources' / legal_name).is_file():
            raise FileNotFoundError(app / 'Contents/Resources' / legal_name)


def check_destination(destination):
    if destination.suffix != '.app' or destination.is_symlink():
        raise ValueError(f'配置先は symlink ではない .app パスを指定してください: {destination}')
    if destination.exists():
        info = plistlib.loads((destination / 'Contents/Info.plist').read_bytes())
        if info.get('CFBundleIdentifier') not in ('works.gfp.app', 'works.gfp.desktop'):
            raise ValueError(f'配置先は GFP のアプリではありません: {destination}')


def publish(staged, destination):
    """検証済みの同一 filesystem 上の bundle を移動する。旧版は消さず退避。"""
    check_destination(destination)
    ensure_stopped(destination)
    backup = None
    if destination.exists():
        backup = destination.with_name(f'{destination.stem}.backup-{uuid.uuid4().hex[:12]}.app')
        destination.rename(backup)
    try:
        staged.rename(destination)
    except OSError:
        if backup:
            backup.rename(destination)
        raise
    if backup:
        print(f'旧アプリの退避先: {backup}')
    print(f'生成/配置先: {destination}')


def poppler_prefix(explicit=None, no_poppler=False):
    """同梱する Poppler の Homebrew prefix。`--poppler-prefix` → env `GFP_POPPLER_PREFIX` → 既定の場所。"""
    if no_poppler:
        return None
    env = os.environ.get('GFP_POPPLER_PREFIX')
    prefix = explicit or (Path(env) if env else None) or default_prefix()
    if prefix is None or not all((prefix / 'bin' / t).is_file() for t in POPPLER_TOOLS):
        raise ValueError('同梱する Poppler が見つかりません（brew install poppler）。'
                         f'--poppler-prefix か GFP_POPPLER_PREFIX で場所を、または --no-poppler を指定してください: {prefix}')
    return prefix


def stage_binaries(source_dir, staging_dir, app_binary):
    """配布アセンブラが期待する 4 本（gfp-app / gfp-estimate / gfp-plan / gfp-law）を揃える。"""
    staging_dir.mkdir(parents=True, exist_ok=True)
    for name in MAC_BINARIES:
        src_name = app_binary if name == 'gfp-app' else name
        src = source_dir / src_name
        if not src.is_file():
            raise FileNotFoundError(src)
        shutil.copy2(src, staging_dir / name)
        (staging_dir / name).chmod(0o755)
    return staging_dir


def bundle(destination, debug=False, notary_profile=None, poppler=None, no_poppler=False, legacy_webview=False):
    check_destination(destination)
    destination = destination.resolve()
    identity = os.environ.get('GFP_CODESIGN_IDENTITY')
    if not identity or not identity.startswith('Developer ID Application:'):
        raise ValueError('GFP_CODESIGN_IDENTITY に Developer ID Application 証明書名を設定してください')
    prefix = poppler_prefix(poppler, no_poppler)
    if legacy_webview:
        run('mise', 'run', 'build-ui')
        app_pkg = 'gfp-app'
    else:
        app_pkg = 'gfp-gpui'
    profile_args = [] if debug else ['--release']
    for package in ((app_pkg,), ('gfp-estimate',), ('cad-plan', '--bin', 'gfp-plan'), ('gfp-law',)):
        run('cargo', 'build', '--locked', *profile_args, '-p', *package)
    metadata = json.loads(subprocess.check_output(
        ['cargo', 'metadata', '--format-version', '1', '--no-deps'], cwd=ROOT, text=True))
    raw_binaries = Path(metadata['target_directory']) / ('debug' if debug else 'release')
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text(encoding='utf-8'))['workspace']['package']['version']
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.gfp-build-', dir=destination.parent) as temporary:
        binaries = stage_binaries(raw_binaries, Path(temporary) / 'bin', app_pkg)
        if notary_profile:
            output = destination.parent / f'desktop-{datetime.now():%Y%m%d-%H%M%S}-{uuid.uuid4().hex[:8]}'
            poppler_args = ['--no-poppler'] if prefix is None else ['--poppler-prefix', prefix]
            run(sys.executable, ROOT / 'scripts/release/desktop.py', '--binaries', binaries,
                '--output', output, '--target', 'aarch64-apple-darwin', '--notary-profile', notary_profile, *poppler_args)
            publish(output / 'GFP.app', destination)
            print(f'公証済み配布DMG・manifest: {output}')
            return
        app = assemble_mac(binaries, Path(temporary), version, ROOT / 'apps/desktop/native/assets/icon.icns',
                           poppler_prefix=prefix)
        sign_mac(app, identity)
        publish(app, destination)


def ensure_stopped(destination, terminate=False):
    executable = destination.resolve() / 'Contents/MacOS/gfp-app'
    pattern = '^' + re.escape(str(executable)) + r'([[:space:]]|$)'
    result = subprocess.run(['pgrep', '-f', pattern],
                            stdout=subprocess.DEVNULL, check=False)
    if result.returncode == 0 and terminate:
        subprocess.run(['pkill', '-TERM', '-f', pattern],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
        for _ in range(30):
            result = subprocess.run(['pgrep', '-f', pattern],
                                    stdout=subprocess.DEVNULL, check=False)
            if result.returncode != 0:
                break
            import time
            time.sleep(0.1)
    if result.returncode == 0:
        raise ValueError(f'起動中の GFP を終了してから再実行してください: {destination}')
    if result.returncode != 1:
        raise RuntimeError('GFP の稼働状態を確認できませんでした')


def install(source, destination):
    check_destination(destination)
    destination = destination.resolve()
    if source == destination or destination.is_relative_to(source) or source.is_relative_to(destination):
        raise ValueError('生成元と配置先は重ならない別のディレクトリを指定してください')
    validate_app(source)
    run('codesign', '--verify', '--deep', '--strict', source)
    ensure_stopped(destination, terminate=True)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.gfp-install-', dir=destination.parent) as temporary:
        app = Path(temporary) / 'GFP.app'
        shutil.copytree(source, app, symlinks=True)
        run('codesign', '--verify', '--deep', '--strict', app)
        ensure_stopped(destination, terminate=True)
        publish(app, destination)
    run('open', destination)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    build = sub.add_parser('bundle', help='GPUI 版（既定）または旧 WebView 版と MCP 群をビルドし署名済み .app を作成')
    build.add_argument('--debug', action='store_true', help='release の代わりに debug バイナリを使用')
    build.add_argument('--notary-profile', help='指定時だけ配布DMGを作成し、公証・stapleする')
    build.add_argument('--output', type=Path, default=ROOT / 'dist/GFP.app')
    build.add_argument('--poppler-prefix', type=Path, help='同梱する Poppler の Homebrew prefix（既定 /opt/homebrew/opt/poppler）')
    build.add_argument('--no-poppler', action='store_true', help='Poppler を同梱しない（開発用。PDF は手元の Poppler が要る）')
    build.add_argument('--legacy-webview', action='store_true', help='旧 WebView 版 (gfp-app + SolidJS UI) でビルドする')
    copy = sub.add_parser('install', help='生成済み .app を検証・配置して起動')
    copy.add_argument('--source', type=Path, default=ROOT / 'dist/GFP.app')
    copy.add_argument('--destination', type=Path, default=Path.home() / 'Applications/GFP.app')
    args = parser.parse_args()
    try:
        if args.command == 'bundle':
            bundle(args.output.absolute(), args.debug, args.notary_profile,
                   args.poppler_prefix.resolve() if args.poppler_prefix else None,
                   args.no_poppler, args.legacy_webview)
        else:
            install(args.source.resolve(), args.destination.absolute())
    except (ValueError, OSError, RuntimeError, subprocess.CalledProcessError) as error:
        parser.exit(1, f'{error}\n')


if __name__ == '__main__':
    main()
