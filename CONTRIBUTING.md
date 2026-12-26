# Contributing to Go Fast Packing (GFP)

**Go Fast Packing (GFP)** へのフィードバック、バグ報告、機能提案、Pull Request を歓迎します。
行動規範は [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)、商標と帰属表示は [TRADEMARK.md](TRADEMARK.md) / [NOTICE](NOTICE)、専門免責事項は [DISCLAIMER.md](DISCLAIMER.md) を参照してください。

---

## 開発環境のセットアップ（Windows / macOS）

Windows で初めて環境を作る方は、PowerShell での手順と **Agent にコピペするだけで環境診断〜起動確認まで進むプロンプト** を掲載した **[Windows はじめてガイド (`docs/guide/51-windows-getting-started.md`)](docs/guide/51-windows-getting-started.md)** から入るのが一番スムーズです。

### 前提ツール

| ツール | 用途 |
|---|---|
| **Rust** (latest stable `1.100.1+`, edition 2024) | GPUI ネイティブアプリ `gfp-gpui` および各 MCP / ドメインクレート（Windows は Visual Studio C++ Build Tools + CMake を含む） |
| **Bun** | クロスプラットフォーム開発ランナー `scripts/dev.ts`・健全性検査 `scripts/health.ts`・`apps/portal` / `apps/desktop/ui` のビルドと単体テスト（`bun.lock` が正本、`npm` 不使用） |
| **protoc** | Protocol Buffers コンパイラ（ビルド時に必要） |
| **Poppler** (`pdfinfo`, `pdftotext`, `pdftoppm`) | PDF 図面の目次化・表抽出・ページ描画（macOS: `brew install poppler`、Windows: `scoop install main/poppler`。Windows 配布インストーラーには自動同梱） |
| **mise** (任意) | `mise.toml` に定義された開発タスクのショートカット実行（未導入でも `bun scripts/*.ts` で同じ操作が可能） |

### クローンと初期化（Windows PowerShell / macOS 共通）

```bash
git clone https://github.com/chronista-club/go-fast-packing.git
cd go-fast-packing
git submodule update --init --recursive

# 前提ツールが揃っているか診断（不足があれば導入コマンドを表示）
bun scripts/dev.ts doctor
```

### よく使うコマンド（Windows PowerShell / macOS 共通）

```bash
# デスクトップアプリ（GPUI 正本 + 同梱 MCP 3 本）の開発起動
bun scripts/dev.ts app          # または mise run app

# リポジトリ健全性セルフチェック（Markdown リンク・mise タスク参照・docs 索引点検、< 1 秒）
bun scripts/health.ts           # または mise run health

# デスクトップ手元検証ゲート（gfp-gpui / gfp-app の Rust テスト・clippy + UI 型検査・単体テスト）
bun scripts/dev.ts check        # または mise run check
```

> **注意**: GitHub Actions の Linux CI では OS ネイティブ GUI を持つ `gfp-gpui` / `gfp-app` 本体のビルドは対象外のため、`apps/desktop/` や `crates/desktop/` に触れた変更では必ず手元で `bun scripts/dev.ts check`（または `mise run check`）を通してください。

---

## コーディング・設計規約

詳細は [AGENTS.md](AGENTS.md) および [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) を参照してください。

- **単位**: 長さ・高さ・平面座標はすべてミリメートル（`mm`）、面積は平方メートル（`m²`）。
- **Simplicity**: 幾何検証・面積計算・描画データ導出などの計算層は副作用のない決定論的な純関数に保ち、ファイル保存・MCP・プロセス起動などの I/O 層と分離します。
- **語彙規約**: 利用者の Claude / Codex / Gemini CLI を指す語は **`Agent`**（和文との間は半角スペース）に統一し、画面上の会話領域は「チャット」「チャットパネル」と呼びます（`apps/desktop/ui/src/shell/vocabulary.test.ts` で自動検査されます）。

---

## ライセンスと貢献物の扱い

本リポジトリは [Apache License, Version 2.0](LICENSE) のもとで公開されています。Apache License 2.0 第 5 条に基づき、Pull Request 等を通じて本プロジェクトへ提出された貢献物（Contribution）は、特段の別段合意がない限り同ライセンス条件のもとで提供されたものとして扱われます。
