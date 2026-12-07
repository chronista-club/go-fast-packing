# 承認の関所 — 設計 SPEC（C3、Axis B の入口）

> 状態: **実装済み**（2026-08-28、C 系列 C3）。前提: C2 出荷済み（PR #61、markdown / mermaid 描画）。
> wire は **claude 2.1.250 で実測**（推測ではない）。再現手順は §7。
> 記憶: creo 設計記録（C3 の起票 + 実測 annotation）。

## 0. TL;DR

Echoes（headless claude）の tool 実行に **人の承認**を挟む。GFP が配布可能になるための前提条件。

- **有効化は `--permission-prompt-tool stdio`**。`stdio` は「MCP tool 名」の位置に入る**特別値**で、
  意味は逆 — MCP を経由せず **既存の双方向 stream-json パイプに `can_use_tool` control_request が飛ぶ**。
  新しい MCP サーバも追加プロセスも要らない。
- **`--permission-mode` の明示が必須**。未指定は `auto` に落ち、承認要求が **1 回も飛んでこない**。
  `bypassPermissions` も同じ（canUseTool を呼ばずに全許可する）。
- **既定は `auto`**（CC と同じ既定）。モードは GUI のセレクタで切り替え、**プロセス再起動なしで即反映**。
- **拒否は行き止まりではない**。`message` が `tool_result` に `is_error` で入り、Agent が理由を読んで
  代替案に切り替える（実測）。Axis B が「拒否」ではなく「対話」になる根拠。
- **C3 は claude 専用**。codex は承認要求に応答できる経路が `codex exec` に無く、
  app-server 移行が前提のため未実装（§8）。

**Why** — 出発点は配布ブロッカーだった:

`host.rs` は `--permission-mode bypassPermissions` で全ツール素通しに固定していた。理由は当時の
コメント通り「Bash 等は headless で許可待ち→承認 UI が無い」。ドッグフード中は無害だが、**他人の
マシンで他人の図面フォルダに対し Agent が無条件に全 tool 実行**する状態では配布できない。

なお同コメントの「`--permission-prompt-tool` は 2.1.197 で削除済」は **2.1.250 では誤り**
（`--help` に出ない hidden option として現存する）。C3 はこの前提の訂正から始まった。

## 1. wire（実測、2026-08-28 / claude 2.1.250）

```mermaid
sequenceDiagram
    participant GUI as web-bundle (カード)
    participant Host as EchoesAgentHost
    participant CLI as claude (headless)
    CLI->>Host: control_request {subtype: can_use_tool, …}
    Note over CLI: 応答が来るまで tool を実行せず turn を止める
    Host->>GUI: EchoesEvent::PermissionRequest
    GUI->>Host: respond_permission(request_id, decision)
    Host->>CLI: control_response {subtype: success, response: {behavior…}}
    CLI->>Host: tool_result（allow なら実行結果 / deny なら message が is_error で入る）
```

**要求**（engine → host）:

```json
{"type":"control_request","request_id":"f6f322cc-…","request":{
  "subtype":"can_use_tool","tool_name":"Bash","display_name":"Bash",
  "input":{"command":"touch probe.txt","description":"Create empty probe.txt file"},
  "description":"Create empty probe.txt file",
  "permission_suggestions":[{"type":"addRules",
    "rules":[{"toolName":"Bash","ruleContent":"touch probe.txt"}],
    "behavior":"allow","destination":"localSettings"}],
  "decision_reason":"This command requires approval","decision_reason_type":"other",
  "tool_use_id":"toolu_01…"}}
```

**応答**（host → engine）:

```json
{"type":"control_response","response":{"subtype":"success","request_id":"…","response":<inner>}}
```

| inner | 実測結果 |
|---|---|
| `{"behavior":"allow"}` | tool 実行 → turn 正常完了 |
| `{"behavior":"deny","message":"…"}` | message が `tool_result` に `is_error:true` で入り、Agent が「拒否された・再試行していない」と理解。**turn は壊れない** |
| `{"behavior":"allow","updatedPermissions":[…]}` | 以後の同 tool は control_request なしで通る |

