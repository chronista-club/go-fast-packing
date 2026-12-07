# GFP logo

操作手順は [guide 13](../../docs/guide/13-logo-generator.md)、設計は
[design 13](../../docs/design/13-logo-generator.md) を参照。

GFPロゴの唯一の正本（SSOT）は [`source.svg`](source.svg)。2026-10-10に、
Logo Generatorで最後に保存した形・配色・質感・照明・表記を正式採用した。
上面だけに厚みを持たせた開いた G を使う。
`output/brand/gfp-form-*.png` は画像生成による検討案で、SVGの生成元にはしない。

今後の変更はこのSVGへ保存し、PNG・配布用SVG・Generatorを再生成する。
`output/brand/` と配布フォルダ内のファイルは派生物。そちらを直接直して正本に代えない。
Web・アプリのロゴやアイコンへ展開するときも、このSVGから生成する。

SVGはそのまま表示できる。`gfp-logo-model` metadata に頂点、パラメータの値・範囲を
まとめて保持する。厚みと開口部の隙間、3面の色を編集し、SVGひとつで再開できる。
`render3d` には粒子・マットさ・照明・背景・表記を保持する。
形の描画は `scripts/brand/logo-model.mjs` で更新する。別のJSONを正本にしない。

角度は60°・120°に固定する。metadataの頂点は等角グリッドの座標で、SVGの描画時に
x方向を√3倍する。辺は垂直または水平から±30°になり、厚み・隙間の調整でも角度を保つ。
画像の輪郭から頂点を個別に目測しない。入隅は小さい側の角が60°・120°になる。

## 単独の3D Logo Generator

初回のみ依存を入れ、リポジトリのルートから起動する。

```sh
bun install --cwd scripts/brand
node scripts/brand/serve-studio.mjs
```

`http://127.0.0.1:12093/` をブラウザで開く。VPやGFPアプリの起動は不要。
Boardにも同じURLを表示できる。ポートを変える場合は `GFP_LOGO_PORT=12094` を指定する。

- 形・色: 上面の厚み、隙間、3面の色、表記、添える言葉、文字の表示。
- 質感: 物体に固定した粒子の強さ・細かさとマットさ。
- 光: 主光の向き・高さ・強さ、補助光の強さ。ドラッグで回転、スクロールで拡大。
- 保存: `assets/brand/source.svg` に反映する。他で正本が更新されていた場合は上書きを拒否する。
- 書き出し: 2048×2048のPNG（背景あり／透過）と編集用SVG。PNGは `output/brand/logo-generator/exports/` に保存される。

SVGそのものを画像として開いた場合は2Dのシンボルが表示される。3Dの質感・影・文字を含む
見た目はPNGに書き出す。SVG内の設定はGeneratorで読み込むと復元される。
ブラウザ内の下書きは、正本の版が一致する場合に再開する。下書きの保存は正本への保存とは別。

### 配布できるフォルダを作る

```sh
node scripts/brand/build-studio.mjs
```

`output/brand/logo-generator/` をフォルダごとコピーすれば単独で使える。
Node.js 22以降で、そのフォルダの `node start.mjs` を実行する。
依存のインストールやリポジトリは不要。保存先はコピー先の `source.svg` になる。
ビルドし直すと生成フォルダの `source.svg` はリポジトリの正本から再生成されるため、
配布先で調整したSVGはビルド出力の外に保持する。

`index.html` の直接起動用データも同梱する（file URLでの起動は未確認）。この場合はビルド時の設定で始まり、保存はSVGの
ダウンロードになる。続きは保存したSVGを読み込む。ファイルへの直接上書きは行わない。

### 検証

```sh
bun test scripts/brand/*.test.mjs
```

2Dの角度、SVGの往復、3Dの等角投影、質感設定、保存APIの競合防止を検証する。
描画・粒子と照明の操作・PNG出力は実ブラウザでも確認する。

## 2DのBoardエディタ

```sh
bun test scripts/brand/logo-model.test.mjs
node scripts/brand/build-editor.mjs
```

`output/brand/gfp-logo-editor.board.html` をVP BoardのHTMLとして表示する。
スライダーの変更はプレビューのみ。「SVGを書き出す」で表示したSVGをコピーして保存し、
「SVGを読み込む」で再開できる。Boardの更新・終了・lane切り替えをまたいで未保存の編集は保持しない。
正本への採用は、編集値を確認して `source.svg` に反映し、previewを再生成する。

VP本体のEditorには接続していない。この編集UIはPortalには依存しない。
Mac アプリは正本の 3D ロゴを文字なし・ベージュ背景・落ち影ありで書き出したアイコンを使う。
生成手順は [アイコン素材の README](../../apps/desktop/native/assets/icon-src/README.md) を参照。
