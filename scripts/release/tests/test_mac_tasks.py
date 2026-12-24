"""ローカル .app タスクの契約。外部コマンド境界だけを実行記録用 fixture に置換する。"""
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).parents[1] / 'mac.py'
ROOT = SCRIPT.parents[2]

@unittest.skipIf(os.name == 'nt', 'POSIX executable fixtures')
class MacTaskTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        for name in ('desktop.py', 'mac.py'):
            src = SCRIPT.parent / name
            if src.exists():
                dest = self.root / 'scripts/release' / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, dest)
        (self.root / 'Cargo.toml').write_text('[workspace.package]\nversion="0.3.2"\n')
        for legal in ('LICENSE', 'NOTICE', 'DISCLAIMER.md', 'THIRD-PARTY-NOTICES.md'):
            (self.root / legal).write_text(legal)
        icon = self.root / 'apps/desktop/native/assets/icon.icns'
        icon.parent.mkdir(parents=True)
        icon.write_bytes(b'icon')
        self.bin = self.root / 'tools'
        self.bin.mkdir()
        self.log = self.root / 'calls.jsonl'
        self.env = {**os.environ, 'PATH': str(self.bin) + os.pathsep + os.environ['PATH'],
                    'TASK_FIXTURE_ROOT': str(self.root), 'TASK_FIXTURE_LOG': str(self.log),
                    'GFP_CODESIGN_IDENTITY': 'Developer ID Application: Test Identity'}
        fixture = '#!' + sys.executable + '\n' + '''
import json, os, pathlib, sys
root = pathlib.Path(os.environ['TASK_FIXTURE_ROOT'])
name = pathlib.Path(sys.argv[0]).name
args = sys.argv[1:]
with open(os.environ['TASK_FIXTURE_LOG'], 'a') as f: f.write(json.dumps([name, *args]) + '\\n')
if name == 'git': print('a' * 40)
if name == 'hdiutil': pathlib.Path(args[-1]).write_bytes(b'dmg')
if name == 'pgrep':
    stopped = (root / '.stopped').exists()
    sys.exit(0 if (os.environ.get('FIXTURE_RUNNING') and not (stopped and not os.environ.get('FIXTURE_STUBBORN'))) else 1)
if name == 'pkill':
    (root / '.stopped').write_text('1')
    sys.exit(0)
if name == 'codesign' and os.environ.get('FIXTURE_BAD_SIGNATURE'): sys.exit(1)
if name == 'otool': print(args[-1] + ':' if args[0] == '-L' else '')
if name == 'cargo':
    if args[0] == 'metadata':
        print(json.dumps({'target_directory': str(root / 'custom target')}))
    elif args[0] == 'build':
        if os.environ.get('FIXTURE_BUILD_FAIL'): sys.exit(1)
        profile = 'release' if '--release' in args else 'debug'
        name = args[args.index('--bin') + 1] if '--bin' in args else args[args.index('-p') + 1]
        binary = root / 'custom target' / profile / name
        binary.parent.mkdir(parents=True, exist_ok=True)
        binary.write_bytes(binary.name.encode())
'''
        for name in ('mise', 'cargo', 'codesign', 'open', 'pgrep', 'pkill', 'git', 'hdiutil', 'xcrun', 'spctl',
                     'otool', 'install_name_tool'):
            tool = self.bin / name
            tool.write_text(fixture)
            tool.chmod(0o755)
        self.script = self.root / 'scripts/release/mac.py'
        src = SCRIPT.parent / 'mac_poppler.py'
        if src.exists():
            shutil.copy2(src, self.root / 'scripts/release/mac_poppler.py')
        keg = self.root / 'brew/Cellar/poppler/26.10.0'
        (keg / 'bin').mkdir(parents=True)
        for tool in ('pdfinfo', 'pdftotext', 'pdftoppm'):
            (keg / 'bin' / tool).write_bytes(tool.encode())
        (keg / 'COPYING').write_text('GPL')
        (self.root / 'brew/opt').mkdir()
        (self.root / 'brew/opt/poppler').symlink_to(keg, target_is_directory=True)
        self.env['GFP_POPPLER_PREFIX'] = str(self.root / 'brew/opt/poppler')

    def run_task(self, *args, **extra_env):
        return subprocess.run([sys.executable, str(self.script), *args],
                              cwd=self.root, env={**self.env, **extra_env},
                              text=True, capture_output=True)

    def calls(self):
        return [json.loads(s) for s in self.log.read_text().splitlines()] if self.log.exists() else []

    def make_app(self, path):
        contents = path / 'Contents'
        (contents / 'MacOS').mkdir(parents=True)
        (contents / 'Resources').mkdir(parents=True)
        for name in ('gfp-app', 'gfp-estimate', 'gfp-plan', 'gfp-law'):
            (contents / 'MacOS' / name).write_bytes(name.encode())
        for legal in ('LICENSE', 'NOTICE', 'DISCLAIMER.md', 'THIRD-PARTY-NOTICES.md'):
            (contents / 'Resources' / legal).write_text(legal)
        (contents / 'Info.plist').write_bytes(plistlib.dumps({'CFBundleIdentifier': 'works.gfp.app', 'CFBundleExecutable': 'gfp-app'}))

    def test_bundle_defaults_to_gpui_and_signs_real_bundle(self):
        result = self.run_task('bundle', '--debug')
        self.assertEqual(result.returncode, 0, result.stderr)
        app = self.root / 'dist/GFP.app'
        self.assertEqual((app / 'Contents/MacOS/gfp-app').read_bytes(), b'gfp-gpui', '既定は GPUI バイナリを gfp-app として配置')
        self.assertEqual((app / 'Contents/MacOS/gfp-estimate').read_bytes(), b'gfp-estimate')
        self.assertEqual((app / 'Contents/MacOS/gfp-plan').read_bytes(), b'gfp-plan', '図面 MCP も隣に')
        self.assertEqual((app / 'Contents/MacOS/gfp-law').read_bytes(), b'gfp-law', '法令 MCP も隣に')
        self.assertEqual(plistlib.loads((app / 'Contents/Info.plist').read_bytes())['CFBundleIdentifier'], 'works.gfp.app')
        self.assertEqual((app / 'Contents/Resources/poppler/bin/pdftoppm').read_bytes(), b'pdftoppm')
        self.assertTrue((app / 'Contents/Resources/poppler/THIRD-PARTY-NOTICES.txt').is_file())
        calls = self.calls()
        self.assertNotIn(['mise', 'run', 'build-ui'], calls)
        self.assertIn(['cargo', 'build', '--locked', '-p', 'gfp-gpui'], calls)
        self.assertIn(['cargo', 'build', '--locked', '-p', 'gfp-estimate'], calls)
        self.assertIn(['cargo', 'build', '--locked', '-p', 'cad-plan', '--bin', 'gfp-plan'], calls)
        self.assertIn(['cargo', 'build', '--locked', '-p', 'gfp-law'], calls)
        signed = [c for c in calls if c[0] == 'codesign' and '--sign' in c]
        self.assertEqual([Path(c[-1]).name for c in signed],
                         ['pdfinfo', 'pdftoppm', 'pdftotext', 'gfp-app', 'gfp-estimate', 'gfp-plan', 'gfp-law', 'GFP.app'])
        self.assertTrue(all(self.env['GFP_CODESIGN_IDENTITY'] in c for c in signed))
        self.assertFalse(any(c[0] == 'open' for c in calls))

    def test_bundle_legacy_webview_builds_ui_and_webview_binary(self):
        result = self.run_task('bundle', '--debug', '--legacy-webview')
        self.assertEqual(result.returncode, 0, result.stderr)
        app = self.root / 'dist/GFP.app'
        self.assertEqual((app / 'Contents/MacOS/gfp-app').read_bytes(), b'gfp-app')
        calls = self.calls()
        self.assertEqual(calls[0], ['mise', 'run', 'build-ui'])
        self.assertIn(['cargo', 'build', '--locked', '-p', 'gfp-app'], calls)

    def test_bundle_without_poppler_is_explicit_and_missing_homebrew_is_explained(self):
        result = self.run_task('bundle', '--debug', '--no-poppler')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((self.root / 'dist/GFP.app/Contents/Resources/poppler').exists())
        result = self.run_task('bundle', '--debug', GFP_POPPLER_PREFIX=str(self.root / 'nowhere'))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('brew install poppler', result.stderr)

    def test_failed_build_preserves_previous_output(self):
        app = self.root / 'dist/GFP.app'
        self.make_app(app)
        marker = app / 'previous'
        marker.write_text('keep')
        result = self.run_task('bundle', FIXTURE_BUILD_FAIL='1')
        self.assertNotEqual(result.returncode, 0)
        self.assertTrue(marker.exists())
        self.assertIn('cargo', result.stderr)

    def test_install_keeps_previous_app_and_opens_verified_replacement(self):
        source = self.root / 'dist/GFP.app'
        target = self.root / 'Applications/GFP.app'
        self.make_app(source)
        self.make_app(target)
        (target / 'previous').write_text('keep')
        result = self.run_task('install', '--destination', str(target))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((target / 'previous').exists())
        self.assertTrue(list(target.parent.glob('GFP.backup-*.app/previous')))
        self.assertTrue(source.exists())
        self.assertEqual(self.calls()[-1], ['open', str(target.resolve())])
        self.assertTrue(any(c[:4] == ['codesign', '--verify', '--deep', '--strict'] for c in self.calls()))

    def test_install_stops_running_app_and_refuses_stubborn_or_bad_signature_without_replacing(self):
        source = self.root / 'dist/GFP.app'
        target = self.root / 'Applications/GFP.app'
        self.make_app(source)
        self.make_app(target)
        (target / 'previous').write_text('keep')
        for env in ({'FIXTURE_RUNNING': '1', 'FIXTURE_STUBBORN': '1'}, {'FIXTURE_BAD_SIGNATURE': '1'}):
            with self.subTest(env=env):
                result = self.run_task('install', '--destination', str(target), **env)
                self.assertNotEqual(result.returncode, 0)
                self.assertTrue((target / 'previous').exists())
                self.assertFalse(any(c[0] == 'open' for c in self.calls()))
        self.log.unlink(missing_ok=True)
        (self.root / '.stopped').unlink(missing_ok=True)
        result = self.run_task('install', '--destination', str(target), FIXTURE_RUNNING='1')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(any(c[0] == 'pkill' for c in self.calls()))
        self.assertEqual(self.calls()[-1], ['open', str(target.resolve())])

    @unittest.skipUnless(sys.platform == 'darwin', 'desktop.py macOS packaging branch')
    def test_notary_option_produces_notarized_dmg_through_release_packager(self):
        result = self.run_task('bundle', '--notary-profile', 'test profile')
        self.assertEqual(result.returncode, 0, result.stderr)
        manifests = list((self.root / 'dist').glob('desktop-*/GFP-*.json'))
        self.assertEqual(len(manifests), 1)
        manifest = json.loads(manifests[0].read_text())
        self.assertTrue(manifest['notarized'])
        self.assertFalse(manifest['ready_for_publication'])
        artifact = (manifests[0].parent / manifest['artifact']).resolve()
        self.assertEqual(artifact.read_bytes(), b'dmg')
        calls = self.calls()
        self.assertIn(['xcrun', 'notarytool', 'submit', str(artifact), '--keychain-profile', 'test profile', '--wait'], calls)
        self.assertIn(['xcrun', 'stapler', 'validate', str(artifact)], calls)
        self.assertTrue((self.root / 'dist/GFP.app/Contents/MacOS/gfp-estimate').exists())
        self.assertFalse(any(c[0] == 'open' for c in calls))

    def test_bundle_replaces_legacy_single_binary_bundle_by_backing_it_up(self):
        previous = self.root / 'dist/GFP.app'
        self.make_app(previous)
        (previous / 'Contents/MacOS/gfp-estimate').unlink()
        info = previous / 'Contents/Info.plist'
        data = plistlib.loads(info.read_bytes())
        data['CFBundleIdentifier'] = 'works.gfp.desktop'
        info.write_bytes(plistlib.dumps(data))
        result = self.run_task('bundle', '--debug')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((previous / 'Contents/MacOS/gfp-estimate').exists())
        backups = list(previous.parent.glob('GFP.backup-*.app'))
        self.assertEqual(len(backups), 1)
        self.assertFalse((backups[0] / 'Contents/MacOS/gfp-estimate').exists())

    def test_bundle_does_not_replace_running_output(self):
        app = self.root / 'dist/GFP.app'
        self.make_app(app)
        (app / 'previous').write_text('keep')
        result = self.run_task('bundle', '--debug', FIXTURE_RUNNING='1')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('起動中', result.stderr)
        self.assertTrue((app / 'previous').exists())

    def test_install_rejects_same_path_through_parent_symlink(self):
        source = self.root / 'dist/GFP.app'
        self.make_app(source)
        alias = self.root / 'alias'
        alias.symlink_to(source.parent, target_is_directory=True)
        result = self.run_task('install', '--destination', str(alias / 'GFP.app'))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('別のディレクトリ', result.stderr)
        self.assertFalse(any(c[0] == 'open' for c in self.calls()))
