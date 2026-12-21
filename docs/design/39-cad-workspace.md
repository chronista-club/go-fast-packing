# 39. CAD パッケージの作業場

> **Status**: Draft — 単位 1・2・2c・3a・3b・3c・3d・4、および **単位 5（Viewport-First CAD レイアウト + `CAD_VIEWS` / `CAD_PANELS` 宣言レジストリ + `<案件>/GFP/sketch-state.kdl` 永続化）**を実装
> **Related**: spec 39、design 16（図面パネル）、design 24（積算v2 の作業場）、design 38
> **対象**: `apps/desktop/ui/src/apps/cad/{workspace.ts,sketch-state.ts,select.ts,edit.ts,drag.ts,opening.ts,wall.ts,room.ts,edit-session.ts,orbit.ts,components/CadWorkspace.tsx,components/CadStepCards.tsx,components/PlanPane.tsx,components/OrbitPane.tsx,plan.ts}`、
> `crates/formats/gfp-case-format/src/lib.rs`（`Kind::SketchState`）、
> `apps/desktop/native/src/{sketch_state.rs,plan_view.rs,plan_edit.rs,auth/mod.rs,app/case_view.rs}`、
> `apps/desktop/ui/src/apps/estimate/phases.ts`、`apps/desktop/ui/src/workspace/components/ProjectWorkflow.tsx`、
> `apps/desktop/ui/src/App.tsx`、`apps/desktop/native/src/echoes/store.rs`（`PaneState`）

## 構成（単位 5: Viewport-First CAD & `SketchState`）

- **宣言的レジストリ（`apps/cad/workspace.ts`）**: `CAD_VIEWS`（`plan / axo / elevation`）と `CAD_PANELS`（`underlay / validation / quantities / export / history / tasks`）を UI 骨格から分離し、`layoutForCadStep` / `cadStepForLayout` で既存の `PaneState.cad_step` と 100% 後方互換を保つ。
- **Viewport-First レイアウト（`CadWorkspace.tsx` + `index.css`）**: `.cad-workspace` を縦 100% 固定の 3 層（`.cad-topbar` 1 行 HUD / `.cad-viewport` フルハイト図面領域＋空状態方眼グリッド `.cad-empty-stage`＋右下フローティング選択 HUD `.cad-floating-hud` / `.cad-dock` 折りたたみボトムドロワー）で構成する。補助パネルを開いても中央の図面キャンバスは消さない。
- **手書き状態永続化（`sketch_state.rs` + `sketch-state.ts`）**:
  - `gfp-case-format` に `Kind::SketchState`（root `gfp-sketch-state`）を追加し、`<案件>/GFP/sketch-state.kdl` を `CaseFile::transaction_optional`（排他ロック・scoped・破損 KDL の空上書き禁止）で読み書きする。
  - `plan_view::gather` が `PlanView.sketch_state` に同 `seq` で載せて配信し、`ImportSketch`（`floor` 付き）で `latest` を自動記録、`SketchStateUpdate`（`set_latest / mark_applied / clear_applied`）で `applied` を永続化する。
  - UI 純関数 `resolveFloorSketch` / `sketchReflectPrompt` が KDL と資料台帳（`sources`）を突き合わせて `empty / pending / diff / synced` を導出し、`diff` 時は前回反映ファイルと直近ファイルの両パスを明示した `plan_patch` 差分依頼文を生成する。

## 構成（単位 1〜4 基盤）

- `apps/cad/workspace.ts`（純関数）: `CAD_STEPS`（id・名前・次へ渡すもの・見せる図の種類）、`isCadStep`、
  `sheetsForStep`、`stepPrompt` / `stepEmptyText`（tool 名を含む頼み方。実案件の寸法や例は入れない）、`cadMessage`。
- `apps/cad/plan.ts`: `sheetKind(floor)`（階 / 3D / 展開図）と `currentDocument(view)`（一番新しく更新した文書）を追加。
- `CadWorkspace.tsx`: 見出し（案件名・図面文書のパス・更新時刻）、`cad-step-nav`（6 STEP）、STEP の見出しと
  「チャットで確認する」、STEP の図（`PlanPane` に STEP の図だけの view を渡す）か「このSTEPでできること」の札、
  図面タスク（`workTasks`）、次へ渡すもの、前後の STEP。積算v2 の `EstimateWorkspace` と同じ並び。
- `PlanPane.tsx`: 図が無いときの文と頼み方を `emptyText` / `askPrompt` で差し替えられるようにした。既定は従来の 1F の頼み方。
- `ProjectWorkflow.tsx`: `renderCad` を受けると、CAD 画面では図面タスクを `estimate-work-tasks` の折りたたみとして
  作業場の中へ置く（積算v2 の `renderEstimate` と同じ）。見出しと `PlanPane` は作業場側が持つ。
  `renderCad` が無ければ従来の「CAD · 図面タスク」画面のまま（fixture の後方互換）。
- native `plan_view::gather`（単位 2）: 文書ごとに `cad_plan::validate` を呼び、`report`（`cad_plan::Report` をそのまま serde）か
  `parse_error` を `PlanDocument` に載せる。`GFP/<文書名>.{dxf,glb,json,pdf}` を `exports`（パス・種類・更新時刻・大きさ）として並べる。
  gfp-app が `cad-plan` に依存するのはこの読取のため（書くのは `gfp-plan`、派生は純関数）。読む量は文書 1 本分で、
  SVG と同じ上限（4 MB）を超える文書は理由だけ持つ。
- GUI（単位 2）: `plan.ts` に検証結果と清書物の型。`workspace.ts` に `roomsWithoutElevation` / `areaGap` / `tracePrompt` /
  `unfoldPrompt` / `quantitiesPrompt` / `exportPrompt` / `EXPORT_FORMATS`（純関数）。`CadWorkspace` は STEP ごとに札を足す:
  下図 = 階ごとの下図と候補線、資料の PDF（`sources` の `kind: "pdf"`）と頁・階を選んで `plan_trace` を頼む /
  平面 = 違反・注意・階ごとの部屋表（芯面積・床面積に入るか）・Σ部屋と外壁輪の差・通り芯のスパン /
  展開図 = 展開図ごとの面・壁の正味・要確認、まだ無い部屋に `plan_unfold` を頼む / 数量 = 展開図ごとに `plan_quantities` を頼む /
  清書 = 書き出した物の一覧と形式ごとに `plan_export` を頼む。読めない文書は `role="alert"` で理由を出す。
- 単位 3a（図の上で選ぶ）: 幾何の型（`FloorGeometry`、Rust `cad_plan::geometry` の写し）は `plan.ts`（`gfp:plan` の線の型）に置き、
  `apps/cad/select.ts`（純関数）に `pointInPolygon`、`hitTest`（点 > 開口 > 壁 > 部屋。点は半径 60 mm。直接編集（3c）の pointer 操作の契約で、
  いまの画面のクリックは層の描画順で同じ優先を得る）、`selectionLabel`、`editPrompt`（変えた項目だけ・丸めない・変更が無ければ null）。
  幾何は native が `cad_plan::floor_geometry` で描画と同じ変換・多角形として各階の図（`PlanSheet.geometry`）に添える（cad lane の PR #202）。
  `PlanPane` は `<img>` を測った箱（`.planpane-canvas` 基準、ResizeObserver）に同じ `viewBox` の透明な SVG を重ねる。`<img>` は幅・高さ auto で
  箱の比率が図と同じなので `meet` でそのまま一致する（CSS だけで箱を揃える方法は fit / 実寸・幅優先 / 高さ優先でずれた）。層は選べる STEP
  （`onSelect` を渡したとき）だけ出し、透明な縁は押せない。選択は図の `path` で識別する（同じ階名の写し `plan-before-*.gfp` と取り違えない）。
  `CadWorkspace` の平面 STEP に「選択」の札（図の更新で作り直さない非 keyed）: 見出し、今の値、新しい値の入力（空欄は undefined、0 にしない）、
  「この修正をチャットで頼む」（変えた項目があるときだけ有効。選んだ図の文書で `cadMessage` を包む）、「選択を外す」。
  案件・STEP のキーは値で重複排除した memo にし、チャットの開閉など shell の他の変化で選択を失わない。
  点の文書座標（`doc_x` / `doc_y`）は幾何に含めてもらい、TS で描画の変換を逆算しない。
  native `plan_view::gather` は `validate` で得た `Plan` から階ごとに `cad_plan::geometry::floor_geometry` を呼び、
  **保存済み SVG が文書より新しく（更新時刻）、かつ SVG の `viewBox` 属性と `view_box` が合うときだけ** `PlanSheet.geometry` に付ける。
  `plan_write` / `plan_patch` は SVG を描き直さないので、厚さ・開口の位置のように範囲が変わらない編集でも文書の方が新しくなり、
  古い図に今の幾何を重ねない（3a の主な編集はすべてこの種類）。`viewBox` の照合は、別の文書を描いた図や下図だけの階（描画が画像の寸法で
  範囲を決める）を落とすためのもの。相談文は `plan_patch` の後に `plan_render` で描き直すまで頼み、描き直されれば層が戻る。
  時刻の比較は文書 1 本の単位なので、どの階・どの要素を直しても（展開図の finish / keep の `plan_patch`、`plan_unfold`、`plan_trace` も）
  文書が新しくなり、描き直していない階の層はすべて消える。native は `PlanSheet.stale` で「文書より古い」と伝え、平面 STEP は理由を示して
  その階の `plan_render` を頼むボタンを出す（描き直した階から層が戻る）。フォルダの複製などで図の更新時刻が文書より古くなった場合も同じ。
  入力欄の値は、選び直したときと選んだ要素の今の値が変わったとき（Agent の編集、画面の採用・取り消し・やり直しなど）に作り直し、幾何が無い間と同じ値の再配信では触らない
  （依頼前の値に戻ったり、触っていない項目を「変更」として元に戻す依頼になったりしない）。
  直接編集（3c）では native が描画と幾何を同時に作る形に寄せ、この時刻比較をなくす。
