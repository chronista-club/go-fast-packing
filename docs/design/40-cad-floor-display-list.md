# 40. 平面図の表示リスト

> **Status**: Draft
> **Related**: spec 40、spec/design 16、設計記録
> **対象**: `crates/cad/cad-plan/src/{display_list,layout,render_types,svg,geometry}.rs`
> **描画先向けの入口**: `src/display_list/resolved.rs`、`apps/desktop/native/src/plan_view.rs`、設計記録

## 構成

```mermaid
flowchart LR
  P[Planと読み込み済み下図] --> L[layout: 参照解決と範囲]
  L --> D[display_list: 配置と表現]
  D --> S[svg: 数値書式と直列化]
  D --> G[geometry: 主形状を既存型へ写す]
```

`display_list::floor_display_list`が純粋な導出の入口。公開の`render_floor_with`と`floor_geometry`もこれを呼ぶ。
両方を必要とする呼出側は一度導出して、`svg::render_display_list(&list)`と`list.geometry()`を使える。
nativeの`plan_view`は階ごとに一度導出し、保存済みsheetとの照合にも同じ幾何を使う。従来の2つの公開入口を別々に呼べば2回導出する点は変わらない。

`layout.rs`は旧geometry内部の参照解決・範囲・帯の計算を保持する非公開モジュール。
表示リストの導出だけが呼び、`svg.rs`と`geometry.rs`は座標変換・帯・開口位置を計算しない。
壁と開口の多角形は主形状として一度だけ導き、SVGと幾何がそれを読む。
`render_types`が`UnderlayImage`と`RenderError`を持ち、`svg`の再公開で既存の公開パスを保つ。導出側はSVGへ依存しない。

## データ

`DisplayList`は階名、未丸めの`view_box`、公称`mm_per_px=10`、書体、`elements`と`commands`を持つ。
Serialize対応。文書の状態・履歴・検証結果の代わりにはしない。
現時点ではSerializeだけを持ち、Deserializeと画像bytesの転送表現は各描画先を作る単位で決める。

- `commands`の順が描画順。`BeginGroup` / `EndGroup`がstyleの継承範囲を示す。
  初期値は塗りblack・線なし・書体sans-serif。子の同じstyle属性は親を上書きする。
- `Draw`は層、元要素の添字、形状、明示したstyleを持つ。style配列の順はSVGの属性順を保存する。
- 層は背景、点、部屋、下図、通り芯、候補線、壁、開口、寸法、ラベル。
  ラベルは元の部屋や通り芯と同じgroup内に置く場合がある。層で再ソートしない。
- `Shape`は背景、非描画の点、線分、折れ線、多角形、円、円弧、文字、画像。
  円弧は始終点・半径・y下向きでの回転方向を持つ。現行の開き戸は小さい円弧。
- 文字はliteralと未丸め数値のrun。面積は小数2桁、寸法は従来の`round`後に整数、という書式をwriterで適用する。
  文字の配置とサイズは未丸め。面積ラベルの収まりを測るときだけ、従来の表記文字数を使う。
- 画像は配置・サイズと読み込み済みPNG bytes。導出中にファイルを読まず、base64化はSVG writerで行う。
- `elements`は任意の名前、種類別データ、主形状のcommand添字。
  点の文書座標、通り芯のat_mm、壁の種類/厚さ/from/to と芯の `axis`（SVG座標、未丸め）、開口の親壁/at/幅、部屋の用途を保持する。
  名前のない寸法は元の`floor.dims`のindex、候補線は各sketchを文書順に連結したindex、下図はPDF名と頁を持つ。
  図面内で同名があっても、別種類と表内の添字で区別する。検証・永続IDの契約は増やさない。
- 主形状は`Draw.source`から元要素へ戻れる。部屋名・面積、開口記号、通り芯バブルも同じ元要素を参照する。
  自動の通り芯スパン寸法・題・背景のような派生注釈は元要素参照を持たない。
- 厚さが正で、長さが1mm未満でない候補線（長さがNaNの場合も含む）は帯のpolygonが主形状。それ以外は線が主形状になる。SVGの`data-kind="sketch"`は帯の有無にかかわらず線に付く。

