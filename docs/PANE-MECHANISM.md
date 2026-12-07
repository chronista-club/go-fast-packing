# GFP Pane 機構 — 工程 = 画面の器（固定プリセット / DOM-native 隠蔽境界）

**Status**: S1〜S3.1実装済み。2026-10-28に現在の責務を照合。積算の金額と保存版は共通core、工程と明細は同一の読取結果を使う。建築CADの図面・3Dは [design 16](design/16-cad-plan.md) のWebView表示。以下のS4/native wgpuは未選択の旧構想で、現行3Dの前提ではない。
**Scope**: web-bundle の AppShell 再編、工程ストリップ = ナビ、画面 state 永続化、SlotRect IPC、実装 PR 分割
**前提 doc**: `docs/APP-UX-VISION.md`（UX 決定、§7 改訂済み）、`docs/DESKTOP-APP.md`（shell / IPC 基盤）、`docs/ECHOES-PROJECTS.md`（Project 軸）

---

## 0. TL;DR

web-bundle の 1 カラム chat UI を「**工程 = 画面**」の AppShell へ再編する。原理は「**中央 = その人がいまやること、左右 = いつも同じ道具**」（dev、2026-08-24）— 左右のレール（Sidebar / Companion=Echoes Drawer）は不変で、**中央（舞台）だけが工程で入れ替わる**。ユーザーにレイアウトを組ませない — 各工程画面は固定構成（積算 = 図面↔明細ペア、3D = 全面、資料 = 一覧）で、**工程ストリップがナビゲーション**。paneはScreen内の実装概念とする。native pane（wgpu）のSlotRect合成は当時の将来構想（§5）であり、現在の建築CADはWebView内の図面・3D表示を使う。

## 1. 語彙

| 語 | 意味 |
|---|------|
| **Screen（工程画面）** | 舞台に立つ単位。工程に紐づく**固定構成**。`ScreenKind = documents \| estimate \| model3d \| …`（工程の増加に応じ拡張） |
| **Stage（舞台）** | 中央領域。常に 1 つの Screen を表示 |
| **Companion（チャットパネル）** | Echoes チャット。常駐の右 Drawer、折りたたみ可。Screen では**ない**（全画面に存在） |
| **PhaseStrip（工程ストリップ）** | ヘッダー常設の工程帯 = **ナビゲーション**。工程を選ぶとその Screen が舞台に立つ。承認点（検印）の将来接続点 |
| **Pane / PaneSlot** | Screen 内部の部品と矩形枠（例: 積算 Screen = drawing pane + estimate pane の固定ペア）。**ユーザーには露出しない実装概念**。native pane のときだけ SlotRect を native と同期 |

v1 からの削除: `Preset`（single/split-h/triple）、レイアウト選択 UI、pane 入替。

## 2. web-bundle 再編（Solid 側）

```
<AppShell>
  <Header>     … プロジェクト名 / PhaseStrip（ナビ）/ model バッジ（既存 header 要素を吸収）
  <Sidebar>    … 現行のまま（プロジェクト索引 + 積算 MCP 行）
  <Stage>      … アクティブな Screen を 1 つ描画
  <Companion>  … ChatLog + Composer の移設（現行 chat-main）。折りたたみトグル
</AppShell>
```

- **挙動の不変条件**: Echoes の IPC（`{kind:"echoes"}` envelope / `gfp:echoes-*` CustomEvent）、foldInto、busy 管理は一切変えない
- Screen は `ScreenKind` ごとの Solid コンポーネント。内部の pane 分割（積算のペア等）は Screen 自身が持つ固定レイアウト
- native pane（`model3d` 等）の透過プレースホルダとnative描画は§5の旧構想。現在の建築CADは `PlanPane` / `OrbitPane` のWebView表示

**Companion の中身**（S2 でチャットが引っ越してくる時の内訳）: 現行 `ChatLog` の `.chat-head` は 3 つの軸を 1 行に混ぜている（アプリ名 / 会話のモデル・コスト / 会話の context）。引っ越しの際に仕分ける:

| 要素 | 移設先 | 理由 |
|---|---|---|
| `GFP` ブランド | Header | アプリの名前であって会話の属性ではない（S2 で移した） |
| `Echoes` | Companion（チャットパネルの head） | チャットの名前。S2 では Companion 側に残した（表示名は 2026-10-04 に CHAT へ変えた。design 09） |
| model picker / Codex バッジ | Companion | 「この会話がどのモデルか」= チャットの属性 |
| コストメーター（`$…`） | Companion | この会話の燃焼量。Screen 横断で居座らせない |
| context ゲージ | Companion | この会話の残量 |