- 単位 3b（立体でも選ぶ・文書から作る・チャットに入れる）:
  - **選択の識別**: `SelectedElement { document, floor, sel }`（`select.ts`）。3a の図の `path` から、図面文書と階に変えた。平面の図と立体は別の図
    なので、path では同じ要素にならない。写しとの見分けは文書で保つ。`CadWorkspace` は選択を 1 つ持ち、平面と立体の `PlanPane` に同じものを渡す。
    外すのは案件が変わったときと、選べない STEP へ移ったとき（平面 ⇄ 立体では保つ）。
  - **文書から配るもの**: native `plan_view::gather` が、`validate` で得た `Plan` から文書ごとに `cad_plan::axo::orbit_scene(plan, None, Se)`
    （`PlanDocument.orbit`）と、階ごとの `floor_geometry`（`PlanDocument.floors[{floor, geometry}]`）を付ける。どちらも図の有無・鮮度に依らない。
    読めない文書・作れない階は省く（鍵ごと出さない）。図の上の当たり判定の層は従来どおり `PlanSheet.geometry`（描いた図と合うときだけ）。
    札の値は `floors` を先に見て、無ければ図の幾何、どちらも無ければ名前だけ（値を作らない）。
  - **立体の形**（`orbit.ts`、純関数）: `parseOrbitScene` が形を検査する（文書から届いた形にも、SVG の metadata の形にも同じ検査。
    面と開口の頂点を合わせて数え、壊れていれば丸ごと null）。`makeOrbitModel` は面に `userData.target = { floor, sel }` を付ける
    （壁の箱 → wall、床 → その部屋）。開口は cad-plan が返す「穴を埋める箱」を透明な面にして当たりにし、稜線は引かない。
    `pickOrbit(model, camera, x, y)` は光線で一番手前の部材を返す（壁は表の面だけ。描画と同じ）。`highlightOrbit` は同じ階・種類・名前の面を
    すべて青へ寄せ（開口で割れた壁は箱の数だけ）、開口は不透明度を上げる。外すと元の色・透明に戻す。`sceneUpTo` はその階までの面と開口に絞る。
    `sameOrbitScene` は内容（JSON）で比べる。native は毎 turn 同じ内容を新しい値で配るので、同じなら前の形を保ち差し替えない。
  - **`OrbitPane`**: 形は `live`（文書の形）を優先し、無ければ保存済みの図の metadata。最初の向き（`from`）と積む階（`top`）は、保存済みの図の
    指定があればそれに揃える（Agent が「北西から」と描いた向きを保つ）。`OrbitCanvas` は形が変わっても作り直さず、`model` だけ差し替える。
    カメラ・拡大・注視点・画面に収める半径は変えず、「視点を戻す」のときだけ今の形に合わせ直す。選択の変化でも作り直さない（`highlightOrbit` と再描画だけ）。
    形や選択の変化とは別に、`identity`（案件 ID + 文書のパス。`PlanPane` の `scope` から渡す）が変わったら作り直す。別の建物に前の視点を
    持ち越さず、表示する階と静止画の切替も戻す（keyed の `Show`）。タブ・STEP・静止画の切替で外れたときも作り直しになる。
    視点を保つ約束は「同じ文書の形が変わったとき」に限る。
  - **見せる図を保つ**（`plan.ts` の純関数 `keepSheet`、`PlanPane` の `shown`）: 利用者が選んだタブ（選んだ案件の中で、今の一覧にあるときだけ効く）
    > いま見えている図 > 見ていた文書の最初の図（STEP を移って、見ていた図が今の一覧に無いとき）> `pickSheet` の「一番新しい文書の最初の図」。Agent は直す前に写し（`plan-before-*.gfp`）を取ることがあり、写しの方が
    新しくなる。そこで写しの図へ移ると `identity` が変わって立体を作り直し、直したときにもう一度戻って、視点が 2 回戻る。
    別の STEP で押したタブは今の一覧に無いので、それを理由に一番新しい文書へ移らない（見えている図を保つ）。
    逆に、写しを見ているうちに元の文書が直されたら移る: 前の配信にもあった別の文書（`seen` = 文書と更新時刻）が更新されて一番新しくなったとき。
    新しく届いただけの文書（写し）では移らない。`seen` と見ていた図・文書は、別の案件へ持ち越さない。
    既知の限界: Agent が前からある写しを同じ名前で取り直すと、本体の編集と見分けられず写しへ移る（本体が直されれば戻る。視点はその都度戻る）。
    文書の更新時刻だけでは、写しの取り直しと本体の編集を区別できない。
    クリックは pointerdown から pointerup までの動きが 4 px 以内の左ボタンだけ（OrbitControls の回転・移動と両立する）。
    静止画は保存済みの図があるときだけ切り替えられ、文書より古ければ静止画の上にそう示す。
  - **3D の図が無い文書**: `workspace.ts` の `viewForStep` が、立体の STEP に限り `orbit` を持つ文書へ置き場の図を 1 枚足す
    （`floor: "3D"`、`svg: ""`）。`PlanPane` のタブと `OrbitPane` はそのまま使う。足すのは `parseOrbitScene` を通る形のときだけ
    （面が無い・大きすぎる形に足すと、画像の無い「静止画」になる）。native も、壁も部屋も無い文書の立体（`meshes` が空）は配らない。
    `parseOrbitScene` は同じ値の検査結果を覚えるので、1 回の配信を図の一覧・図面パネル・立体が確かめても検査は 1 度。
  - **古い図の注意**: 平面は従来どおり（層を出さず、その階の描き直しを頼める）。立体は、文書の形が届いていれば今の形なので出さない。
    届いていない・画面で扱えない（文書を読めない、形が大きすぎる）ときだけ「この立体は図面文書より古い形です」と示す。
  - **参照文**（`select.ts` の `mentionPrompt`）: `[選んだ部材] <文書> · 階 <階> · <tool の語> "<記号>"（今の値）` の 1 行。`editPrompt` と同じ
    呼び方・同じ値（`subject` を共用）。幾何が無ければ名前だけ、文書に無い名前は null。入力欄への足し方は `workspace.ts` の純関数
    `appendMention(previous, line, document, standalone, current)`: 空なら `cadMessage` で包んだ `standalone`、文章があれば末尾の改行を整えて
    次の行、同じ行がすでにあれば何もしない。足す先の閲覧対象（見出しの `図面文書:` の行。見出しが無ければ送信時に付く `currentDocument`）と
    違う文書の部材は `line(true)` で「閲覧対象とは別の図面文書」と明記する。`CadWorkspace` は `onMention(line, document, standalone)` で渡し、
    `App.tsx` の `mentionCompanion` が `appendMention` を当てて、足したかどうかを返す（札の下の案内を変える）。
    行末で終えるので、続けて頼みごとを書ける。`onAsk`（入力中なら入れない）とは別の経路にした。修正の依頼は丸ごと 1 つの文なので置き換えないが、
    参照は足していく材料だから。
