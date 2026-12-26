# AGENTS.md — go-fast-packing 開発規約（SSOT）

建築 CAD・積算・法規照合のローカルファースト基盤（Apache-2.0）。全 coding agent 共通の唯一の正本。
全体構成は [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)、仕様・設計・ガイド一覧は [docs/README.md](docs/README.md)、MCP 設定・環境変数は [docs/MCP-SETUP.md](docs/MCP-SETUP.md)、開発タスク正本は `package.json`（`bun run <task>`、`mise run <task>` は互換エイリアス）を参照。

## 1. ブランチ・lane・検証ゲート

- **trunk**: `nightly`（`main` は公開 release 専用・**直 push 禁止**）。PR は `gh pr create --base nightly`（本文冒頭に `mem_xxx`）、merge は `lead` のみ（`--squash --delete-branch`）。ブランチ段階（`spike/` ローカル専用 → `wip/` → `review/`）は `branch-step` スキルに従う（門 = `bun run check`）。
- **worktree 隔離**: 並列 lane（`.vp/lanes/estimate`、`.vp/lanes/cad` 等）は **lead checkout（repo 本体）の branch を切り替えない**。新規 worktree では `git submodule update --init --recursive`（`vendor/agent-chat`）を実行する。
- **検証と CPU 譲り合い**: TDD（RED → GREEN）必須。Linux CI はネイティブ GUI `gfp-app` 非対象のため、デスクトップ変更時は手元で `bun run check`（全体は `bun run ci-local`、文書・契約点検は `bun run health`）を通す。macOS で直接 `cargo` を叩く際は `taskpolicy -c utility`（不在時は `nice -n 10`）を付ける。

## 2. sub lane の権限（task の段 — 未指定時は B）

| 段 | 対象 | Ready 前の自己レビュー | PR / merge |
|---|---|---|---|
| **A: 直し** | 単発 bug・doc・設定（revert 1 発で戻る） | gate のみ | PR → `lead` merge |
| **B: 機能** | 複数ファイル・新挙動・UI | `moody-blues` 1 回（指摘と対応を PR に記載） | PR → `lead` レビュー & merge |
| **C: 危険** | 保存形式・履歴契約・排他・`agent-chat`・複数 repo | `santa`（`moody-blues` × `sticky-fingers`） | **Draft PR** → `lead` 後、**利用者可否** |
| **調査** | 読取・実測・設計案のみ（変更なし） | — | PR 出さない（wire + creo で報告） |

- **sub lane 禁止事項**: `~/Applications/GFP.app` 差替え（`bun run install-mac`）、PR merge、他 lane の worktree 操作、**実案件データの書き換え**。

## 3. 設計・実装・安全柵

- **Pure Core / Imperative Shell**: 幾何・数量/金額計算・クロスチェック・表示リスト生成は純関数（副作用なし・決定論）に保ち、保存・MCP・プロセス起動の I/O と分離する。
- **正本と免責境界**: 通常 I/O は `CaseFile` の KDL 専用（破損時の旧 JSON 自動 fallback や空上書き禁止）。回答や出力ファイルの存在を、条件採用・数量確定・有資格者の承認へ自動読み替えしない（[DISCLAIMER.md](DISCLAIMER.md)）。
- **単位・ID・ツール**: 全寸法・座標・高さは `mm`、面積は `m²`、UUID は `v7`。UI は **bun** 専用（**npm 禁止** — `bun.lock` が正本）。日本語コメント・コミット・文書を基本とする。
- **macOS バイナリ更新**: 署名済みバイナリへの `cp` 上書きは署名キャッシュ不整合で `SIGKILL` されるため、`mv` 置換または `codesign -s - --force` を使う。

## 4. 語彙（自動検査: `apps/desktop/ui/src/shell/vocabulary.test.ts`）

- 利用者の Claude / Codex / Gemini CLI は **`Agent`**（和文との間は半角空白:「Agent が直す」。`相棒`・`エージェント`・デスクトップでの単独 `AI` は禁止）。
- 会話領域（コード上の `Companion` 等は不変）は **`チャット`** / **`チャットパネル`** と書き、`Agent` と呼ばない。依頼ボタンに相手名は入れず **`チャットで頼む`** とする（下書き挿入まで・入力中の文は消さない・自動送信しない）。