## 座標と線幅

図面mmでx右・y下。文書座標から`(x-min_x+2600, max_y-y+2600)`へ写す。
範囲は軸ごとに補い、片軸だけなら空の軸を0..1000mmとする。下図だけなら従来どおり頁の範囲を使う。
導出はf64のまま。viewBoxの整数化、形状の小数1桁、文字サイズの整数化はSVG writerの仕事。
既存幾何のadapterは既存契約のため同じ丸めを行うが、文書座標・寸法は丸めない。

`Length`は`DrawingMm(value)` / `PaperMm(value)` / `ScreenPx(value)`。
現在のstroke-width 10/12/18/25等は図面mmで、紙上のmmでも画面固定pxでもない。
SVGの公称1px=10mmでは10mmの線が1pxになるが、表示サイズを変えると一緒に拡縮する。
紙上の線幅には出図縮尺、画面pxにはカメラ/表示倍率の規約が必要なので、今回の導出はDrawingMmだけを作る。
型は他の2単位を直列化できるが、`render_display_list`は換算規約のない単位を`UnsupportedLengthUnit`として拒否する。
従来のSVGにCSSの`mm`/`px`をそのまま書き、viewBoxで意図せず拡縮させることはしない。
これらの単位を実際に使う見た目と描画先は後続の単位で実装する。

## バイト互換

`svg.rs`は形状ごとのタグと属性を書くだけ。`SvgMetadata`は既存SVGにあったdata-kind/name/opening/layerだけを出すための互換情報。
選択の正本はelements/sourceで、data属性がない通り芯や点にも参照がある。
空のgroup、groupの属性順、要素の属性順、色の綴り、丸め、改行を保持する。
`render_floor_with`が作るDrawingMmだけのリストは、既存RenderErrorの契約を変えず書ける。
新しい直接のwriter入口は長さの単位を検査してから同じwriterへ渡す。

`tests/fixtures/floor-svg/`は移行前の実装を実行して固定した出力。自動更新しない。
既存4fixture全階、斜め/小数/未解決/開口/寸法、下図と候補線、下図だけ、片軸、NaN候補線の計11出力を比較する。
表示リストへの移行時は既存`tests/geometry.rs`を無変更で通した。公開型の`bubble`とその幾何テストは、その後spec 16で追加した。表示リストの試験は決定性、serde、未丸め値、全選択要素の主形状、未解決項目後の元順序を確認する。

## 描画先向けの解決

`display_list::DisplayList::resolved_items(&self) -> Result<Vec<ResolvedItem<'_>>, ResolveError>`。
保持するcommandsを変えず、先頭からstyleのstackをたどる。形状と画像bytesは借用し、見た目だけを組み立てる。
`ResolvedItem`は`command_index`、`layer`、`source`、`shape: &Shape`、`style: ResolvedStyle`、`top_level_group: Option<usize>`を持つ。
`Shape::Point`は非描画なので省く。最上位BeginGroupは空でも0から数え、入れ子は親の番号を使う。
group外はNoneだが、背景と題はcommandsの順とcommand_indexで区別する。離れたNone同士をまとめて順序を変えない。
groupの不整合は`UnbalancedGroup`を返し、途中までの結果を成功として渡さない。

`ResolvedStyle`のフィールドと初期値:

| フィールド | 表現 / 初期値 |
|---|---|
| fill / stroke | `Option<[u8; 3]>`、sRGBの8bit RGB / black・線なし |
| fill_opacity | `f64` / 1 |
| stroke_width | `Length` / DrawingMm(1) |
| dash | `Vec<Length>` / 空（実線） |
| opacity | `f64` / 1 |
| font_size | `Option<Length>` / None |
| text_anchor_middle | `bool` / false |

