# Echoes ChatView — D5a 設計 SPEC（ChatWindow 磨き）

> 状態: **凍結**（2026-07-11）。D5 前半（UI 磨き）の実装 SSOT。後半 D5b（積算統合 E2E）は別途。
> 前提: D3〜D4c 出荷済み（`docs/ECHOES-SESSIONS.md`）。**新しい IPC 契約は増やさない** —
> 描画するデータは凍結済み `EchoesEvent` に全て載っている（今まで捨てていたものを畳むだけ）。

## 0. TL;DR

D4c までの ChatWindow は本文（`message_chunk`）と tool 名しか描いていない。D5a で
**thinking 折りたたみ / tool call+result / plan ウィジェット / model バッジ / context ゲージ**
を描く。参照 = VP `chatview.tsx`（`~/repos/vantage-point/crates/vp-app/webview/chatview.tsx`、
MIT/Apache → 取り込み可）。**描画意味論は VP を踏襲し、state 管理は GFP 現行
（activeCwd / busy Map / envelope フィルタ）を維持**する。

## 1. コンポーネント分割（widget 追加の前提）

App.tsx（436 行）に直接足すと肥大するため、まず分割する:

```
web-bundle/src/
  App.tsx            — state（signals）と IPC 配線のみ残す（container）
  echoes.ts          — EchoesEvent / EchoesEnvelope / SessionsEvent 型 + 純関数
                       （relativeTime / basename / tool 要約等）
  components/
    Sidebar.tsx      — セッション一覧（D4c 実装の移動）
    ChatLog.tsx      — 会話ログ（bubble + 下記 widget）
    Composer.tsx     — 入力欄 + 送信
```

分割は**挙動不変のリファクタ**として行い、widget 追加はその上に乗せる。

## 2. Widget 意味論（fold 規則）

会話ログの内部表現を `Line { role, text }` の平面配列から **turn 構造**へ拡張する
（user 発話 / assistant turn（本文 + thinking + tool 列 + …）の列。live と replay が
**同じ fold** を通ること — replay は同じ EchoesEvent 列が envelope で届くだけ）。

| Event | 描画 |
|---|---|
| `thought_chunk` | assistant turn 内の**折りたたみ「思考」ブロック**へ append。default 閉、streaming 中はインジケータ。※ replay では復元されない（transcript に思考本文が残らない — 仕様） |
| `tool_call` | turn 内に **tool 行**: アイコン + name + **input 要約**（下記 §3）。本文 bubble はここで切る（現行踏襲） |
| `tool_call_update` | `tool_use_id` で対応する tool 行に **✓/✗**（`is_error`）を付け、result 本文は折りたたみ（クリック展開、長文は truncate 表示 + 展開） |
| `plan` | 会話ペイン上部（ヘッダ下）に **plan ウィジェット**を 1 個（最新の Plan で置換）。項目: `completed`=✓ 打消し / `in_progress`=▶ 強調（`active_form` があればそれを表示）/ `pending`=○ |
| `session_init` | ヘッダに **model バッジ**（`model` があれば）。active cwd の session のみ反映（envelope フィルタ内） |
| `turn_completed` | ヘッダに **context ゲージ**（`context_tokens / context_window` の % バー、無ければ非表示）+ **累計 cost**（`cost_usd` の総和、$表示）。busy 解除は現行踏襲 |
| `replay_start` | 会話クリア（現行）+ plan / ゲージ / model バッジもリセット（turn 構造ごと） |

- **fold は純関数側（echoes.ts）に寄せ、component は描画に徹する**（テスト可能性）
- tool 行と result の対応が取れない `tool_call_update`（replay 先頭欠け等）は黙って捨てる
- 切替（activeCwd 変更）時は plan / ゲージ / model も**その session の replay で再構築**される
  （= リセットは replay_start に一元化。per-cwd キャッシュは持たない — D4 と同じ「replay が SSOT」）

## 3. tool input 要約（純関数 `toolSummary(name, input)`）

| tool | 要約 |
|---|---|
| Bash | `input.command`（1 行目、~80 文字 truncate） |
| Read / Edit / Write / NotebookEdit | `input.file_path` の basename（フルパスは title 属性） |
| Grep / Glob | `input.pattern` |
| TodoWrite | 「plan 更新」（plan ウィジェット側が本体） |
| Task / Agent | `input.description ?? input.prompt` 先頭 |
| その他 | `JSON.stringify(input)` 先頭 ~80 文字 |

## 4. 受入基準

- `bunx tsc --noEmit` PASS / `bun run build` 緑
- **非退行**: D4c の全挙動（sidebar / 切替 / 削除 / busy / IME ガード / envelope フィルタ）
- fold の純関数化: `echoes.ts` の fold / toolSummary / relativeTime が component 非依存で import 可能

## 5. 非対象（D5a で先送り）

- 画像 / ファイル添付の描画（EchoesEvent に語彙が無い）
- permission_request UI（bypassPermissions 運用の間は不要、spec doc 32 §10.1）
- markdown レンダリング（本文は plain text のまま。余力があれば別 PR）
- D5b: 積算セッション実 E2E（AI 積算士 MCP、DESKTOP-APP.md §6）