- CSS: `.cad-workspace` / `.cad-step-nav` / `.cad-step-heading` / `.cad-workspace-card` / `.cad-ask-status` /
  `.cad-handoff` / `.cad-step-actions` は積算の同名規則に並べて当てる（規則の複製ではなく selector の追加）。
  図面パネルと 3D の大きさを決める `.planpane-canvas` / `.planpane-img` / `.plan-orbit*` は #173 で落ちていたので戻し、
  `.cad-workspace > .planpane { flex-shrink: 0 }` で縦に詰まっても図を潰さない。

## 閲覧設定

`PaneState` に任意の `cad_step` を追加する（`underlay / plan / axo / elevation / quantities / export`）。
GUI の `ShellState.cadStep` ↔ `screen_changed` の `cad_step` ↔ native の `PaneState.cad_step`。
native は中身を解釈せず文字列として保存する。GUI の `normalizePaneState` が既知の値だけを受け、
未知は捨てて先頭の STEP（下図）に倒す。積算の `estimate_step` と同居し、互いに影響しない。
保存の保留・統合・案件切替の扱いは design 24「閲覧設定と旧画面」と同じ経路。

## 図の選び方

`gfp:plan` の view は文書ごとに階の図を持つ。`sheetKind` で階 / 3D / 展開図に分け、STEP の `sheets` に合う図だけの
view を `PlanPane` に渡す（文書の一覧・更新時刻・読取エラーは保つ）。`PlanPane` の「一番新しく更新した文書の最初の図」の
規則はそのまま効く。別案件の `gfp:plan` は App が `project_id` で捨てるので作業場には届かない。

## チャット

「チャットで確認する」「依頼文を入れる」「3D を描き直す」は `cadMessage` で `[CADの閲覧対象]`（案件 ID・図面文書・STEP）を
先頭に添えて `askCompanion` へ渡す。既に `[…の閲覧対象]` で始まる文（CAD でも積算v2 でも）は包み直さない（`hasViewingHeader`）。
下書きを入れてから STEP や画面を変えて送っても、見出しは 1 つで相談元の STEP のまま。入力中の文章があれば置き換えず `false` が返り、画面に理由を出す。
通常送信と Codex のキュー追加は App の `withScreenContext` が画面ごとに包む（積算v2 = `estimateMessage`、CAD = `cadMessage`）。
図面文書のパスは `currentDocument`（一番新しく更新した文書）。無ければ「未作成（plan_write で作ってから作業する）」。

- 単位 3c（画面のコマンドで直す）:
  - **責務の分け方**: コマンドを本文の書き換えに直すのは cad-plan の `edit::apply`（純関数、対象の値だけを変える）。保存と版の履歴は cad-plan の
    `store`（排他・期待する版の照合・snapshot → 文書 → 索引の順の原子的な公開。`gfp-plan` MCP の書き込みも同じ経路）。native（`plan_edit.rs`）は
    その 2 つを組み、画面は選択と数値からコマンドを作る（`edit.ts` の `commandFor`）。値の解釈や本文の編集を native や TS で重ねて実装しない。
  - **プレビュー**（native `plan_edit::preview`）: 文書を読む → `apply` → `validate` → 当てた後の `Plan` から全階の値・文書から描いた平面図・立体を作って返す。
    足すコマンドなら、cad-plan が決めた開口の名前を `added` に載せる（それ以外は鍵ごと出さない）。
    書かない。履歴も作らない。`base_version` = 当てる前の本文の sha256。検証の違反は失敗にせず `report.errors` として返す（画面が見せ、採用を止める）。
    当てられないコマンド（対象が無い・今の値と同じ）は理由を返す。
  - **画面の見せ方**: `edit.ts` の `applyPreview(view, preview)` が、その文書の `floors`・`orbit`・`report` だけをプレビューのものに差し替える。
    `viewForStep` は差し替えた view から図を選ぶので、平面図・立体・部屋の表がそのままプレビューの形になる（図面パネルに専用の分岐を足さない）。
    選んだ要素の「今の値」と入力欄は、差し替える前の view（`props.plan`）から取る。プレビューの値で入力欄を書き換えると、採用する値と入力が食い違う。
    面積の変化は `areaChanges(今の検証結果, プレビューの検証結果)`。
  - **プレビューの寿命**: `CadWorkspace` の effect が、選び直し・コマンドの変化（`sameCommand`）・文書の版の変化で消す。採用の結果を待つ間の版の変化は
    その採用が書いたものなので、注意を出さずに消す。応答は `attempt`（種類・依頼の ID・案件）と照合し、別の依頼・別の案件の応答は使わない。
    応答が 15 秒来なければ、書けたか分からないと伝える（書けていれば図面文書の配り直しで分かる）。
  - **採用・取り消し・やり直し**（native `adopt` / `undo` / `redo`）: `store::update(doc, Some(base_version), Change { Gui, command.summary() }, …)` の中で
    `apply` と `validate` をもう一度行い、違反があれば書かない。版が違えば `Conflict`（`gfp:plan-edit` の `conflict: true`）。取り消し・やり直しは
    `store::undo` / `redo` に画面の見ている版を渡す。どれも、図面文書の事実を配り直してから結果を返す（書けたときは新しい版と履歴、書けなかったときは今の版）。
    結果を先に返すと、配り直しが届くまで画面は古い形と古い版のままで、続けて押した取り消しが古い版を前提にして版の違いになる。
    画面は、結果が届くまで依頼を保ち（重ねて頼めない）、採用を待つ間の版の変化ではプレビューを注意なしで消す。
    検証に通らない文書（すでに違反がある）への採用は、その違反を直すコマンドでない限り書かない（Agent の `plan_patch` と同じ決まり）。
  - **指せる文書**: `GFP/<名前>.gfp`（`GFP/` 直下の `.gfp`）だけ。`plan_view::gather` が配る範囲と同じ。名前は通常の要素 1 つで、区切り・`..`・
    ドライブ名（Windows の `C:x.gfp` は join で案件フォルダの外を指す）を含まない。サブフォルダ・履歴の中の版・symlink は指せない。
    `:` はどの OS でも拒む（検査を 1 つの環境で固定するため）。macOS で名前に `:` を含む文書（Finder では `/` と見える）は、一覧には出るが画面からは直せない。
  - **版と履歴の配信**（native `plan_view::gather`）: 文書ごとに `version`（本文の sha256。検証に通らない文書にも付く。取り消しで前の版へ戻せるように）と、
    `history`（`store::history` を直近 30 段に絞った `HistoryView`。`total`・`head`・`can_undo`・`can_redo`・`external_change`）。読めなければ `history_error`。
    `store::history` は索引の形だけを確かめ、過去の版の中身は開かない（毎 turn 呼ぶため。中身の照合は書くとき・戻すとき）。
    記録されていない変更があるとき（`external_change`）は、取り消しはできる（先に今の本文を「外部」として記録してから一つ前へ）。やり直しはできない。
  - **平面図を文書から描く**: native は、Agent の図が今の文書と合わない階（その階の図に幾何が付かない = 古い・無い・範囲が違う）に、`floors[].svg` として
    `cad_plan::svg::render_floor` の図を付ける。`viewForStep` が、平面では `floors[].svg` があればその図と幾何（`derived: true`）、無ければ Agent の図を選ぶ。
    下図では Agent の図があればそれを使い、無い階だけ文書の図で場所を作る。並びは文書の階の順、文書にもう無い階の図は後ろ。
    3a の「文書より古い図では選べない」は、文書を読めないとき（`floors` が届かない）だけ残る。
  - **通り芯**: 選択の種類は `grid_x` / `grid_y`（X と Y で同じ名前を付けられるため、軸を種類に含める）。当たりは cad-plan が返す破線の線分（`line`）を
    太い透明な `<line>` にする。層の順は 部屋 → 通り芯 → 壁 → 開口 → 点。文書の位置は `at_mm`。通り芯は建物で共有なので、どの階の図から選んでも同じ線で、
    コマンド（`move_grid`）は階を持たない。立体には通り芯の形が無いので、立体では示さない（札と履歴は出る）。
  - **応答が来ないとき**（15 秒）: プレビューは書かないので取り直しを促す。書く依頼は、書けたか分からないと伝える（履歴と図で確かめられる）。
    版の違いで断られたときの文言も依頼の種類で分ける（採用はプレビューの取り直し、取り消し・やり直しは今の形と履歴の確認）。

