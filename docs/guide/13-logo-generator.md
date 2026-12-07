# 13. Logo Generatorで形・質感・光を調整する

> **Related**: design 13、[SVGの正本](../../assets/brand/source.svg)

GFPロゴのSSOTは `assets/brand/source.svg`。形・色・質感・照明・表記の変更はここへ保存する。
PNGや配布フォルダは正本から生成したコピーとして扱う。

## 起動

Node.js 22以降と、初回の依存導入にbunを使う。リポジトリのルートから実行する。

```sh
bun install --cwd scripts/brand
node scripts/brand/serve-studio.mjs
```

表示された `http://127.0.0.1:12093/` をブラウザで開く。同じURLをVP Boardにも表示できる。
GFPアプリやVPの起動は必須ではない。

## 調整と保存

1. 「形・色」で厚み・隙間・3面の色・表記を調整する。
2. 「質感」で粒子の強さ・細かさ・マットさ、「光」で主光と補助光を調整する。
3. ドラッグで回転、スクロールで拡大。「元の角度」で等角の視点へ戻す。
4. 「保存」で `assets/brand/source.svg` に反映する。

下書きは同じブラウザで復元できるが、正本への反映には「保存」を使う。
「保存値に戻す」は最後に読み込んだ、または保存した設定へ戻す。

「PNG 2048px」「透過PNG」は現在の見た目を `output/brand/logo-generator/exports/` に書き出す。
「編集用SVG」は設定を含むSVGをダウンロードする。「SVGを読み込む」で再開できる。
SVG単体の表示は2Dのシンボル。粒子・影・文字を含む画像にはPNGを使う。

## 別の場所で使う

```sh
node scripts/brand/build-studio.mjs
```

生成された `output/brand/logo-generator/` をフォルダごとコピーする。
コピー先で `node start.mjs` を実行する。依存のインストールは不要で、保存先は同梱の `source.svg`。
再ビルド時に生成フォルダのSVGは正本から置き換わるため、コピー先の編集を生成フォルダへ戻さない。

`index.html` の直接起動用データも同梱するが、file URLの直接起動は未確認。
この方式ではビルド時の設定で始まり、保存はSVGダウンロードになる。

## 困ったとき

- ポートが使用中: `GFP_LOGO_PORT=12094 node scripts/brand/serve-studio.mjs` で別ポートを使う。
- 正本が別の場所で更新された: まず「編集用SVG」で手元の編集を残し、ページを開き直す。
- 3Dを開始できない: 画面のエラーを確認し、WebGLを使用できるブラウザで開く。
- Boardでページが出ない: 起動したターミナルとローカルサーバーが動いているか確認する。

## 検証

```sh
bun test scripts/brand/*.test.mjs
```

幾何・SVG往復・3D投影・質感設定・保存競合を検証する。描画と操作は実ブラウザでも確認する。
