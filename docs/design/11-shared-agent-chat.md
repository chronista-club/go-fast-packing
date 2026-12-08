# 11. VP / GFP のチャット共通化

> **Status**: Draft — protocol・翻訳・Codex要求台帳・起動契約は共有済み。process lifecycle / native履歴 / reducer / UI は未移行
> **Related**: VP design 86（旧 74）、設計記録、design 08
> **対象**: `apps/desktop/native/src/echoes/`, `apps/desktop/ui/src/integrations/agent-chat/echoes.ts`

共有先はユーザー裁定により独立 repo `agent-chat`（Rust と SolidJS を同居）。
設計の正本は VP `docs/design/86-shared-agent-chat.md`（旧 74。nightly の 74-brand-identity と衝突したため繰り下げ）。

## 現在の差分

- `origin/nightly` の `0605aed` を起点に専用 worktree を作成。
- `166978c` の MCP 会話内承認を明示的に取り込む。lead の未コミット変更は取り込まない。
- `EchoesEvent` / `PlanEntry` / `McpServerStatus`、Codex permission / request の型を
  `agent-chat-protocol` から公開する。イベント本体の別コピーは持たない。
- WebView の event union は同じ Rust から生成された package の型を使う。
  `shared-agent-chat.test.ts` は VP と同じ Rust fixture を実際の GFP reducer に通す。

共有 repo は private の `chronista-club/agent-chat`。GFP は `vendor/agent-chat` に submodule（相対 URL
`../agent-chat.git`）で固定し、Cargo の path 依存と Bun の `file:` 依存はそこを指す（2026-10-04、dev 選択）。
ルート workspace は `exclude = ["vendor"]`（agent-chat は自前の workspace を持つ）。共有側を更新したら submodule の
指す commit を進め、apps/desktop/ui で `bun install --force`。CI は secret `AGENT_CHAT_TOKEN`（agent-chat の Contents: read）で
submodule を取得する。crates.io / npm への公開と版の付け方は未確定。

## 次の移行

Codex の要求台帳と item 翻訳は共有済み（2026-10-02）。GFP の WebView は `codex_message` を描く。
次は Codex の process host（起動・resume・queue・native 履歴）。lifecycle の SessionInit / TurnCompleted /
Error は `codex_rpc_translate.rs` の GFP 側にまだ残る。

ProjectStore / StoreRecorder、案件 cwd、MCP/rules/sandbox、WebView bridge を adapter に残し、
Claude/Codex host を共有化する。その後 reducer と Solid UI を共有し、旧実装を削除する。
Box 関連の app / App.tsx / Sidebar の未統合変更は、統合時に別 checkout と突合する。

## Claude CLI の stdio 承認 wire 契約（`host.rs` / `translate.rs`）

headless Claude Code のツール実行承認は追加 MCP サーバを立てず、既存の双方向 `stream-json` パイプ上で完結させる:

- **起動引数**: `--permission-prompt-tool stdio` に加え **`--permission-mode <mode>` の明示が必須**。未指定は CLI 内部で `auto` に落ち、`stdio` を渡していても `can_use_tool` 要求が一度も届かない（`permission_cli_args()` が常に明示する理由）。
- **要求 / 応答 wire**:
  - 要求（CLI → host）: `{"type":"control_request","request_id":"…","request":{"subtype":"can_use_tool","tool_name":"…","input":{…},"permission_suggestions":[…]}}`
  - 応答（host → CLI）: `{"type":"control_response","response":{"subtype":"success","request_id":"…","response":{"behavior":"allow"|"deny", …}}}`（`deny` の `message` は `tool_result` に `is_error: true` で渡り、turn を壊さず代替案へ誘導できる）。
  - 未対応の `control_request`（`request_user_dialog` / `elicitation`）を黙殺すると CLI が永久待機するため、`translate::unanswerable_control_request` で検知して `subtype: "error"` で終端する。
- **`permission_suggestions` のスコープ制限**: CLI 提案は既定で `destination: "localSettings"`（ディスクへの恒久書込）だが、「この会話では許可」では `sessionScopedSuggestions()` が `destination: "session"` に書き換え、`addRules` 以外（`setMode`）は除外する（`.claude/` を汚さない）。
- **6 モードと動的切替**: Claude Code の標準 6 値（`default` / `acceptEdits` / `plan` / `auto`（既定）/ `bypassPermissions` / `dontAsk`）をそのまま使い、実行中の会話には再起動なしの `set_permission_mode` `control_request` で即時反映する。永続化は案件ごとの `echoes.kdl` の `permission_mode`（未知値は `sanitize_permission_mode` で既定 `auto` へ戻す）。
- **カード表示と終端**: 承認カードでは `rm -rf` 等の対象が隠れないよう要約（`toolSummary()`）を使わず全文（Bash `command` または JSON 全体）を表示し、応答送信・`permission_cancelled`・`error`（engine 途絶）で必ずカードを閉じる。

