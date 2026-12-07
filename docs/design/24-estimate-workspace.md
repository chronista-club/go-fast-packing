# 24. 案を固定して読む積算ワークスペース

> **Status**: Draft
> **Related**: spec 24、guide 24、design 04・22・23、設計記録
> **対象**: `apps/desktop/native/src/estimate_workspace.rs`、`apps/desktop/native/src/app/case_view.rs`、`apps/desktop/ui/src/apps/estimate/workspace.ts`、`apps/desktop/ui/src/apps/estimate/components/EstimateWorkspace.tsx`、`apps/desktop/ui/src/App.tsx`

## 読取と対象

WebViewは`pane/estimate_read`へ`project_id`・`session_id`（未選択はnull）・`request_id`を送る。
nativeはProjectStoreから案件フォルダを解決し、Mutexを解放してから読取を行う。
`SessionsSnapshot`が`CaseFile`経由でJSON/KDLを一度読み、一覧と選択案を同じ時点から投影する。
案IDは保存索引から直接引き、本文IDと異なる場合も失敗とする。金額は既存のcore関数による。
移行・正本保存・revision更新は行わない。
旧工程との並行読取はCaseFileの共有lockで行い、保存・移行の排他lockとは競合する（design 23）。

`gfp:estimate-workspace`は同じ3つのIDと`{sessions, session, error}`を返す。
選択案変更時は本文を空にして読込中へ移り、前の案の数値を新しい選択の下に表示しない。
応答の要求IDは完了時に失効する。画面の再生成後も新しいランダムIDを使う。
15秒で応答がなければ理由と再読込を表示し、自動再送しない。

既存の`gfp:estimate`は最新案を持つが、v2では更新通知としてだけ受ける。
その本文で表示を置き換えず、現在選択中のIDで読み直す。
案件・案IDは独立したmemoを通し、STEPやチャット開閉だけの変更で読込を起こさない。

## 閲覧設定と旧画面

`PaneState`へ任意の`estimate_step`・`estimate_session_id`を追加する。
前者は`documents / assumptions / strategy / quantities / pricing / review`。
後者は積算案IDであり、会話ID・ProjectWorkflowのタスクIDとは異なる。
既存の`screen_changed`と保存結果通知を使う。旧データでは資料確認・未選択から始める。
未知STEPも資料確認へ倒す。保存対象はアプリの閲覧設定で、案件の積算正本ではない。

旧`last_screen`の`sources / extract / estimate / refine / deliver`は旧画面に復元する。
`estimate-v2`だけが新6STEPへ入る。5工程と6STEPに自動の完了状態マッピングはない。
attach後は初回pane復元まで保存を保留する。人が操作した項目だけを保持し、
復元値へ重ねてから一度保存する。画面移動だけで未操作の案・STEP・チャット設定を失わず、
falseやnullへの明示変更も復元値より優先する。復元後の重複通知は採用しない。
復元待ちで案件を離れた場合は保留中の操作を捨て、保存済み設定を維持する。
遅れた別案件の復元を、次の案件への保存に使わない。

## チャットと表示

既存AppShell/Companion/Composerを維持し、中央のEstimateWorkspaceだけを切り替える。
6STEPにチャットを複製・再mountしない。通常送信とキュー追加の文に、その時点の対象を添える。
通常送信の楽観表示にも同じ文を使い、再生前後で対象の記録が変わらないようにする。
画面の相談操作は、その時点の案件・案・STEP・保存版と対象メモを入力文に含める。
この下書きの先頭にある閲覧対象は、送信時の画面選択で包み直さない。本文で相談元を確認・編集できる。
入力中の文章がある場合は置換せず、画面側にもその理由を通知する。自動送信はしない。
案を変えても実行中turnは同じ会話に残る。応答テキストは画面・正本への更新命令として解釈しない。
自然文によるSTEP移動や前提採用の操作APIは、この単位には含めない。

資料は保存された参照を表示し、PDFの採用版を保管済みとは扱わない。
数量と金額は同じ明細から投影し、出典欄・根拠メモ・数量確度・単価根拠欄を区別する。
数量式や根拠がメモにある可能性を、構造化欄の欠損だけで否定しない。
金額合計は明細の保存値合計であり、全工種の算定・検算・承認状態を表さない。
0円もそのまま残し、未算定・対象外への分類は作らない。

## GUIの第一弾