**折りたたみ**: 閉じても幅 0 にはせず細いレール（〜48px）を残す。アイコン + busy インジケータが見え、「チャットは常駐」という設計原理が視覚的に保たれ、実行中ターンの気配も消えない。

**Companion の左右位置は未確定（2026-08-28、dev）**: 既定は右端だが「Sidebar の隣（左）」に置く案もある。設計原理が定めるのは「中央 = やること / 左右 = いつも同じ道具」であって「チャットは右」ではないため、**どちらでも原理に反しない**。したがって AppShell は CSS grid の `grid-template-areas` だけで左右を切り替えられる形で実装する（`data-companion="left|right"`、Solid 側は `companionSide` prop を受けるだけでコンポーネントの中身は不変）。**切り替えは一時的な実験装置ではなく当面残す設定とする**（dev: 「使ってみてから、ユーザに試してもらってから変えるかもしれない」）。既定は右端。位置は画面 state に載せる（`companion_side`、S2 で永続化。S1 の間はメモリ保持）。なお本トグルが与える自由度は「器の左右反転 1 個」であり、廃止した v1 のプリセット選択（レイアウトを組ませる UI）とは別物 — この線引きを越えない。左案の実利 = 操作系（プロジェクト選択 + チャット）が左に集約され、Stage が右側を広く使える（S3 の図面↔明細ペアで効く）。**Stage が中央であることだけは原理そのものなので動かさない**。

## 3. 画面 state と永続化

```jsonc
// project 単位の画面 state = `projects/<uuid>/echoes.json` の `pane`（S2 実装形。無ければ未記録）
{
  "last_screen": "estimate",   // ScreenKind（§6 の工程と 1:1）| null = 未 pin（現在地に追従中にチャットパネルだけ動かした）。native は解釈しない（未知の値は GUI が現在地に倒し、チャットパネルの設定は保つ）
  "companion_open": true,
  "companion_side": "right"    // "left" = Sidebar の隣（使ってみて決める設定、§2）
}
```

- **SSOT = native**（`ProjectStore::set_pane_state`、同じ値の再送は書かない）。GUI は楽観更新 → `{kind:"pane"}` で通知 → native が正
- 復元 = APP-UX-VISION §3: **最後に見ていた工程画面を復元**（attach 時の `gfp:pane-state`）。state が無い project は「工程の現在地」の Screen（`defaultScreen` = 左から最初の未完了。データ未紐付けは資料）。**現在地への追従は「復元もユーザー操作も無い間」だけ**（`screenPinned`）— 事実が後から届いても、人が選んだ Screen は動かさない
- チャットパネルは既定で**開く**（S2 でチャットが引っ越したので、畳んだままだと会話できない）。**未記録の project はチャットパネルの左右を直前の project から引き継ぐ**（左右は案件を跨ぐ好み。毎回 right に戻すと煩わしい。レビューで両論あり、引き継ぎを採った）
- project 切替の瞬間に `pinned` を false に倒す（復元が届くまで前 project の Screen を pin したままにしない。連打で pane-state が捨てられても現在地に追従できる）
- v1 の layout/slots 構造は不要になった — 帽子導入時に `visible_screens`（帽子 = 見える工程画面の集合）を足す

## 4. IPC 契約（追加分）

既存 envelope（`echoes` / `auth` / `console`）は不変。`pane` kind を追加する:

| 向き | 形 |
|---|---|
| WebView → Rust | `{kind:"pane", cmd:{type:"screen_changed", project_id, screen, companion_open, companion_side}}`（PhaseStrip 操作 / チャットの開閉 / 左右切替。native が永続化）✅ S2 — `project_id` を明示する（切替直後の遅延到着で別 project に書かない） |
| WebView → Rust | `{kind:"pane", cmd:{type:"render_page", project_id, file, page, dpi?}}`（積算 Screen の図面側。`file` = 案件フォルダからの相対パス = 台帳 `files[].path` / セッション `documents[].source_path`、`page` は 1 始まり。native は **案件フォルダに閉じ込めて解き**（`sources/resolve.rs`: 絶対パス / `..` / symlink / 未ダウンロード placeholder を拒否）pdftoppm で描く）✅ S3 |
| WebView → Rust | `{kind:"pane", cmd:{type:"slot_rect", screen, slot, rect:{x, y, w, h, dpr}}}`（**native pane を含む Screen のみ**。ResizeObserver + rAF まとめで送出。S4） |
| Rust → WebView | `CustomEvent("gfp:estimate", {detail:{project_id, view:{session: SessionView \| null, store_error?}}})`（**現在の積算セッションの全量**: 明細（`amount` 付き）・flags・資料（`source_path` / `sha256`）・revision・pin。`gfp:phases` と同じ場所 + **積算 MCP の変更系 tool の結果**で配る = local-first の SessionChanged。表示（工事種別の束ね・小計・発光・出典の照合）は GUI の純関数 `estimate.ts`）✅ S3 |
| Rust → WebView | `CustomEvent("gfp:page", {detail:{project_id, file, page, pages, dpi, png: data URL \| null, error, cached}})`（`render_page` の応答。**必ず 1 回**返る。失敗は `png: null` + `error` の文 — 未ダウンロード / 見つからない / 案件外）✅ S3 |
| Rust → WebView | `CustomEvent("gfp:pane-state", {detail:{project_id, pane: {last_screen, companion_open, companion_side} \| null}})`（attach 時の復元 / 将来の帽子切替）✅ S2 |
| Rust → WebView | `CustomEvent("gfp:plan", {detail:{project_id, view:{documents[{path, mtime_ms, sheets[{floor, path, mtime_ms, svg}]}], error}}})`（図面文書の描画、design 16。`gfp:phases` と同じ場所 + **図面 MCP の変更系 tool の結果**で配る。GUI は CadTool の図面パネルで `<img>`（data URL）として描く）✅ 2026-10-23 |
| Rust → WebView | `CustomEvent("gfp:phases", {detail:{project_id, facts: PhaseFacts}})`（工程の**事実**。attach / 資料スキャン完了 / 受領セット確定 / turn 完了で配る。判定は GUI の純関数 `phaseStates`）✅ S2 |

- slot_rect は物理 px + dpr を運ぶ（wgpu surface 座標への変換は native 側の責務）
- 「真の状態遷移時のみ event を発火」する auth の規約（DESKTOP-APP §3）を踏襲: `gfp:pane-state` は復元・帽子適用時のみ。screen_changed のエコーバックはしない（無限 loop 防止）
- **SessionChanged のローカル版（S3）**: live の Unison broadcast は無いので、gfp-app が engine の event 列で `mcp__gfp-estimate__{CreateSession,AddItem,UpdateItem,DeleteItem,AddDocument,UpdateDocument,ExportCsv}` の `ToolCall` を覚え、対応する `ToolCallUpdate`（`is_error: false`）が返った時点で `sessions.json` を読み直して `gfp:phases` + `gfp:estimate` を配る（`mcp_local::is_estimate_mutation`、`app.rs` の pump）。tool の結果が返る = MCP サーバが書き終えた後、なので file watcher の debounce や部分書き込みの曖昧さが無い。turn 完了でも配る（S2 と同じ）
- **金額**: `gfp-app::estimate::ItemView::amount_of` が共通の `gfp_estimate_core::item_amount` を呼ぶ（基本料 + round(数量 × 単価)）。GUIは渡された整数金額を集計する。サーバとGUI adapterに別々の金額計算実装を持たない。
- **工程と明細**: `gfp-app::session_snapshot::gather` が `sessions.json` を一度読み、同じ `SessionsSnapshot` から `PhaseFacts` と `EstimateView` を作る。保存版とdecodeは `gfp-estimate-core::storage` の契約を共用する。各画面の表示用部分型は独立して持ち、サーバの全量型へ統合しない。
- `PhaseFacts`（`crates/gfp-app/src/phases.rs`）は資料台帳・積算セッション・納品台帳から工程判定に必要な値を投影する。読取失敗や未知の保存版は `store_error` で伝える。詳細は [積算の共通基盤](design/01-estimate-foundation.md)。

## 5. native pane 合成 — SlotRect方式（未選択の旧構想）

当時の設計案を保持する。建築CADの見回せる3DはWebViewのWebGL経路で実装済みであり、
このnative合成を後続の必須作業とはしない。

- 方式: wry WebView の該当領域を**透過**にし、背後の native wgpu surface へ slot_rect で位置同期する。z-order は「wgpu（下）← WebView（上、slot 部分は透明）」を基本とする
- 「工程 = 画面」の恩恵: model3d Screen は**全面 1 slot** なので、合成の初手が最も簡単なケースになる（スクロール追従も不要）
- 入力ルーティング: slot 内の pointer / wheel event は WebView 側で捕捉して `{kind:"pane"}` IPC で native へ転送する（v1。プラットフォーム毎の hit-test 透過は使わない）
- **実証点 = model3d Screen（EPIC Phase 2）**。それまで native pane は仕様上の存在に留める
- 未決（spike の Exit criteria へ送る）: macOS WKWebView / Windows WebView2 での透過合成の成立、DPR 変化（モニタ跨ぎ）