- 単位 3d の一切れ目（図の上でドラッグして値を決める、REQ-021）:
  - **考え方**: ドラッグは、数値の欄の別の入れ方。作るのは `EditChange`（欄に入れるのと同じ形）だけで、コマンド・プレビュー・採用は 3c の道をそのまま通る。
    図面文書の側（cad-plan）にも native にも、新しい操作を足していない。
  - **計算**（`apps/cad/drag.ts`、純関数）: `dragTarget` が、掴める要素と今の値を返す（通り芯・点・開口。開口は壁の from → to の向きも）。
    開口の向きは、開口の多角形の最初の辺から取る。cad-plan の帯（`layout::OpeningShape` の `strip_with_normal(j1, j2, …)`）は j1 → j2 の辺から始まり、
    j1 → j2 は壁の from → to の向き。壁の端の点は引かない。幾何の `points` には文書の点ノードしか入らず、ふつうの書き方（通り芯の交点 `X1/Y1` を結ぶ壁）
    では見つからないため（レビューで見つかった。最初の作りでは、見本の家の開口が掴めなかった）。
    `dragChange` が、動かした量（図の座標、mm）と縮尺から新しい値を作る。今の値に足すだけで、図の原点は使わない（図の y は下向きなので、文書の y は逆に数える）。
    10 mm 刻みに丸め、その向きの動きが画面で 4 px 未満なら今の値のまま返す（動かしていない軸の値を、丸めて別の値にしない）。
    「動かしていない」を mm で決めると、図が縮んで見えているとき（全体表示で 1 px がおよそ 20 mm）に、1 px のぶれでもう一方の値が変わる。
    `dragOffset` は、仮の図形を丸めた後の値の位置へずらす量。`hasChange` が偽なら、離しても何も頼まない。
  - **図の縮尺**: 図の 1 px が何 mm かは、`mmPerPixel(viewBox, 層の箱)`。層は `<img>` を測った箱に `xMidYMid meet` で重ねているので、縦横の大きい方。
    `getScreenCTM` は使わない（疑似の DOM に無く、箱はすでに測っている）。見出しの置き場だけ、層の `getBoundingClientRect` から求める（`clientToViewBox`）。
  - **図面パネル**（`PlanPane`）: 掴める図形に `onPointerDown`。押したときに、今の値・縮尺・仮の図形の形を控える（`Press`）。
    Agent の turn のたびに同じ図が届き直し、層の図形は作り直されるので、控えた値で続ける。動きと離す操作は、押している間だけ窓で受ける
    （図形の外へ出ても、図形が作り直されても届く）。`setPointerCapture` も試みるが、作り物の event では失敗するので、失敗しても続ける。
    4 px 動いたらドラッグ。ドラッグ中は `dragging` の signal が仮の図形（掴んだ図形の写し）と見出しを出す。どちらも当たりにしない。
  - **離したとき**: 値が変わっていれば `onDrag(掴んだ要素, 新しい値)` を呼ぶ。`PlanPane` は選択も図面文書も変えない。
    `CadWorkspace` の `applyDrag` が、掴んだ要素を選び、下書きに新しい値を重ねて、`askPreview` を呼ぶ。
    選び直したときは、3a からある effect が欄と下書きを今の値に揃える（前の要素に打ちかけた値を持ち越さない）。同じ要素なら揃え直さないので、
    ほかの欄に打った値は残る。欄（`initial`）には下書きの値を書き直す。欄は `initial` が変わるたびに書き直されるので、文書の値のままだと、
    ほかの欄に打った値が見た目だけ消える。
  - **直後のクリック**: ドラッグを離すと、ブラウザは続けてクリックを届ける（届く先は、掴んだ図形か、離した場所の図形や余白）。
    `swallowClick` が立っている間は、選び直さず、選択も外さない。次に層を押したときに戻す。
  - **やめ方**: ドラッグ中の Escape（窓の capture で受け、ほかの部品に渡さない。押しただけの間は手を出さない）、ブラウザがポインタを取り上げたとき、
    窓が前面でなくなったとき、文脈メニューが出たとき、ボタンを押していない動きが届いたとき（離す操作が届かなかった）、見ている図が別の図に替わったとき、
    受け口（`onDrag`）が無くなったとき（STEP の移動・応答待ち）、掴んだ要素の値か図の枠（viewBox）が届いた図で変わったとき
    （`dragTarget` を引き直して控えと比べる）、部品が外れたとき。どれも値を渡さない。掴める図形を次に押したときも、前の押しを片付けてから始める。
    図が替わったかは、図のパスの値で比べる（図は届くたびに作り直されるので、signal の変化では比べない）。
  - **動かしていない値**: `dragChange` は、その向きに 4 px 動かしていない値を返さない（`EditChange` に入れない）。`applyDrag` は下書きに重ねるので、
    その欄に打ってあった値はそのまま残る。見出しには、動かした向きだけを出す（今の値を「そのまま」と見せない）。
  - **応答待ち**: `CadWorkspace` は、平面の STEP で、依頼の応答を待っていないときだけ `onDrag` を渡す。渡していない間、層に `draggable` の class は付かない。
    STEP を見るのは、下図の STEP にも同じ平面図（同じパス）が出て、図の切り替えではドラッグをやめないため（下図には選ぶ層が無いが、
    押している間の窓の受け口は残る）。
  - **プレビュー中のドラッグ**: 図面パネルが見せているのはプレビューの形なので、掴んだ値もプレビューの値。新しい値は絶対値で渡り、
    `commandFor` は図面文書の値と比べてコマンドを作る。文書の値へ戻すドラッグでは、コマンドが無くなり、プレビューが消える。
  - **通り芯の丸い記号**: `GridLine.bubble`（中心と半径、図の座標）が届いた通り芯だけ、同じ `data-kind` の `<circle class="bubble">` を置く。
    線と同じ選択・同じドラッグ。`hitTest` も丸い記号の中を通り芯とする。位置や半径を画面で作らない（描画の定数を写さない）。
  - **見た目**: 掴める図形は、動く向きの指の形（`ew-resize` / `ns-resize` / `move`）。仮の図形は破線で、太さは図の縮尺に依らない（`non-scaling-stroke`）。
    見出しは画面で 13 px。指の右上に出し、図の右寄りでは左へ、上の端では下へ寄せる（層の外は切れる）。
  - **文書から描いた図の印**: 図面パネルの見出しに「図面文書から描いた図」と出す（`PlanSheet.derived`）。下図の画像が入らない理由が分かる。
    プレビュー中の図は、まだ文書に無い形なので「プレビューの形（まだ書いていません）」と出す（`applyPreview` が文書に `previewing` を付ける）。
  - **履歴の札**: 選んだ要素の文書（選んでいなければ今の図面文書）の履歴を、平面と立体の STEP に出す。新しい順、いまの版に印、取り消した段は薄く。
    誰の変更か（画面 / Agent / 外部）と見出し（画面のコマンドは `Command::summary`、Agent は tool 名と要点）を出す。

## やってはいけない

