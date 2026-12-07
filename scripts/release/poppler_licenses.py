#!/usr/bin/env python3
"""同梱 Poppler の部品ごとのライセンス文書を取り出す保守用の道具（GPL 対応、2026-10-21）。

desktop.POPPLER_COMPONENTS の各部品について、conda-forge の win-64 パッケージ（同じ版、Poppler の
ビルド日 BUILD_DATE 以前に公開された最新ビルド）を取得し、info/licenses/ を
scripts/release/poppler-licenses/<パッケージ>-<版>/ に書き出す。部品や版を変えたら実行し、差分をレビューして commit する。

    uv run --no-project --with zstandard python scripts/release/poppler_licenses.py
"""
import importlib.util
import io
import json
import shutil
import tarfile
import urllib.request
import zipfile
from pathlib import Path

import zstandard

HERE = Path(__file__).resolve().parent
BUILD_DATE = '2026-09-04'  # oschwartz10612/poppler-windows v26.07.0-0 の公開日
# conda パッケージに入っていないが、ライセンスが本文の同梱を求めるもの（上流の同じ版から取る）
EXTRA = {
    'libjpeg-turbo': {'README.ijg': 'https://raw.githubusercontent.com/libjpeg-turbo/libjpeg-turbo/{version}/README.ijg'},
    # conda-forge の lcms2 2.19 は about.json が LICENSE を指すのにパッケージへ同梱していない
    'lcms2': {'LICENSE': 'https://raw.githubusercontent.com/mm2/Little-CMS/lcms{version}/LICENSE'},
}
SKIP_SUFFIXES = ('.docx',)  # vc14_runtime は同じ条文の TXT / RTF / DOCX を持つ。DOCX は配らない


def load_desktop():
    spec = importlib.util.spec_from_file_location('desktop', HERE / 'desktop.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def conda_package(name, version):
    url = f'https://api.anaconda.org/package/conda-forge/{name}/files'
    files = json.load(urllib.request.urlopen(url, timeout=60))
    builds = [f for f in files
              if f['attrs'].get('subdir') == 'win-64' and f['version'] == version
              and f['upload_time'][:10] <= BUILD_DATE]
    if not builds:
        raise LookupError(f'conda-forge に win-64 の {name} {version} がありません')
    return max(builds, key=lambda f: f['upload_time'])


def license_members(data, basename):
    """パッケージの info/licenses/ 以下を (相対パス, 中身) で返す。"""
    if basename.endswith('.conda'):
        outer = zipfile.ZipFile(io.BytesIO(data))
        info = next(n for n in outer.namelist() if n.startswith('info-'))
        raw = zstandard.ZstdDecompressor().stream_reader(io.BytesIO(outer.read(info))).read()
        tar = tarfile.open(fileobj=io.BytesIO(raw))
    else:
        tar = tarfile.open(fileobj=io.BytesIO(data), mode='r:bz2')
    for m in tar.getmembers():
        if m.isfile() and m.name.startswith('info/licenses/'):
            rel = Path(m.name).relative_to('info/licenses')
            if '..' in rel.parts or rel.suffix.lower() in SKIP_SUFFIXES:
                continue
            yield rel, tar.extractfile(m).read()


def main():
    desktop = load_desktop()
    for c in desktop.POPPLER_COMPONENTS:
        pkg = conda_package(c['package'], c['version'])
        out = desktop.LICENSES_DIR / desktop.license_dir(c)
        if out.exists():
            shutil.rmtree(out)
        data = urllib.request.urlopen('https:' + pkg['download_url'], timeout=120).read()
        written = []
        for rel, body in license_members(data, pkg['basename']):
            (out / rel).parent.mkdir(parents=True, exist_ok=True)
            (out / rel).write_bytes(body)
            written.append(str(rel))
        for rel, url in EXTRA.get(c['package'], {}).items():
            (out / rel).parent.mkdir(parents=True, exist_ok=True)
            (out / rel).write_bytes(urllib.request.urlopen(url.format(**c), timeout=60).read())
            written.append(rel)
        if not written:
            raise LookupError(f"{pkg['basename']} にライセンス文書がありません")
        print(f"{pkg['basename']} ({pkg['upload_time'][:10]}, {pkg['attrs'].get('license')}): {', '.join(written)}")


if __name__ == '__main__':
    main()
