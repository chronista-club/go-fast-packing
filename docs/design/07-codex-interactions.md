# 07. Codex の承認・質問への応答

> **Status**: Active
> **Related**: 設計記録、[案件別MCP](06-codex-estimate-mcp.md)
> **対象**: `echoes/codex_host.rs`、`codex_interactions.rs`、`codex_rpc_translate.rs`、`web-bundle/src/components/CodexRequestCard.tsx`

## 振る舞い

Codex がコマンド実行・ファイル変更・追加権限を求めたら、要求全文をカードに表示する。
利用者は今回だけ許可、拒否、中断を選ぶ。`requestUserInput` は選択肢と自由記述を表示し、
全質問への回答を元の要求へ返す。秘密入力は password field を使い、回答を会話ログへ保存しない。
ファイル変更の差分を取得できなかった場合は許可ボタンを無効にする。

送信中はボタンを無効にし、書き込み完了までカードを閉じない。回答の検証エラーはカードに表示して
回答を保持する。接続途絶・送信成否不明は host を終了し、全要求を失効させる。自動再送しない。

## 構成

案件の会話ごとに `codex app-server --listen stdio://` を常駐させる。起動は最初の送信時。
`initialize` → `initialized` → `thread/start` または `thread/resume` → `turn/start`。
初期化・会話開始の応答期限は60秒、stdin書き込みは10秒。
既存の会話 ID、案件別 MCP と共通ルールの `-c` 注入、アプリ所有の replay log を保持する。
resume 失敗は元 ID を残して通知し、勝手に新規会話へ切り替えない。

承認は `on-request`、reviewer は `user`、sandbox は `workspace-write`。
各 turn に cwd とその書込 root、networkAccess=false を明示する。個人設定の自動レビューを
採用しない。追加権限は表示した要求だけを turn 限定で返す。永久ルールの追加は扱わない。
この sandbox と人による承認は Claude の原本保護ポリシーと同一ではない。
MCPサーバー自体のファイル操作はサーバー側のポリシーに従う。

JSONL の読み取り、回答書込、要求台帳の更新は一つの actor で直列化する。
表示 ID は host ごとの UUID + 連番。Codex の文字列/数値 request ID は別に保持し、同じ型で返す。
要求を thread/turn に束縛し、別会話、重複 ID、解決済み ID を拒否する。
WebView の IPC は案件 ID も明示する。現在表示中の案件を回答先として推測しない。

未回答要求は host の実行時状態のみ。再 attach 時に生きている host から snapshot を送り、
履歴から復活させない。`serverRequest/resolved`、turn 完了、中断、host 終了で失効する。
プロセス終了後の次の送信は保存済み会話 ID で新しい host を起動する。

本文は item/completed で一度配信し、既存の MCP tool 名・結果・失敗判定を再利用する。
app-server は常駐するため turn 完了で MCP を切断表示にしない。
未知の逆方向要求は JSON-RPC エラーを返して、黙って回答待ちにしない。

## 範囲

Codex 0.154.0 の `app-server generate-json-schema` を通信仕様の確認元とする。
モデル選択、非同期質問セッション、MCP elicitation フォームは後続。
旧会話の本文は引き続き GFP の replay log から表示する。

## やってはいけない

- `--dangerously-bypass-approvals-and-sandbox` を代替経路にしない。
- 承認要求や秘密の回答を replay log に書かない。
- 回答 IPC の送信だけで UI を成功にしない。
- 不明なファイル差分を要約だけで許可させない。
- command/file の `cancel` は native が中断する。重ねて `turn/interrupt` を送らない。
- 途絶後の要求を新しい host に再送しない。

## Status log

- 2026-09-17: ユーザーが次段として承認・質問対応を選択。app-server / 要求台帳 / 専用カードを実装。実GUIでの検収は別途行う。
- 2026-09-17: `mise run check` は native 267件、UI 108件、Clippy・型検査・bundle を通過。実Codex 0.154.0 の initialize、JSONL子プロセスとの回答/中断/途絶、Chrome上のカード操作・案件切替を確認。実モデルが要求を発行するアプリ内会話は実機確認待ち。
- 2026-09-17: ユーザーの実機報告と画面で、質問回答の受信、コマンド許可（`pwd` 正常終了）、拒否（`rejected by user`、未実行）、中断（`aborted by user`、応答ターン停止）を確認。基本パターンの実機検収済み。ファイル変更・追加権限の各カードと、積算MCPを含む一連の作業はこの報告の確認範囲に含めない。

- 2026-09-17: PR #108 に Agent の設定・案件別MCP・承認対応を統合。Moody Blues quick レビュー PASS、`mise run check` 再実行成功（native 267 passed / 4 ignored、UI 108 passed、Clippy・型検査・bundle）。

- 2026-09-18: [design08](08-codex-permissions.md) で MCP ツール承認の elicitation に対応。承認設定の固定値は会話ごとの明示選択へ拡張。
