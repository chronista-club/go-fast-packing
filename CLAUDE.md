# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) and other coding agents when working with code in this repository.
エージェント共通のブランチ・lane 運用、task の段、語彙の基本規約は [`AGENTS.md`](./AGENTS.md) を参照してください。

## プロジェクト概要

Go Fast Packing (GFP) — 建築設計・積算・法規照合のローカルファースト AI ワークフロー基盤（Apache-2.0）。
建築 CAD は案件内の `plan.gfp`（`cad-plan`）を正本とし、平面図・アクソメ・展開図・数量・清書 PDF を決定論的に派生する。DXF / GLB 等は `cad-plan::bridge` で `cad-core::Building` へ写して出力する。積算の計算・保存版の読取契約は `gfp-estimate-core`、資料台帳・積算セッションは案件内の KDL で保持する。

**主導線 = デスクトップ GFP**（`gfp-app` + `apps/desktop/ui` + ローカル stdio MCP `gfp-estimate` / `gfp-plan` / `gfp-law`）。利用者自身の Claude Code / Codex / Gemini CLI と手元の stdio MCP を使い、案件資料・積算・図面・納品記録はすべてローカルに置く（`docs/LOCAL-FIRST.md`）。

案件の正本とアプリ settings / echoes は共通 `CaseFile` で保存する（`docs/design/23-case-kdl.md`）。
積算 sessions は保存時に文書版 2 の索引と案別 `*.parts/<sha256>.kdl` へ分割する。
参照解決は `CaseFile` を通す。単体 KDL の直接 decoder に索引を渡さない（`docs/design/26-session-kdl-references.md`）。
確認事項・回答は sessions schema 8。GUI と MCP は `gfp-case-store::confirmations` の共通更新を通し、期待版・操作 ID・採用履歴を照合する。回答記録を条件採用・数量確定へ読み替えない（`docs/design/28-estimate-confirmations.md`）。

## ビルド・検証

```bash
# 手元検証（WebView bundle 生成 → gfp-app Rust test/clippy → desktop UI tsc/test）
mise run check

# 全クレート + Web + パッケージング契約の一括検証
mise run ci-local    # check + ci-rust + ci-web

# デスクトップアプリのビルド・署名・起動（macOS）
mise run app

# 個別クレートのビルド（gfp-app は先に `mise run build-ui` で UI バンドルを生成しておく）
mise run build-ui && cargo build -p gfp-app
cargo build -p gfp-estimate             # 積算 stdio MCP
cargo build -p cad-plan --bin gfp-plan  # 建築 CAD stdio MCP
cargo build -p gfp-law --bin gfp-law    # 法令検索 stdio MCP
cargo build -p cad-core                 # 建築ドメインモデル
cargo build -p cad-render               # 平面図の wgpu 描画

# 個別クレートのテスト
cargo test -p gfp-estimate-core  # 数量・クロスチェック・CSV・モデル
cargo test -p gfp-estimate       # 積算 MCP・PDF ジョブ・セッション履歴
cargo test -p cad-core           # cad-core（blueprint round-trip 等）
cargo test -p cad-plan           # 図面文書の検証・描画・MCP・bridge
cargo test -p cad-render         # 平面図の GPU 描画（GPU 非搭載環境では該当検査を skip）
cargo test -p gfp-law            # 法令ツリー探索・MCP
```

### ツールチェーンの前提

- **Rust Edition 2024**（最新 stable）
- **protoc**: `protobuf-compiler`（ビルド時に必要。macOS: `brew install protobuf`、Ubuntu: `apt-get install protobuf-compiler`）
- **Poppler**: 和文 PDF 図面の文字・表・画像抽出に使用（macOS: `brew install poppler`、Ubuntu: `poppler-utils fonts-noto-cjk`、Windows 配布版はインストーラに同梱）
- **依存プロトコル**: `club-kdl` / `club-unison` は crates.io 公開版を参照
- **共有チャット基盤**: `vendor/agent-chat`（公開リポジトリ `https://github.com/chronista-club/agent-chat.git` の submodule）。clone 後は `git submodule update --init --recursive`
- **bun**: `apps/desktop/ui` / `apps/portal` のツールチェーン（**npm 禁止** — `bun.lock` が SSOT）

### macOS アプリのビルドと配布候補生成

