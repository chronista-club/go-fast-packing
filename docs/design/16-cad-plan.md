# 16. cad-plan — 点を共有する KDL 文書と MCP 8 tool

> **Status**: Draft
> **Related**: [spec 16](../spec/16-cad-plan.md)、[design 14](14-kdl-serialization.md)、[ARCHITECTURE](../ARCHITECTURE.md)
> **対象**: `crates/cad/cad-plan/src/{model,check,geom,text,svg,png,pdf,bridge,trace,axo,elev,qty,unfold,mcp}.rs`、`crates/cad/cad-plan/src/bin/gfp-plan.rs`、`crates/formats/cad-pdf/src/render.rs`（`page_geometry`）、`apps/desktop/native/src/echoes/{mcp_local,mcp_auth,codex_launch,codex_interactions}.rs`、`apps/desktop/native/src/plan_view.rs`、`apps/desktop/native/src/app/case_view.rs`、`apps/desktop/ui/src/apps/cad/{plan.ts,components/PlanPane.tsx}`

## Abstract

spec 16 を実装する。文書（KDL）が状態、サーバは状態を持たず毎回ファイルを読んで検証して書く。
Agent が書いたテキストをそのまま保存し、型から再生成しない。

## Architecture

```mermaid
flowchart LR
    A[Agent<br/>claude / codex] -- plan_write / plan_patch --> M[gfp-plan --mcp-stdio]
    M -- parse + check --> R[報告: 面積 / 違反 / 注意]
    M -- temp + rename --> F[(案件/GFP/plan.gfp)]
    M -- plan_render --> S[SVG / png]
    M -- plan_export --> C[cad-core Building] --> D[dxf / glb]
    A -- plan_trace --> M
    M -- extract_paths / detect_scale / detect_walls --> P[(案件/設計図/*.pdf)]
    P -- pdftoppm --> S
    R --> A
    S --> A
```

- **文書が状態**: `<案件>/GFP/plan.gfp`。同一性は記号（`EW-S` / `D1` / `LDK` / `X3/Y1`）。UUID は無い。
- **点の共有**: 通り芯の交点と名前付きの点だけが幾何のプリミティブ。壁は 2 点、部屋は点の輪（芯）、寸法は 2 点、開口は壁の上の距離。
- **検証は文書全体に毎回**: write / patch のたびに parse → check。違反があれば書かない。
- **テキストは書いたまま**: patch は文字列置換。club-kdl の writer（コメントと整形を保持しない）は使わない。
- **積算 MCP と同じ規律**: stdio、`GFP_CASE_DIR` の中だけ、temp + rename（[design 03](03-pdf-execution.md) / [ARCHITECTURE](../ARCHITECTURE.md) と同じ）。
- **下図は文書の一部、確定した要素とは別のノード**: 既存図面（PDF）の頁は `underlay`（配置）と `sketch`（未解釈の線）として
  階に入る。面積・外壁の輪・書き出しには入らない。Agent が頁の画像と候補線を見て `grid` / `wall` を書く（スレッドの原則
  「確定した要素と、未解釈の線・下図・推定結果を分けて保持する」）。

## Data Model（`gfp version=1`）

| ノード | 位置 | 属性 | 意味 |
|---|---|---|---|
| `gfp` | top | `version` | 文書の版。実装より新しければ触らない |
| `building "名"` | top | `use` `structure` | 建物。`grid` と `floor` を持つ |
| `grid { x "X1" 0; y "Y1" 0 }` | building | 位置 mm | 通り芯。交点 `"X1/Y1"` が点になる。階をまたいで共有 |
| `floor "1F"` | building | `level` `height` | 階（FL と階高、mm） |
| `point "P1"` | floor | `x` `y` | 通り芯に乗らない点だけ名前を付ける |
| `wall "W1"` | floor | `from` `to` `kind` `thickness` `height?` | 壁芯は from → to、厚さは芯から両側 t/2。kind は `exterior` / `partition` |
| `door "D1"` / `window "AW1"` | floor | `wall` `at` `width` `height` `sill?` `kind?` | `at` は壁の from からの距離で**開口の中心** |
| `room "LDK" { corners … }` | floor | `use`、corners は点の参照 | 芯の輪。面積は芯面積 = 床面積の内訳 |
| `dim` | floor | `from` `to` `offset?` | 任意の寸法線（表示のみ）。通り芯のスパン寸法は描画が自動で付ける |
| `underlay "設計図/01 建築図.pdf"` | floor（1 つ） | `page` `mm-per-pt` `origin-x` `origin-y` | 下図。案件フォルダからの相対パスの PDF と頁（1 始まり）。頁の表示座標（pt、`/Rotate` 適用後、左下原点）を `mm = (pt − origin) × mm-per-pt` で文書に写す |
| `sketch { line x1 y1 x2 y2 thickness? }` | floor（複数可） | `source?` `page?` | 未解釈の線（`plan_trace` が入れる壁候補、mm）。面積・輪・書き出しに入らない |
| `elevation "和室"` | floor（複数可） | `height?`（天井高、省略時は階高）`source?` `room?` | 展開図。部屋の内側から見た壁の面を並べる。平面（点・壁）とは別に持つ。`room` は平面から起こした部屋（`plan_unfold` が書く。天井・床の面積をその部屋の内法から出し、幅のずれを注意にする） |
| `finish "壁" "クロス張替"` | elevation | 部位（壁 / 天井 / 床 / 廻り縁 / 幅木）、仕様? | 工事の範囲。書いた部位だけが数量の行になる。メモに無ければ書かない（利用者に聞く） |
| `face "東"` | elevation | `width?` `height?`、子 `chain` | 面。`chain #null 830 170 990 70` は左からの寸法の列（`#null` = 未記入、全幅との差引）。全幅が無ければ列の合計 |
| `opening` / `column` / `band` / `line` / `note` | face | `span`（区間、1 始まり）`height?` `sill?` `kind?` `keep?` / `span` / `depth` / `tick` か `span` + `y` / `span?` `y?` `check?`、`guess?` | 開口・柱（床から天井）・帯（天井から）・メモの線（境の縦線か区間の横線）・書き込み。`guess="span height sill"` は書いていない値（仮置き）。開口の `height` を省くと上の帯の下端まで（差引）、`keep` は建具の扱い（`#true` そのまま / `#false` 交換・新設 / 無し = 未確認）。開口・柱の名前は面の中で一意 |

長さは `Mm`、単位を持たない数（pt や比）は `Num`（`model.rs`、同じ macro）。club-kdl 0.14 の `f64` は小数リテラルしか
受けないので、整数も小数も受ける newtype を置いて文書側に `.0` を強いない。

## Implementation

- `model.rs`: 型。club-kdl の derive（`#[kdl(document)]` / `children` / `child, unwrap_args` / `property(rename = "use")`）。
- `check.rs`: 参照解決 → 不変条件 → 報告。止める違反（`errors`）と注意（`warnings`）を分ける。
  - 違反: 参照未解決、記号の重複（壁 / 開口 / 部屋 / 点 / 通り芯 / 階）、thickness ≤ 0、from = to、
    開口の `at ± width/2` が壁長の外、同じ壁の開口の重なり、開口の上端が壁高超え、部屋の corners < 3、
    自己交差、面積 0。
  - 注意: 部屋の辺の下に壁が無い（辺の一部だけ壁があるときは「一部しかない (NN%)」と割合で言う。複数の壁の和で見る）、
    外壁が閉じていない、外壁が無い、Σ部屋 と床面積の差（0.01 ㎡ かつ 0.1% 超）、
    壁の端が他の壁の開口の中に当たる（T 字の取り合いが窓やドアに来る。実機で Codex は自分で窓をずらしたが、気づかない時の保険）。
  - 床面積に入れない用途（`counts_as_floor_area`、`use` が balcony / veranda / terrace / deck / porch / void と和名）は
    部屋として面積を出すが Σ部屋 に足さない（`RoomReport.floor_area = false`）。実案件の 2 階のバルコニー 29.8 ㎡ で要った。
  - 床面積 = 外壁（`kind="exterior"`）の閉じた輪の面積。頂点は座標で同一視（名前付きの点が交点と重なっても繋がる）。
    複数の輪は合計（中庭の引き算は未対応）。部屋同士の重なりは直接は見ず、Σ部屋 の超過で気づく。
