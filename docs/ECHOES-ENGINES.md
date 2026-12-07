# Echoes engine 軸 — E1 設計 SPEC（codex engine 追加）

> **2026-09-14更新:** Agent の選択はアプリ設定へ移り、同じ案件の中で会話を区切って切り替える。現行仕様は[design05](design/05-ai-settings.md)。以下の「1案件1engine固定」「UIは現在の1会話だけ」は旧仕様。

> 状態: **凍結**（2026-07-17、dev 決定: BYO-agent 拡張 — 建築ユーザは codex/ChatGPT から入る仮説）。
> E1 の実装 SSOT。前提: D3〜D5c 出荷済み（`docs/ECHOES-SESSIONS.md` / `docs/ECHOES-CHATVIEW.md`）。
> 移植元 = VP の TurnHost 系（PR #776/#778 実証済、`~/repos/vantage-point` MIT/Apache → 取り込み可）。
> コピー方式（D3 と同じ: VP と独立進化）。
> **2026-08-31 改訂**: §2.1 の `open_project` は**廃止**（P1 で `create_project` に分解、
> [`ECHOES-PROJECTS.md`](./ECHOES-PROJECTS.md) §4.1）。engine 軸の決定（1 プロジェクト 1 engine /
> codex は replay log を書く / 語彙を汚さない）は**不変**。

## 0. TL;DR

Echoes の engine を claude 固定から **claude | codex の 2 本立て**にする。engine は
**セッション（cwd）単位の不変属性**（作成時に選び、以後変えない — VP doc 33「1 会話 1 エンジン」
の法を継承）。claude が既定。codex は turn-scoped host（1 turn = 1 プロセス、VP TurnHost 移植）で
駆動し、transcript を持たないため **replay log（EchoesEvent の JSONL disk 永続）** を replay 源にする。

**Why（BYO-agent）**: BYO 原則の本質は「知能はユーザーが持ち込む」。codex CLI は ChatGPT
サブスクの sign-in で使える = ターゲット層（建築関連ユーザ）の既存サブスクがそのまま
CadApp の Agent になる。原価フラット・一律 ¥3,000 の構造は不変（`gfp-business-model` メモリ 2026-07-17）。

## 1. モデル

| | claude | codex |
|---|---|---|
| host 形 | 常駐 stream-json（`EchoesAgentHost`、既存） | **turn-scoped**（`TurnHost<CodexEngine>`、新規移植）— submit のたび `codex exec --json` を 1 プロセス spawn |
| 会話 id | `SessionInit.session_id` | `thread.started.thread_id`（record-from-init） |
| resume | `--resume <sid>` | `codex exec resume <id>`（UUID 指名。`--last` は使わない） |
| replay 源 | claude transcript（jsonl、既存 `transcript.rs`） | **replay_log**（`~/.gfp/echoes-replay/<sanitize(cwd)>.jsonl`） |
| interrupt | （E1 対象外、既存どおり） | turn task abort → `kill_on_drop`（control channel が無い） |
| model 切替（D5c） | 対応（既存） | **非対応**（set_model は no-op + warn。UI は picker を隠す） |
| self-heal | — | resume 空振り（終端イベントも実イベントも無し）→ 記録 id 破棄 → 素で同一 prompt 再実行 1 回 |

- **catalog（`SessionMeta`）に `engine` を additive 追加**（`Option<String>`、None = claude =
  既存 store 後方互換）。`session_id` は engine の会話 id を engine 非依存に収める（codex は thread id）
- **replay_log は codex のみ書く**（claude は transcript が SSOT — 二重化しない。VP #789 と同じ原則）。
  書き手 = pump tap（SessionInit / 本文 / tool / TurnCompleted。**Error は書かない** — 一時状態で
  会話内容ではない）+ submit 成功時の `UserMessage`。TurnCompleted 境界で 2MiB に truncate
- **`--dangerously-bypass-approvals-and-sandbox` 前提**（headless に承認 UI が無いため。claude の
  `bypassPermissions` と同じ信頼境界 = 自分のマシンで自分の作業を任せる）