```bash
GFP_CODESIGN_IDENTITY='Apple Development: <you>@example.com (TEAMID)' mise run app
```

- `mise run app`: WebView bundle 生成 → `gfp-app` / `gfp-estimate` / `gfp-plan` / `gfp-law` build → `codesign --identifier works.gfp.app` → 起動（未設定時は ad-hoc `-` 署名）。
- `mise run bundle-mac`: 署名済み `dist/GFP.app` の生成（4 バイナリ + `LICENSE` / `NOTICE` / `DISCLAIMER.md` + Homebrew Poppler を同梱）。公証 DMG 生成は `mise run bundle-mac -- --notary-profile PROFILE`。詳細は [`docs/guide/desktop-release.md`](./docs/guide/desktop-release.md)。
- 個人環境固有の `GFP_CODESIGN_IDENTITY` 等は gitignore 済みの `mise.local.toml` に置く。

### 主な環境変数

| 変数 | 用途 |
|------|------|
| `GFP_CASE_DIR` | `gfp-app` が各ローカル MCP に渡す案件フォルダ。指定時は案件内の PDF を複製せず台帳 `GFP/sources.kdl`（`source_path` + SHA-256）を参照する |
| `GFP_ESTIMATE_STORE_PATH` | 積算セッションの KDL 正本（`sessions.kdl`）の保存先 |
| `GFP_ESTIMATE_DOCS_PATH` | 積算用 PDF 抽出結果・キャッシュの保存先 |
| `GFP_DELIVERY_STORE_PATH` | 納品台帳（append-only JSONL）。未設定時は `GFP_ESTIMATE_STORE_PATH` の隣 `deliveries.jsonl` |
| `GFP_ESTIMATE_BIN` | `gfp-app` が注入する `gfp-estimate` バイナリの明示パス |
| `GFP_PLAN_BIN` | `gfp-app` が注入する `gfp-plan` バイナリの明示パス |
| `GFP_LAW_BIN` | `gfp-app` が注入する `gfp-law` バイナリの明示パス |
| `GFP_POPPLER_DIR` | `cad-pdf` が使う Poppler（`pdfinfo` / `pdftotext` / `pdftoppm`）の `bin/` パス |
| `GFP_PLAN_RENDER` | `gpu` 指定時（macOS）、`gfp-app` で平面図の wgpu 描画ビューを有効化（`docs/design/42-plan-gpu-viewer.md`） |

## アーキテクチャとクレート構成

全体構成と設計原則は [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md) を参照してください。

| クレート | 役割 |
|---------|------|
| `cad-core` | 建築ドメインモデル（Project / Building / Floor / Wall / Space / Grid / Opening）+ 面積・法規ロジック（`docs/GFP-BLUEPRINT.md`） |
| `cad-plan` | 建築 CAD 正本 `<案件>/GFP/plan.gfp`（KDL）の型・検証・平面/立体/展開図描画・清書 PDF・数量算出 + stdio MCP `gfp-plan`（`docs/spec/16-cad-plan.md`、`docs/design/16-cad-plan.md`） |
| `cad-render` | `cad-plan::display_list` を wgpu で描画するレイヤ（`docs/spec/41-cad-render.md`、`docs/design/41-cad-render.md`） |
| `cad-pdf` | 図面 PDF からの文字・表・領域画像抽出（Poppler）およびベクタ幾何抽出（`pdf_oxide`）。`gfp-audit` CLI を含む |
| `cad-gltf` | `Building` → glTF 2.0 (`.glb`) / バイナリ STL 出力 |
| `cad-dxf` | `Building` → DXF 出力（AutoCAD / Jw_cad 向け） |
| `gfp-program` | `design-spec.kdl` → `cad-core` 翻訳および規制・材料・視線軸チェック |
| `gfp-case-format` | 案件正本の KDL エンコード/デコードと版契約（I/O なし） |
| `gfp-case-store` | 案件正本の原子的 KDL 保存・ロック・分割参照解決・確認事項更新 |
| `gfp-estimate-core` | 積算の数量/金額計算・明細モデル・決定論クロスチェック・CSV・スキーマ読取契約（I/O なし） |
| `gfp-estimate` | ローカル積算 stdio MCP サーバ（`gfp-estimate --mcp-stdio`）および PDF ワーカー制御 |
| `gfp-law` | 日本建築関連法令コーパスの階層ツリー探索エンジン + stdio MCP `gfp-law`（`docs/spec/45-law-pageindex-mcp.md`） |
| `gfp-app` | `tao` + `wry` + 埋込み `apps/desktop/ui` のネイティブデスクトップシェル（`apps/desktop/native`） |