**答えられない要求の終端**（安全弁）:

```json
{"type":"control_response","response":{"subtype":"error","request_id":"…","error":"…"}}
```

`request_user_dialog` / `elicitation` も同じ control_request として飛ぶ（CLI 内部では
`Set(["can_use_tool","request_user_dialog","elicitation"])` として一括扱い）。C3 はこれらに答えないので、
**捨てると engine が永久に待つ**。`translate::unanswerable_control_request` が検知し、stdout ポンプが
error 応答で終端する。

### 実機での動作確認（2026-08-29、`acceptEdits` モード）

```
attach permission mode: acceptEdits          ← store から復元
submit (13 chars) → permission mode: acceptEdits
permission request: tool=Write  request_id=f3ef9099…   ← カードが出た
permission response: … decision=allow                  ← 「許可」
submit (16 chars)
permission request: tool=Bash   request_id=380839a7…   ← カードが出た
permission response: … decision=allow+session          ← 「この会話では許可」
submit (20 chars)                            ← **承認要求が来ていない**
```

最後の submit で要求が来ていないのが **session スコープが効いた証拠**
（`updatedPermissions` が engine 側に登録され、同種の操作が承認なしで通った）。

## 2. 提案は解釈せず往復させる

`permission_suggestions` は「以後も許可」の中身（`addRules` / `setMode`）を CLI 側が提案してくる。
GFP は**ルール文法を解釈しない** — `EchoesEvent::PermissionRequest.suggestions` に生 JSON のまま載せ、
GUI が押されたら `updatedPermissions` としてそのまま返す。CLI 側の schema が変わっても GFP は壊れない。

**例外は `destination` 1 個**。提案は既定で `localSettings`（ディスクの settings ファイルに恒久ルールを
書く）で届くが、「この会話では許可」と思って押したボタンで恒久ルールを無断で書き足すのは筋が悪い。
`sessionScopedSuggestions()` が `session` に寄せ、`addRules` 以外（= `setMode`）は落とす
（モード変更はセレクタの領域なのでボタンに混ぜない）。実測で session でも 2 回目以降は承認なしで
通ることを確認済み、かつ `.claude/` は生成されない。

## 3. モード（claude）

**値もラベルも CC のものをそのまま使う**。GFP 独自の語彙は作らない — CC 熟知者にとって独自
ラベルは「CC のどのモードか」を毎回翻訳させるコストになる（dev 指摘 2026-08-28
「GFP 独自だと混乱しそう」）。

| 内部値 | CC の UI 文言 | CLI の定義 |
|---|---|---|
| `default` | manual mode | 危険な操作のたびに確認する |
| `acceptEdits` | accept edits | ファイル編集と一般的なファイル操作を自動承認 |
| `plan` | plan mode | tool を実行せず計画だけ立てる |
| `auto` | auto mode | classifier が安全性を判定（**CC の既定 = GFP の既定**） |
| `bypassPermissions` | bypass permissions | 全許可（canUseTool を呼ばない） |
| `dontAsk` | don't ask | 確認せず、承認が要るものは自動で拒否 |

セレクタはこの **6 つ全部**を CC の Shift+Tab 循環集合と同じ順で出す
（バイナリ内の循環定義 `["default","acceptEdits","plan","auto","bypassPermissions","dontAsk"]`）。
一部を「選ぶ意味が伝わらないから」と省くと、CC を知っている人が探して見つからない状態になる。

**⚠️ 実測（2026-08-29、実機検収）**: `acceptEdits` でも **`Write`（新規ファイル作成）は
承認要求が来る**。CC の説明は「accept edits (auto-approve file edits and common file commands)」
だが Write は自動承認の対象外だった。「編集は自動」というラベルから受ける印象と挙動が違うので、
セレクタの hint 文言を見直す余地がある。

**`manual` は `default` のエイリアス**。CLI の `--permission-mode` choices には `manual` があるが、
内部値と TUI 表示は `default` / "manual mode"。実測で `--permission-mode manual` を渡したのに
`system/init` が `permissionMode: default` を報告したのはこれが理由。GUI は内部値 `default` を送る。