- **既知の挙動（P1、レビューで確認・仕様と判断）**: turn 実行中に次の prompt を送ると（queue
  経路）、replay log 上は user 発話が実行中 turn のイベント列の途中に記録される。これは live の
  optimistic 表示（送信即 user bubble）と同じ見え方であり、**live と replay の表示は一致する**。
  「queued 発話を turn 完了後に見せる」へ変えたくなったら、user 発話 tap を TurnHost の
  turn 開始タイミングへ移す（書き手の 1 点化と合わせて再設計）

## 2. インターフェース（additive、既存契約は不変）

### 2.1 IPC in（追加分のみ）

```jsonc
{"kind":"echoes","cmd":{"type":"attach","cwd":"/abs/path","engine":"codex"}}  // engine 省略 = 既存どおり
{"kind":"echoes","cmd":{"type":"open_project","engine":"codex"}}              // picker → attach へ貫通
```

engine の解決順（`resolve_engine`、純関数）: **catalog 既存 entry の engine（不変属性が最優先）→
runtime override（attach で指定された作成時の希望）→ claude**。既存セッションの engine は
attach で上書きできない（1 会話 1 エンジン）。

### 2.2 IPC out（追加分のみ）

```jsonc
"gfp:echoes-sessions" detail.sessions[] に "engine": "claude" | "codex" を追加
```

### 2.3 ChatHost（app 層の host 束ね）

```rust
enum ChatHost { Claude(EchoesAgentHost), Codex(TurnHost<CodexEngine>) }
// subscribe / submit / stop / engine を透過。LanePool<ChatHost> で LRU 常駐（既存機構そのまま）
```

## 3. 移植ファイル（VP → gfp-app、コピー時に剥がす seam）

| gfp-app | VP 由来 | 剥がした seam |
|---|---|---|
| `echoes/turn_host.rs` | `echoes/turn_host.rs` | InFlight/commit_seq（VP 内部契約）を削除。session 記録は既存 `SessionRecorder` seam に接続（`clear` を trait に追加） |
| `echoes/codex_host.rs` | `echoes/codex_host.rs` + `lane/codex_session.rs` | session store → `SessionCatalog`（recorder 経由）。CLI パス解決は `claude_path` と同型の GFP-local |
| `echoes/codex_translate.rs` | `echoes/codex_translate.rs` | ほぼ verbatim（golden test 込み） |
| `echoes/replay_log.rs` | `echoes/replay_log.rs` | key を (project, label) → cwd 単体に。base = `GFP_ECHOES_REPLAY_DIR` / `~/.gfp/echoes-replay` |
| `echoes/engine.rs` | `echoes/engine.rs` | EngineKind を Claude \| Codex の 2 値に（cursor / agy は入れない） |

## 4. 検収条件

1. `cargo test -p gfp-app` green（golden test 移植込み）
2. claude 既存動作**不変**（attach / submit / replay / model 切替 / sidebar）
3. 実機 E2E: codex セッション新規作成 → 会話成立 → アプリ再起動 → replay 復元 → resume 継続
4. codex 未導入マシンで codex セッションを作った場合、Error バブルで案内が出る（クラッシュしない）

## 5. 非目標（over-scope 防止）

- cursor / agy engine（VP には居るが CadApp は BYO-agent の 2 本立てで十分）
- 1 cwd = N session（E2 = doc 38 の CadApp 翻訳。engine は session 属性なので E2 でそのまま合成）
- codex の model 切替 / permission 制御 / MCP 設定注入（headersHelper は別 todo）
- 既存 codex セッションの engine 変更 UI
# 現行 Codex host

2026-09-17以降は [design07](design/07-codex-interactions.md) の app-server を使用する。
以下の E1 の exec/bypass/turn-scoped の説明は導入時の経緯として残す。
2026-10-02 に exec 経路の `echoes/turn_host.rs` / `echoes/codex_translate.rs` は削除した（実装者なし）。
item 翻訳と要求台帳は共有 `agent-chat-host`（[design11](design/11-shared-agent-chat.md)）。
本文は item 単位の `codex_message`（delta 追記・completed 全文置換）で流れ、replay log には全文だけ残す。
