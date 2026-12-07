"""Mac への Poppler 同梱の契約（design 13）。otool / install_name_tool は runner 境界で置換する。"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).parents[1]))
import mac_poppler as module  # noqa: E402


def fake_prefix(root):
    """Homebrew と同じ並び: Cellar/<formula>/<版>/… と opt/<formula> → Cellar の symlink。"""
    poppler = root / 'Cellar/poppler/26.10.0'
    freetype = root / 'Cellar/freetype/2.15.0'
    (poppler / 'bin').mkdir(parents=True)
    (poppler / 'lib').mkdir()
    (poppler / 'share/poppler/cMap/Adobe-Japan1').mkdir(parents=True)
    (poppler / 'share/poppler/cMap/Adobe-Japan1/UniJIS-UTF16-H').write_bytes(b'cmap')
    (poppler / 'COPYING').write_text('GPL-2.0-or-later')
    for tool in ('pdfinfo', 'pdftotext', 'pdftoppm'):
        (poppler / 'bin' / tool).write_bytes(tool.encode())
        (poppler / 'bin' / tool).chmod(0o555)
    (poppler / 'lib/libpoppler.165.0.0.dylib').write_bytes(b'poppler')
    (poppler / 'lib/libpoppler.165.dylib').symlink_to('libpoppler.165.0.0.dylib')
    (freetype / 'lib').mkdir(parents=True)
    (freetype / 'lib/libfreetype.6.dylib').write_bytes(b'freetype')
    (freetype / 'LICENSE.TXT').write_text('FTL')
    (root / 'opt').mkdir()
    (root / 'opt/poppler').symlink_to(poppler, target_is_directory=True)
    (root / 'opt/freetype').symlink_to(freetype, target_is_directory=True)
    (root / 'etc/fonts/conf.d').mkdir(parents=True)
    (root / 'etc/fonts/fonts.conf').write_text('<fontconfig><cachedir>/opt/homebrew/var/cache/fontconfig</cachedir></fontconfig>')
    return root / 'opt/poppler'


class FakeRunner:
    """otool の出力を返し、install_name_tool の呼び出しを記録する。"""

    def __init__(self, root):
        self.root = root
        self.calls = []
        freetype = f'{root}/opt/freetype/lib/libfreetype.6.dylib'
        self.deps = {
            'pdftoppm': ['@rpath/libpoppler.165.dylib', freetype, '/usr/lib/libSystem.B.dylib'],
            'pdftotext': ['@rpath/libpoppler.165.dylib', '/usr/lib/libSystem.B.dylib'],
            'pdfinfo': ['@rpath/libpoppler.165.dylib', '/usr/lib/libc++.1.dylib'],
            'libpoppler.165.0.0.dylib': [f'{root}/opt/poppler/lib/libpoppler.165.dylib', freetype,
                                         '/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation'],
            'libfreetype.6.dylib': [f'{root}/opt/freetype/lib/libfreetype.6.dylib', '/usr/lib/libSystem.B.dylib'],
        }

    def __call__(self, args, **kw):
        args = [str(a) for a in args]
        self.calls.append(args)
        if args[0] == 'otool' and args[1] == '-L':
            name = Path(args[2]).resolve().name
            lines = [f'{args[2]}:'] + [f'\t{d} (compatibility version 1.0.0, current version 1.0.0)' for d in self.deps[name]]
            return subprocess.CompletedProcess(args, 0, '\n'.join(lines) + '\n', '')
        if args[0] == 'otool' and args[1] == '-l':
            rpath = '' if Path(args[2]).suffix == '.dylib' else (
                'Load command 12\n          cmd LC_RPATH\n      cmdsize 32\n         path @loader_path/../lib (offset 12)\n')
            return subprocess.CompletedProcess(args, 0, rpath, '')
        return subprocess.CompletedProcess(args, 0, '', '')


@unittest.skipIf(os.name == 'nt', 'macOS Mach-O / Homebrew Poppler packaging tests require POSIX symlinks and chmod')
class ClosureTests(unittest.TestCase):
    def test_closure_resolves_rpath_and_absolute_references_and_skips_system_libraries(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            prefix = fake_prefix(root)
            runner = FakeRunner(root)
            libs = module.closure([prefix / 'bin' / t for t in module.POPPLER_TOOLS], runner)
            self.assertEqual(sorted(libs), ['libfreetype.6.dylib', 'libpoppler.165.dylib'])
            # 参照された名前で写し、実体は symlink の先
            self.assertEqual(libs['libpoppler.165.dylib'],
                             (root / 'Cellar/poppler/26.10.0/lib/libpoppler.165.0.0.dylib').resolve())
            self.assertEqual(libs['libfreetype.6.dylib'],
                             (root / 'Cellar/freetype/2.15.0/lib/libfreetype.6.dylib').resolve())

    def test_fat_binary_headers_are_not_references(self):
        def runner(args, **kw):
            out = (f'{args[2]}:\n{args[2]} (architecture arm64):\n'
                   '\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1.0.0)\n')
            return subprocess.CompletedProcess(args, 0, out, '')
        self.assertEqual(module.mach_o_deps(Path('/x/pdfinfo'), runner), ['/usr/lib/libSystem.B.dylib'])

    def test_unresolvable_reference_is_an_error(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            prefix = fake_prefix(root)
            runner = FakeRunner(root)
            runner.deps['pdfinfo'] = ['@rpath/libmissing.1.dylib']
            with self.assertRaises(FileNotFoundError):
                module.closure([prefix / 'bin/pdfinfo'], runner)

    def test_keg_of_reads_formula_and_version_from_the_cellar_path(self):
        self.assertEqual(module.keg_of(Path('/opt/homebrew/Cellar/poppler/26.10.0/lib/libpoppler.165.0.0.dylib')),
                         ('poppler', '26.10.0'))
        self.assertIsNone(module.keg_of(Path('/usr/lib/libSystem.B.dylib')))


@unittest.skipIf(os.name == 'nt', 'macOS Mach-O / Homebrew Poppler packaging tests require POSIX symlinks and chmod')
class StageTests(unittest.TestCase):
    def test_stage_lays_out_tools_libraries_data_fonts_and_licenses(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            prefix = fake_prefix(root)
            runner = FakeRunner(root)
            dest = root / 'out/poppler'
            info = module.stage_poppler_mac(prefix, dest, runner)
            # cad-pdf::process が探す Resources/poppler/bin/
            self.assertEqual(sorted(p.name for p in (dest / 'bin').iterdir()), ['pdfinfo', 'pdftoppm', 'pdftotext'])
            self.assertTrue(os.access(dest / 'bin/pdftoppm', os.X_OK))
            self.assertEqual((dest / 'lib/libpoppler.165.dylib').read_bytes(), b'poppler')
            self.assertFalse((dest / 'lib/libpoppler.165.dylib').is_symlink(), '実体を写す')
            self.assertEqual((dest / 'lib/libfreetype.6.dylib').read_bytes(), b'freetype')
            # poppler-data は写さない（libpoppler が Homebrew の場所を焼き込んでいて、同梱しても読まれない）
            self.assertFalse((dest / 'share').exists())
            # fontconfig の設定は Homebrew のものを写さず、システムのフォントだけを書く
            conf = (dest / 'etc/fonts/fonts.conf').read_text(encoding='utf-8')
            self.assertIn('<dir>/System/Library/Fonts</dir>', conf)
            self.assertIn('<cachedir prefix="xdg">fontconfig</cachedir>', conf)
            self.assertNotIn('/opt/homebrew', conf)
            # ライセンス
            self.assertEqual((dest / 'licenses/poppler-26.10.0/COPYING').read_text(), 'GPL-2.0-or-later')
            self.assertEqual((dest / 'licenses/freetype-2.15.0/LICENSE.TXT').read_text(), 'FTL')
            notices = (dest / 'THIRD-PARTY-NOTICES.txt').read_text(encoding='utf-8')
            self.assertIn('poppler 26.10.0', notices)
            self.assertIn('freetype 2.15.0', notices)
            self.assertIn('https://poppler.freedesktop.org/poppler-26.10.0.tar.xz', notices)
            self.assertIn('Independent JPEG Group', notices)
            self.assertEqual(info['version'], '26.10.0')
            self.assertEqual([c['name'] for c in info['components']], ['freetype', 'poppler'])

    def test_stage_rewrites_references_into_the_bundle(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            prefix = fake_prefix(root)
            runner = FakeRunner(root)
            dest = root / 'out/poppler'
            module.stage_poppler_mac(prefix, dest, runner)
            rewrites = [c for c in runner.calls if c[0] == 'install_name_tool']
            freetype = f'{root}/opt/freetype/lib/libfreetype.6.dylib'
            # 実行ファイル: 参照を @executable_path/../lib/ に（@rpath も絶対パスも）
            self.assertIn(['install_name_tool', '-change', '@rpath/libpoppler.165.dylib',
                           '@executable_path/../lib/libpoppler.165.dylib', str(dest / 'bin/pdftoppm')], rewrites)
            self.assertIn(['install_name_tool', '-change', freetype,
                           '@executable_path/../lib/libfreetype.6.dylib', str(dest / 'bin/pdftoppm')], rewrites)
            # dylib: 自分の id と、隣の dylib への参照を @loader_path/ に
            self.assertIn(['install_name_tool', '-id', '@loader_path/libpoppler.165.dylib',
                           str(dest / 'lib/libpoppler.165.dylib')], rewrites)
            self.assertIn(['install_name_tool', '-change', freetype,
                           '@loader_path/libfreetype.6.dylib', str(dest / 'lib/libpoppler.165.dylib')], rewrites)
            # システムのライブラリは触らない
            self.assertFalse(any('/usr/lib/' in ' '.join(c) or '/System/' in ' '.join(c) for c in rewrites))
            # 署名する Mach-O の並び: dylib → 実行ファイル
            files = module.mach_o_files(dest)
            self.assertEqual([p.name for p in files],
                             ['libfreetype.6.dylib', 'libpoppler.165.dylib', 'pdfinfo', 'pdftoppm', 'pdftotext'])

    def test_stage_refuses_missing_tools_or_existing_destination(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            prefix = fake_prefix(root)
            runner = FakeRunner(root)
            (prefix / 'bin/pdftotext').unlink()
            dest = root / 'out/poppler'
            with self.assertRaises(FileNotFoundError):
                module.stage_poppler_mac(prefix, dest, runner)
            self.assertFalse(dest.exists(), '欠けていたら何も置かない')
            (prefix / 'bin/pdftotext').write_bytes(b'pdftotext')
            dest.mkdir(parents=True)
            with self.assertRaises(FileExistsError):
                module.stage_poppler_mac(prefix, dest, runner)

    def test_default_prefix_is_homebrew_when_present(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.assertIsNone(module.default_prefix([root / 'none']))
            prefix = fake_prefix(root)
            self.assertEqual(module.default_prefix([root / 'none', prefix]), prefix)

    def test_stage_collects_spdx_named_licenses_and_mpl_sbom_notice_while_failing_closed_on_gpl(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            prefix = fake_prefix(root)
            glib = root / 'Cellar/glib/2.90.2'
            nss = root / 'Cellar/nss/3.134'
            (glib / 'lib').mkdir(parents=True)
            (glib / 'lib/libglib-2.0.0.dylib').write_bytes(b'glib')
            (glib / 'LGPL-2.1-or-later.txt').write_text('GNU LESSER GENERAL PUBLIC LICENSE')
            (nss / 'lib').mkdir(parents=True)
            (nss / 'lib/libnss3.dylib').write_bytes(b'nss')
            (nss / 'sbom.spdx.json').write_text(json.dumps({
                'packages': [
                    {
                        'SPDXID': 'SPDXRef-Archive-nss-src',
                        'name': 'nss',
                        'versionInfo': '3.134',
                        'licenseConcluded': 'MPL-2.0',
                        'downloadLocation': 'https://ftp.mozilla.org/pub/security/nss/releases/NSS_3_134_RTM/src/nss-3.134.tar.gz',
                    },
                ],
            }), encoding='utf-8')
            (root / 'opt/glib').symlink_to(glib, target_is_directory=True)
            (root / 'opt/nss').symlink_to(nss, target_is_directory=True)

            runner = FakeRunner(root)
            glib_lib = f'{root}/opt/glib/lib/libglib-2.0.0.dylib'
            nss_lib = f'{root}/opt/nss/lib/libnss3.dylib'
            runner.deps['libpoppler.165.0.0.dylib'].extend([glib_lib, nss_lib])
            runner.deps['libglib-2.0.0.dylib'] = [glib_lib, '/usr/lib/libSystem.B.dylib']
            runner.deps['libnss3.dylib'] = [nss_lib, '/usr/lib/libSystem.B.dylib']

            dest = root / 'out/poppler'
            module.stage_poppler_mac(prefix, dest, runner)
            self.assertEqual(
                (dest / 'licenses/glib-2.90.2/LGPL-2.1-or-later.txt').read_text(encoding='utf-8'),
                'GNU LESSER GENERAL PUBLIC LICENSE',
            )
            nss_notice = (dest / 'licenses/nss-3.134/MPL-2.0-NOTICE.txt').read_text(encoding='utf-8')
            self.assertIn('MPL-2.0', nss_notice)
            self.assertIn('https://mozilla.org/MPL/2.0/', nss_notice)
            self.assertIn('NSS_3_134_RTM/src/nss-3.134.tar.gz', nss_notice)

            # GPL 等で本文同梱が必須な keg にライセンス本文が無い場合は SBOM があっても拒否する
            (nss / 'sbom.spdx.json').write_text(json.dumps({
                'packages': [{
                    'SPDXID': 'SPDXRef-Archive-nss-src',
                    'name': 'nss',
                    'licenseConcluded': 'GPL-2.0-or-later',
                    'downloadLocation': 'https://example.com/src.tar.gz',
                }],
            }), encoding='utf-8')
            with self.assertRaises(FileNotFoundError):
                module.stage_poppler_mac(prefix, root / 'out/poppler-fail', runner)


if __name__ == '__main__':
    unittest.main()