- `geom.rs`: 符号付き面積、線分の交差、同一直線上の区間、区間の和集合。許容は 1 mm。
- `edit/mod.rs`: `Command`（MovePoint / MoveGrid / SetOpening / SetWall / AddOpening / RemoveOpening / AddWall / RemoveWall / SplitRoom）、
  `EditError` と純関数 `apply` / `apply_with_summary`、入力検査・属性更新。
  `edit/opening.rs` は `add_opening` / `remove_opening`、`edit/wall.rs` は `add_wall` / `remove_wall` を扱う。
  `edit/room.rs` は `split_room` の輪郭分割・局所編集・必要な壁の追加を扱う。
  `edit/point.rs` は `NewPoint {name,x,y}` の候補配列を既存参照または新設点へ解決する。
  AddWall / SplitRoom の `points: Vec<NewPoint>` は serde の default と空配列省略で既存JSONを維持する。
  候補の有限座標・非空名・一意名・端点からの参照・既存参照名との衝突を先に検査する。
  仮名に `/` は使わない。二つの候補が同位置なら拒否し、候補以外の参照は追加前の文書で確認する。
  候補ごとに階の点→grid交点を文書順で探す。`resolve_point` で曖昧な名前・不正座標を拒否し、
  一致には `same_pt` を使う。座標は丸めず、再利用時は既存点を移動しない。
  新設点は `choose_name_reserved` で文書全体の既存名と同操作の明示指定名を避けて採番する。
  最後の point の後ろ、無ければ最後の要素の後ろ、空なら階ブロック内へ局所挿入する。
  候補の配列順に処理して挿入ごとにspanを取り直す。確定名の置換対象は元のfrom/toで判定する。
  仮参照を確定名へ置換し、pointsを空にした `Command` を `apply_with_summary` へ一度だけ再投入する。
  既存の壁・部屋の検査を共用し、最終 `AppliedEdit` にだけ新設点名の見出しを添える。
  途中の本文は保存しないため、後段の失敗で点が残らない。`Command::summary()` では候補の仮名を明示する。
  `edit/node.rs` は一意な階の選択・点参照の解決・採番・引用、`edit/text.rs` は行頭・行末とノードの局所挿入・削除を共用する。
  コマンドを網羅する match から直接振り分け、開口追加・削除に到達不能な分岐を持ち込まない。
  CRLF・CR・LF は共通の判定で長い区切りから照合し、既存の改行と末尾改行なしを保つ。
  編集の対象はKDL構文木でbuilding→gridまたはfloor→要素の順に一意に選ぶ。原文保持のできる
  `kdl`（workspace既存の6系）をcad-planでも使う。club-kdl 0.17のeditは既存値の置換のみで
  省略属性を追加できないため。文書型のparse/validateは引き続きclub-kdlである。
  整形を消さずvalue_reprのみを置換し、追加属性は既存属性の後ろに単一空白で足す。
  ASTの無編集round-tripが原文と一致しなければエラーで停止する。型から全文を再生成しない。
  入力値は有限、width/thicknessは正、壁kindはexterior/partition。部分指定の同値は触らず、
  全項目が同値ならNoChange。入力のf64を最短往復表記で出し、i128範囲外は指数表記にする。
  対象や入力のエラーと文書の構文/版のエラーを分ける。validate・保存I/Oは呼出側に残す。
  開口の追加・削除は構文木で対象と位置を解決し、元本文のバイト範囲にだけ挿入・削除を施す。
  名前は文書の構文木を辿って採番する（コメント化したノードは含めない）。追加行は直前の
  開口/壁のインデント・改行に揃え、セミコロンで並ぶ文書では同じ並びへ追加する。
  名前と壁参照は引用・エスケープしてKDLとして書く。削除では周囲と末尾のコメントを残し、
  消したノードの区切りだけを除く。文書全体の再整形や正規表現による名前の選択をしない。
  行の途中のノードを削除するときは、その行の改行を残す。セミコロン後に空白・注記だけで
  行が終わる文書では新しい行へ足す。行内への追加は元の終端の前に `; 新ノード` を挿入し、
  削除では直前の `; ` と対で除くことで、追加前の空白・終端をそのまま戻す。
  壁の追加は新設候補を点参照へ解決してから構文木上で処理する。`check::Points` と同じく `/` を含む参照は通り芯交点、
  それ以外は指定階の点。後勝ちで曖昧な定義を採用せず `unique` で拒否し、座標の型・有限性を確認する。
  `hypot` で非有限長を調べ、同じ参照と `geom::same_pt` で同位置の端点、同じ階の既存壁と一致する両端座標（順不同）を拒否する。
  端点同士・既存壁との比較はいずれも検証と同じ距離 0.001 mm 未満の許容差を使う。
  部分重複や文書全体の検証はこの入口へ持ち込まない。壁の追加先は最後の壁→最後の点→最後の要素。
  空の階ブロックでは閉じ括弧の行を保ち、新しい行（行内ならセミコロン終端）を挿入する。
  壁の削除では同じ階の `wall` 参照が一致する開口を集め、名前を文書順で見出しに残す。
  削除対象を後ろから一つずつ再解析して消す。行内の隣接ノードは区切りを共有するため、元の範囲をまとめて削除しない。
  部屋の分割では角を優先して端点を照合し、辺へは線分上の投影点との `same_pt` で照合する。
  既存の `geom::on_segment` は 1 mm 許容なので、この輪郭判定には使わない。
  既存角に一致した端点は角の参照を保持し、辺上の端点だけを元の巡回順に挿す。
  二点で輪を二つの連続した弧へ切り、`is_simple_polygon` と符号付き面積で両方を検査する。
  元と逆符号の輪は外を通る切断線なので拒否する。交差・途中の境界への接触は単純性で拒否する。
  元の輪自体の不正は `corners` のエラー、分割後の輪の不正は「分割線が部屋の輪郭を横切るか、角・辺に重なる」
  という `from/to` のエラーに分ける。画面に表示する理由から、直す対象を取り違えないようにする。
  元の先頭角を含む弧を元の部屋に戻す。先頭角が切断端点なら、先頭から元の順で辿る弧を残す。
  分割線は両輪で逆向きなので面積に相殺される。辺への投影は照合専用で、既存点を移動しない。
  許容差内の辺上点が厳密には辺からずれていれば、差し込んだ実座標の分だけ微小な面積差を持つ。
  `corners` は元の entry の書式を使って値を置換し、減った entry のコメント・空白を終端の前へ残す。
  新しい部屋には名前・用途と新しい輪だけを入れ、元の注記を複製しない。子ブロックにも明示的な書式を
  設け、KDL writer の既定 LF が CRLF の文書へ混ざるのを防ぐ。
  本文を再解析して更新後の span で元の部屋の後ろへ挿し、必要なら `wall::add_wall` を続けて呼ぶ。
  `wall::has_wall` は `AddWall` の重複拒否と `SplitRoom` の既存壁再利用で共用する。
  保存は呼ばず、一つの `AppliedEdit` を返す。部屋の途中だけが履歴へ積まれる経路を作らない。
  `apply_with_summary(text, &Command) -> Result<AppliedEdit, EditError>` の `text: String` と
  `summary() -> &str`、`added() -> Option<&str>` は同じ編集結果。`added` は新設壁・開口の確定名、部屋分割では新部屋名を保持し、
  削除と属性更新では `None`。従来の `apply` はこの本文を返すラッパー。
  `Command::summary` だけで自動採番した名前や削除した種類を履歴に残そうとしない。
- `store.rs`: `version_of` / `update` / `undo` / `redo` / `history`。本文のsha256と保存I/Oをここに集める。
  `<stem>.history/lock`をstdのFile lockで排他し、currentの読取→expected→fの編集・検証→保存を一単位にする。
  `update_with_change(doc, expected, f)` は排他・期待版照合後に `f(&str) -> Result<(String, Change), E>`
  を一度だけ呼ぶ。新設開口の確定名を含む見出しも本文と同じ版から作れる。従来の `update` は
  固定の `Change` をこの入口へ渡すラッパーで、保存手順・失敗時不変は共通。
  dropで明示unlockし、子プロセスの継承fdに排他を残さない。読取は既存lockだけを共有取得し、新設しない。
  `.history`配下の編集を大小文字非依存で拒否する（macOSのcanonicalizeは別表記の大文字を残す）。
  snapshotはNamedTempFileを書き終えsync_allしてからpersist_noclobber。既存ならhash一致を確認し、上書きしない。
  文書/索引は同じ親のtempをsync_allしてからpersistし、Unixでは親dirもsyncする。既存ファイルのpermissionsは保つ。
  公開順はsnapshot→文書→索引。途中停止で索引に無い現在の本文は次の書き込み時にExternalへ積み、
  orphan snapshotだけでは履歴を増やさない。f失敗/Conflictは版を公開しない（排他用dir/lockは残る）。
  索引はclub-kdlのASTで厳密に読む/書く。rootは`gfp-plan-history version=1 head=...`、子entryは
  `id`/`at-ms`/`actor`/`label`/`version`。未知・重複・欠落の項目、head範囲外、非v7/重複id、
  不正なsnapshot hash書式を拒否する。`read_index`は索引だけを読み、毎turnのgatherで呼ぶ`history`は
  snapshotを開かず、現在本文のhashとheadを比較してexternal_changeを返す。履歴段数分の本文読取・hash計算はしない。
  `read_verified_index`を使うupdate/undo/redoは全参照snapshotを照合し、欠落・改変・symlinkで停止する。
  snapshotの破損検出は「履歴閲覧時」から「更新・復元時」へ移る。採用履歴から推測復旧しない。
  現在の文書自体が欠落した場合も更新を止める。
  新規文書だけは空文字をfに渡す。既存文書の初回はActor::External・見出し「履歴を取り始める前の文書」で先に記録する。
  `capture_current`は履歴があれば「外部で変更された文書」を使う。既存entryのlabel（旧`baseline`を含む）は変更しない。
  undo/redoが外部変更を拾うとExternalを追加してredo枝を外す。移動先なしなら索引だけを公開しNoUndo/NoRedo。
  一般のundo/redoはentryを増やさず、図面のvalidateを再実行せず、headと本文だけを戻す。
  SHA256にはsha2、完成候補の公開/後始末にはtempfile（dev依存から移動）を使う。共にworkspaceの既存解決版。
  ローカルの協調writer同士を排他する。lockを無視する外部writerとの同時競合やクラウドの複数PC同期は保証しない。
  Windows実機と電源断時の永続性は別途確認する。
  `mcp::validate_and_write`はstore::updateのf内で編集とvalidateを行う。patch/trace/unfoldも文書読取をlockの外で行わない。
  traceのPDF抽出は文書と独立なので排他の前、階の照合と挿入は排他の中。tool応答の既存キーは維持する。
  派生SVG/png/PDF等は従来の出力経路で、文書履歴には積まない。
  nativeの`plan_view::gather`はGFP直下の通常ファイルのみを列挙し、sourcesの再帰scanは案件直下GFPを全除外する。
  estimate側のcase_sourcesもGFP配下を資料参照対象から除くため、historyは図面/資料台帳へ混ざらない。
