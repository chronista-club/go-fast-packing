# 12. Codex の入力設定（model / effort・モード・実効権限・送信待ちの列・画像）

> **Status**: モデル・推論設定、停止、画像、送信待ちの native 接続済み。通常/Plan 切替は未対応。実機操作の検収待ち
> **Related**: design 08（会話ごとの権限）、design 11 / VP design 86（旧 74）（共通化）、設計記録
> **対象**: `web-bundle/src/components/{ChatLog,Composer}.tsx`、`web-bundle/src/{App.tsx,echoes.ts}`、`@chronista-club/agent-chat/{codex-settings,codex-queue,images}`

## 決定

VP の Codex 入力設定（model / effort の選択、モード、実効権限の詳細）を共有部品
`CodexSettingsControls` で使う。**権限の選択欄だけアプリが slot で差し込む**。
GFP は design 08 の 4 段階（会話が権限を持ち、毎ターン明示する。フルアクセス時の積算 MCP 自動許可を含む）、
VP は Codex 本体の権限メニュー（native が所有）。送信待ちの列（`CodexQueuePanel`）と画像の添付
（`createImageAttachments` / `ImageAttachmentList`）も共有部品を使う。

## 表示の切替

Codex 会話では共通の設定欄を入力欄の近くに表示する。候補取得中と取得失敗を明示し、失敗時には再取得できる。共有部品を出すときは、実効権限は native の実値（`runtime`）を見せ、
GFP の固定の対応表（`CodexPermissions` の実効権限）は隠す。

### 送信待ちの列と画像

host が `codex_queue` を出した会話だけ、入力欄の上に列を出し、画像の貼り付け / drop を受け付け、応答中は
「次に実行」で入力を列に積める。出さない間は列も画像も出さない（対応する host の snapshot を待つ）。
画像は送信時に engine へ渡すだけで、会話の記録・replay には残さない（VP と同じ）。案件の切替で列・入力設定・添付を捨てる。

## WebView ↔ native の取り決め

### native → WebView（`ConversationEvent`、共有 protocol）

| event | 意味 |
|---|---|
| `codex_config { config, request_id: null }` | host の snapshot。`models`（`model/list`）・`model` / `effort`（native 既定）・`selection`（会話の明示選択）・`runtime`（実効権限とモード）。設定値はこれだけが変える |
| `codex_config { request_id, error }` | `set_codex_selection` の保存結果。`request_id` が現在の要求と一致したときだけ反映し、成功 ACK の `config` では値を変えない（遅れた ACK が新しい snapshot を巻き戻さない） |

| `codex_queue { queue, request_id: null }` | 列の snapshot（`thread_id` / `turn_id` / `ready` / `items[{id, client_id, text, editable}]` / `error`）。列の中身はこれだけが変える |
| `codex_queue { request_id, error }` | `codex_input` の結果。`request_id` が送信中の入力と一致したときだけ反映（成功で解除、失敗は入力を残して「入力を戻す」） |
| `engine_exited` | 列を操作不可（`ready=false`、`turn_id=null`）にする |

`replay_start`（案件・会話の切替）で設定・保存待ち・列・送信中の入力を捨てる。30 秒結果が無ければ WebView が保存待ちを解く。

### WebView → native（`send({type, …})`）

| type | 項目 | host がすること |
|---|---|---|
| `set_codex_selection` | `project_id` / `conversation_key` / `model` / `effort` / `request_id` | idle の時だけ会話の次送信の model / effort を保存し、保存結果の `codex_config` を返す。実行中の turn は中断しない |
| `codex_input`（モード） | `project_id` / `conversation_key` / `request_id` / `action: {kind: "mode", mode: "default" \| "plan"}` | 次の応答の進め方を変える。権限は変えない。反映後の `codex_config` snapshot で表示が確定する |
| `codex_input`（列） | `project_id` / `conversation_key` / `thread_id` / `request_id` / `action: {kind, …, images, client_id}`。kind = `add{text}` / `start{id}` / `update{id, text}` / `reorder{ids}` / `delete{id}` / `refresh` | VP の native queue と同じ操作。結果を `codex_queue{request_id}` で返し、列の変化は snapshot で配る。`ready` でない列には `refresh` 以外が来ない |
| `submit` | 従来の項目 + `images?: [{media_type, data}]`（base64、1 枚 5MB まで） | 画像付きの turn を始める（`codex_queue` を出す host だけ受ける） |

