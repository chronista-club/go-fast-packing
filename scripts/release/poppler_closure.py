#!/usr/bin/env python3
"""同梱する Poppler の bin 一式（desktop.POPPLER_BIN_FILES）を出し直す保守用の道具。

GFP が使う 3 本（pdfinfo / pdftotext / pdftoppm）から import / delay-import を辿り、
同じディレクトリにある DLL の閉包を表示する。POPPLER_VERSION を上げたときに実行し、
結果で POPPLER_BIN_FILES を置き換える。

    uv run --no-project --with pefile python scripts/release/poppler_closure.py <poppler の bin>
"""
import sys
from pathlib import Path

import pefile

TOOLS = ('pdfinfo.exe', 'pdftotext.exe', 'pdftoppm.exe')


def closure(bin_dir, roots=TOOLS):
    present = {p.name.lower(): p for p in Path(bin_dir).iterdir()}
    todo, need = [r.lower() for r in roots], set()
    while todo:
        name = todo.pop()
        # 同じディレクトリに無いもの（kernel32.dll 等の OS 側）は辿らない。
        # api-ms-win-* は API set で、Windows 10 以降は OS が解決するので配らない（desktop.py 参照）
        if name in need or name not in present or name.startswith('api-ms-win-'):
            continue
        need.add(name)
        pe = pefile.PE(str(present[name]), fast_load=True)
        pe.parse_data_directories(directories=[
            pefile.DIRECTORY_ENTRY['IMAGE_DIRECTORY_ENTRY_IMPORT'],
            pefile.DIRECTORY_ENTRY['IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT'],
        ])
        for attr in ('DIRECTORY_ENTRY_IMPORT', 'DIRECTORY_ENTRY_DELAY_IMPORT'):
            todo.extend(e.dll.decode().lower() for e in getattr(pe, attr, []))
    return sorted(need), present


def main():
    need, present = closure(sys.argv[1])
    for name in need:
        print(name)
    size = sum(present[n].stat().st_size for n in need) // (1024 * 1024)
    total = sum(p.stat().st_size for p in present.values()) // (1024 * 1024)
    print(f'--- {len(need)} files, {size} MB（bin 全体 {total} MB）', file=sys.stderr)


if __name__ == '__main__':
    main()
