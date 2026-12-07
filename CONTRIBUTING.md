# Contributing to Go Fast Packing (GFP)

**Go Fast Packing (GFP)** へのフィードバック、バグ報告、機能提案、Pull Request を歓迎します。
行動規範は [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)、商標と帰属表示は [TRADEMARK.md](TRADEMARK.md) / [NOTICE](NOTICE)、専門免責事項は [DISCLAIMER.md](DISCLAIMER.md) を参照してください。

---

## 開発環境のセットアップ

### 前提ツール

| ツール | 用途 |
|---|---|
| **Rust** (latest stable, edition 2024) | ネイティブアプリ `gfp-app` および各 MCP / ドメインクレート |
| **Bun** | `apps/desktop/ui` / `apps/portal` のビルド・型検査・単体テスト（`bun.lock` が正本、`npm` 不使用） |
| **protoc** | Protocol Buffers コンパイラ（ビルド時に必要） |
| **Python 3.11+** (または **`uv`**) | `scripts/release/` のパッケージング・単体テスト（`tomllib` 標準ライブラリを使用） |
| **Poppler** (`pdfinfo`, `pdftotext`, `pdftoppm`) | PDF 図面の目次化・表抽出・ページ描画（macOS: `brew install poppler`） |
| **mise** (任意) | `mise.toml` に定義された開発タスクの実行 |

### クローンと初期化

```bash
git clone https://github.com/chronista-club/go-fast-packing.git
cd go-fast-packing
git submodule update --init --recursive
```

### よく使うコマンド

```bash
# デスクトップ UI 生成 + gfp-app (Rust) テスト・clippy + UI 型検査・単体テスト
mise run check

# Rust ワークスペース主要クレートの検証
mise run ci-rust

# Web / UI / リリーススクリプトの検証
mise run ci-web

# デスクトップアプリの開発起動
mise run app
```

> **注意**: GitHub Actions の Linux CI では OS ネイティブ GUI を持つ `gfp-app` 本体のビルドは対象外のため、`apps/desktop/` に触れた変更では必ず手元で `mise run check` を通してください。

---

## コーディング・設計規約

詳細は [AGENTS.md](AGENTS.md) および [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) を参照してください。

- **単位**: 長さ・高さ・平面座標はすべてミリメートル（`mm`）、面積は平方メートル（`m²`）。
- **Simplicity**: 幾何検証・面積計算・描画データ導出などの計算層は副作用のない決定論的な純関数に保ち、ファイル保存・MCP・プロセス起動などの I/O 層と分離します。
- **語彙規約**: 利用者の Claude / Codex / Gemini CLI を指す語は **`Agent`**（和文との間は半角スペース）に統一し、画面上の会話領域は「チャット」「チャットパネル」と呼びます（`apps/desktop/ui/src/shell/vocabulary.test.ts` で自動検査されます）。

---

## ライセンスと貢献物の扱い

本リポジトリは [Apache License, Version 2.0](LICENSE) のもとで公開されています。Apache License 2.0 第 5 条に基づき、Pull Request 等を通じて本プロジェクトへ提出された貢献物（Contribution）は、特段の別段合意がない限り同ライセンス条件のもとで提供されたものとして扱われます。