- `text.rs`: `patch(text, edits)`。各 `before` がちょうど 1 箇所。どれか外れたら何も変えない。
  `insert_trace(text, floor, block)` は `floor "1F" …` の行を探し（`floor_block`: `{` は文字列とコメントの外で探す。子の無い
  `{ }` 無しの floor には行末のコメントの手前に ` {` を、次の行に `}` を足す — 骨だけの文書で止まっていた。`{` の後ろの行末
  コメントは floor の行に残す）、その階の既存 `underlay` / `sketch` を外して直下に入れる（字下げは既存の子に合わせる。括弧は
  文字列とコメントを飛ばして数える）。他の子とコメントはそのまま。`insert_elevation` も同じ `floor_block` を使う。
- `trace.rs`: `trace_pdf(pdf, page, opts)` — cad-pdf の `extract_paths` → 座標を**表示の向き**に写す
  （`to_displayed`: pdf_oxide は回転前の MediaBox 座標、pdftoppm は `/Rotate` 適用後。頁の寸法と回転は
  cad-pdf の `page_geometry`（pdfinfo）から）→ `region`（左上原点の比率）で絞る → 頁の文字を読む（`page_words`、pt のまま）→
  縮尺は `scale` を渡されればそれ、無ければ `scale_from_dimensions`（寸法の列: 同じ行で隣り合う寸法文字の中心の間隔は 2 つの値の
  平均に当たる。隣どうしの比のうち一番多くが ±1.5% でそろう値の平均、3 組以上。標準の縮尺に 0.5% 以内なら寄せる）、それも
  無ければ cad-pdf `detect_scale`（同じ値の寸法文字が等間隔に並ぶ前提 — 青葉邸 2F は窓の 1,650 が離れて 3 つ並び 1:12.3 を
  返した。寄せるのは同じ）、どれも無ければ `scale`（"1:100" / "1/50" / "100"、`parse_scale`）を求めてエラー →
  `detect_walls`（平行線ペア）→ 同一直線上（1° 以内・ずれ 30 mm 以内）で隙間 300 mm 以内の候補を 1 本に繋ぐ
  （`merge_collinear`。開口で切れた断片は隙間が大きいので残る）→ 300 mm 未満を捨て、長い順に 400 本まで →
  **原点 = `origin_pt`（呼び手が渡した表示座標 pt）か候補の bbox の左下**（候補の座標が (0, 0) から始まり、そのまま
  通り芯に写せる）→ `format_block` で `underlay` + `sketch` のテキスト。
  **寸法文字**: cad-pdf `table::extract_words`（poppler `pdftotext -bbox`、表示の向き・左上原点）で頁の文字を読み（縮尺を
  決める前）、縮尺と原点が決まってから中心を同じ原点基準の mm に写して（`place_texts`）`texts`（数字が先、縦書きの印、300 件まで）で返す。寸法のチェーン（995 / 1,650 / 995 …）の
  各文字は区間の中点に置かれるので、通り芯と開口の位置がそこから exact に出る。候補線より確実な入力。文字を拾う範囲は
  `region` より `text_margin`（頁の 12%）広く取る（チェーンは図の外にある。図枠の線を外すための `region` では落ちる）。
  文書には入れない（結果だけ。文書は小さく保つ）。
  **寸法の列**（REQ-PLAN-017）: `dimension_chains` が数字の文字を行に分け（列の位置が 2 pt 以内）、となりの中心の間隔と 2 つの値の
  平均の差が 2.5 pt（か値の 2%）以内の間をつなぐ。刻みは値の累計に、ずれの平均（5 mm に丸め）を足す — 1 つの文字の位置に
  頼らず、値は exact。`grid_candidate` は軸ごとに広い列（一番広い列の半分以上）の両端（北と南 / 西と東）を取り、刻みを 5 mm で
  まとめる。日本の平面図は外から 全体 → 通り芯 → 開口の端 の順に書くので、全体（1 つの数字）は列にならず、外側の列が通り芯。
  実案件の 1F で 4 辺とも刻みが 0 から始まり（原点を芯に合わせた後）、2F では北と南がそろって 50 から始まった — 原点のずれに
  気づく材料なので `notes` で言う。外側の刻みが 1,000 mm 以上から始まるのは芯のずれではなく、頁のほかの図や図枠の線が候補に
  入って原点（候補の左下）が建物の外に落ちた時（2F を範囲なしで取り込むと y が 2,715 から）— `region` で絞るよう言う。
  報告に縮尺の決め方（`scale_from`: 指定 / 寸法の列 / 線と寸法文字の推定）、寸法の列の mm/pt とそろった組の数、cad-pdf の推定
  mm/pt、頁にある縮尺らしい文字（"1/50"）、線の総数、候補の数と広がり、文字を読めなかった理由を付ける。
- 報告は記号名で返す。club-kdl のツリーは位置を持たないので、行・列が付くのは構文エラーだけ。
- `geometry.rs`: `floor_geometry(plan, floor) -> Result<FloorGeometry, RenderError>` は選択用のSerialize型を返す純関数。
  `view_box: [f64;4]`、`origin: [f64;2]`、`points[{name,x,y,doc_x,doc_y}]`（階の明示点のみ）、`grid{x:[{name,x,at_mm,line,bubble?}],y:[{name,y,at_mm,line,bubble?}]}`、
  `walls[{name,kind,thickness_mm,from,to,polygon}]`、`openings[{name,kind,wall,at_mm,width_mm,polygon}]`、
  `rooms[{name,use,polygon}]`。壁kindはexterior/partition、開口kindはdoor/window（開き方ではない）、useはstring/null。
  壁from/toは原文の点参照名。開口at_mmは壁fromから開口中心まで。壁・開口のpolygonは4点、部屋は芯の輪。
  開口の最初の辺（polygon[0] → polygon[1]）は壁のfrom → toの向き（SVG座標）。画面はこの辺から壁に沿った移動方向を得る。
  文書由来の寸法は原文値を保つ。点・線・多角形のSVG座標は小数1桁、viewBoxと通り芯の円の半径は整数に丸める。名前は未エスケープの原文で返す。
  点のdoc_x/doc_yは文書のmm値（y上向き）を丸めず返し、TS側で描画座標から逆算しない。
  `DisplayList.origin` は描画で使う Frame から `[min_x - MARGIN, max_y + MARGIN]` として導き、
  `FloorGeometry.origin` へ丸めずコピーする。SVG座標から文書座標は `[origin[0]+x, origin[1]-y]`。
  空の軸の既定範囲や下図だけの範囲も同じ Frame に集約し、TS に範囲計算を複製させない。SVG writer は変更しない。
  通り芯のat_mmも原文の位置を丸めず返す。lineはSVG座標の始点・終点`[[x1,y1],[x2,y2]]`で、バブルは含まない。
  bubbleは`Option<GridBubbleGeometry>`（中身は`{ center: [f64;2], radius: f64 }`）。表示リストのCircleをDraw.sourceの要素添字で線分と結び、中心は小数1桁、半径は整数に丸める（どちらもSVGと同じ）。
  円は一度の命令走査で要素添字ごとに控える。円の配置順や名前では結ばず、geometry側に描画定数を写さない。
  導出した通り芯は必ず線と円を持つ。対応する円がない表示リストでも通り芯の位置と線分は残し、bubbleだけNoneにする。JSONでは`skip_serializing_if = "Option::is_none"`で鍵を省く。同じsourceの円が複数なら最初を使う。
  `Frame::grid_x_line/grid_y_line`が描画と返却線分を共有する。x軸は上から下、y軸は左から右。
  線の範囲はMARGIN-1300からheight/width-MARGIN+700まで。幾何APIでは小数1桁、描画は従来どおり出力時に丸める。
  配置と表現は`display_list::floor_display_list`へ導く（design 40）。非公開の`layout::resolve_floor`と`Frame`が参照解決・範囲・余白・y反転を担い、表示リスト内では丸めない。
  x/yの範囲は軸ごとに空を判定して0..1000mmで補う。xのみの通り芯でyの±∞を残したり、yのみの実範囲を上書きしたりしない。
  `svg.rs`は表示リストを書き、`geometry.rs`はその主形状を既存型へ写し、通り芯は円も読む。多角形を二重計算しない。
  `ElementData::Wall.axis` は解決済みの壁の始点・終点を SVG 座標へ写した未丸めの線分。
  `WallGeometry.axis` へ写すときだけ、通り芯の `line` と同じ `rounded` を通す。丸めた多角形から芯を逆算しない。
  未解決の壁/部屋と親壁のない開口を省き、階が無ければNoSuchFloor。エラーや重複名の検証は従来のcheckへ委ね、名前を永続IDとはみなさない。
  sketchは返却しないが範囲には含む。下図画像なしのrender_floorに対応し、画像だけで広がる範囲はAPIに持ち込まない。
  保存済みSVGとの鮮度・同一性は保証しないため、native/UI側は同じ文書と描画条件の図に重ねる（接続は別工程）。