## 6. PhaseStrip — ナビ + 工程の現在地 ✅ S2（2026-09-04）

- 表示: **5 工程（資料 → 抽出 → 積算 → 精緻化 → 納品）**を点列で（設計裁定 2026-09-04。承認は v1 では出さない — 検印は別 spec）。データ源 = **手元のファイル**（`gfp:phases` の `PhaseFacts`、§4。local-first なので REST / Unison 購読ではない）
- **操作: 工程を選ぶ = その Screen へ遷移**。資料 = `SourcesScreen`、他の 4 工程 = **工程ビュー**（`PhaseScreen`: その工程の要約 + 次の一手 + 「チャットに依頼文を入れる」）。S3 で積算の工程ビューが図面↔明細ペアに置き換わる
- 判定（`phases.ts` `phaseStates`、純関数）:

  | 工程 | 完了 ✓ | 進行中 ● | 未着手 ○ |
  |---|---|---|---|
  | 資料 | 図面の目次がある | ファイルはあるが読めていない（未DL / 目次失敗） | 台帳なし / 空 |
  | 抽出 | 資料を束ねたセッションがある | セッションはあるが資料 0 | セッションなし |
  | 積算 | 明細がある | セッションはあるが明細 0 | セッションなし |
  | 精緻化 | 全行 confirmed | 確定した行があるが要確定が残る | 明細なし / 全行が要確定（初期積算のまま） |
  | 納品 | 最新の revision で納品済み（版不明の旧記録も済み扱い） | 納品の後にセッションが進んだ（明細が変わっていれば再納品） | 納品なし |

  「手が入った」を revision で見ない — AddItem / AddDocument でも revision は進む（gfp-estimate `mutate`）ので初期積算でも > 1 になる（レビュー指摘）。納品の一致は revision で見るしかなく、資料の付け替えだけでも「進んだ」と出る（明細の digest は S3 以降の候補）

  現在地 = 左から最初の未完了（全部完了なら納品）。「現在のセッション」= `sessions.json` の更新が最新のもの
- 帽子 UI は v1 では出さない（owner 単帽子相当）。帽子 = `visible_screens` の集合として後続（invite 文脈の native 取得が前提）
- ~~**前提課題**: gfp-app の ProjectId と gfp-estimate セッションの紐付け~~ → local-first で消滅（セッションは `<案件>/GFP/estimate/` にあり、案件 = project）

## 7. 実装 PR 分割（S 系列 v2）

v1 の S2（プリセット切替 UI）は消滅し、直線化した。

| PR | 内容 | Exit criteria |
|---|---|---|
| **S1** | web-bundle 再編: AppShell の 4 スロット（Header / Sidebar / Stage / Companion）を導入。**チャットは暫定で Stage に置く**（案 B、2026-08-28 決定 — S1 単体で体験を後退させないため。Companion は枠 + 折りたたみ機構のみで既定は畳んだ状態）。S2 で資料 Screen が入る時にチャットを Companion へ移す。**挙動不変** | 既存の会話 E2E（送信・切替・削除・MCP 行・モデル切替・replay 復元）が再編後も全通過。Companion の折りたたみ（細いレール 〜48px、幅 0 にはしない）が動く |
| **S2** ✅ | PhaseStrip = ナビ + 画面 state 永続化（`echoes.json` の `pane`: last_screen / companion_open / companion_side）+ 工程ビュー + **チャットを Companion へ**（2026-09-04）。sources と資料 Screen は R2 で先行出荷済み（`PROJECT-SOURCES.md` §4）。Header の暫定タブは PhaseStrip に置き換わった | project を開くと工程が strip に出て（現在地 ● / 完了 ✓）、工程クリックで Screen が切り替わり、再起動で復元。工程ビューに要約と次の一手。会話はチャットパネル（既定 440px、畳んで 48px、左右切替）に入る |
| **S3** ✅ | estimate Screen v1（2026-09-04）: **図面↔明細の固定ペア**（左 = `DrawingPane`: セッションが束ねた PDF のタブ + ページ送り + 幅 / 原寸、右 = 工事種別ごとの明細 + 小計 + 合計 + 決定論クロスチェックの flags + 受領図 pin）。編集はしない（Agent 経由）。**行選択 → 図面ページ**: 明細の note / spec / name の図番（`A-07` `Ａ－０７` `A07` を同一視、`p5` はページ参照として除外）を台帳 `sheets[].drawing_no` と突き合わせ（`sheetRefsOf`）、出典の図面のページへ動く。根拠パネルに出典 chip。**発光**: 同じセッションの更新で追加 / 変わった行だけ 2.2s 光る（`glowIdsOf`。初回・別セッションは光らせない）。図面側の資料に **差替後**（sha256 が積算時と違う）/ **未DL** / **見つからない** / 案件外（旧データ）を出す | ペア画面で明細が SessionChanged 発光更新、行選択→図面ページ表示 ✅（架空精機 案件: 明細 83 行中 図番の出典あり行が A-07 / A-08 のページへ） |
| **S3.1** ✅ | **出典の構造化**（2026-09-04、dev「実務的にあると良さそう」）: `SessionItem.sources[]`（`document_id` / `page` / `drawing_no?` / `region?`（ページ比率、左上原点）/ `note?`、**sessions.json v3**）。積算 MCP: `AddItem.sources` / `UpdateItem.patch.sources`（丸ごと置換、資料 id・page・領域を検証）、**`RenderRegion` / `ExtractTable` の応答に `source_ref`**（そのまま sources に渡せる形。表は外接矩形の比率）。積算士プロンプト / skill に「図面を読んだ行は sources に、相場感だけの行は空」。**納品 CSV に 11 列目「出典」**（`A-07 p10; A-08 p11`、既存 10 列は不変、設計裁定）。GUI: 構造化があれば**それだけ**を出典に（note の図番 heuristics は fallback）、行を選ぶと図面の**その領域**へ（矩形を重ねて scrollIntoView）| 積算士が RenderRegion で見た領域を AddItem に写すと、行クリックでその領域が光る。CSV に出典列 |
| **S4（保留）** | 当時のmodel3d Screen / wgpu SlotRect構想。現在の建築CADは別経路のWebView表示を実装済み | native合成が必要な用途を選んだ場合に、実証範囲を決め直す |

