# 29. 資料閲覧の参照解決と描画

> **Status**: Draft
> **Related**: spec 29、design 24・27・28、設計記録
> **対象**: `apps/desktop/native/src/estimate_documents.rs`、`estimate_workspace.rs`、`auth/mod.rs`、`app/case_view.rs`、`apps/desktop/ui/src/apps/estimate/components/DocumentViewer.tsx`、`EstimateWorkspace.tsx`、`crates/integrations/gfp-case-store/src/history.rs`

## 案件全体の資料台帳（`GFP/sources.kdl`）・受領スナップショット・pin・差分契約

案件フォルダ内の図面・資料は利用者にフォルダ整理規約を課さず（日付別・分野別・ベタ置き・PDF 以外混在をすべて許容）、`gfp-app::sources` が開いた時点で自動走査して `<案件>/GFP/sources.kdl` に**受領スナップショット**（古い順・削除しない）として記録する:

- **受領スナップショットと非暗黙 DL**: `roots[0]` は絶対パスを保存せず `GFP/` の親として導出する。各スナップショットは `files[]`（`indexed` / `listed` / `index_failed` / `cloud_placeholder` / `unreadable`）と PDF 頁単位の `sheets[]`（`IndexSheets`）を持つ。クラウド同期のタイムスタンプ更新でスナップショットが増殖しないよう**同一性比較から `mtime` を除外**し、macOS の未取得ファイル（`SF_DATALESS` → `cloud_placeholder`）は走査・照合時に暗黙ダウンロードしない。走査は `GFP/`・dotfile・`~$` ロック・外向き symlink を除外する。
- **積算セッションの `snapshot_id` pin**: `EstimateSession.snapshot_id` は案件内 PDF を束ねた時点の最新スナップショットを指し（資料は複製せず `documents[].source_path` + `sha256` で参照）、頁単位ツールの読取時に毎回 SHA-256 を照合する。未スキャン PDF を束ねた場合は `pin_stale: true`、`GetSession` 時点でより新しいスナップショットが存在する場合は `pin_behind: true` と図面 PDF 集合の変化有無 `pdf_changed` を返す。
- **純関数による差分・図番重複導出（`sources/diff.rs`）**: 台帳には差分を保存せず、最新と 1 つ前のスナップショットから `new_sheets`（新）/ `revised_sheets`（差替）/ `removed_sheets`（消えた図面）/ `duplicates`（最新内で前後空白除去 + **NFKC + 大文字化**した図番が重複する組）/ `other_files` を純関数で導出して資料画面へ配信する。

## 読取と検証

`Archive::versions_metadata` は索引で採用された鎖・snapshot hash・target・版接続・資料ID/hash/size対応を検証する。
PDF hashの形式と256MiB上限も維持するが、PDF実体の存在と内容は保証しない。
既存 `snapshot` / `versions` と全更新経路は従来どおりPDF実体も検証する。
現在版の確認事項表示も `confirmations::context_metadata` を使い、従来の `context` による全PDF再読を避ける。
期待revision/headは同じ索引から取り、保存時には `execute` が強検証をやり直す。
内部の鎖検証は共用し、閲覧用の独立した鎖実装を作らない。

`WorkspaceView.document_states` は選択版の資料ごとに採用PDFと現在原本を検査する。
採用側は `available`（検査時点で内容一致）/ `unavailable`（理由を併記）/ `unrecorded`。
現在側は `matching` / `changed` / `unknown` / `unavailable`。
`archived` は履歴参照の存在だけを示し、PDF実体の一致保証へ変換しない。
状態の検査時点と描画時点は異なるため、描画のたびに選択PDFを再検証する。

## 描画IPC

`estimate_document` / `gfp:estimate-document` は案件・案・版・資料ID・`adopted|current`・頁・request_idを持つ。
UIからpathやhashを受け取らず、nativeが案件の `project.kdl` と選択案の履歴から解決する。
現在版も数値revisionを必須にし、要求後に版が進んでも別版を描かない。

採用PDFは `GFP/estimate/source-versions/<sha256>.pdf`、現在原本は保存されたsource_path。
旧原本コピーはアプリサポート配下 `estimate/docs/<sha256>.pdf` を参照する。
採用PDFに現在原本へのfallbackは設けない。履歴導入前は採用PDF閲覧を利用できない。

案件境界・symlink・placeholderを検査し、`boundary::open_read` の同じFDからprivate tempへコピーする。
採用側はコピーしたbytesのhash/sizeを保存参照と照合し、このtempをPopplerへ渡す。
元の共有pathを描画時に開き直さず、キャッシュで実体検証を省略しない。
案件のリンクは対象照合・copy完了までProjectStoreのロックで固定し、Poppler実行前に解放する。
描画は既存の同時実行枠とcad-pdfのプロセス期限・出力制限を共用する。

## UI

専用 `DocumentViewer` に画像・要求・タイマーを閉じ込め、既存DrawingPaneの現在原本pathベースの契約とは混ぜない。
採用/現在原本を見出しで明示し、保存出典の領域は採用PDFの該当頁だけに重ねる。
領域は有限値かつ0〜1の順序正しい矩形に限定する。
資料を開く・切り替えるとviewerへスクロールし、出典領域は画像のload後に画面内へ寄せる。
七つの要求キーすべてが一致した応答だけを受け取る。次の要求は画像を消し、unmountはlistenerとタイマーを解除する。
相談は既存の `ask` 経路で案・表示版・STEPを添え、入力中の文章を置換しない。

## 検証

Rust fixtureで保存bytes固定、別対象拒否、欠落/改ざん、健全な別資料、未知hash、旧コピー、境界、placeholder判定、実Poppler描画を検証する。
placeholder試験はOSフラグ判定を差し替え、実ファイルのopen前・read前の停止を確認する。クラウドプロバイダ実機の観測とは区別する。
UIは実App bundleとhappy-domのIPC境界試験で、全キー照合・閉じる・案切替・出典領域・相談下書き保持を確認する。

## やってはいけないこと

- `versions_metadata` の成功を実体検証済みと呼ぶ、または更新の検証へ使う。
- 孤立PDFや現在原本で、欠落した採用PDFを埋める。
- 表示や出典を読取履歴へ昇格させる。
- 本検証のために実案件120mm案244を更新・採用・再計算する。

## Status log

- 2026-11-05: U5のnative/UI契約を追加。既存の強検証を維持し、資料単位の状態と描画を分離。