- `svg.rs` / `png.rs`: 平面図。mm のまま viewBox に載せ（1 px = 10 mm）、北を上にする。壁は芯 ± t/2 の帯、
  開口は切欠き（開き戸は吊元 from 側の弧、引き戸（`kind` に sliding / pocket / 引）は半分ずつ 2 枚の板を壁の両側に
  ずらした引違いの記号、窓は二重線。`data-opening="swing|sliding"`）、部屋は名前と芯面積（題の「部屋合計」は床面積に
  入る部屋だけ）、通り芯は破線とバブルとスパン寸法（自動）。要素に `data-kind` / `data-name` を付ける。png は resvg で
  システムフォント、2 倍。
  下図: `render_floor_with(plan, floor, Some(&UnderlayImage))` が頁の png を data URI の `<image>`（opacity 0.5）で
  敷く — SVG 1 枚で完結させる（図面パネルは `<img>` の data URL で描くので外部参照は解決されない）。
  候補線は青の細線 + 厚さの薄い帯（`data-kind="sketch"`）。描く順は 部屋の塗り → 下図 → 通り芯 → 候補線 → 壁。
  範囲は候補線も含め、下図しか無ければ頁の全体。画像の置き場は `(pt − origin) × mm-per-pt`（左端 pt 0、上端 pt 頁高、
  pt は px × 72 / dpi）。
- `axo.rs`: 建物の立体（アクソメ、REQ-PLAN-012）。`floors_up_to(plan, top)` で `level` が `top` 以下の階を積み、
  `wall_boxes` が壁を芯 ± 厚さ/2 の箱にする（開口で切り、窓の下は腰壁、開口の上は垂れ壁。壁の端が他の壁の芯に乗る所は
  厚さの半分だけ伸ばして隅を埋める）。部屋は床の面（`level` + 2 mm、耳を切って三角形に）。平行投影のカメラは方角
  （南東が既定）から仰角 30° で見下ろす。隠れ面は自前の z バッファ（`rasterize`、2 倍で描いて縮める）で、重なった箱・
  斜めの壁・張り出しも破綻しない。輪郭は、面の番号が変わり、法線が違うか奥行きが画素の 12 倍を超えて跳ぶ所に引く
  （同じ平面に並ぶ箱の継ぎ目には引かない）。部屋名は一番上の階だけで、床の見えている画素の重心に置き、見えている所が
  小さい部屋（壁の陰）には付けない。吹抜は床を作らないため立体には部屋名も付けず、名前は平面図に残す。
  床の除外は `check.rs` の `VOID_USES` / `is_void_use` を bridge・静止画・操作用形状で共有し、Σ部屋の不算入判定にも含める。
  出力は png を data URI で埋めた SVG（単位は仕上がりの半分 → `render_png` の 2 倍で
  画素が 1:1）。`plan_render` は `view="axo"` のとき `GFP/<文書名>-3D` に書くので、図面パネル（`plan_view::gather`）は
  「3D」のタブとして出す。SVG の `metadata#gfp-orbit-scene` に version 1 の JSON を UTF-8/base64 で格納し、GUI で
  見回す形状も同じファイルで運ぶ（metadata経由では別ファイル不要）。`units=mm`、`building`、`top`、`from` と、
  各 mesh の `kind` / `floor` / `name` / RGB 色 / 三角形の頂点列を持つ。静止画と同じ `wall_boxes` / 床の三角形分割を使い、
  壁の箱は裏面・底面も含む6面を出す。名前は base64 の内側に閉じ、XML を壊さない。
  公開API `orbit_scene(&Plan, Option<&str>, ViewFrom) -> Result<OrbitScene, RenderError>` でも同じデータを返し、
  nativeが検証で得たPlanから配信できる。`OrbitScene` / `OrbitFloor` / `OrbitMesh` / `OrbitOpening` はDebug・Clone・Serialize。
  追加キーは `floors[{name,level,height}]` と `openings[{floor,name,wall,kind,vertices}]`（kindはdoor/window）。
  `meshes`のkindは従来のwall/floor、色・名前・三角形列は保持し、未知キーを無視するversion 1 readerに対応する。
  非公開の`wall_parts`が壁片と開口箱を同じループで解く。壁端（接合部の半厚延長を含む）への切詰めと、
  開口始端順の走査で先行開口が消費した幅を共有し、当たり箱のzは床から壁上端までに制限する。
  重なる開口も既存描画の扱いを保つため、後続の箱は未消費幅だけになる（重複開口の是正はcheck側）。
  `box_vertices`で壁/開口の6面36頂点を同じ順序にする。`top=None`はlevel最大の階、階なしはNoSuchFloor。
  非有限のlevel/階高・出力頂点はNonFiniteGeometryで拒否し、render_axoも描画前に同じAPIを通す。
  これは保存・検証のAPIではなく、保存済みSVGの鮮度確認もしない。native/UI接続と実画面の選択確認は別工程。
- `orbit.ts` / `OrbitPane.tsx`: Three.js と OrbitControls をアプリに同梱する。外部配信や通信を要しない。
  SVG は inert な DOMParser で metadata だけを読む。版・単位・有限座標・三角形・RGB・サイズ上限を検証してから GPU に渡し、
  SVG 本文は DOM に挿入しない。mm の `(東, 北, 上)` を m の `(東, 上, 南)` へ写す。平行投影で仰角30度から始め、
  全体を包む球が縦横どちらにも収まる倍率にする。回転・ズーム・移動はビューだけの状態で、同じ内容の通知では保持する。
  描画は操作・サイズ変更時だけ。形状更新・タブ/案件の切り替えでは controls、ResizeObserver、RAF、GPU の形状・材質・renderer を解放する。
  旧図面・不正な metadata・WebGL 作成失敗・context loss は静止画へ戻す。「静止画」で従来の題・部屋名付き描画も見られる。
  PDF の余白・縮尺は現場フィードバック待ちで、この段では変えない。
- `elev.rs`: 展開図（実測メモから清書、REQ-PLAN-013）。`analyze` が面ごとに幅と区間を決め（`resolve`: 未記入 1 つは
  全幅との差引、全幅が無ければ列の合計、列が無ければ全幅 1 区間）、区間に乗る開口・柱・書き込みを検証し、面の横に書く
  要確認（短い文）を作る。開口の位置と高さは `OpeningGeom` に 1 度だけ解く（`height` が無ければ面の一番深い帯の下端
  まで、差引の式を持つ）— 検証・面積・描画・数量が同じ値を使う。向かい合う面（名前が東西・南北）の幅の差は注意にし、図では両方の面の横に、報告の
  `to_confirm` には `"東・西: …"` で 1 回だけ出す。開口・柱の名前の重複は違反（要確認の「窓の腰高」がどの窓か分からなくなる）。`check_floor` が
  `FloorReport.elevations`（面の幅・区間・壁の面積・`to_confirm`）を返し、`render_elevation` が A3 横（mm、面を 2 列 × 2 段以上）
  に描く: 列の数は 2〜4 から縮尺が一番大きくなるもの（同じなら少ない方。面の多い部屋は幅の狭い面が多いので列を増やすと
  段が減る。平面から起こしたホール 10 面は 2 列だと 1:117 だった）、縮尺は 1:20 / 25 / 30 / 40 / 50 / 60 / 80 / 100 / 150 / 200 から
  全ての面が収まる最小の分母、測った値だけ寸法にし、仮置きは
  琥珀の破線、差引は (数値)、区間が狭ければ寸法の文字を 1 段下げる。区間の書き込みは区間の幅（狭ければ 24 mm）で折り返し、
  `y` が無ければ区間の下の方から上へ積む。書体は和文のある書体を先に並べる（`sans-serif` だけだと
  resvg が字ごとに別の書体へ落ち、等幅が混じる）。横の一覧は半角の語（`2,950`）を切らずに折り返す。`plan_render` の
  `view="elev"` は 1 室 1 枚を `GFP/<文書名>-展開-<室名>` に書き、`to_confirm` を返す（図面パネルは GUI の変更なしでタブにし、
  表示だけ `sheetLabel` で「室名 展開図」にする）。室名は `elevation_label`: 同じ名前の展開図が別の階にもあれば `<階> <室名>`
  （1F と 2F の WC が同じファイルに描かれ、後の階が前の階を消していた）。階を付けた時は、前に階なしの名前で描いた図
  （どの階のものか分からない）を消す。タブは「2F WC 展開図」（`sheetLabel` は変えない）、図の題も同じ呼び名。
