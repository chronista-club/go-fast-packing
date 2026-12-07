import importlib.util
import pathlib
import tempfile
import unittest
from unittest.mock import patch
import contextlib
import io
import json

SCRIPT = pathlib.Path(__file__).parents[1] / 'desktop.py'

class DesktopPackageTests(unittest.TestCase):
    def test_mac_bundle_contains_local_engine_and_stable_identity(self):
        spec = importlib.util.spec_from_file_location('desktop', SCRIPT)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            binaries = root / 'bin'
            binaries.mkdir()
            for name in ('gfp-app', 'gfp-estimate', 'gfp-plan', 'gfp-law'):
                (binaries / name).write_bytes(name.encode())
            app = module.assemble_mac(binaries, root / 'out', '0.4.0', None)
            self.assertTrue(app.is_dir(), "配布可能な .app を組み立てる")
            import plistlib
            info = plistlib.loads((app / 'Contents/Info.plist').read_bytes())
            self.assertEqual(info['CFBundleIdentifier'], 'works.gfp.app')
            self.assertEqual(info['CFBundleShortVersionString'], '0.4.0')
            self.assertEqual((app / 'Contents/MacOS/gfp-estimate').read_bytes(), b'gfp-estimate')
            self.assertEqual((app / 'Contents/MacOS/gfp-plan').read_bytes(), b'gfp-plan')
            self.assertEqual((app / 'Contents/MacOS/gfp-law').read_bytes(), b'gfp-law')
            for legal in ('LICENSE', 'NOTICE', 'DISCLAIMER.md', 'THIRD-PARTY-NOTICES.md'):
                self.assertTrue((app / 'Contents/Resources' / legal).is_file(), f"{legal} を .app に同梱する")
            self.assertFalse((app / 'Contents/Resources/poppler').exists(), 'prefix 無しでは同梱しない')

    def test_missing_engine_does_not_create_partial_bundle(self):
        spec = importlib.util.spec_from_file_location('desktop', SCRIPT)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            (root / 'gfp-app').write_bytes(b'app')
            with self.assertRaises(FileNotFoundError):
                module.assemble_mac(root, root / 'out', '0.4.0', None)
            self.assertFalse((root / 'out/GFP.app').exists())

class WindowsEncodingTests(unittest.TestCase):
    def test_windows_packaging_reads_utf8_under_legacy_locale(self):
        spec = importlib.util.spec_from_file_location('desktop', SCRIPT)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        read_text = pathlib.Path.read_text
        def legacy_read(path, encoding=None, **kwargs):
            return read_text(path, encoding=encoding or 'cp1252', **kwargs)
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            (root / 'Cargo.toml').write_text('# 日本語の説明\n[workspace.package]\nversion = "0.4.0"\n', encoding='utf-8')
            for name in ('gfp-app.exe', 'gfp-estimate.exe', 'gfp-plan.exe', 'gfp-law.exe'):
                (root / name).write_bytes(b'binary')
            revision = root / 'revision.txt'
            revision.write_text('a' * 40, encoding='utf-8')
            archive = root / 'poppler.zip'
            digest = poppler_zip(archive)
            out = root / 'out'
            artifact = out / 'GFP-0.4.0-x86_64-pc-windows-msvc.exe'
            bootstrapper = root / 'downloaded-wv2.exe'
            bootstrapper.write_bytes(b'wv2')
            argv = ['desktop.py', '--binaries', str(root), '--output', str(out),
                    '--target', 'x86_64-pc-windows-msvc', '--revision-file', str(revision),
                    '--poppler-zip', str(archive), '--webview2-bootstrapper', str(bootstrapper)]
            calls = []
            def fake_run(*args):
                calls.append([str(a) for a in args])
                artifact.write_bytes(b'installer')
            with patch.object(module, 'ROOT', root), patch.object(module.sys, 'argv', argv), \
                 patch.object(module.sys, 'platform', 'win32'), \
                 patch.object(module, 'POPPLER_SHA256', digest), \
                 patch.object(module, 'POPPLER_BIN_FILES', TEST_BIN_FILES), \
                 patch.object(module, 'check_microsoft_signature', lambda path: None), \
                 patch.object(pathlib.Path, 'read_text', legacy_read), \
                 patch.object(module, 'run', side_effect=fake_run), \
                 contextlib.redirect_stdout(io.StringIO()):
                module.main()
            manifest = json.loads(artifact.with_suffix('.json').read_text(encoding='utf-8'))
            self.assertEqual(manifest['version'], '0.4.0')
            self.assertEqual(manifest['revision'], 'a' * 40)
            # Poppler を並べたディレクトリを Inno Setup に渡す
            # desktop.py は --output を resolve する（macOS の /var → /private/var、Windows の 8.3 短縮名）
            self.assertIn(f'/DPopplerDir={out.resolve() / "poppler"}', calls[0])
            self.assertTrue((out / 'poppler/bin/pdftotext.exe').is_file())
            self.assertEqual(manifest['poppler'], {'version': module.POPPLER_VERSION, 'sha256': digest})
            # WebView2 の Evergreen Bootstrapper を決まった名前で置き、Inno Setup に渡す
            staged = out.resolve() / module.WEBVIEW2_BOOTSTRAPPER_NAME
            self.assertIn(f'/DWebView2Bootstrapper={staged}', calls[0])
            self.assertEqual(staged.read_bytes(), b'wv2')
            import hashlib
            self.assertEqual(manifest['webview2_bootstrapper'], hashlib.sha256(b'wv2').hexdigest())