### Web / UI 構成

| ディレクトリ | 役割 |
|---|---|
| `apps/desktop/ui` | デスクトップ `gfp-app` に焼き込む SolidJS ワークスペース UI（案件ホーム・資料・積算・建築 CAD・成果品・チャット・免責確認） |
| `apps/portal` | 公開ポータルサイト（`gfp.works` トップ + `/docs`）。単体完結（`cd apps/portal && bun test`） |
| `apps/viewer` | `.gfp` / `.glb` の 3D ブラウザビューア |

### ローカル MCP バイナリの手動更新（macOS 注意事項）

> macOS で既存バイナリへ `cp` でその場上書きすると、カーネル内の署名キャッシュ不整合により次回起動時に `SIGKILL` される場合がある（[Updating Mac Software](https://developer.apple.com/documentation/security/updating-mac-software)）。差し替え時は新しいファイルを用意して `mv` で置き換えるか `codesign -s - --force` で再署名すること。

## コーディング規約

- 日本語コメント・日本語ドキュメントを基本とする
- 単位: 高さ・平面座標を含む全寸法はミリメートル（`mm`）。面積は平方メートル（`m²`）
- UUID は v7（時刻ソート可能）
- 派生の計算部分は純関数（副作用なし・決定論）に保ち、保存・MCP・プロセス実行の I/O と分ける
- 語彙は下の「語彙」に従う（利用者の Claude / Codex CLI は **Agent** と書く）

### 語彙（2026-11-15 裁定）

| 指すもの | 書き方 | 書かない |
|---|---|---|
| 利用者の Claude / Codex CLI。チャットで動き、MCP の tool を使う相手 | **Agent** | 相棒、エージェント、AI |
| チャットの入れ物。画面の端のパネル（既定は右）。コード上は `Companion` | チャット、チャットパネル | Agent |

- 和文と `Agent` の間は半角で空ける（「Agent が直す」）。
- `Agent` は相手だけを指す。開閉や左右の話は「チャット」「チャットパネル」で書く（「チャットの開閉」「チャットパネルを左へ」）。
- 頼むボタンの名前に相手の名を入れない。ボタン名に「頼む」と書くなら「チャットで頼む」とする（「この修正をチャットで頼む」）。
  頼むボタンがするのは、チャットパネルを開いて、依頼文の下書きを入力欄に入れるところまで。入力中の文章は消さない。送るのは利用者。
- 注釈や文書でボタンを指すときは、実在するボタン名を書く。
- Agent へ渡す依頼文の中では、相手を三人称で呼ばず、指示だけを書く。
- コードの名前（`Companion` など）と保存の鍵（`companion_open` など）は変えない。
- 日付つきの記録の中で引いた、当時の画面の文言（ボタン名・読み上げ名）と人の発言は、当時のまま残す。地の文は今の語彙に揃える。
- 設計文書の本文は、今の語彙と今のボタン名で書く。節の見出しに日付があっても、今の設計を説明している所は本文として扱う。
- 設定の画面も同じ語で書く（「使用する Agent」）。コードの名前（`ai_settings` など）は変えない。
- 「ユーザーエージェント」「サブエージェント」のような別の語は、この決まりの外。
- 技術の総称としての AI も、この決まりの外（「AI ワークフロー」、Axis A の「AI 生成」）。
- 名前の一部の AI も、この決まりの外（「AI 積算」「AI Estimate」「AI 補完」「Box AI」）。
- 積算の役割名「AI 積算士」も、この決まりの外。変更の予定があり、新しい名前が決まるまで今の表記のまま使う。
- `README.md` も同じ語で書く（「Agent と積算・図面作業を進める」）。公開サイト（`apps/portal`）は、この決まりの外。
- 見張りは `apps/desktop/ui/src/shell/vocabulary.test.ts`（見張る範囲: `apps/desktop/ui/src`、`apps/desktop/ui/scripts`、`apps/desktop/native/src`、`crates/` の Rust。`docs/` は対象外）。