- `qty.rs`: 展開図から積算の明細行に渡す数量（REQ-PLAN-014）。`elev::analyze` の幅と区間・開口の解をそのまま使い、部屋ごとに
  壁（面の総 − 開口 − 柱の見付）・天井と床（`room` があれば平面の部屋の内法の輪の面積。無ければ南・北の面の幅の平均 × 東・西の
  面の幅の平均、矩形とみなす）・廻り縁（周長）・
  幅木（周長 − 腰高 0 の開口）のうち `finish` に書いた部位と、建具（`keep=#false` の開口を `kind` か名前 × 内法の寸法で
  まとめた箇所）を出す。未指定部位と扱い未記入の建具は行にせず、範囲・仕様・建具の扱いを `Quantities.to_confirm` で聞く。
  部位指定あり・仕様未記入は「仕様未記入」の行と問いを返す（`plan_quantities` は
  これを展開図の要確認の前に並べる）。数量に効く推定だけを理由にする
  （開口の幅が差引の区間・位置や高さの仮置き・帯からの差引の高さ・列の合計の全幅・向かい合う面の幅の差。腰高の仮置きは幅木だけに効く）。
  式 `basis` の数は数量と同じ丸め（`round2`）で書く — `{:.2}` は偶数丸めで、10.645 が式 10.64・数量 10.65 にずれた。
  行の名前と問いの部屋は `elev::elevation_label`（別の階にも同じ名前があれば「2F WC」）。
  `scope_for_elevation(plan, floor, elev, analysis)` が範囲・仕様・建具の問いの正本。既存 `elev::analyze` の解を受け、
  `QuantityScopeReport` の `finishes`（5部位のpart/specified/spec）・`openings`（face/ordinal/name/span/keep）・`to_confirm` を返す。
  数量の実数は含めず、`quantities` はこの記入状況と問いを使って既存の数量行を出す。
  `check` は文書全体とroom参照の検証後、errorsが空の場合だけ同じ関数で `ElevationReport.quantity_scope` を埋める。
  エラー時は全配列が空の既定値。`ElevationReport.room` はモデルの参照をそのまま写し、未紐付けもnullで明示する。
  報告の追加だけなのでKDL保存型・版は変えない。`ordinal` は面ごとの1始まり記入順で、名前なしの開口も落とさない。
  `plan_quantities` は検証に通った文書だけ。応答の問いは範囲の問い→既存の寸法の問いの順で一度ずつ並べる。
  積算へは `hint` に従って対象を照合する。`AddItem` 成功のitem_idを保持し、既存対象は完全item_idで `UpdateItem` する。
  名前だけの対象選択・応答不明時のAddItem再送はしない。costing導入案では旧経路による金額に関わる項目の変更と行の追加が拒否されるので利用者に確認する。
  basis/assumptionsはnoteの原文として残し、assumedを確認なしに昇格しない。単価・price_basisは別判断で、不明単価を0にしない。
  AddItemに必須のunit_priceが未定なら利用者に確認するか、仮単価とprice_basis.confidence=placeholder、noteの理由を明示して登録する。
  SourceRefには実在する積算資料だけを使い、CADパス等はnoteへ記す。通常明細の登録はspec35/36の土間計算記録・採用ではなく、
  構造化引継ぎDTO・自動同期・再計算は作らない。
- `unfold.rs`: 平面から展開図（REQ-PLAN-015）。`inner_ring` が部屋の芯の輪を点の表で解決し、重なる点と辺の途中の点を外し、
  右回りにそろえ（内側が辺の右、見る向きが左、面の左から右 = 辺の始点から終点）、辺ごとに同一直線上の壁
  （`collinear_interval`）を集めて、一番長く乗る壁の厚さの半分だけ内側にずらした線どうしの交点を内法の頂点にする
  （入隅・出隅とも同じ式。L 字の入隅では内法の面が芯の角を厚さの半分だけ越える）。`unfold` は北を見る面から右回りに並べ、
  方角の名前（8 方位、重なれば番号）を付け、辺に乗る壁の `door` / `window` を中心 ± 幅/2 で面の位置に写し、壁の無い区間を
  「壁なし」（天井まで、`keep=#true`）にし、開口の端で `chain` を切る（端は mm に丸める — 平面の 679 の戸の中心から出る
  145.5 を寸法にしない）。壁があるかは辺の壁の区間ではなく**壁の足跡**で見る: `footprints` が壁を芯 ± 厚さの半分の長方形にし
  （端点が他の壁の線に乗る端はその壁の厚さの半分だけ延ばす — L 字の角が埋まり、T 字の脚は相手の中に収まる。自由端は芯の端で
  切る）、`band_span` が面の帯（芯の線から内法の線まで、±1 mm）で切った足跡の t の範囲を壁とする。辺の壁だけを見ると、面に
  向いた自由端の小口（青葉邸 1F のホールで、北の収納の開口の脇の壁 130 が 65）と、向こう側の L 字の角（LDK の畳コーナー側で
  収納の角が 65 短く、畳コーナー側の面と幅が食い違った）を取りこぼした。`kind` は英語の記号を和名に（sliding → 引き戸 / 引違い窓）。出力は `elevation` のテキストで、
  `text::insert_elevation` が floor の最後に足す（同じ名前は `replace` で外して入れ直す。他の子とコメントはそのまま）。
  `check_links`（`check` から）が `room` の存在と、面の幅（並べ替えた組）が内法と 1 mm 以内でそろうかを見る。
  `qty` は `room` があれば天井・床を `inner_ring` の面積にする。
- `pdf.rs`: 清書の PDF（REQ-PLAN-016）。図は SVG を使い回す（同じ図を 2 通りに描かない）。`floor_sheet` は `sketch` を外した写しを
  `render_floor` で描き（`underlay` は元から敷かない）、その SVG のルートの中身を入れ子の `<svg x y width height viewBox>` にして
  A3 横の紙に縮尺どおりの大きさで中央に置く（縮尺は 1:50 / 100 / 150 / 200 / 300 / 500 から収まる最小の分母。平面図の SVG は
  寸法と通り芯のために まわりに 2,600 mm の余白を持つので、実案件の 1F（9 m 角）は 1:100）。入れ子の `font-family` は展開図と
  同じ和文の書体の並び。`sheets` が階ごとに平面図 → 展開図の順に (題, SVG) を並べ、`sheets_pdf` が usvg の木（システムの書体、
  png と同じ `png::fonts`）を krilla-svg で A3 の頁に描く（`draw_svg` に頁の大きさを pt で渡すと、SVG の mm の幅が頁に合う）。
  文字は輪郭にせず書体を埋め込む（Hiragino W4 の部分集合、CID・ToUnicode あり → pdftotext で読める）。
  依存: krilla 0.8 / krilla-svg 0.8 は usvg 0.47 を要るので、resvg も 0.47 にそろえた（usvg を 2 つ持たない）。
- `bridge.rs`: 文書 → `cad_core::Building`（壁・開口は壁 id で結ぶ・部屋・通り芯・外壁の輪を求積領域に）。
  dxf / glb / json は既存の派生をそのまま呼ぶ。cad-core は変えない。
- `mcp.rs` + `bin/gfp-plan.rs`: stdio の 8 tool。`Case::resolve` が書くパスを `<案件>/GFP/` に閉じ、
  `Case::resolve_source` が読む PDF を案件フォルダの中に閉じる（空・絶対・`..`・外向き symlink は拒否、実体必須）。
  書き込みは temp + rename。server の `instructions` に書式の要点と例、下図の流れを置く（Agent が docs を
  読まずに書ける）。`plan_trace` は 文書を parse → 階の存在 → PDF の解決 → `trace_pdf` → `insert_trace` →
  検証して書く、の順。入力 `origin`（[x, y] pt）で原点を指定でき、結果に `texts` を付ける。`plan_render` は階に `underlay` があれば `cad_pdf::render_region`（pdftoppm、`UNDERLAY_DPI` = 100、
  A3 で 1654 × 1170 px・数百 KB）で頁を描いて埋め、描けなければ `underlay_error` を付けて平面図だけ返す。