- STEP を図面文書の完了バッジにしない。検証の合格・面積の整合は `plan_read` / `check` の結果であり、STEP の位置ではない。
- 画面で検証を別実装しない。`cad_plan::validate` の結果をそのまま出す（Agent が見るものと同じ）。
- 頼み方の文に、画面で選んでいない値（天井高・縮尺・通り芯）を入れない。Agent が資料か利用者に確かめる。
- 清書物の一覧を納品・検収の記録にしない（納品は spec 38 の共通機能）。更新時刻は生成元の文書やハッシュの証明ではない。
- 幾何を TS で計算し直さない（壁の厚みの多角形、y の反転、余白）。描画とずれたら当たりが狂う。`floor_geometry` の値だけを使う。
- 当たり判定の層に案件フォルダの SVG の中身を入れない（design 16）。層は native が配った幾何から画面が作る透明な図形だけ。
- 3a の画面は文書を書かない。相談文は今の値を添え、他を変えないと書く。古い選択（図面文書に無い名前）は「見つからない」と出す。
- 立体の形が変わるたびに canvas やカメラを作り直さない（視点が戻ってしまう）。差し替えるのは `model` だけ。
- 立体の面の当たりを、平面の幾何から TS で作らない。壁の切り方・開口の箱は `cad-plan` の `orbit_scene` の値だけを使う。
- 参照文に頼みごと（`plan_patch` など）を書かない。何を頼むかは利用者が書く。値の届かない要素に値を作って書かない。
- プレビューなしで書かない。採用は、利用者がプレビューを見て押したときだけ。プレビューの依頼で文書や履歴に触らない。
- 文書の版を確かめずに書かない・戻さない。採用にはプレビューを作った版、取り消し・やり直しには画面が見ている版を必ず渡す。
- 図面文書を `store` を通さずに書かない（native から `std::fs::write` しない）。Agent の書き込みと排他・履歴を分けると、取り消しが Agent の編集を壊す。
- 壊れた履歴の索引を推測で直さない・空で作り直さない。理由を伝えて、取り消し・やり直しを出さない。
- プレビューの値で入力欄や「今の値」を書き換えない。今の値は文書の値。
- 履歴の一覧を納品・検収・承認の記録にしない。版の並びであって、誰かが内容を確かめた印ではない。
- 保存済みの 3D の図を「今の形」として扱わない。操作する形は文書から。図は静止画と、向き・積む階の指定にだけ使う。
- `ElevationReport.wall_net_m2` を壁の仕上数量として出さない（柱の見付の控除は `plan_quantities` の仕事）。
- 展開図と部屋を名前で照合しない。紐付けは `ElevationReport.room` だけ（2b）。`room` の無い展開図と、`room` が平面に無い部屋を指す展開図
  （部屋の改名等）は「平面と紐付かない」枠に理由つきで出し、見出しにも「（平面に無い部屋）」と注記する（`unlinkedElevations` / `roomLinkLabel`）。
- `quantity_scope` の空配列を「記入済み」と見せない。`Report.errors` があるときは cad-plan が算出しないので、違反を直すよう示す。
- 案件フォルダの SVG を inline にしない（design 16）。`PlanPane` の `<img>` を通す。
- 頼み方の**例文**（`stepPrompt`）に実案件の寸法・室名を入れない（Agent が例を答えとして写す。design 16「instructions の例」）。
  画面で選んだ階・部屋・展開図・資料の頁は対象なので入れてよい（REQ-008）。選んでいない値（天井高・縮尺・通り芯）は入れない。
- 単位 1 の画面から図面文書を書かない。書くのは Agent の `plan_write` / `plan_patch`（GUI 編集は単位 3）。
- `estimate-work-tasks` の class 名は CAD でも流用している。名前の整理は別作業で、CSS の意味を変えない。
- `renderCad` を渡さない経路（fixture・旧画面）を壊さない。

- 単位 3d の二切れ目（開口の新設と削除、REQ-022）:
  - **計算**（`apps/cad/opening.ts`、純関数）: `placeOnWall` が、押した点を壁の芯へ写して位置（from から開口の中心まで）を決める。芯は、cad-plan が
    幾何に添える `axis`（壁の from → to、SVG 座標、小数 1 桁。多角形からは推し量らない）。10 mm 刻み（`drag.ts` の `DRAG_STEP_MM`）に丸め、幅の半分より内側の刻み
    （下限は切り上げ、上限は切り捨て）に寄せる。置ける刻みが無い壁は null。
    `openingCommand` が作りかけ（`OpeningDraft`）から `add_opening` / `remove_opening` を作る。寸法が数でない・正でない間は null。扉の sill は null。
    採用した後に選ぶ開口の名前は、native がプレビューに載せる `added`（cad-plan の `AppliedEdit::added`）を使う。形の差分からは探さない。
    芯の長さが 0 の壁（形が読めていない）は「形が図面文書から読めない」と出し、長さのある壁で置けないときは「短い」と出す。
  - **作業場**（`CadWorkspace`）: `placing`（置く種類）と `draft`（作りかけ）の 2 つの signal。`draft` があれば、`command()` は選択の値でなく作りかけから作り、
    プレビューの対象の文書も作りかけのもの。プレビューの寿命の effect も、作りかけの文書とコマンドで比べる。図の上で選ぶと（`select`）、足す作りかけはやめ、
    消す作りかけは同じ開口のときだけ残す。値の欄に打つと、消す作りかけはやめる。採用が成功したら、足した開口を選ぶ・消した開口の選択を外す。
    置いている間の Escape は窓の capture で受け、ほかの部品に渡さない。置いている間はドラッグの受け口を渡さない。
  - **図面パネル**（`PlanPane`）: `placing` の間は、壁の押下を `onPlace`（押した点は `clientToViewBox` で図の座標に）で渡し、ほかの図形と余白の押下は無視する。
  - **名前と見出し**: 名前を決めるのは cad-plan（採番）。履歴の見出しも、文書を見て決めた名前で作る（文書付きの入口。native が使う）。
  - **遅れた結果**: 書く依頼（採用・取り消し・やり直し）が 15 秒で時間切れになったら、その依頼を `late` に控える。後から同じ依頼の結果が届いたら、
    今の依頼の印には触らずに受け取り、成功なら「採用しました」と出し、その採用が足した開口を選ぶ（3c では遅れた結果は使わなかった。
    足す作りかけが残って、同じ開口をもう一度足せてしまうので変えた）。選ぶ名前は、採用の依頼に持たせた `added`（採用したプレビューのもの）で、
    その後に受け取った別のプレビューの名前ではない。作りかけの札は、採用したコマンドと同じときだけ片付ける（時間切れの後に寸法を直していたら残す）。
    札を残すときは何も選ばない（足す作りかけがある間は何も選ばない、の決まりを保つ）。消す採用では、その開口（同じ文書・階・名前）を選んでいたときだけ選択を外す。控えている採用がある間の版の変化（自分の採用が書いたもの）では、
    「図面文書が変わった」とは出さない。案件が変わったら控えを捨てる。
- 単位 3d の三切れ目（壁の新設と削除、REQ-023）:
  - **計算**（`apps/cad/wall.ts`、純関数）: `snapPoints` が壁の端に使える点を並べる（名前付きの点を先、通り芯の交点 `X/Y` を後。同じ所なら名前付きの点が勝つ）。
    `nearestPoint` が押した所から半径の中で一番近い点を返す（無ければ null）。半径は図の 12 px（`WALL_SNAP_PX`）を、図の 1 px が何 mm かで mm に直したもの。
    `wallCommand` が作りかけ（`WallDraft`）から `add_wall` / `remove_wall` を作る。厚さが数でない・正でない、両端が同じ間は null。高さと名前は null（cad-plan に任せる）。
  - **作業場**（`CadWorkspace`）: `placing` に `"wall"` を足し、`wallStart`（選んだ始まりの点と、押した図の文書・階）を持つ。`placing` が変わると `wallStart` は忘れる。
    2 つ目の点で作りかけを作ってプレビューを頼む（`place` と同じく、置くのをやめ、選択を外す）。別の図（文書・階）を押したら、そこを始まりにし直す。
    作りかけは開口と同じ `draft` に入れ、`draftCommand` が種類で `openingCommand` / `wallCommand` を選ぶ。選び直したときに残すのは、消す作りかけと同じ要素を選んだときだけ。
    採用の後は、足した壁を選ぶ（作りかけが残っていれば選ばない）。消した壁を選んでいたら外す。
  - **図面パネル**（`PlanPane`）: `placingPoint` の間は、図形でも余白でも、押した点（図の座標）と図の 1 px が何 mm かを `onPlacePoint` で渡す。選ばない。掴めない
    （作業場が `onDrag` を渡さない）。
  - **native**: 変えていない。コマンドは cad-plan の `Command` として渡り、プレビューの `added` も開口と同じ経路で壁の名前を運ぶ。
