#!/usr/bin/env python3
"""Mac の .app に Poppler（pdfinfo / pdftotext / pdftoppm）を同梱する（design 13、2026-10-24）。

Homebrew の keg から 3 本と、それらが読み込む dylib の閉包を `Contents/Resources/poppler/{bin,lib}` に写し、
参照先（絶対パスと @rpath）を bundle の中（実行ファイルは `@executable_path/../lib/`、dylib は `@loader_path/`）
へ書き換える。cad-pdf::process は `Resources/poppler/bin/` を探し、隣の `etc/fonts/fonts.conf` を
`FONTCONFIG_FILE` で渡す（Homebrew の fontconfig は既定の設定を Homebrew の場所に探すため）。
署名は呼び手（desktop.sign_mac）が dylib → 実行ファイル → bundle の順に行う。
配る各 keg の LICENSE / COPYING を `licenses/<formula>-<版>/` に写し、`THIRD-PARTY-NOTICES.txt` に並べる。

poppler-data（日本語の CMap、`share/poppler`）は**同梱しない**: Homebrew の libpoppler はデータの場所を
`/opt/homebrew/Cellar/poppler/<版>/share/poppler` で焼き込んでおり、コマンドラインの道具に差し替える口が無い
（Windows 版は DLL の場所から引く）。同梱しても読まれない。Homebrew の無い Mac では、フォントを埋め込まず
予め定義された CMap（90ms-RKSJ-H 等）を使う和文 PDF の文字が読めない。Identity-H の埋め込みフォント（実案件の
図面はこれ）は影響しない。

otool / install_name_tool は `runner`（subprocess.run 互換）越しに呼ぶ。契約テストはここを置換する。
"""
import json
from pathlib import Path
import re
import shutil
import subprocess

POPPLER_TOOLS = ('pdfinfo', 'pdftotext', 'pdftoppm')
# OS が持つライブラリ（同梱しない・参照を書き換えない）
SYSTEM_PREFIXES = ('/usr/lib/', '/System/')
LICENSE_GLOBS = (
    'LICENSE*', 'LICENCE*', 'COPYING*', 'COPYRIGHT*',
    'LGPL-*', 'GPL-*', 'AGPL-*', 'MPL-*', 'Apache-*', 'BSD-*',
)
# 上流 tarball に単体 LICENSE ファイルが無く、URL 通知で再頒布要件（例: MPL-2.0 §3.2）を満たすライセンスのみ許可
SBOM_NOTICE_LICENSES = {
    'MPL-2.0': 'https://mozilla.org/MPL/2.0/',
}
HOMEBREW_PREFIXES = (Path('/opt/homebrew/opt/poppler'), Path('/usr/local/opt/poppler'))
CELLAR_RE = re.compile(r'/Cellar/([^/]+)/([^/]+)/')
# 同梱 Poppler 用の fontconfig の設定。埋め込まれていないフォントの代わりを macOS のフォントから探す
FONTS_CONF = """<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<!-- GFP が同梱する Poppler 用。cad-pdf が FONTCONFIG_FILE で渡す（scripts/release/mac_poppler.py が書く） -->
<fontconfig>
	<dir>/System/Library/Fonts</dir>
	<dir>/Library/Fonts</dir>
	<dir>~/Library/Fonts</dir>
	<dir>/System/Library/AssetsV2/com_apple_MobileAsset_Font7</dir>
	<dir>/System/Library/AssetsV2/com_apple_MobileAsset_Font8</dir>
	<cachedir prefix="xdg">fontconfig</cachedir>
	<cachedir>~/.fontconfig</cachedir>
</fontconfig>
"""


def default_prefix(candidates=HOMEBREW_PREFIXES):
    """Homebrew の poppler（3 本が揃う prefix）。無ければ None。"""
    for c in candidates:
        c = Path(c)
        if all((c / 'bin' / t).is_file() for t in POPPLER_TOOLS):
            return c
    return None


def _otool(flag, path, runner):
    return runner(['otool', flag, str(path)], capture_output=True, text=True, check=True).stdout


def mach_o_deps(path, runner):
    """`otool -L` が並べる参照（dylib では先頭に自分の id が来る）。fat binary の見出し行は飛ばす。"""
    lines = _otool('-L', path, runner).splitlines()[1:]
    return [line.split()[0] for line in lines if line.strip() and not line.strip().endswith(':')]


