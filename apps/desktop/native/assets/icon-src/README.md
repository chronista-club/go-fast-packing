# Mac アプリアイコン

正本は [`assets/brand/source.svg`](../../../../../assets/brand/source.svg)。
`gfp-icon-1024.png` と `../icon.icns` はその派生物。
`gem3d.html` は以前のアイコンの検討用で、現在の生成元ではない。

## ロゴからの書き出し

1. リポジトリのルートで `node scripts/brand/serve-studio.mjs` を起動する。
2. `http://127.0.0.1:12093/` で「保存値に戻す」「元の角度」を選ぶ。
3. 「形・色」の「文字を表示」を外し、明るいベージュ背景のまま「PNG 2048px」を押す。アイコン用の設定なので正本へ保存しない。
4. 書き出された PNG を以下の `exported_png` に指定して変換する。

2026-10-22: ベージュ背景・落ち影あり・文字なしの PNG をユーザー確認後に採用。

生成元 SVG SHA256:
`a5e284cab63abbccb8539daedf0b21249d4b55af2d1500f83566214c8eb6f94f`

## ICNS の再生成（macOS）

リポジトリのルートで実行する。

```sh
exported_png="output/brand/logo-generator/exports/書き出したPNGの名前.png"
icon_master="apps/desktop/native/assets/icon-src/gfp-icon-1024.png"
sips -z 1024 1024 "$exported_png" --out "$icon_master"
icon_tmp=$(mktemp -d)
mkdir "$icon_tmp/icon.iconset"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$icon_master" --out "$icon_tmp/icon.iconset/icon_${size}x${size}.png"
  doubled=$((size * 2))
  sips -z "$doubled" "$doubled" "$icon_master" --out "$icon_tmp/icon.iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$icon_tmp/icon.iconset" -o apps/desktop/native/assets/icon.icns
```

パッケージ処理 `scripts/release/desktop.py` がこの ICNS を `.app` に同梱する。
インストール済みアプリへ反映する場合は、アイコン更新後にアプリを再署名して再起動する。
