# 13. SVGを正本とするLogo Generator

> **Status**: Active — ロゴのSSOTとして採用。ローカル実装・Chrome／VP Boardで確認済み
> **Related**: guide 13、設計記録（採用）、設計記録（方向性）
> **対象**: `assets/brand/source.svg`, `scripts/brand/`

## 構成

上面だけを厚くしたGFPのシンボルを、2D・3Dで同じ設定から描画する。
VPやPortalへの依存を持たず、単独のローカルWebアプリとして調整・保存・出力する。
アプリのアイコン置換や、VP本体のEditorへの接続は対象外。

`source.svg` の `gfp-logo-model` metadata に幾何・パラメータ・3D設定を保持する。
SVG内のpolygonはそのモデルから導いた表示用データ。別のJSONを正本にしない。

| モジュール | 役割 |
| --- | --- |
| `logo-model.mjs` | SVGの検証・更新。等角グリッドから60°・120°の輪郭を導出 |
| `logo-3d.mjs` | 2Dの輪郭を3つの直交面に持ち上げ、各面の押出しを定義 |
| `studio-settings.mjs` | 粒子・マットさ・照明・背景・表記の検証とSVG内への保存 |
| `studio.mjs` / `grain.glsl` | Three.jsの描画、物体座標の粒子、UI、PNG生成 |
| `studio-server.mjs` | loopback配信、SVGの保存、PNGの出力 |
| `build-studio.mjs` | 依存をbundleした単独フォルダを生成 |

## 幾何と描画

SVGの横座標を√3倍し、辺を垂直または水平から±30°に制限する。
3Dでは3面の等角投影がSVGの頂点へ一致するように逆投影する。
上面の厚みはSVGの値、左右の薄い面の厚みは6単位。回転で見える裏面も作る。

粒子は画面・時刻に依存しない3Dノイズとし、色・粗さ・微細な法線に反映する。
主光、半球光、補助の縁取り光と床の影を使う。初期視点は等角投影、操作時は自由に回転できる。
2048px PNGには現在の視点と表記を焼き込む。SVG単体の通常表示は2Dのシンボルであり、
3Dの質感・影・文字はGeneratorで復元する。

## 保存

ローカルサーバーは `127.0.0.1` でのみ待ち受ける。保存には起動時のnonceと正本の
SHA-256 revisionを要求する。保存列を直列化し、競合を409で通知してからtemp→renameで反映する。
ブラウザ下書きは正本のrevisionと一致する場合だけ復元する。

開発起動時は `assets/brand/source.svg`、配布フォルダ起動時は同梱の `source.svg` を更新する。
生成フォルダを再ビルドすると同梱SVGは正本から置き換わる。配布先の編集は別の場所に保持する。

## やってはいけない

- 画像生成したPNGから頂点を再推定して正本を更新しない。
- rangeの値をmin/max/stepより先に設定しない。ブラウザの初期範囲で値が丸められる。
- 接合面の深度競合を放置しない。下・左・上の順にpolygon offsetで優先し、PNGでも確認する。
- aspect-ratioとmin-heightだけでプレビュー幅を決めない。WebKitの狭い埋め込みで設定欄へはみ出すため、幅を明示する。
- ビルド成功をWebGLの描画確認や、実ブラウザの操作確認の代わりにしない。

## Status log

- 2026-10-10: dev「これをロゴのSSOTにしよう」。最新の保存状態を正式採用。
  正本は `assets/brand/source.svg` に一本化し、形・配色・質感・光・表記を含める。
  PNG・配布用SVG・Generator内の設定は正本から再生成する。アプリ／Webへの組込は別作業。
- 2026-10-10: 単独起動、粒子・照明・表記、SVG保存、PNG出力を実装。10テスト通過。
  ChromeのHTTP起動で描画・粒子・光・回転・保存・再読込・背景付き／透過PNGを確認。
  VP Board（WebKit）の描画と保存も確認。BoardにはHTTPページをiframeで埋め込む。
  file URLでの直接起動は、ブラウザ操作のURL制限により未確認。