## 検証

`apps/desktop/ui` では `./node_modules/.bin/tsc --noEmit` を使用する。
`bun exec tsc --noEmit` はこの環境で意図した noEmit 検証にならなかったため使用しない。
bundle を生成してから `cargo test -p gfp-app --lib echoes --no-fail-fast`。
実機 CLI のテストは明示的に除外されるため、単体テストと実機確認を区別する。

## Status log

- 2026-10-27: Codex の停止後に本文が消える実機不具合を修正。replay log に本文 delta も記録し、
  `item/completed` が届かない turn も再表示する。通常完了した item は既存 reducer が全文で置換するため
  二重表示しない。旧版の全文だけのログもそのまま読める。一時的な要求・設定・権限状態の除外と、
  `TurnCompleted` 境界の 2 MiB 上限制御は継続する。

- 2026-10-02: Codex command builder を共有 `agent-chat-host::codex_process` へ切替。
  executable 差し替え時も native の引数と MCP/rules overrides を保持する（RED→GREEN）。
  GFP は引き続き cwd / CLI解決 / overrides を注入。process の状態機械・native履歴の接続は未移行。
  `cargo test -p gfp-app --lib --no-fail-fast`: 268成功・8 ignored。実機確認は未実施。

- 2026-10-02: Codex の item 翻訳を共有 `agent-chat-host::codex_rpc_translate` へ。旧 exec 形式への書き換えと
  exec 用翻訳器・TurnHost（実装者なし）を削除し、設定型は `codex_host::CodexHostConfig` へ。本文は item 単位の
  `codex_message` で delta が流れ、completed の全文で置換（WebView reducer に追加、テスト 4）。replay log は
  delta を書かず全文だけ。MCP の tool 名 `mcp__<server>__<tool>` と業務エラーの失敗扱い・接続状態は共有側が保持し、
  積算 MCP の発光更新の判定は不変。gfp-app 267 成功・8 ignored（echoes 160 = 旧 exec 経路 13 本削除・1 本追加）、
  apps/desktop/ui 型検査・TS 118・bundle 成功。実機確認は未実施。
- 2026-10-02: Codex を主 engine とする裁定により host 共有化は Codex から。Codex 要求台帳を
  `agent-chat-host::codex_interactions` へ移し、`echoes/codex_interactions.rs` は GFP カードへの射影と
  フルアクセス時の自動許可判定だけにした。公開 API・既存テスト 7 本は無変更で成功、echoes 172 成功・6 ignored。
  一般 MCP フォームは従来どおり許可不可のカード。挙動の差分: 拒否を提示しないコマンド承認は拒否を
  cancel で返す、MCP 要求の turnId は相関情報として扱う（VP と同じ）。実機確認は未実施。
- 2026-10-02: 共有 protocol を両アプリへ接続。Rust 対象 170 成功・6 ignored、
  WebView 既存対象 33 成功、ローカル tsc と bundle 成功。host/UI の移行と実機確認は未実施。

- 2026-10-04: native `codex_input` を接続。actor 内で thread/turn を照合する停止、
  native queue の取得・追加・編集・削除・並べ替え・再開・steer を実装。snapshot と要求 ACK を分離し、
  停止 ACK は終了扱いにしない。ページ取得中の通知では全ページを再取得し、期限・重複ID・循環cursorを検査。
  画像は共有 `codex_input` で base64 / MIME / 5 MiB を検証し、native input にだけ渡す。
  queue/settings snapshot は replay に記録せず、待機入力の user echo は本文と添付ラベルだけにする。
  model/list + config/read は会話を生成しない独立プロセスで読み、設定保存と各送信前に候補を検証する。
  モデル設定は会話単位で保存し、保存失敗時はメモリも更新しない。plan/default の切替は未実装（UI 非表示）。
  偽 app-server で画像・設定・queue操作・停止ID・拒否後retry・非終端ACKを検証。
  実機の build/restart は GFP 側で実施する。共有 host の lifecycle 統合、native履歴接続、配布依存固定は残る。