def mach_o_rpaths(path, runner):
    """`otool -l` の LC_RPATH。"""
    out = _otool('-l', path, runner).splitlines()
    rpaths = []
    for i, line in enumerate(out):
        if line.strip() == 'cmd LC_RPATH':
            for follow in out[i + 1:i + 4]:
                follow = follow.strip()
                if follow.startswith('path '):
                    rpaths.append(follow[5:].split(' (offset')[0])
                    break
    return rpaths


def is_system(reference):
    return reference.startswith(SYSTEM_PREFIXES)


def resolve_reference(reference, loader, rpaths):
    """参照を実体のパスにする（@rpath は loader の LC_RPATH で、@loader_path / @executable_path は loader の場所で）。"""
    loader_dir = str(Path(loader).resolve().parent)

    def expand(p):
        return p.replace('@loader_path', loader_dir).replace('@executable_path', loader_dir)

    if reference.startswith('@rpath/'):
        for rpath in rpaths:
            candidate = Path(expand(rpath)) / reference[len('@rpath/'):]
            if candidate.exists():
                return candidate.resolve()
        return None
    candidate = Path(expand(reference))
    return candidate.resolve() if candidate.exists() else None


def closure(tools, runner=subprocess.run):
    """tools が読み込む dylib の閉包。{参照された名前: 実体}。OS のライブラリは含めない。"""
    found = {}
    queue = [Path(t) for t in tools]
    while queue:
        loader = queue.pop()
        rpaths = None
        for reference in mach_o_deps(loader, runner):
            if is_system(reference):
                continue
            name = Path(reference).name
            if name in found:
                continue
            if rpaths is None:
                rpaths = mach_o_rpaths(loader, runner)
            real = resolve_reference(reference, loader, rpaths)
            if real is None:
                raise FileNotFoundError(f'{loader} が参照する {reference} が見つかりません')
            if real.resolve() == Path(loader).resolve():
                continue  # dylib の自分の id
            found[name] = real
            queue.append(real)
    return found


def keg_of(path):
    """Homebrew の Cellar パスから (formula, 版)。Cellar の外なら None。"""
    m = CELLAR_RE.search(str(path))
    return (m.group(1), m.group(2)) if m else None


def keg_root(path):
    m = CELLAR_RE.search(str(path))
    return Path(str(path)[:m.end()]) if m else None