- cad-pdf: `render::page_geometry(pdf, page)`（MediaBox の寸法と `/Rotate`、pdfinfo。`effective_page_size_pt` はこれを使う）を
  公開した。cad-pdf の他は触らない。

## 配線（gfp-app）

- `mcp_local.rs`: `gfp-plan` を積算 MCP と同じ順（env `GFP_PLAN_BIN` → 自分の隣 → app support `bin/` → PATH）で探し、
  `inject_with_plan` が**案件フォルダが紐付いているときだけ** `mcpServers.gfp-plan` を足す（env は `GFP_CASE_DIR` だけ）。
  無ければ積算だけ（従来どおり）。
- `mcp_auth.rs`: Local の解決時に `gfp-plan` も解決して保持する。
- `codex_launch.rs`: GFP 自身が注入するサーバー（積算・図面）を全部 Codex に渡す（1 サーバ限定を解いた）。
- `codex_interactions.rs`: フルアクセスの turn では `gfp-plan` のツール承認も自動で許可する。
- `mise run app` は `gfp-plan` も build する。
- Sidebar の「図面 MCP」行: `gfp:echoes-mcp-auth` の `local_plan_binary`（隣に見つかったか）と、直近 SessionInit の `gfp-plan` の status（生きた接続）。鍵は無い。

## 図面パネル（gfp-app、GUI）

- native `plan_view::gather` が `<案件>/GFP/` の `<stem>.gfp` と `<stem>-<階>.svg` を読み（SVG は名前が一番長く合う文書のもの —
  Agent が取った写し `plan-before-parapet.gfp` の図を `plan.gfp` の階にしない）、`gfp:plan`（`{project_id, view: {documents[{path, mtime_ms, sheets[{floor, path, mtime_ms, svg}]}], error}, seq}`）で配る。
  `seq` は集め始めた順の番号（増えるだけ）。画面は案件ごとに、受け取った番号より古い配信を捨てる（design 39 の 2026-11-20）。
  同じ集めの工程（`gfp:phases`）と積算（`gfp:estimate`）にも同じ番号が付き、画面は種類ごとに同じように捨てる（2026-11-21）。
  配るのは積算の事実と同じ場所（`echoes_emit_facts`: attach / スキャン完了 / turn 完了）に加え、**図面 MCP の変更系 tool**
  （`plan_write` / `plan_patch` / `plan_render` / `plan_export` / `plan_trace`、`mcp_local::is_plan_mutation`）の結果が返った時点
  （積算の SessionChanged と同じ仕掛け。claude / codex 共通、tool 名 `mcp__gfp-plan__<tool>`）。
- symlink は読まない。1 枚 4 MB を超える SVG は読まずに `error` で知らせる（下図を埋めた SVG は A3 100 dpi で 200 KB 程度）。
- GUI は `plan.ts`（純関数）+ `PlanPane.tsx`。2026-11-08 からは CAD の作業場（design 39）の STEP の中に置き、STEP に合う図だけの
  view を渡す（`renderCad` 無しの旧画面では図面タスク Screen の上部のまま）。SVG は `<img src="data:image/svg+xml;base64,…">`
  で描く — Box 共有の案件フォルダに置かれる可視ファイルなので inline にして script を走らせない。図（階・3D・展開図）はタブ、
  fit / 実寸の切替。見出しは今見ている図の文書（文書は名前順なので先頭は写しのことがある）、最初に見せるのは一番新しく
  更新した文書の図、同じ階の図が別の文書にもあればタブに文書名を添える。文書が無ければ「依頼文を入れる」導線。

## やってはいけない

- 見出しの文字列検索で新設点名を挿入しない。部屋名にも「、壁 」が含まれ得るため、点名は独立した括弧で末尾へ追記する。
- 候補から作る新設点を先に保存しない。文字列参照は追加前に検査し、未定義の参照を自動採番で満たさない。

- 型から文書を書き直さない（コメントと整形が消える）。書き戻すのは Agent のテキスト。
- club-kdl の `f64` を直接フィールドに使わない（整数リテラルを読めない）。長さは `Mm`。
- `<案件>/GFP/` の外のパスを読み書きしない（積算 MCP の `resolve_in_case` と同じ規律）。
- SVG を書く Rust の raw 文字列で色 `"#222"` を含む行に `r#"…"#` を使わない（`"#` で閉じてしまう）。`r##"…"##` にする。
- 図面 MCP を案件フォルダ無しで注入しない（文書の置き場が決まらない）。
- 案件フォルダの SVG を GUI で inline（`innerHTML`）にしない。`<img>` の data URL で描く。
- 下図の画像を SVG から**ファイル参照**しない（`<img>` の data URL からは解決されない）。data URI で埋める。
- pdf_oxide の座標をそのまま使わない（`/Rotate` 非適用）。`page_geometry` の回転で表示の向きに写してから縮尺・壁検出・原点を決める。
- 検出した縮尺を黙って信じない。報告に mm/pt と頁の縮尺文字を出し、Agent が `scale` で上書きできるようにする
  （実案件の 2 階平面図で 1:12.3 と誤検出した）。
- `sketch` を面積・輪・書き出しに入れない（未解釈の線。確定は `wall` を書くこと）。
- 通り芯の候補（`grid_candidate`）を文書に自動で書かない。寸法の列の書き方は図面ごとに違う（外側が全体と通り芯の 2 段とは
  限らない）ので、下図と見比べるのは Agent。
- 候補の bbox の端を外壁の芯だと決めつけない（1F で 66 mm、2F で 83 mm ずれた）。芯は寸法文字から決め、`origin` で
  trace をやり直す。`underlay` の原点だけ patch で変えると、同時に入った `sketch` が（trace 時の原点基準のまま）ずれる。
- 文字の範囲を `region` で絞り切らない（寸法のチェーンは図の外にある）。候補線の `region` は図枠を外すために狭く、
  文字はその少し外まで。
- バルコニー・ポーチ・吹抜を Σ部屋 に足さない（床面積ではない）。部屋として描くのはよい。
- 立体で手摺壁・腰壁を階高で立てない。`wall` の `height` を書く（省略すると階高。実案件の 2 階のバルコニーで 2.6 m の箱になった）。
- 寸法しか無いメモから工事を決めつけない。数量の行は `finish` に書いた部位と `keep=#false` の建具だけ（段 7 は全部を行に
  したので、残すふすまが建具の行になり、触らない天井も行になった）。
- 残す建具を書き起こしで注記にしない（「ふすま そのまま」を `note` にしたら北面を丸ごと壁と数え、壁が 5.89 ㎡ 多かった）。
  `opening … kind="ふすま" keep=#true`。
- 立体の隠れ面を描く順（画家のアルゴリズム）で解かない。壁の箱は隅で重なり、斜めの壁もあるので z バッファにする。
- 実測メモの値を合わせない。向かい合う面の幅や、列の合計と全幅が違っても、書いてあるとおりに持って注意で知らせる
  （どちらかの読み違いか、部屋が矩形でないかは現地でしか分からない）。
- 書いていない値に寸法を付けない。仮置き（`guess`）は破線と「仮」で示し、要確認の一覧に出す。描くために置いた値を
  測った値と同じ見た目にしない。
- 仮置きの開口は、腰高だけが仮でも箱ごと破線にする（描いた箱の位置が測った値ではないので）。どれが仮かは箱の中の
  「腰高 仮」と横の一覧で示す。
- instructions の例に実案件のメモを写さない（Agent が例を答えとして写す。2026-10-25 の盲検で、例が試験のメモ
  そのものだと指摘された）。
- 実測の展開図を平面に合わせない。実測は面ごとに測るので、面を文書の単位にする。平面から起こすのは `plan_unfold` の
  1 回の写しで、平面を直しても追従しない（`room` の照合が注意で知らせ、起こし直すのは Agent）。
- 清書の PDF に下図の画像と壁候補を入れない（なぞるための補助。印刷したら清書ではなくなる）。
- PDF の文字を輪郭にしない（検索・コピーできなくなり、ファイルも重くなる）。書体を埋め込む。
- 平面から起こす時に天井高・工事の範囲・建具の扱いを入れない（平面に無い）。天井高は呼び手が渡し、`finish` と `keep` は
  `plan_quantities` が利用者に聞く。

## Status log

- 2026-11-23: `points: Vec<NewPoint>` をローカル本文内で参照へ解決し、新設点・壁・部屋を一つの編集結果にまとめる。文書全体の点名採番では同時作成する壁・部屋名も予約する。DisplayList / FloorGeometry に未丸めの origin を添える。