Opacity以外は親の値を子へ引き継ぎ、同じ属性の最後の指定で上書きする。Noneの塗り/線や空の破線列も明示的な上書き。
Opacityは要素ごとの最後の指定（無指定なら1）を祖先の積に掛ける。不透明度は各要素で0..1へ制限し、非有限なら`InvalidOpacity`。
fill_opacityは継承・上書きで、祖先との積ではない。描画時の塗りalphaはfill_opacity×opacity、線と画像はopacityを使う。
これはSVGのgroup全体・要素全体を一度合成する規則の近似。重なる子のほか、一つの要素の塗りと線を別々に描く場合も、重なる所がSVGより濃くなりうる。現在の導出でOpacityを付けるのは下図の画像だけなので、この重なりによる差は生じない。
文字サイズは勝手に補わず、Textに至ってもNoneなら`MissingFontSize`。現在の導出はすべての文字にサイズを指定している。
解決済みのfont_sizeは丸めない値。SVG writerはfont-sizeを整数で書くため、最大0.5図面mmの差が出うる（細い部屋でfit_fontが返す265.625はSVGでは266）。
長さの単位は解決時に変換しない。現在はDrawingMmだけが導出され、他単位の実際の使用は後続。

色は3桁/6桁のhexとwhite/black（前後の空白、ASCII大小文字を許容）を読む。色の変換やガンマ補正をせず、sRGB bytesを渡す。
未対応のCSS表記は`UnsupportedColor`。Styleの文字列をそのまま保持してSVGへ出す経路には、この制限を持ち込まない。
`UnsupportedColor { command, value }`と`InvalidOpacity { command, value }`は、不正な属性を持つDrawまたはBeginGroupのcommand添字と値を返す。

`display_list::format_text_runs(&[TextRun]) -> String`が文字書式の唯一の入口。
リテラルはそのまま、Fixedは指定小数桁、Dimensionは`f64::round`の後に整数化。面積の末尾0や寸法0.5→1を保つ。
面積ラベルの収まりを測る文字列も、表示に使う同じrunsからこの関数で作る。
XMLエスケープは含めず、SVG writerが文字列全体へ一度適用する。別の描画先は未エスケープの文字列を使う。

## nativeでの再利用

`plan_view::derive_with_sheet_match`の階ループに`floor_display_list`を一か所だけ置く。
同じlistからgeometryを作り、保存済みsheetが使えるかを照合してから、必要な階だけSVG writerを呼ぶ。
gatherは読み終えたsheetへ、鮮度とviewBoxが合う場合だけ同じgeometryを複製して付ける。階の再導出はしない。
既存`derive_from_plan`の引数と戻り値は維持し、編集プレビューも同じ経路へ渡す。立体・UIの契約は変えない。

## 測定

`cargo run --release -p cad-plan --example bench_floor_display -- 100`。
100×100部屋、両軸の通り芯、外周壁4本。同じPlanを使い、3回warm-up後の15回の中央値をmsで出す。
解析と検証・画像化・UI・転送は測定外。戻り値の破棄は含む。導出、resolved_itemsの生成と全項目の走査、writer、再利用時の幾何、既存入口の全体を別々に測る。
旧経路との比較はPR #217で実施済み。テスト固定commit `07a1656`で同じexampleを使った結果はPR #217に記録している。描画先向けの入口を追加するPR #218では、解決済み項目の生成と走査の時間を測る。

## やってはいけない

- SVG断片を表示リストへ格納しない。別の描画先が同じ配置と表現を読める型にする。
- 図面mmを紙上mmと呼ばない。SVGのunitless値を画面固定pxと呼ばない。
- SVGとの一致だけで新しいGPU/PDF/PNG経路や実機表示が検証済みとしない。
- 互換テストを通すために固定SVGを書き換えない。
- 要素・commandの添字を保存IDとして使わない。
- 未対応の色を黒に置き換えない。groupの近似opacityを厳密なSVG合成と呼ばない。

## Status log

- 2026-11-15: 平面図の表示リストを導入。SVGと既存選択用幾何を共通の主形状から導く。GPU/アプリの配線は別工程。
- 2026-11-15: レビュー対応。NaN候補線の帯も旧出力と一致させ、寸法run・文書要素との対応を直接検査。入力/エラー型を描画先から分離。
- 2026-11-16: 解決済みの見た目と文字の共通入口を追加。nativeがSVG・幾何・保存図の照合で階ごとの導出を共用する。