def keg_license_entries(formula, version, root):
    """keg から同梱すべきライセンスの [(相対ファイル名, Path | str)] を返す。見つからなければ空リスト。"""
    entries = {}
    for g in LICENSE_GLOBS:
        for p in root.glob(g):
            if p.is_file():
                entries[p.name] = p
    reuse_dir = root / 'LICENSES'
    if reuse_dir.is_dir():
        for p in sorted(reuse_dir.iterdir()):
            if p.is_file() and p.name not in entries:
                entries[p.name] = p
    if entries:
        return [(name, entries[name]) for name in sorted(entries)]

    sbom_path = root / 'sbom.spdx.json'
    if not sbom_path.is_file():
        return []
    try:
        sbom = json.loads(sbom_path.read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return []
    archive = next(
        (
            pkg for pkg in sbom.get('packages', [])
            if pkg.get('name') == formula and str(pkg.get('SPDXID', '')).startswith('SPDXRef-Archive-')
        ),
        None,
    )
    if not archive:
        return []
    lic = archive.get('licenseConcluded')
    src = str(archive.get('downloadLocation', ''))
    lic_url = SBOM_NOTICE_LICENSES.get(lic)
    if not lic_url or not src.startswith(('https://', 'http://', 'ftp://')):
        return []
    notice = (
        f'{formula} {version}\n'
        f'License: {lic} ({lic_url})\n'
        f'Source Code Form: {src}\n\n'
        f'This component is distributed in Executable Form under the terms of {lic}.\n'
        f'You may obtain a copy of the Source Code Form and the License at the URLs above.\n'
    )
    return [(f'{lic}-NOTICE.txt', notice)]


def mach_o_files(dest):
    """署名する並び: dylib（lib/）→ 実行ファイル（bin/）。"""
    dest = Path(dest)
    libs = sorted((dest / 'lib').glob('*.dylib')) if (dest / 'lib').is_dir() else []
    bins = sorted(p for p in (dest / 'bin').iterdir() if p.is_file()) if (dest / 'bin').is_dir() else []
    return libs + bins


def stage_poppler_mac(prefix, dest, runner=subprocess.run):
    """`prefix`（Homebrew の opt/poppler）から `dest`（Contents/Resources/poppler）へ同梱一式を並べる。"""
    prefix, dest = Path(prefix), Path(dest)
    tools = [prefix / 'bin' / t for t in POPPLER_TOOLS]
    for t in tools:
        if not t.is_file():
            raise FileNotFoundError(f'Poppler の実行ファイルがありません: {t}')
    if dest.exists():
        raise FileExistsError(f'既存の成果物を上書きしません: {dest}')
    # 先に全部を調べてから書く（閉包が閉じなければ何も置かない）
    libs = closure(tools, runner)
    references = {t: [r for r in mach_o_deps(t, runner) if not is_system(r)] for t in tools}
    for name, real in libs.items():
        references[real] = [r for r in mach_o_deps(real, runner) if not is_system(r) and Path(r).name != name]

    bin_dir, lib_dir = dest / 'bin', dest / 'lib'
    bin_dir.mkdir(parents=True)
    lib_dir.mkdir()
    for t in tools:
        target = bin_dir / t.name
        shutil.copy2(t, target)
        target.chmod(0o755)
        for reference in references[t]:
            runner(['install_name_tool', '-change', reference, f'@executable_path/../lib/{Path(reference).name}', str(target)],
                   check=True)
    for name, real in sorted(libs.items()):
        target = lib_dir / name
        shutil.copy2(real, target)  # symlink なら実体を写す
        target.chmod(0o755)
        runner(['install_name_tool', '-id', f'@loader_path/{name}', str(target)], check=True)
        for reference in references[real]:
            runner(['install_name_tool', '-change', reference, f'@loader_path/{Path(reference).name}', str(target)], check=True)

    # fontconfig の設定（Homebrew のものは Homebrew の cache の場所を指すので写さず、システムのフォントだけを書く）
    (dest / 'etc/fonts').mkdir(parents=True)
    (dest / 'etc/fonts/fonts.conf').write_text(FONTS_CONF, encoding='utf-8')

    # ライセンス: 配る keg ごとに本文を写し、一覧を書く
    kegs = {}
    for path in [*tools, *libs.values()]:
        keg = keg_of(path.resolve())
        if keg:
            kegs[keg] = keg_root(path.resolve())
    components = []
    for (formula, version), root in sorted(kegs.items()):
        entries = keg_license_entries(formula, version, root)
        if not entries:
            shutil.rmtree(dest, ignore_errors=True)
            raise FileNotFoundError(f'Homebrew keg にライセンス文書が見つかりません: {formula} {version} ({root})')
        files = []
        for name, source in entries:
            target = dest / 'licenses' / f'{formula}-{version}' / name
            target.parent.mkdir(parents=True, exist_ok=True)
            if isinstance(source, Path):
                shutil.copy2(source, target)
            else:
                target.write_text(source, encoding='utf-8')
            files.append(name)
        components.append(dict(name=formula, version=version, licenses=files))
    poppler_version = next((c['version'] for c in components if c['name'] == 'poppler'), None)
    lines = [
        'GFP が外部プロセスとして同梱する Poppler（pdfinfo / pdftotext / pdftoppm）と、それが読み込むライブラリ（Homebrew の keg から構成）。',
        'これらは GFP 本体とは別プロセスの独立したソフトウェアであり、それぞれのライセンスに従って再頒布しています。',
        '各部品のライセンス本文は licenses/<formula>-<版>/ に同梱しています。',
        '',
        f'Poppler ソースコード入手先 (GPL-2.0-or-later): https://poppler.freedesktop.org/poppler-{poppler_version}.tar.xz'
        if poppler_version else 'Poppler ソースコード入手先 (GPL-2.0-or-later): https://poppler.freedesktop.org/',
        '各 Homebrew formula のビルド定義・上流ソース URL: https://github.com/Homebrew/homebrew-core/tree/HEAD/Formula',
        '',
    ]
    for c in components:
        lines.append(f"- {c['name']} {c['version']}: {', '.join(c['licenses'])} (licenses/{c['name']}-{c['version']}/)")
    lines += [
        '',
        'This software is based in part on the work of the Independent JPEG Group.',
        '（jpeg-turbo 等の IJG ライセンスが求める表示）',
    ]
    (dest / 'THIRD-PARTY-NOTICES.txt').write_text('\n'.join(lines) + '\n', encoding='utf-8')
    info = dict(version=poppler_version, components=components,
                tools=list(POPPLER_TOOLS), libraries=sorted(libs))
    (dest / 'components.json').write_text(json.dumps(info, ensure_ascii=False, indent=1) + '\n', encoding='utf-8')
    return info