権限の変更は従来どおり `set_codex_permission`（design 08）。

## アプリの設定とテーマ（2026-10-04）

左下の歯車から開く「アプリの設定」（画面中央のダイアログ、`AppSettings.tsx`）に、アプリ全体の設定を集める。
節には「表示」（テーマ）と「Agent」（使用する Agent・保存・再確認）がある。上部の「設定 · Codex」ボタンは撤去した。

テーマは creo-ui の 4 系統（oldschool / mint / sora / contrast）の dark 版。既定は oldschool（dev「Mint がきつい」）。
`build.mjs` の `<html data-theme>` と `src/theme.ts` の `DEFAULT_THEME` を揃える。見本は各テーマの `data-theme` を
持たせた要素で、tokens.css の実際の色で描く。macOS の WebView は `with_html`（origin null）で localStorage が
SecurityError のため、保存は native の settings.json。

| 方向 | 内容 |
|---|---|
| WebView → native | `{type: "set_theme", theme, request_id}` |
| native → WebView | `gfp:ai-settings` の全応答（get_settings / set_engine / set_theme）に `theme: string \| null` |
| settings.json | version 1 のまま optional `theme`。engine とテーマは互いの保存で消えない。未知の値も保持し、WebView が既定へ倒す |

WebView は画面のテーマを手元の選択で持ち、native がテーマを返したときだけ合わせる（theme の無い旧 native の応答で
既定へ戻さない）。テーマの保存待ちは Agent の選択の保存待ちと独立。失敗は確定値へ戻してエラー表示、10 秒未応答も通知する。

権限の適用状態: GFP は turn ごとに権限を明示するので、native の設定値（config/read）は会話の実効値にならず `runtime` を
送らない（native 担当の判断）。共有部品に `runtimeAvailable=false` を渡して「確認中」を出さず、
`codex_permission_state` / applied から 4 段階の「適用済み設定」を出す。
実際の操作範囲や MCP の権限とは区別する。開始・再開時の設定照合と、標準の書き込み境界は
[design 08](08-codex-permissions.md) に従う。
待機入力の追加・再開も保存済みの権限を native actor へ渡し、次 turn の設定受理を確認してから送る。
実行中の turn への追加指示（steer）は、その turn の権限を維持する。

## 検証

- `bun test src/echoes.codex-config.test.ts`: snapshot / 拒否 / 古い結果 / 遅れた ACK / replay の 5 件
- `bun test src/echoes.codex-queue.test.ts`: snapshot / 結果の成功・失敗 / 別要求 / engine 終了と replay の 4 件
- `node apps/desktop/ui/scripts/test-codex-queue-webview.mjs [out.png]`（repo ルートから）: 列の行と並べ替え・取り消し、
  画像の貼り付け（同期で既定動作を止める）とチップ、「次に実行」を実 WKWebView で検証
- `node apps/desktop/ui/scripts/test-codex-settings-webview.mjs [out.png]`（repo ルートから）: 実 WKWebView で
  従来表示の維持・共有部品への切替・権限 slot・native の実効権限・確定まで選択を戻す・コールバックを検証し、画面を撮る

## Status log

- 2026-10-02: WebView 側を実装（共有 `CodexSettingsControls`、reducer、ChatLog の切替、App の送信、CSS）。
  VP の設定パネルも同じ共有部品へ移行。host 側の実装と実機確認は未実施。