**⚠️ 罠**: mode 未指定は `auto` に落ちる。`--permission-prompt-tool stdio` を渡していても
承認要求は 1 回も来ない（実測: `system/init` が `permissionMode: auto` を報告し、`touch` が黙って通った）。
`permission_cli_args()` が常に mode を明示するのはこのため。

**切替は再起動なし**。model 切替（`echoes_set_model`）が host 差し替え（= 古いモデルの host を捨てて
resume 付き再 spawn）なのに対し、承認モードは `set_permission_mode` control_request で走っている
会話にそのまま効く。

```json
{"type":"control_request","request_id":"…","request":{"subtype":"set_permission_mode","mode":"default"}}
```

## 4. 永続はプロジェクト単位

`echoes.json` の `permission_mode` に載る（claude 専用）。**アプリ全体の設定にしない**理由:
「この案件は他人から預かった図面フォルダを参照するので毎回確認したい / この案件は自分の実験用なので
素通しでいい」はプロジェクトの性質であって、アプリの好みではない。

解決順は model と同型: **セッション選択 → store の記録 → 既定 `auto`**（`resolve_permission_mode`）。
未知の文字列は `sanitize_permission_mode` が既定へ落とす — そのまま argv に流すと CLI が起動時に
落ちて会話が始まらない。

## 5. 入力は省略しない

tool 行の `toolSummary()` は読みやすさのため input を要約する（パスを basename にする等）。
**承認カードではこれを使わない** — 要約で `rm -rf` の目的語が隠れた状態で許可を押せてしまう。
`permissionInputBody()` が Bash の `command` を全文、他の tool は JSON 全体を出す。

## 6. カードの寿命

engine は応答まで turn を止めているので、**出したカードは必ず終端させる**。

- 応答送信と同時に GUI が閉じる（`dropPermission`）— native も engine も「解決した」イベントを
  返さないため。同時に閉じることで二重送信も防ぐ。
- `permission_cancelled`（turn 中断 / 他クライアントが先に答えた）で閉じる。
- `error`（engine 途絶）で全部閉じる — 応答先が消えた後の「押しても何も起きないボタン」を
  画面に残さないため。
- 並列 tool 呼び出しで複数同時に飛ぶことがあるので `pendingPermissions` は**配列**。

## 7. 再現手順（spike）

```bash
claude -p --input-format stream-json --output-format stream-json \
  --include-partial-messages --verbose \
  --permission-prompt-tool stdio --permission-mode manual
```

stdin に `{"type":"user","message":{"role":"user","content":[{"type":"text","text":"Bash で touch probe.txt を実行して"}]}}`
を 1 行で流すと、stdout に `control_request` が飛ぶ。`--permission-mode` を外すと飛ばない（= §3 の罠）。

## 8. codex は別の流儀（**未実装** — app-server 移行が前提）

C3 は **claude 専用**。codex 側は従来どおり `--dangerously-bypass-approvals-and-sandbox` のまま
（承認カードもサンドボックスも無い）。プリセット切替を実装しかけたが **revert した**（2026-08-28、
dev 判断「まずは GFP App + claude で足元固め」）。理由は下記の行き止まりで、UI を出しても
機能しない可能性が高いため。

### 守り方の哲学が違う

| | claude | codex |
|---|---|---|
| 守り方 | **承認で守る**（人が判断する） | **サンドボックスで守る**（触れる領域を絞る） |
| 軸 | 承認 1 軸（6 モード） | `approval_policy` × `sandbox_mode` の 2 軸 → TUI は 3 プリセット |
| GFP の現状 | 承認カード（本 doc） | **どちらも無い**（bypass フラグで両方無効） |

Codex の値: `approval_policy` = `untrusted`（v0.149.0 で退役）/ `on-request` / `never` /
`granular{…}`、`sandbox_mode` = `read-only` / `workspace-write`（**network 既定遮断**）/
`danger-full-access`。TUI `/approvals` は 3 プリセット（Read Only / Auto / Full Access）。

### `codex exec` の行き止まり

