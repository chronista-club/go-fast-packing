-- R-Peek Chains: GFP ネイティブ GPUI シェル（Design 50）を .app バンドル化・署名して起動する。
-- 現行 WebView 版（app）と並走して実機確認でき、Dock / Cmd+Tab にも GFP アイコンが付く。
return function(_ctx)
  local build_sh = [[
set -euo pipefail
taskpolicy -c utility cargo build -p gfp-gpui
taskpolicy -c utility cargo build -p gfp-estimate
taskpolicy -c utility cargo build -p cad-plan --bin gfp-plan
taskpolicy -c utility cargo build -p gfp-law --bin gfp-law

# macOS 開発用 .app バンドル（リリース用 GFP.app と同一構造: Contents/MacOS に MCP 群を同梱）
APP_DIR="target/debug/GFP GPUI.app"
STAGE_DIR="target/debug/.GFP-GPUI.app.staging"
rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR/Contents/MacOS" "$STAGE_DIR/Contents/Resources"

cp target/debug/gfp-gpui "$STAGE_DIR/Contents/MacOS/gfp-gpui"
cp target/debug/gfp-estimate "$STAGE_DIR/Contents/MacOS/gfp-estimate"
cp target/debug/gfp-plan "$STAGE_DIR/Contents/MacOS/gfp-plan"
cp target/debug/gfp-law "$STAGE_DIR/Contents/MacOS/gfp-law"
cp apps/desktop/native/assets/icon.icns "$STAGE_DIR/Contents/Resources/icon.icns"

cat > "$STAGE_DIR/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>ja</string>
  <key>CFBundleDisplayName</key>
  <string>GFP GPUI</string>
  <key>CFBundleExecutable</key>
  <string>gfp-gpui</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleIdentifier</key>
  <string>works.gfp.gpui</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>GFP GPUI</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.5.2</string>
  <key>CFBundleVersion</key>
  <string>0.5.2</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
</dict>
</plist>
PLIST

# 署名済みバイナリへの cp 上書きによる SIGKILL を防ぐため staging → mv 置換で差し替え
rm -rf "$APP_DIR"
mv "$STAGE_DIR" "$APP_DIR"

SIGN_ID="${GFP_CODESIGN_IDENTITY:--}"
codesign -s "$SIGN_ID" --identifier works.gfp.gpui --force --deep "$APP_DIR"
codesign -dv "$APP_DIR" 2>&1 | grep -E '^(Identifier|Authority=Apple Dev|Signature=adhoc)' | sed 's/^/  署名: /'
]]

  local launch_py = [[
import os, signal, subprocess, time

app_path = os.path.abspath("target/debug/GFP GPUI.app")
bin_path = os.path.join(app_path, "Contents", "MacOS", "gfp-gpui")
legacy_bin = os.path.abspath("target/debug/gfp-gpui")
if not os.path.exists(bin_path):
    raise SystemExit(f"✗ bundle binary not found: {bin_path}")

for target in (bin_path, legacy_bin):
    r = subprocess.run(["pgrep", "-f", target], capture_output=True, text=True)
    for line in r.stdout.splitlines():
        if line.strip().isdigit():
            pid = int(line.strip())
            if pid != os.getpid():
                try:
                    os.kill(pid, signal.SIGTERM)
                except OSError:
                    pass
time.sleep(0.3)

log = open("/tmp/gfp-gpui-dev.log", "ab")
proc = subprocess.Popen(
    [bin_path],
    stdin=subprocess.DEVNULL,
    stdout=log,
    stderr=subprocess.STDOUT,
    start_new_session=True,
    close_fds=True,
)
log.close()
print(f"✓ launched {app_path} (pid={proc.pid}, log=/tmp/gfp-gpui-dev.log)")
]]

  return {
    id = "app-gpui",
    label = "Run GFP GPUI",
    description = "gfp-gpui + MCP を .app バンドル化・署名 → 起動",
    slot = "cargo-build",
    phases = {
      { id = "build", label = "Build & Bundle", cmd = { "bash", "-lc", build_sh } },
      { id = "launch", label = "Launch", cmd = { "python3", "-c", launch_py } },
    },
  }
end