- 2026-10-02: 送信待ちの列と画像の添付を共有部品で出せるようにした（reducer、Composer、App の codex_input / submit
  images、CSS、検証スクリプト）。VP の queue パネル・画像処理・添付一覧も共有部品へ移行。host 側は未実装。

- 2026-10-04: GFP の入力欄近くへ設定を配置。候補待ち/取得失敗/再取得、変更は次送信からの案内、
  画像ファイル選択ボタン、応答中の停止を追加。停止は `codex_input` の
  `{kind:"interrupt",turn_id}` を project/conversation/thread/request ID と送信する。
  turn ID が確認できるまでは停止不可。queue一覧取得の失敗でも有効なturnは停止できる。ACK は終了とは区別し、
  `turn_completed` で停止中を解除。未応答は45秒で再試行可能にする。
  shared `modeAvailable` は optional（既定true）で、GFP の未対応mode操作は無効化する。
  `test-chat-controls-webview.mjs` で実Appを描画し、設定IPC・停止のID・ACK/完了の分離・配置を確認。
  これはmock IPCを使うWKWebView検証で、実Codex確認とは別。native接続後の実機確認は未実施。

- 2026-10-04: live queue snapshotにturn IDがあればキュー起動の応答としてbusyを反映。ACKや取得途中の空snapshotではbusyを解かない。全App WKWebViewテストでキュー起動と一覧失敗時の停止も検証。

- 2026-10-04: native接続は8f3cfe9、共有hostはe0ea515。担当Lane報告でGFP Rust276成功・8ignored、共有67成功。
  親LaneでUI128テスト、型検査、3種WKWebView操作テストと最終bundle/native build成功を確認。
  Anycreative署名の `target/debug/GFP.app` に更新版を配置・起動し、WebView/MCP/会話attachのログを確認。
  画面操作ツールはGFPへのアクセス未許可のため、実機UIのモデル選択・停止・画像・queueの検収はユーザー確認待ち。

- 2026-10-04: WebView の担当を shared-agent-chat lane へ一本化（設計裁定）し、0d526f5 / 286ce10 / 2cabc22 / 共有 94dbbc8 を
  レビュー。native の IPC（`codex_config` / `set_codex_selection` / `codex_input` の各 action / `submit.images`）との一致を確認。
  修正 2 点: 停止の失敗が送信中入力の失敗表示と停止エラーに二重に出て、失敗した停止要求が次の `codex_input` をふさいでいた
  → 停止エラーだけに出し送信中入力から外す。送信待ちの列が設定欄の上に離れていた → 会話 → 設定 → 列 → エラー → 入力の順に。
  `test-chat-controls-webview.mjs` に 3 確認を追加（修正前 RED を確認）。型検査・TS 128・bundle・WKWebView 5 本成功、
  gfp-app 276 成功・8 ignored。native の clippy 警告 2 件（codex_host.rs）は native 担当へ連絡。

- 2026-10-04: a17b37a を Anycreative 署名で起動し、dev が実機で検収 OK: ① effort の保存（保存中 → 確定値）、
  ② 本文の streaming と「■ 停止」（停止中 → 応答終了で解除）、③ 応答中の「次に実行」で列に積み、終了後に実行、
  ④ 画像の添付と送信（Codex が内容を回答）。attach 時点で model 候補が届くことも確認。
  既知: native が `runtime` を送らないため実効権限が「確認中…」のまま（native 担当へ連絡）。モード切替は未対応で無効。
- 2026-10-04: テーマ（既定 OldSchool、4 系統）と左下の歯車 → アプリの設定を追加（5ea593f / c4a0857）。テーマの保存は
  WebView 485c169 + native f1a4501、runtime 未提供の表示は 68956a9（共有 b598a72）。gfp-app 281 成功・8 ignored、
  clippy 警告 0、TS 134、WKWebView 5 本成功。
- 2026-10-04: 実機検収 OK。dev が歯車 → アプリの設定で Sora を選択 → settings.json に `"theme": "sora"` と
  `"engine": "codex"` が並んで保存され、再起動後も Sora で表示されることを確認。