- 単位 3d の四切れ目（部屋の分割、REQ-024）:
  - **計算**（`apps/cad/room.ts`、純関数）: `outlinePoints` が、その部屋の輪郭（芯の輪の辺）の上にある点を `snapPoints` から選ぶ（辺からの距離 1e-3 mm 以内。
    cad-plan の `same_pt` と同じ）。`splitName` が新しい部屋の既定の名前（「元の名前-2」から、使われていない番号まで）。`splitCommand` が `split_room` を作る
    （名前の前後の空白は落とし、空なら null。壁は `WALL_DEFAULTS` の間仕切り 120 mm）。`wall.ts` の `nearestOf` が候補の中で一番近い点を返す。
  - **作業場**（`CadWorkspace`）: `placing` に `"split"` を足し、`splitTarget`（分ける部屋と、その図の文書・階）を持つ。始まりの点は壁と同じ `wallStart`。
    `placing` が変わると `wallStart` を忘れ、`"split"` でなくなれば `splitTarget` も忘れる。分ける部屋の図（同じ文書・階）でだけ点を受ける。
    作りかけ `SplitDraft` は `draft` に入れ、`draftCommand` が `splitCommand` を選ぶ。採用の後は、`added`（新しい部屋の名前）の部屋を選ぶ（作りかけが残っていれば選ばない）。
  - **壁を足すときのヒント**: 始まりの点の階も示す（「1F の a から」）。2F のタブに移っても前の階の点だと分かるように。
- 単位 3d の残り（既存の点が無い所に点を作って壁を足す・部屋を分ける、REQ-023・024）:
  - **図の原点**（`plan.ts` の `FloorGeometry.origin`、`viewer.ts` の `drawingOrigin`）: cad-plan が `FloorGeometry.origin: [origin_x, origin_y]`（SVG 座標 `(0, 0)` に当たる文書座標、丸めなし）を返す（PR #235）。`drawingOrigin` は `geometry.origin` があればそのまま使い、無ければ従来の通り芯・名前付き点からの逆算に落とす。点も通り芯も無い階でも `doc_x = origin[0] + svg_x`、`doc_y = origin[1] - svg_y` で変換できる。
  - **新設点の候補**（`edit.ts` の `NewPoint`、`wall.ts` の `pickWallPoint` / `newPoints`、`room.ts` の `pickOutlinePoint`）:
    - `pickWallPoint(g, at, radius)` は、(1) 半径 `radius`（12 px）内の既存の点（`nearestPoint`）→ (2) 半径内の既存の壁の芯（`w.axis`）の上に写して 10 mm 刻みに丸めた点 → (3) 自由位置を 10 mm 刻みに丸めた点 の順で `SnapPoint` を返す。
    - `pickOutlinePoint(g, room, at, radius)` は、(1) 半径内の輪郭上の既存の点（`outlinePoints`）→ (2) 半径内の輪郭の辺の上に写して 10 mm 刻みに丸めた点 を返し、輪郭から半径の外は `null`。線分の上の丸め（`snapOnSegmentDoc`）は、水平・垂直の辺では固定軸の正確な文書座標を保って移動軸を 10 mm 刻みに丸め、斜めの辺では始点からの距離を 10 mm 刻みに丸めて線分上に置く（cad-plan の `same_pt` < 0.001 mm を必ず満たす）。
    - 丸めた座標が既存の点や通り芯の交点と `same_pt`（< 0.001 mm）で一致するなら、新設点を作らず既存の点を返す。
    - 新しく作る `SnapPoint` は `doc: [doc_x, doc_y]` と仮参照名 `"新しい点 (x, y)"` を持ち、`newPoints([from, to])` が `points: NewPoint[]` を組み立てて `add_wall` / `split_room` に載せる（既存の点だけのときは `points` を省く）。cad-plan が文書全体で未使用の最小の `P<n>` を採番して `point` を挿入し、壁・部屋と 1 つの編集として返すので、取り消し 1 回で新設点も一緒に戻る。

## 検証の対応

- `apps/cad/workspace.test.ts`: STEP の定義、図の選び方、相談文。実 App の DOM で 6 STEP の移動・下書き保持・送信なし・
  STEP 復元・図の切替・相談文の対象・入力中の文章の保全。単位 2: 展開図の無い部屋と面積の差、頼み方の tool 名と引数、
  平面の違反・注意・部屋表・読めない文書、下図の資料選択、展開図の要確認と起こす札、数量と清書の札。
- `plan_view::tests::reads_the_report_and_exports_of_each_document`: native が検証結果・読めない理由・清書物を配る。
- `apps/estimate/phases.test.ts`: `cad_step` の往復と未知の値。
- `auth::estimate_workspace_contract_tests::pane_round_trip_preserves_cad_step`: native の往復。
- `scripts/test-cad-workspace.mjs`: 実 WKWebView で 6 STEP、STEP ごとの図、図面タスクの位置、下書き保持、送信なし、画面往復・案件切替・再 mount での STEP 復元、図面パネルと 3D の大きさ（`GFP_CAD_FIXTURE_DIR` に `gfp-plan` が描いた実 SVG を置くと本物の図で確かめる）。
- `scripts/test-package-switcher.mjs`: CAD 画面に 6 STEP と折りたたみ内の図面タスクがあること（切替・復元の検査は共通画面のもの）。
- 単位 3b: `apps/cad/orbit.test.ts`（面の部材・光線での選択・強調と復帰・開口の当たり箱・階の絞り込み・形の検査・同じ内容の判定）、
  `apps/cad/select.test.ts`（参照文、幾何なしの見出し）、`apps/cad/workspace.test.ts`（選択の共有と外れる条件、参照の追記、古い選択、
  3D の図が無い文書の立体、文書の値での札、古い図の注意の出し分け）、`plan_view::tests::derives_the_orbit_scene_and_floor_values_from_the_document_itself`、
  `scripts/test-cad-workspace.mjs`（実 WebGL でのクリック選択・強調の画素・ドラッグでは選ばない・開口・階の切替・文書の変化で視点を保つ・
  平面との共有・静止画の切替。押す場所は App と同じ `fitOrbitCamera` と `pickOrbit` で求める。`GFP_CAD_SNAPSHOT=axo` で立体を撮る）。
- 単位 3c: `apps/cad/edit.test.ts`（コマンド・プレビューの差し替え・面積の変化）、`apps/cad/select.test.ts`（通り芯の当たり・見出し・相談文）、
  `apps/cad/workspace.test.ts`（プレビュー・採用・版の違い・履歴・文書の図・通り芯の DOM）、`plan_edit::tests`（プレビューは書かない、採用・取り消し・
  やり直し、指せる文書、通り芯、応答の形）、`plan_view::tests::{renders_the_floor_from_the_document_when_no_saved_figure_matches_it,
  tells_the_version_and_recent_history_of_each_document}`、`auth::…::parses_pane_plan_edit_commands`、`scripts/test-cad-workspace.mjs`
  （架空の native の応答で、プレビュー・採用・取り消し・やり直し・通り芯を実 WKWebView で。`GFP_CAD_SNAPSHOT=preview` でプレビュー中を撮る）。
- 単位 3d の一切れ目: `apps/cad/drag.test.ts`（縮尺・ドラッグと見なす動き・掴める要素・値と刻み・仮の図形のずれ・見出し・画面の点から図の座標・見出しの置き場）、
  `apps/cad/select.test.ts`（丸い記号の当たり）、`apps/cad/planpane-drag-dom.test.ts`（図面パネル: 選ぶだけの動き、仮の図形と見出し、離した所の値、
  直後のクリック、Escape、値が変わらないドラッグ、点と開口、壁と部屋、丸い記号、受け口が無い図と右ボタン、届き直し、図の切り替え、窓の前面、
  届かなかった離す操作、ほかのポインタ、窓への登録、見出しの置き場）、`apps/cad/cadworkspace-drag-dom.test.ts`（作業場: 選ぶ・欄に入れる・プレビューを頼む・
  書かない、採用、選び直し、ほかの欄の値、打ち直した欄、プレビュー中、応答待ち、文書の値へ戻す）、`scripts/test-cad-workspace.mjs`
  （実 WKWebView で、指の形・仮の線の位置・見出しの大きさと場所・離した後の欄とプレビュー・書いていないこと・Escape・縮んだ図。
  押す・動かす・離すは作り物の `PointerEvent`。`GFP_CAD_SNAPSHOT=drag` でドラッグ中を撮る）。
- 単位 3d の二切れ目: `apps/cad/opening.test.ts`（既定の寸法、壁の芯への写し、端に寄せる、短い壁、コマンド、増えた開口）、
  `apps/cad/cadworkspace-opening-dom.test.ts`（置く・窓・置いている間の押下と Escape・短い壁・採用と選択・寸法を直す・選んでやめる・
  置いている間の余白とドラッグ・消す・消すのをやめる・ボタンの出る STEP と応答待ち）。