class WebView2BootstrapperTests(unittest.TestCase):
    """installer に同梱する WebView2 Evergreen Bootstrapper（2026-10-21）。中身が随時更新されるので署名で照合する。"""

    def setUp(self):
        spec = importlib.util.spec_from_file_location('desktop', SCRIPT)
        self.module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.module)

    def runner(self, status, subject):
        def run(*args, **kwargs):
            out = json.dumps({'Status': status, 'Subject': subject})
            return __import__('subprocess').CompletedProcess(args, 0, stdout=out, stderr='')
        return run

    MS = 'CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US'

    def test_accepts_valid_microsoft_signature(self):
        self.module.check_microsoft_signature('x.exe', runner=self.runner('Valid', self.MS))

    def test_rejects_invalid_or_foreign_signature(self):
        for status, subject in (('NotSigned', ''), ('HashMismatch', self.MS),
                                ('Valid', 'CN=Evil Corp, O=Evil Corp')):
            with self.assertRaises(ValueError, msg=f'{status} {subject}'):
                self.module.check_microsoft_signature('x.exe', runner=self.runner(status, subject))

    def test_prepare_places_the_file_under_the_fixed_name(self):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            src = root / 'any-name.exe'
            src.write_bytes(b'wv2')
            checked = []
            path = self.module.prepare_webview2_bootstrapper(src, root / 'out', check=checked.append)
            self.assertEqual(path, root / 'out' / self.module.WEBVIEW2_BOOTSTRAPPER_NAME)
            self.assertEqual(path.read_bytes(), b'wv2')
            self.assertEqual(checked, [path], "置いたファイルの署名を確かめる")

def poppler_zip(path):
    """poppler-windows の Release zip と同じ並びの小さな zip を作り、sha256 を返す。"""
    import hashlib
    import zipfile
    top = 'poppler-26.07.0'
    with zipfile.ZipFile(path, 'w') as z:
        z.writestr(f'{top}/Library/bin/pdftotext.exe', b'exe')
        z.writestr(f'{top}/Library/bin/poppler.dll', b'dll')
        z.writestr(f'{top}/Library/bin/Lerc.dll', b'lerc')  # 実物も大文字混じり
        z.writestr(f'{top}/Library/bin/glib-2.0-0.dll', b'unused')  # 3 本が読み込まない DLL
        z.writestr(f'{top}/Library/include/poppler/x.h', b'header')
        z.writestr(f'{top}/Library/lib/poppler.lib', b'lib')
        z.writestr(f'{top}/share/poppler/cMap/Adobe-Japan1/UniJIS-UTF16-H', b'cmap')
        z.writestr(f'{top}/share/poppler/COPYING', b'license')
    return hashlib.sha256(path.read_bytes()).hexdigest()


#: テスト用 zip の中で「必要な一式」とみなすもの（本物の一覧は desktop.POPPLER_BIN_FILES）
TEST_BIN_FILES = ('pdftotext.exe', 'poppler.dll', 'lerc.dll')