操作部品はcreo-uiの公開`CUButton`と`components.css`を使う（tokensの後、アプリCSSの前に同梱）。
6STEPの番号・現在地、保存案の文脈、成果領域、確認ポイント、次へ渡すものを表示する。
前後のSTEP移動は閲覧設定だけを変え、端では無効にする。案の再読込や完了判定は発生させない。

前提メモは既存明細のnoteを原文のまま表示する。新しい採用条件や回答の正本は作らない。
確認ポイントは選択案の出典欄・数量の確度・単価根拠欄の未記録行数と保存済みflagsから導く。
これらは確認対象が重なるため総件数へ足し合わせない。欄が空であることと根拠が存在しないことを区別する。
操作案の固定データ（図面不一致、採用条件、完了状態）は取り込まない。

中央領域の幅に応じて確認ポイントを下へ回し、メモ一覧は高さを制限してスクロールする。
ウインドウ幅1000px以下では同じCompanionを下段へ置く。DOMの再生成をせず、入力・実行状態を保つ。
アプリ設定は現在darkの4系統を提供する。lightの確認はブラウザ検証環境でトークンを当てた表示確認であり、
製品へのlight選択機能の追加ではない。

## やってはいけない

- 更新が新しい案を自動選択したり、見つからないIDを別案へ置き換えたりしない。
- 旧5工程の件数判定を6STEPの完了バッジに流用しない。
- STEPの表示だけで保存値や会話をリセットしない。
- 案一覧を差し替えるとselectが先頭へ戻る場合がある。option更新後にも選択IDを適用する。
- 会話の文章を「保存成功」と見なさない。前提の新保存と依存更新は後続の共通業務処理で扱う。

## 検証の対応

- `estimate_workspace::tests`: 明示した旧案、未選択・削除済み案、未知保存版、JSON/KDLの不変性。
- `auth::estimate_workspace_contract_tests`: IPCの必須識別子、paneのSTEP/案IDの往復。
- `workspace.test.ts`: 実Appの6STEP移動、下書き・busy保持、古い応答の排除、明示選択の保持、遅いpane復元、送信文脈。
- `mise run check`: nativeテスト・clippy、UI型検査・全テスト。CIのnative対象外は既存方針のまま。
- 実画面・実agentの証拠は案件コピーの検証記録へ置き、ソース試験と区別する。

## Status log

- 2026-10-31: B1とU1/U2/U3の閲覧部分を追加。業務データの新保存契約は変更していない。
- 2026-10-31: PR #171レビューのP2へ対応。復元前の操作で設定全体を上書きする問題を、
  保存保留と項目ごとの統合で修正。実AppのIPC/DOMで復元・次回起動・明示未選択・案件切替を確認。
- 2026-11-01: 設計記録のGUI第一弾。操作案の6STEPと成果・チャット配置をcreo-uiで整え、
  明細メモ・確認ポイントから相談文を作る。新しい前提の採用保存・再計算は含めない。
- 2026-11-24: 設計記録。案件ホーム（`ProjectWorkflow.tsx`）に「資料 → CAD → 積算 → 成果品・納品」の4段階一貫フローダッシュボード（`projectFlowOverview`）を配置し、最新積算案や成果品画面へ直接遷移可能にした。積算（`EstimateWorkspace.tsx`）では案未選択時の空状態に保存済み案の選択カードと初手作成相談ボタン（`estimateInitialPrompt`）を置き、各STEPの見出しに次の一手相談ボタン（`estimateStepQuickAction`）、STEP 5（金額算定）にも `Costing`（数量と関連費用の採用）を表示、STEP 6（見積確認）から成果品・納品画面への直接遷移導線を追加した。
- 2026-11-27: 設計記録。積算作業場のコンテキストバー（`.estimate-workspace-context`、`estimateContextSummary`）に明細の確度内訳（確定 / 要確定）・保存合計金額（円）・未解決の確認事項件数を常時表示するようにした。STEP 4（数量拾い）の見出しに CAD 図面文書（`GFP/plan.gfp`）の展開図数量を取り込む・照合する相談ボタン（`cadQuantitiesImportPrompt`）と CAD の「数量」STEP を直接開く相互遷移ボタンを配置し、STEP 4（`Quantities.tsx`）と STEP 5（金額算定）の双方に「すべて / 要確認・未確定のみ」（`itemNeedsAttention`）の絞り込みトグルを追加した。