- 2026-11-23: PR #233 のレビュー指摘に対応。分割線が輪郭を横切る・凹角に触れる・辺に沿う場合の
  エラーを元の corners の不正と区別し、3形状の表示文言と元の輪が不正な場合を検査で固定。

- 2026-11-23: `SplitRoom` を追加。輪郭上の既存点で部屋を二分し、用途・元の先頭角側の名前を保持。
  任意の壁追加/再利用を同じ編集へまとめ、局所編集・改行/注記保持・面積・凹形状・一回の undo を検査。
  画面/native は lead の design 39 REQ-024 で接続する。

- 2026-11-21: PR #230 のレビューで壁編集の完全一致判定と検証の許容差の違いを再現。
  短い壁・重複壁の端点比較を `same_pt` へ統一し、許容差の内外と逆向きを検査に追加。

- 2026-11-21: 壁の新設・所属開口を含む削除コマンドを追加。既存点の参照、ゼロ長と重複壁、採番、
  局所編集・追加削除のバイト一致、削除見出しと `added()` を検査。native/画面の接続は lead の別工程。

- 2026-11-20: 壁の新設前の整理。edit をコマンド・開口・行の扱いに分け、改行判定を共用。
  `WallGeometry.axis` と `AppliedEdit::added()` を追加。既存の原文保持・描画の契約は維持し、native/画面の接続は別工程。

- 2026-11-20: PR #223 のレビューで、行内ノードの削除による改行の結合と、追加・削除後の
  セミコロン/空白の残留を再現して修正。ブロックコメント付き行、セミコロンで終わる行、
  行内の複数ノード、末尾改行なしを含む原文バイト一致を検査に追加。

- 2026-11-20: 開口の新設・削除コマンド、文書全体で重複しない採番、確定見出しを返す
  `apply_with_summary` と排他内で見出しを受け取る `store::update_with_change` を追加。
  コメント・改行の保持、対象エラー、範囲外と重なり、履歴の期待版・失敗時不変、
  壁 polygon の端点の順序を検査で固定。native/画面への接続と実機確認は別の変更で行う。

- 2026-11-17: 開口の最初の辺が壁のfrom → toを向く契約を追記。通り芯参照のD1・AW1、斜め壁、端点を逆にした壁で検査し、ドラッグの方向の根拠を固定。

- 2026-11-17: レビューで半径の丸めをSVGと同じ整数へ修正。円がなくても通り芯を残すようbubbleを省略可能にし、欠落・重複円の回帰検査を追加。

- 2026-11-17: 通り芯の符号の円をbubbleとして選択用幾何へ追加。sourceから取り出し、両軸・片軸・MoveGrid後のSVG一致と、円の順序に依存しない対応を検証。画面の当たりとドラッグはleadの後続。

- 2026-11-15: 平面図の配置・表現を表示リストへ分離。SVGと選択用幾何が同じ主形状を読む（spec/design 40）。

- 2026-11-14: 初期履歴の見出しを「履歴を取り始める前の文書」に変更。既存索引のlabelは保持する。

- 2026-11-14: leadレビューを受け、historyのsnapshot全件読取を分離。閲覧は索引検査と現在本文の照合のみ、更新・復元は従来の全参照snapshot検証を維持する。

- 2026-11-14: REQ-PLAN-019の共通保存履歴、期待版、External検出、undo/redoを追加。MCPの4writerを同じ排他下の読取・編集・検証・履歴へ接続。
- 2026-11-14: 通り芯に原文位置at_mmと描画線分lineを追加。画面での数値編集と、描かれた破線上だけの選択に使う（起票設計記録）。

- 2026-11-14: REQ-PLAN-018の数値編集Commandとapplyを公開。値以外の本文保持・省略属性追加・階の一意選択・全階共有の通り芯を回帰検証。

- 2026-11-14: 立体の部材選択用にorbit_sceneを公開し、階一覧・扉/窓の当たり箱を追加。壁を切る計算と箱の頂点化を共用し、metadataも公開APIと同じ結果へ統一。旧メッシュ全体・4方向のmetadata一致・開口の寸法/切詰め/重なり・有限座標を回帰で確認。

- 2026-11-09: #202の後続として斜め壁・扉・窓の点列を絶対値で固定。共有法線を反転した誤変更で失敗することを確認。片軸gridの範囲を軸別に補い、xのみ/yのみの2件REDを修正。

- 2026-11-09: 3aの選択用にfloor_geometryを追加。SVGの参照解決・範囲・座標変換・壁/開口の帯を共有し、通常/斜め/小数/別階/未解決/空/sketchの描画との一致をテストで固定。UI接続と実機操作は別工程。

- 2026-11-09: 引継ぎhintに単価必須と仮置き手順を補い、costingの旧編集制限を金額項目・行追加へ限定。必須契約の文言をMCP応答テストで固定し、guideも完全item_idによる照合へ揃えた。

- 2026-11-09: CAD作業場の数量STEP向けにroomとquantity_scopeをReportへ追加。範囲・仕様・建具の問いをqtyで共有し、文書全体の検証成功後だけ算出。積算への引継ぎを対象ID・数量確度・金額モデルの境界に合わせて明記。
- 2026-11-08: 吹抜の立体ラベル非表示を仕様化し、用途判定をcheckへ集約。吹抜・通常室・壁の混在図面と用途判定の回帰を追加し、床除外をbreakに変える誤変更も検出。cad-plan全121件成功。
- 2026-11-07: 吹抜3表記をbridgeでVoidへ写し、同じ用途判定でaxoの静止画・操作用形状の床を除外。輪郭は保持し、GLB/DXFは既存Void処理へ接続。バルコニー・ポーチ・未知用途・空図面を対照にした回帰9件が成功（修正前6件失敗）。
- 2026-10-27: cad-plan を初めて通常 CI に含めたところ、最小 Linux runner で PDF の抽出文字が空になった。
  PNG/PDF はシステムフォントを使うため、CI に `fonts-noto-cjk` を明示し、手元の検証・利用にも書体が必要と記載。
  既存の文字抽出テストと PDF の描画・縮尺は変更しない。
  続く下図テストでは LFS 未取得の参照ファイルを PDF として読んでいたため、自前で生成する 2 KB 未満の fixture 3 枚は
  既存 golden と同じく Git 本体へ格納する。生成スクリプトとの一致と、LFS を使わない checkout での読取を確認する。
  CI の Rust 1.99 の clippy が依存先も検査するため、cad-pdf の Map 走査を `values()`、cad-gltf の固定3要素の走査を
  `as_chunks::<3>()` へ変更する。数値の計算や出力内容は変えず、既存の数量・GLB/STL テストで確認する。
- 2026-10-26: 3D タブにマウスの回転・拡大縮小・移動・視点リセットと静止画切替を追加。
  開口・階高・裏面の Rust テスト、座標変換・不正入力・全体表示・GPU 解放の Web テストを追加。
  実案件の写しを使うブラウザプレビューで、回転・ズーム・右ドラッグ・リセット・同じ内容の再通知・1F/2F 更新・旧図面・描画不能時を確認。
  利用者も「OK。動いてる」と操作を確認。配布済み GFP の WKWebView への反映・確認は別。PDF 縮尺は現場フィードバック待ち。
- 2026-10-26: `cad-plan` の既存テストと clippy（全 target、警告は失敗）を GitHub CI と `mise run ci-rust` に追加。
  `mise run ci-local` も同じ入口を通る。従来は図面の変更ごとに手元で個別実行しており、通常の CI では検証していなかった。
- 2026-10-26: PR #152 の配布版で、実案件の LDK（天井高 2,350 mm）の展開図を起こし直し、既存の note / guess を保持した。
  南1 の小口と東2 の壁なし境界を更新し、2F 下図の origin-x は 323.61 → 326.44 に補正（壁・部屋・床面積は不変）。
  GFP の図面 MCP 行と「LDK 展開図」タブを観測し、利用者が 6 面の表示を確認した。PDF は A3 横 3 頁を描画・書体埋め込み・
  和文抽出まで確認。原寸印刷と、Codex が不足条件を質問する一連の GUI 操作は未確認。