def load_module():
    spec = importlib.util.spec_from_file_location('desktop', SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.POPPLER_BIN_FILES = TEST_BIN_FILES
    return module


class PopplerBundleTests(unittest.TestCase):
    """配布版に同梱する Poppler（2026-10-20、design 13）。"""

    def test_stage_copies_only_required_binaries(self):
        """3 本（pdfinfo / pdftotext / pdftoppm）が読み込む DLL だけを配る（2026-10-21）。"""
        module = load_module()
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            archive = root / 'rel.zip'
            digest = poppler_zip(archive)
            dest = module.stage_poppler(archive, root / 'out' / 'poppler', digest)
            names = sorted(p.name for p in (dest / 'bin').iterdir())
            # 大文字小文字を無視して照合し、元の名前で置く
            self.assertEqual(names, ['Lerc.dll', 'pdftotext.exe', 'poppler.dll'])

    def test_stage_fails_when_required_binary_is_missing(self):
        module = load_module()
        module.POPPLER_BIN_FILES = TEST_BIN_FILES + ('pdftoppm.exe',)
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            archive = root / 'rel.zip'
            digest = poppler_zip(archive)
            with self.assertRaises(FileNotFoundError):
                module.stage_poppler(archive, root / 'out' / 'poppler', digest)
            self.assertFalse((root / 'out' / 'poppler').exists(), "欠けていたら何も置かない")

    def test_pinned_list_covers_the_three_tools(self):
        spec = importlib.util.spec_from_file_location('desktop', SCRIPT)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        for tool in ('pdfinfo.exe', 'pdftotext.exe', 'pdftoppm.exe', 'poppler.dll'):
            self.assertIn(tool, module.POPPLER_BIN_FILES)
        self.assertEqual(len(set(module.POPPLER_BIN_FILES)), len(module.POPPLER_BIN_FILES))
        self.assertTrue(all(n == n.lower() for n in module.POPPLER_BIN_FILES))

    def test_stage_lays_out_binaries_and_cjk_data(self):
        module = load_module()
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            archive = root / 'rel.zip'
            digest = poppler_zip(archive)
            dest = module.stage_poppler(archive, root / 'out' / 'poppler', digest)
            # cad-pdf::process が探す <exe隣>/poppler/bin/
            self.assertEqual((dest / 'bin/pdftotext.exe').read_bytes(), b'exe')
            self.assertEqual((dest / 'bin/poppler.dll').read_bytes(), b'dll')
            # Poppler は DLL の場所から ../share/poppler を引く（日本語の CMap）
            self.assertEqual(
                (dest / 'share/poppler/cMap/Adobe-Japan1/UniJIS-UTF16-H').read_bytes(), b'cmap')
            self.assertTrue((dest / 'share/poppler/COPYING').is_file())
            # 開発用の header / import library は配らない
            self.assertFalse((dest / 'include').exists())
            self.assertFalse((dest / 'lib').exists())
            note = (dest / 'THIRD-PARTY-NOTICES.txt').read_text(encoding='utf-8')
            self.assertIn(digest, note)
            self.assertIn(module.POPPLER_URL, note)

    def test_stage_writes_notices_and_license_texts(self):
        """同梱物のライセンス表示（GPL 対応、2026-10-21）。"""
        module = load_module()
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            archive = root / 'rel.zip'
            digest = poppler_zip(archive)
            dest = module.stage_poppler(archive, root / 'out' / 'poppler', digest)
            note = (dest / 'THIRD-PARTY-NOTICES.txt').read_text(encoding='utf-8')
            for c in module.POPPLER_COMPONENTS:
                self.assertIn(f"{c['name']} {c['version']}", note)
                self.assertIn(c['license'], note)
                self.assertIn(c['source'], note)
                self.assertTrue(any((dest / 'licenses' / module.license_dir(c)).rglob('*')),
                                f"{c['name']} のライセンス文書を同梱する")
            # 版を DLL から読めなかったものは推定と明記する
            self.assertIn('推定', note)
            # IJG ライセンス（libjpeg-turbo）が求める謝辞
            self.assertIn('Independent JPEG Group', note)
            self.assertTrue((dest / 'licenses/poppler-26.07.0/COPYING').is_file())


class PopplerLicenseTableTests(unittest.TestCase):
    """配る bin 一式とライセンス対応表の整合（本物の一覧で見る）。"""

    def setUp(self):
        spec = importlib.util.spec_from_file_location('desktop', SCRIPT)
        self.module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.module)

    def test_api_set_forwarders_are_not_bundled(self):
        # Windows 10 以降は OS が api-ms-win-* を自前で解決する（GFP の対象は Windows 10 以降）
        self.assertFalse([n for n in self.module.POPPLER_BIN_FILES if n.startswith('api-ms-win-')])

    def test_every_bundled_file_belongs_to_exactly_one_component(self):
        owned = [f for c in self.module.POPPLER_COMPONENTS for f in c['files']]
        self.assertEqual(len(owned), len(set(owned)), "1 つのファイルは 1 つの部品にだけ属する")
        self.assertEqual(set(owned), set(self.module.POPPLER_BIN_FILES))

    def test_every_component_has_license_texts_in_repo(self):
        for c in self.module.POPPLER_COMPONENTS:
            d = self.module.LICENSES_DIR / self.module.license_dir(c)
            self.assertTrue(d.is_dir() and any(p.is_file() for p in d.rglob('*')),
                            f"ライセンス文書が無い: {d}")

    def test_stage_rejects_unexpected_archive(self):
        module = load_module()
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            archive = root / 'rel.zip'
            poppler_zip(archive)
            with self.assertRaises(ValueError):
                module.stage_poppler(archive, root / 'out' / 'poppler', '0' * 64)
            self.assertFalse((root / 'out' / 'poppler').exists(), "照合に失敗したら何も置かない")

    def test_stage_refuses_paths_outside_destination(self):
        import hashlib
        import zipfile
        module = load_module()
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            archive = root / 'rel.zip'
            with zipfile.ZipFile(archive, 'w') as z:
                z.writestr('poppler-26.07.0/Library/bin/../../../../evil.txt', b'x')
            digest = hashlib.sha256(archive.read_bytes()).hexdigest()
            with self.assertRaises(ValueError):
                module.stage_poppler(archive, root / 'out' / 'poppler', digest)
            self.assertFalse((root / 'evil.txt').exists())


