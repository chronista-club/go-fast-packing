#!/usr/bin/env bash
# macOS 開発用 `GFP GPUI.app` バンドルを組み立てて署名する。
# リリース用 `GFP.app` と同一構造（Contents/MacOS に同梱 MCP 群、Contents/Resources に icon.icns）。
set -euo pipefail

taskpolicy -c utility cargo build -p gfp-gpui
taskpolicy -c utility cargo build -p gfp-estimate
taskpolicy -c utility cargo build -p cad-plan --bin gfp-plan
taskpolicy -c utility cargo build -p gfp-law --bin gfp-law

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