- 単位 3d の三切れ目: `apps/cad/wall.test.ts`（吸着候補・一番近い点・コマンド）、`apps/cad/cadworkspace-opening-dom.test.ts`（壁を足す・採用・消す・階またぎ）。
- 単位 3d の四切れ目: `apps/cad/room.test.ts`（輪郭の上の点・既定の名前・コマンド）、`apps/cad/cadworkspace-opening-dom.test.ts`（部屋を分ける・名前の変更・輪郭外と別階の拒否・トグル解除・STEP と応答待ち）、`plan_edit::tests::splitting_a_room_names_the_new_room_in_the_preview_and_undo_restores_both`。
- `mise run check`。実案件と実際の Agent での確認は案件のコピーで別記録。

## Status log

- 2026-12-01: iPhone 既定の HEIC / HEIF 手書き図面写真の純 Rust 自動 JPEG 変換。`gfp-app` に C 依存なしの `heic-decoder`（MIT/Apache-2.0、`irot` / `imir` / `clap` 適用）と `image` を追加し、`app/case_view.rs` に `is_heif_bytes`（ISO BMFF `ftyp` 判定）と `heic_to_jpeg`（`probe` で 64 MP 上限検査 → 展開 → 透過があれば白背景合成 → JPEG 品質 92 エンコード）を実装した。`save_sketch_file` は拡張子 `.heic` / `.heif` または HEIF バイト列を受け取ると保存先拡張子を `.jpg` にして JPEG を書き込み、`render_page` は案件フォルダ直置きの `.heic` / `.heif` や `.tif` / `.tiff` も元ファイルを書き換えずにメモリ上で JPEG / PNG へ変換して data URL を返す（PDF 以外の未知形式は `pdftoppm` を呼ばずに拒否）。UI 側（`workspace.ts` の `nextSketchFilename`、`CadStepCards.tsx` の `accept`）も `.heic` / `.heif` を明示許可しつつ推奨保存名を `.jpg` に揃えた。

- 2026-11-30: 手書き図面から CAD に落とし込む初手フローの整理と取り込み・原図プレビュー・基準グリッド選択。STEP 1 のラベルを「手書き・下図」に変え、`CadWorkspace.tsx` で STEP 1 にまだ図面シートが無いときは空の `PlanPane` を出さず「手書き図面・撮り直し」札を最上段に出す一本道レイアウトにし、既存 PDF を下図として敷く（`plan_trace`）札は `<details class="cad-workspace-card cad-underlay-details">` の折りたたみにしまった。`workspace.ts` に純関数 `sketchActionLabel`（対象の階が未作成なら「手書き図面からCADを起こす（チャットで頼む）」、既存なら「手書き・撮り直しを反映（チャットで頼む）」）、`importedSketchPath`（選んだファイルの拡張子を保ったまま重複しない次の連番パスを導く）、`cadQuickAction`（図面文書に階がまだ無ければ最新の手書き・資料から初回書き起こし、階があれば平面 STEP の検証・要確認整理を返す）を追加し、`sketchRetakePrompt` に基準グリッド（910 mm 尺 / 1000 mm メーター / 指定なし）の引数を足した。native（`auth/mod.rs`・`app/case_view.rs`）には `PaneCommand::ImportSketch`（`save_sketch_file` で案件フォルダ外・`GFP/`・隠しファイル・既存ファイル上書きを拒否して保存し、`echoes_scan_sources` 後に `gfp:sketch-imported` を返す）と、`render_page` での画像ファイル（`.jpg` / `.jpeg` / `.png` / `.webp` / `.gif`）の直接 data URL 返却を追加した。`CadStepCards.tsx` の STEP 1 では「手書き図面・撮り直し」札を 1 枚目（主役）に置き、3 ステップ導入ガイド（`.cad-sketch-steps`）、「写真・PDFを取り込む」（ファイル選択・ドロップ）、基準グリッド選択、カード内の「手書き原図プレビュー」、平面 STEP への移動ボタン（`onOpenPlanStep`）を配線した。あわせて `CadWorkspace.tsx` の STEP 1 見出しと `ProjectWorkflow.tsx` の案件ホーム（一貫フロー STEP 2 · CAD）から `cadQuickAction` を呼べるようにした。

- 2026-11-27: 手書き図面・実測メモの「撮り直し（連番・差分更新）」と図面文書の状況サマリバー。`workspace.ts` に純関数 `sketchFiles`（画像・PDF を `mtime_ms` 降順で抽出）、`nextSketchFilename`（既存の連番を引き継いで `+1` し重複を避ける推奨ファイル名）、`sketchRetakePrompt`（階の有る無しに応じて差分 `plan_patch` または新規書き起こしを頼む）、`elevationSketchPrompt`（`source` 属性付きの展開図更新を頼む）、`cadDocumentSummary`（階・部屋・展開図・違反・注意・要確認・清書物・履歴段数の要約）を追加し、`CadStepCards.tsx` と `CadWorkspace.tsx` に配線した。あわせて `scripts/release/mac.py` の `install` で起動中の `~/Applications/GFP.app` を `SIGTERM` で自動停止して差し替え・再起動できるようにした。

- 2026-11-24: CAD 作業場の STEP 5「数量」（`CadStepCards.tsx`）から、展開図の数量候補（`plan_quantities`）を積算案へ引き継ぐ相談文（`quantitiesHandoffPrompt`、spec 16 REQ-PLAN-014 の引継ぎ境界に準拠）を差し込むボタン（違反あり・展開図なしでは無効）と、積算パッケージの「数量拾い」STEP へ切り替えるボタンを追加した。あわせて STEP 6「清書」から共通の「成果品・納品」画面を開くボタンを置いた。

- 2026-11-24: 単位 4。共通パッケージ「成果品・納品」（`screen: "delivery"`、`workspace/components/DeliveryScreen.tsx`）から、図面文書ごとの清書物（`exports`）の一覧表示、`PDF` / `DXF` / `GLB` の `plan_export` 依頼文の差し込み、および CAD 作業場の STEP 6「清書」への移動を接続した。

- 2026-11-22: 単位 3d の四切れ目。部屋の分割（REQ-024）。部屋を選んで「この部屋を分ける」から輪郭の上の 2 点を押し、新しい名前（既定「元の名前-2」）で
  プレビューしてから採用する。分けた線に沿って間仕切り 120 mm の壁も足す（利用者の裁定）。cad-plan の側は cad lane。壁を足すときのヒントに階を出す。

- 2026-11-21: 単位 3d の三切れ目。壁の新設と削除（REQ-023）。「壁を足す」から始まりと終わりの点（名前付きの点か通り芯の交点、12 px で吸着）を押し、
  間仕切り・厚さ 120 mm でプレビューしてから採用する。選んだ壁は「この壁を消す」。乗っている開口も一緒に消える。cad-plan の側は PR #230（cad lane）。

- 2026-11-21: 工程（`gfp:phases`）と積算（`gfp:estimate`）の配信にも、図面文書と同じ集めの番号 `seq` を付けた。画面は種類ごとに
  案件の最後の番号を覚え、それより古い配信を捨てる（`project-view.ts` の `fresh`）。deep レビューの後回しはこれで無くなった。

- 2026-11-20: 開口を置く位置を、壁の多角形から推し量らず、cad-plan が返す壁の芯 `axis` から決める。採用後に選ぶ開口の名前は、
  native がプレビューに載せる `added`（cad-plan の `AppliedEdit::added`）を使い、形の差分（`addedOpening`）をやめた。cad-plan の側は PR #227（cad lane）。
  これで deep レビューの後回しのうち、壁の新設の前に入れる分は済んだ。

- 2026-11-20: `CadWorkspace.tsx` から、STEP ごとの札（下図の階と資料の選び方、平面の検証結果と部屋の表、展開図、数量、清書物）を
  `CadStepCards.tsx` へ移した。表示と頼み方だけで状態は下図の選択欄だけ。値はプレビューを当てた後の図面文書から読む（今までと同じ）。
  続けて、編集の依頼と応答（照合・時間切れ・遅れて届いた結果・プレビューの寿命・知らせる文言）を純関数の状態遷移
  `edit-session.ts` へ移した。`CadWorkspace` に残るのは IPC の送受信・timer・選択の書き換えだけ。見せているプレビューは memo で読み、
  待つ印や知らせが変わっても図を作り直さない。動きは変えていない（deep レビューの後回しの 2 つ）。