class BinaryProvenanceTests(unittest.TestCase):
    def test_imported_revision_survives_a_different_packaging_checkout(self):
        spec = importlib.util.spec_from_file_location('desktop', SCRIPT)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        with tempfile.TemporaryDirectory() as directory:
            revision = pathlib.Path(directory) / 'revision.txt'
            revision.write_text('a8cb2ce0fc4e010dbf6e95967f4e8969a80a118d\n')
            self.assertEqual(module.binary_revision(revision), 'a8cb2ce0fc4e010dbf6e95967f4e8969a80a118d')
            revision.write_text('nightly\n')
            with self.assertRaises(ValueError):
                module.binary_revision(revision)


class ReleaseWindowsWorkflowTests(unittest.TestCase):
    """GitHub Release へ Windows インストーラー一式を添付する workflow とスモーク検証の契約。"""

    def test_release_windows_workflow_builds_all_four_binaries_and_uploads_assets(self):
        repo = pathlib.Path(__file__).parents[3]
        wf = (repo / '.github/workflows/release-windows.yml').read_text(encoding='utf-8')
        for crate in ('-p gfp-app', '-p gfp-estimate', '-p cad-plan --bin gfp-plan', '-p gfp-law --bin gfp-law'):
            self.assertIn(crate, wf)
        self.assertIn('scripts/release/desktop.py', wf)
        self.assertIn('scripts/release/smoke_windows.ps1', wf)
        self.assertIn('gh release upload', wf)

    def test_smoke_windows_checks_all_four_installed_executables(self):
        repo = pathlib.Path(__file__).parents[3]
        smoke = (repo / 'scripts/release/smoke_windows.ps1').read_text(encoding='utf-8')
        for exe in ('gfp-app.exe', 'gfp-estimate.exe', 'gfp-plan.exe', 'gfp-law.exe'):
            self.assertIn(exe, smoke)
        iss = (repo / 'scripts/release/windows.iss').read_text(encoding='utf-8')
        for legal in ('LICENSE', 'NOTICE', 'DISCLAIMER.md', 'THIRD-PARTY-NOTICES.md'):
            self.assertIn(legal, iss)
            self.assertIn(legal, smoke)


if __name__ == '__main__':
    unittest.main()