- 2026-10-22: Draft。型・検証・patch（契約テスト 12 本）。
- 2026-10-22: SVG / png（4 本）、cad-core への橋（2 本）、stdio MCP の 5 tool（7 本、実 stdio でも initialize → tools/list → plan_write を確認）、gfp-app の注入（mcp_local / mcp_auth / codex_launch）。PR #137 マージ。
- 2026-10-22: 実機 dogfood（gfp-app + Codex、Box 案件）: 初回 `plan_write` が一発で検証に通り、`plan_render` の png も出た。
- 2026-10-23: 図面パネル（`gfp:plan`、PlanPane）と Sidebar の図面 MCP 行。PR #139 マージ。
- 2026-10-23: 範囲 2 の実機確認（Codex に「和室を分けて納戸に」→ `plan_patch` 1 回、窓の衝突も自分で回避）。その気づきから、壁の端が開口に当たる注意、狭い部屋のラベル縮小、通り芯スパンの長さ 0 の引出し線の除去。PR #140 マージ。
- 2026-10-23: 範囲 3（下図の取り込み）: `underlay` / `sketch` の型と検証、`insert_trace`、`trace.rs`（表示の向き・縮尺・壁候補・原点）、`plan_trace`、`plan_render` の下図埋め込み、cad-pdf `page_geometry`。テスト 13 本（自作の 1:100 PDF、回転 90° 版も）。実案件の 1 階平面図（A3 1/50、線 2 万本）で縮尺 1:50 を自動検出し、下図と候補線 29 本が壁に重なった（候補は開口で切れた短い断片が多く、通り芯は下図の寸法文字から書く）。PR #141 マージ。
- 2026-10-23〜24: 実機 dogfood（dev「実機で試したい」「順に進めて」）: Codex が 1F を下図から起こし（壁 23・開口 15、原点を
  66 mm 補正）、Claude が MCP 越しに 1F の部屋 11 室（Σ部屋 = 床面積 72.87 ㎡）と 2F（p.16、`/Rotate 90`、`scale="1:50"` +
  `region`、原点を寸法文字で 83 mm 補正、壁 20・開口 12・部屋 9、床面積 49.69 ㎡）を起こした。学びは creo
  設計記録。
- 2026-10-24: 段 5（立体）: `axo.rs`（壁の箱・部屋の床・平行投影・z バッファ・輪郭・見えている部屋だけの名前）、
  `plan_render` の `view="axo"` / `from`。テスト 9 本。実案件で 1F（南西から）と 2F までの全体（南東から）を確認し、
  バルコニーの手摺壁に `height=1100` が無く 2.6 m の壁になっていた文書の誤りを直した。
- 2026-10-25: 段 6（実測メモから清書）: 利用者が Codex のその場の清書（手描きの実測メモ → 四面展開図）を見て
  「この機能があったらサブスク入る」。`elevation` / `face` / `chain` / `opening` / `column` / `band` / `note` の型、`elev.rs`
  （幅と区間・検証・要確認・A3 の展開図）、`plan_render view="elev"`、図面パネルのタブ表示。テスト 14 本（実測メモの文書、
  違反 11 通り、縮尺、MCP、instructions の例）。実際の実測メモ（和室 4 面）を起こし、1:25 で Codex 版と同じ内容が出た。
  盲検（別の AI に写真と instructions だけ渡す）で清書まで書けた（plan_write 3 回・patch 1 回）。挙がった穴を直した:
  floor の level / height が要ることと kind・y・問いの形の要確認を instructions に書く、例を別の部屋にする、面の中の名前の
  重複を違反に、同じ区間の書き込みを積む、メモの線 `line`、幅の差を一覧に 1 回。テスト 16 本。
- 2026-10-25: 段 7（積算への接続）: `qty.rs` と `plan_quantities`（7 本目の tool）。実メモの和室で 壁 21.84 ㎡（推定: 差引の
  開口幅・列の合計の全幅・仮置きの高さ）、天井・床 8.31 ㎡（東西 5 mm の差を平均）、廻り縁 11.54 m、幅木 10.65 m、建具 4 箇所。
  テスト 4 本（全部測った洋室は confirmed、実メモは assumed と理由、展開図なし、MCP）。
- 2026-10-25: 段 8（数量の直し）: dev「実測メモって４つの断面だけど、それで積算に入れるの？」で写真を見直し、3 つの誤りを
  見つけた — 北面の幅いっぱいのふすま（上の 230 だけ壁）を注記にして壁と数えた、開口を全部建具の行にした、何の工事かが
  無いのに仕上の行を出した。`finish`（工事の範囲）、`keep`（建具の扱い）、`height` を省いた開口は上の帯から差引、
  `OpeningGeom`。実メモの和室は 壁 15.95 ㎡（← 21.84）、幅木 7.83 m（← 10.65）、範囲が無ければ行 0 で問いを返す。
  テスト 85 本。
- 2026-10-26: 実機確認 2（dev「OK。次進めよう」で、残りの手順 — 下図から起こす・立体・平面から展開図（全 19 室）・清書の PDF・
  実測メモから積算 — を配布版の gfp-plan と案件の写しで回した）。見つけて直したこと: `{ }` を省いた骨の階に `plan_trace` が
  「階が無い」と止まる（→ `floor_block` が足す）、2F の頁で縮尺が 1:12.3（→ 寸法の列から縮尺、両方の頁で 1:50 ちょうど、
  そろった組 36 / 31）、範囲なしの 2F で原点が建物から 2,715 mm 離れても言わない（→ `region` の注記）、展開図の小口が 65 mm
  足りない形が 2 つ（→ 壁の足跡。変わった面は LDK 南1・ホール北1・2F 廊下西1 の 3 面だけ）、1F と 2F の WC が同じ図・同じ
  数量の行に重なる（→ `elevation_label`。図の題・ファイル名・行の名前が「2F WC」）。立体（南東・北西）、PDF（3 頁、Hiragino 埋め込み）、実測メモ → 数量（壁 15.95 ㎡・
  天井 8.31 ㎡、範囲が無ければ問い）は配布版のまま通った。テスト: trace 4 本、unfold 1 本、elev 1 本、qty 1 本。
- 2026-10-26: 実機確認 1（dev「展開図タブはないね」→ 案件の文書に展開図がまだ無かった。「1F の展開図」を頼んでタブが出た）。
  そこで見つけて直したこと: 図面パネルの見出しが名前順の先頭（Agent の写し `plan-before-parapet.gfp`）を指す（→ 今見ている図の
  文書）、写しを描くとその図が `plan.gfp` の階に混ざる（→ 名前が一番長く合う文書）、LDK の畳コーナーへ開く面に 65 mm の壁が
  出る（→ 入隅で越えた所は、となりの壁が隅まで来ている時だけ壁）。テスト: unfold 1 本、plan_view 1 本、plan.ts 4 本。
- 2026-10-26: 段 12（寸法の列から通り芯の候補）: `trace::dimension_chains` / `grid_candidate`、`plan_trace` の結果に `chains` と
  `grid_candidate`。青葉邸 1F の寸法文字（tests に実データで）で 北 0 / 1,820 / 3,640 / 5,460 / 8,190、東 0 / 1,820 / 5,460 / 7,280 /
  9,100、開口の列は内側で候補に入らない。初見の 2F で 3,640 / 2,730 / 2,730（主寝室・子供室 2 室と一致）と、原点の x が 50 mm
  ずれている兆し（北と南の列が独立に 50 から）。文字の中心は ±2 mm ずれる（1:50 の 0.1 pt = 1.8 mm）ので原点を 5 mm に丸めた。テスト 3 本。
- 2026-10-26: 段 11（清書の PDF）: `pdf.rs`、`plan_export format="pdf"`。実案件の文書（1F・2F の平面図、LDK・ホール・主寝室の
  展開図）で 5 頁・59 KB、実測メモの和室で 1 頁・35 KB。Poppler で頁を描いて SVG と同じ見た目（破線・(数値)・琥珀色・柱の塗り）、
  pdffonts で Hiragino の埋め込み、pdftotext で和文が読めることを確かめた。テスト 4 本。
- 2026-10-26: 段 10（平面から展開図）: dev「実装が進めやすい開発パスをプランして、一気に進めよう」で段 9〜12 を計画した
  最初の機能。`unfold.rs`（内法の輪・面・開口・壁なし）、`plan_unfold`（8 本目の tool）、`elevation` の `room`（天井・床は内法の
  面積、平面との照合）、`insert_elevation`。実案件（青葉邸の 1F・2F、下図から起こした文書）で LDK（L 字 6 面、内法 36.32 ㎡）・
  ホール（10 面、壁なし 3 つ）・主寝室を起こし、展開図と数量の問いまで通した。そこで見つけて直したこと: 建具の問いに部屋の名前が
  無く 3 室だとどの「北」か分からない（→ 部屋・面・名前・種類）、平面の英語の `kind` が図と積算に出る（→ 和名）、天井まで
  の開口が面の高さと同じ寸法を重ねる、面の多い部屋が標準でない縮尺 1:117 になる（→ 2〜4 列）、戸の端の 0.5 mm が寸法の
  文字を重ねる（→ mm に丸める）。テスト 7 本（＋展開図の列 1 本）。
- 2026-10-24: 範囲 3.5（下図の磨き）: `plan_trace` に `origin` と `texts`（寸法文字の mm 位置、poppler `pdftotext -bbox`）、
  同一直線上の候補の結合、床面積に入れない用途（`counts_as_floor_area`）、辺の一部被覆の注意、引き戸の記号。テスト 9 本追加
  （計 52）。実案件の 2 階で南・東・北の寸法チェーンが mm 位置つきで返ることを確認。
- 2026-11-08: 図面パネルを CAD の作業場（spec/design 39、6 STEP）の中へ。`PlanPane` に図が無いときの文と頼み方の差し替えを追加。図面文書・MCP・描画は不変。