- 2026-11-20: 図面文書の配り直し（`gfp:plan`）に、集め始めた順の番号（`seq`、native の `plan_view::next_seq`）を付けた。画面は案件ごとに最後の番号を覚え、
  それより古い配信を捨てる（`project-view.ts` の `receivePlan`）。配り直しは turn の完了・図面 MCP の結果・画面の採用などから並んで走り、画面の採用より前に
  読み始めた配り直しが後から届くと、新しい版を古い版で上書きしていた（team-b の deep レビュー）。番号の無い配信は今までどおり受け取る。

- 2026-11-20: 単位 3d の二切れ目。開口の新設と削除（REQ-022）。「扉を足す」「窓を足す」から壁を押して置き、プレビューしてから採用する。
  選んだ開口は「この開口を消す」。名前と履歴の見出しは cad-plan が決める（cad lane）。

- 2026-11-17: 単位 3d の一切れ目。平面の図の上で、通り芯・点・開口をドラッグして値を決める（REQ-021）。離した所の値でプレビューを頼み、
  書くのは採用したときだけ。値は 10 mm 刻み。画面だけの変更で、cad-plan と native のコマンドは 3c のまま。
  通り芯の端の丸い記号は、`cad-plan` が幾何（`bubble`）を返した通り芯だけ当たりにする（cad lane に依頼、slug `cad-plan-grid-bubble`）。
  確かめていないこと: 実際のマウス・トラックパッドでの操作（検査は作り物の event）。
  独立レビューで直した: 開口の向きを壁の端の点からでなく開口の形から取る（交点を結ぶ壁の開口が掴めなかった）、「動かしていない」を画面の px で決める
  （縮んだ図で縦のぶれが値を変えた）、ボタンを押していない動き・文脈メニュー・STEP の移動・掴んだ値の変化でやめる、動かしていない欄の打った値を残す。

- 2026-11-16: 平面の図面パネルに「大きく開く」を足した。GPU で描く専用の表示域を開く（design 42）。`GFP_PLAN_RENDER=gpu` のときだけ出る。
  図面パネルの平面図と、図の上で選ぶ層は変えていない。
- 2026-11-15: 語彙の変更（決まりは `CLAUDE.md` の「語彙」）。
  - 利用者の Claude / Codex CLI を指す「相棒」「エージェント」を「Agent」にした（画面の文言・注釈・文書）。和文との間は半角の空き。
  - 「相棒」には 2 つの意味があった。チャットの入れ物（開閉・左右）を指していた所は「チャット」「チャットパネル」にした。
  - 相手の名を入れていた頼むボタン「この修正を相棒に頼む」「描き直しを相棒に頼む」は、「この修正をチャットで頼む」「描き直しをチャットで頼む」にした。
    立体の「描き直しを依頼」も「描き直しをチャットで頼む」に揃えた。ほかの頼むボタンの名前は変えていない。
    CAD 作業場では、名前を変えたこれらのボタンは、入力欄が空なら下書きを入れる。入力中の文章があれば入れずに、そう知らせる。どちらの場合も送信はしない。
  - Agent へ渡す文で変えたのは `cadMessage` の見出しだけ。「相棒が取った写しへ切り替えないでください」を、相手を呼ばない
    「その写しへ切り替えないでください」にした。
  - 図が古いことの注記は、「相棒が直したあと、まだ描き直していません」を「まだ描き直されていません」にした。
    古いかどうかは、図と図面文書の更新時刻で決まる。画面の採用や手での編集、フォルダの複製でも、図は古くなる。
  - 図面タスクの画面で `renderCad` を渡さない経路（今は使っていない）の案内文から、「相棒が書き」と「形状の直接編集は今後追加します」を外した。
  - コードの名前（`Companion`、`onAskCompanion`）と保存の鍵（`companion_open`）は変えていない。`cad-plan` は注釈だけを揃えた。
  - `shell/vocabulary.test.ts` が、画面・検査スクリプト・native・crates の Rust を見張る。古い呼び名、和文と Agent の間に空きが無い書き方、
    入れ物を Agent と呼ぶ決まった言い回しを見つけると、テストが失敗する（違反をすべて見つけるわけではない）。語としての AI は、crates を除く 3 つの範囲で見る。
  - 相手を「AI」と呼んでいた文言も Agent に揃えた（利用者の裁定:「すべて Agent に揃える」）。設定の画面、チャットの通知、承認カード、
    エラー文、注釈、文書が対象。変えた文言は design 05 の 2026-11-15 の記録に並べた。技術の総称としての AI と、名前の一部の AI は変えていない。
  - 積算の役割名「AI 積算士」は対象外（変更の予定あり、新しい名前は未定）。
- 2026-11-14: 3c の独立レビューで直した。採用・取り消しの結果を、図面文書の配り直しの後に返す（先だと古い形と古い版が一瞬出て、続けた取り消しが
  版の違いになる）。指せる文書の名前を通常の要素 1 つに絞り（Windows のドライブ相対名）、プレビューは symlink を読まない。応答が来ないとき・版の違いの
  文言を依頼の種類で分ける。通り芯の層を Y → X の順にして当たり判定と揃える。文書から描いた図の印を出す。
- 2026-11-14: 単位 3c。画面のコマンド（点・通り芯・開口・壁の値）、プレビュー（書かない）と採用（版を確かめて `store` で書く）、版の履歴での取り消しと
  やり直し、平面図を文書から描く、通り芯の選択。cad-plan 側は cad lane の PR #210（`edit`）・#211（`store`）・#212（通り芯の位置と線分）。
- 2026-11-08: 単位 1。`cad_step` の往復は RED（往復で落ちる）→ GREEN。作業場の DOM 試験は図面タスクの台帳を fixture で返す形にした。
  利用者の裁定で GUI の形状編集を後続の単位 3 として spec 39 に入れた。コードの範囲は変えていない。
- 2026-11-09: 単位 2。gfp-app → cad-plan の依存を足し、`plan_view` が検証結果と清書物を配る。GUI は STEP ごとの札と対象を添えた頼み方。
- 2026-11-09: 単位 2c。`plan.ts` に `room` / `quantity_scope` の型、`roomsWithoutElevation` を `room` の紐付けに、`unlinkedElevations` / `keepLabel` を追加。
  展開図の札に紐付けと「平面と紐付かない展開図」、数量の札に finish 5 部位・開口ごとの keep・記入の要確認（違反時は出さない）。
  Cargo.lock に gfp-app → cad-plan の依存行を追加（単位 2 で漏れていた。CI は gfp-app を見ないため通っていた）。
- 2026-11-09: 2c の独立レビューで 3 件直した。spec の REQ-010 の結びの位置、違反時に記入状況の札を出さないガードのテスト固定
  （契約外の「違反あり＋記入状況あり」でも出さない、finish が空なら出さない）、`room` が平面に無い部屋を指す展開図の注記と枠。
- 2026-11-14: 3b の再レビューで直した。Agent が写しを取ると `pickSheet` が写しの図へ移り、`identity` の変化で視点が戻ったので、見せる図を保つ。
  文書の形が届いても扱えないときに古い形を注意なしで見せていたので、注意の条件を「扱える形が届いているか」にした。
- 2026-11-14: 3b の独立レビューで直した。`OrbitCanvas` を差し替え方式にしたことで案件・文書をまたいで視点が残ったので `identity` で作り直す。
  面の無い立体に置き場を足していたので `viewForStep` と native の両方で落とす。写しの部材を入力中の文章に足すと送信時の見出しと食い違ったので
  `appendMention` で明記する。`sheetsForStep` は `viewForStep` に置き換わって本番で使われなくなったので消した。
- 2026-11-14: 単位 3b。選択の識別を図の path から文書と階へ変え、平面と立体で共有。立体のクリック選択（壁・床・開口）、文書からの立体と
  階ごとの値（native）、形の差し替えで視点を保つ、表示する階、参照をチャットに足す `onMention`。cad-plan の `orbit_scene` は cad lane の PR #208。
- 2026-11-08: 独立レビューで 2 件直した。送信時に `[CADの閲覧対象]` が二重になる（`hasViewingHeader` で両画面の見出しを包み直さない）、
  案件ホームから図面タスクを選んでも折りたたみが閉じたまま（CAD でも開く）。#173 で落ちていた図面パネル・3D の CSS を戻した。