[openai/codex#24135](https://github.com/openai/codex/issues/24135)（**OPEN**、報告は v0.130.0）:

- `codex exec` は承認プロンプトを出そうとするが、**stdin が閉じているため EOF →「ユーザーが拒否」**
  と解釈され自動キャンセルされる（`user cancelled MCP tool call`）
- **`--ask-for-approval never` は MCP tool 呼び出しには効かない**（session header は
  `approval: never` と出るのにキャンセルされる）。`mcp_approval_policy` /
  `trusted_mcp_servers` 等は黙って無視される
- 動くのは `--dangerously-bypass-approvals-and-sandbox` だけで、これは sandbox も同時に無効化する

> 報告者の言葉: 「approval bypass と sandbox bypass が同じレバーになっている」

GFP は積算 MCP が本体なので、`codex exec` では「sandbox を捨てて MCP を使う」しか選べない。

### 移行先: `codex app-server`（JSON-RPC）

`codex app-server generate-json-schema --out <DIR>` で protocol の完全な JSON Schema が取れる
（サインイン不要の一次情報、0.150.1 で確認）。`ServerRequest`（server → client、応答必須）:

| method | 用途 |
|---|---|
| `item/commandExecution/requestApproval` | コマンド実行の承認 |
| `item/fileChange/requestApproval` | ファイル変更の承認（`grantRoot` で session 中の書き込み許可） |
| **`item/permissions/requestApproval`** | **サンドボックス拡張の承認**（fs read/write/deny を path / glob 単位 + network 有効化） |
| `mcpServer/elicitation/request` | MCP elicitation（構造化入力） |
| `item/tool/requestUserInput` | tool がユーザー入力を求める |
| `applyPatchApproval` / `execCommandApproval` | 旧形（後方互換） |

decision（コマンド実行）: `accept` / `acceptForSession` / `acceptWithExecpolicyAmendment` /
**`applyNetworkPolicyAmendment`**（host 単位で network allow/deny を永続）/ `decline`（turn 継続）/
`cancel`（turn 即中断）。

→ app-server なら **sandbox を効かせたまま「この Agent が `app.gfp.works` に通信します。許可？」**
と問えるので、積算 MCP と sandbox が両立する。claude の control protocol より表現力が高い
（`decline` / `cancel` の区別、network policy の永続、権限拡張の要求）。

**着手は後回し**（配布フェーズで必須になる）。詳細な調査記録 = creo 設計記録。

## 9. 残していること

- **タイムアウトが無い**: GUI がカードを放置すると turn は止まったまま。engine 側に timeout は無く、
  現状は「カードが目に入る位置にある」ことだけが担保。時間切れで自動 deny する案は未実装。
- **拒否理由の入力欄が無い**: `message` は固定文言（`denyMessage()`）。実測で message が Agent に届いて
  行動が変わることは確認済みなので、自由入力にする価値はある。
- **codex は非対応**（§8）: `codex exec` は承認要求に応答できない。
  `EngineKind::permission_switchable()` が false を返し、セレクタは隠れ、応答は no-op。
- **サンドボックスが空いている**: C3 で入れたのは「人の関所」だけ。claude にも sandbox 機能は
  あるが（`sandbox` / `sandboxNetwork` / `autoAllowBashIfSandboxed` 設定）gfp-app は未使用。
  配布フェーズでは「ユーザーが全部許可を押しても破れない層」として要る（PR #63 で学んだ多層防御）。
# Codex の現行対応

2026-09-17以降は [design07](design/07-codex-interactions.md) により app-server の質問・承認へ応答する。
以下の §8 にある「未実装」は移行前の記録。Claude のモード選択は従来どおり独立して扱う。

## Codex MCP承認・会話権限（2026-09-18）

[design08](design/08-codex-permissions.md) で、MCPツール実行の elicitation を今回だけ許可・拒否・中断するカードと、会話ごとの4モードを追加。上記の「Codex 非対応」は旧 exec 時代の記録。標準は on-request / workspace-write / user、明示選択により読み取り中心・自動レビュー・フルアクセスへ切り替える。適用は次の送信から。汎用MCPフォームは引き続き未対応。