当時の後続案は積算→3D massing、帽子、検印、CAD編集だった。現在は建築CADのMCP編集・保存・図面表示を実装済み。massing・帽子・検印・native合成は、この順番で自動的に着手する計画ではなく、具体的な用途から選ぶ。

## 8. Open Questions（着手前に決める / spike で確定）

> **2026-08-26 のローカルファースト決定**で v2 の Q1（ProjectId ↔ 積算セッションの対応付け）は**実質消滅**した — セッションがローカルに生まれるなら紐付け問題そのものが無い。以下は更新後の残課題。

1. **積算エンジンのローカル化 — 決着済み**: 手元の `gfp-estimate --mcp-stdio` を注入し、案件内へ保存する。[LOCAL-FIRST](LOCAL-FIRST.md)。HTTPのlocalhost接続を既定にする方式ではない
2. ~~**受領セット（drawing set）の仕様**~~ → **決着済み（2026-08-30/31）**。[`PROJECT-SOURCES.md`](./PROJECT-SOURCES.md)（受領スナップショット = フォルダではなく台帳 / 規約を要求しない / `snapshot_id` で pin）と [`PROJECT-LAYOUT.md`](./PROJECT-LAYOUT.md)（置き場 = `<案件フォルダ>/GFP/sources.json`）が SSOT。当時の想定 `projects/<uuid>/app.json` は**両方とも変わっている**ので読み替えないこと
3. ~~**estimate Screen の実装素材**~~ → **決着（S3、2026-09-04）**: web/app からの移植ではなく web-bundle に**簡易再実装**（`EstimateScreen.tsx` / `DrawingPane.tsx` + 純関数 `estimate.ts`。web/app は凍結で Auth0 / REST 前提が抜けない）。creo-ui への寄せは表の部品が固まってから
4. **native toolkit spike — 保留**: wgpu合成（S4）は必要な用途を選んでから。現在の建築CADの3D操作に追加実装は不要
5. ~~**明細 → 図面領域の provenance（S3 の後続）**~~ → **決着（S3.1、2026-09-04）**: `SessionItem.sources[]`（§7 S3.1）。構造化があれば heuristics は使わない。旧データ（sources 無し）と相場感だけの行は従来どおり note の図番 → ページ単位
6. ~~**図面ページのキャッシュ（S3 の後続）**~~ → **決着（2026-09-04）**: native が `<app support>/cache/pages/<sha256>/<page>@<dpi>.png` にディスクキャッシュ（`crates/gfp-app/src/pages.rs`。キーはファイルの sha256 = 差替図面を古い画像で出さない。sha256 は stamp（size / mtime / ctime / inode）でメモ化、temp + rename、上限 512 MB で古い順に消す、壊れた entry は miss）。GUI は active な project に 16 ページ（挿入順 FIFO、`withPageCapped`。切替で離れる側は捨てる）。`gfp:page` に `cached` を載せる。custom protocol は採らない（IPC 一本）
