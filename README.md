# Go Fast Packing (GFP)

**ローカルファーストの建築 CAD・積算・法令ワークフロー基盤 — 手元の案件資料と利用者自身の Agent（Claude / Codex / Gemini CLI）をつなぎ、決定論的な検証器のもとで図面・数量・見積・清書を進めるデスクトップ環境 & MCP ツール群。**

*Local-first architectural CAD, quantity takeoff, cost estimation, and building-law MCP workspace powered by deterministic Rust validators and your own coding Agent.*

[![License: Apache-2.0](https://img.shields.io/badge/License-Apache_2.0-blue.svg)](LICENSE)
[![Live](https://img.shields.io/badge/site-gfp.works-2b7fd1)](https://gfp.works)

> [!IMPORTANT]
> **実務利用前の必読事項 / Important Domain Disclaimer ([`DISCLAIMER.md`](DISCLAIMER.md))**
> GFP および接続された Agent の出力（図面・数量・積算・法令検索結果）は作図・積算の**補助資料**であり、建築基準法等の法適合性・構造安全性・数値の正確性を保証しません。見積提出・契約・建築確認申請・施工等の実務に使用する前に、必ず有資格者（建築士・積算責任者等）が原図・現地実測・最新法令と全数照合および検算を行ってください。
> *GFP is an auxiliary drafting and estimation tool, not a substitute for licensed architects or quantity surveyors. Always verify every figure against original drawings and official codes before real-world use.*

---

## 提供しているもの (What Ships Today)

- **デスクトップ `gfp-app`（macOS / Windows）**: 案件フォルダを正本（`<案件>/GFP/`）として開き、利用者自身の Claude Code / Codex / Gemini CLI と継続チャットしながら CAD・積算・成果品出力を進めるネイティブアプリ。クラウドアカウント登録や外部 API キー不要でローカル完結で動作します。
- **建築 CAD MCP `gfp-plan`（[`crates/cad/cad-plan`](crates/cad/cad-plan)）**:
  - 1 建物 = 1 つの KDL 図面文書（`GFP/plan.gfp`）。通り芯交点（`"X1/Y1"`）や名前付き点を壁・部屋・寸法が共有し、点を動かすと全体が追従。
  - 手書きスケッチ写真（iPhone `.heic` 回転補正・自動 JPEG 変換対応）や既存図面 PDF 下図（`plan_trace`）からの平面図・展開図書き起こし。
  - 毎回文書全体の幾何・面積整合を純関数で検証し、平面図 SVG/PNG・見回せる 3D（アクソメ / GLB）・部屋別展開図・仮置き/要確認の描き分け・積算引き継ぎ数量（`plan_quantities`）・原寸縮尺 A3 清書 PDF・DXF（AutoCAD / Jw_cad 向け）を出力。
- **積算 MCP `gfp-estimate`（[`crates/estimate/gfp-estimate`](crates/estimate/gfp-estimate)）**:
  - 図面 PDF の目次化・表抽出・領域レンダリング、出典（`sources`）付きの数量拾い・単価根拠・確認事項・保存版履歴（`sessions.kdl`）、決定論クロスチェック、見積 CSV 出力。
- **日本法令 MCP `gfp-law`（[`crates/law`](crates/law)）**:
  - 法令コーパスの階層ツリー探索と条文参照用のローカル stdio MCP。

---

## ワークスペース構成 (Workspace Layout)

```text
apps/desktop/        native（gfp-app: tao + wry）+ ui（SolidJS 共通枠・案件・積算・CAD・会話）
apps/portal/         公開サイト（gfp.works）
apps/viewer/         3D Blueprint ビューア（.gfp / .glb）
crates/cad/          cad-plan（建築CAD + gfp-plan MCP）/ cad-render（wgpu描画）/ cad-core / gfp-program
crates/estimate/     gfp-estimate-core / gfp-estimate（ローカル積算 MCP）
crates/formats/      cad-pdf / cad-dxf / cad-gltf / gfp-case-format
crates/integrations/ gfp-case-store
crates/law/          gfp-law（法令検索 MCP）
scripts/release/     macOS / Windows 配布パッケージ組立・スモーク検証
```

詳細な依存関係は [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)、ローカルファースト設計は [docs/LOCAL-FIRST.md](docs/LOCAL-FIRST.md)、仕様・設計文書一覧は [docs/README.md](docs/README.md) を参照してください。

---

## クイックスタート (Build & Run)

### 前提ツール (Prerequisites)
- **Rust**（stable, edition 2024）
- **Bun**（`apps/desktop/ui` のビルド・テスト用。`npm` は使用しません）
- **protoc**（Protocol Buffers コンパイラ）
- **Python 3.11+**（または `uv` — リリースパッケージング・検証スクリプト用）
- **Poppler**（`pdfinfo` / `pdftotext` / `pdftoppm` — macOS は `brew install poppler`、Windows 配布物には同梱）

### ビルドと起動

```bash
git clone https://github.com/chronista-club/go-fast-packing.git
cd go-fast-packing
git submodule update --init --recursive

# デスクトップ UI ビルド → gfp-app / gfp-estimate / gfp-plan ビルド → 開発起動
mise run app

# ローカル検証（WebView 生成 + gfp-app Rust test/clippy + UI tsc/test）
mise run check

# CI 相当の一括検証（Rust 全対象クレート + UI + パッケージ検査）
mise run ci-local
```

`gfp-plan` や `gfp-estimate` は単体の stdio MCP サーバとして Claude Code / Codex / Claude Desktop 等に直接接続して使うこともできます（[docs/guide/16-cad-plan.md](docs/guide/16-cad-plan.md) 参照）。

---

## ライセンス・帰属表示・免責 (License, Attribution & Disclaimer)

- **ライセンス**: [**Apache License, Version 2.0**](LICENSE)
- **派生ソフトウェアの帰属表示義務 ([`NOTICE`](NOTICE))**:
  Apache License 2.0 第 4 条 (d) に基づき、本ソフトウェアまたはその派生物（フォーク、組み込み製品、バイナリ配布等）を配布する場合は、[`NOTICE`](NOTICE) ファイルに記載された **Go Fast Packing (GFP) を使用・包含している旨の帰属表示** を付属文書またはアプリ内のライセンス画面等に含める必要があります。
- **商標ポリシー ([`TRADEMARK.md`](TRADEMARK.md))**:
  "Go Fast Packing" / "GFP Blueprint" / "GFP Certified" / "gfp.works" は株式会社エニークリエイティブの商標として保護されます（公式製品と誤認させない形での *"Built with Go Fast Packing (GFP)"* 等の派生元表記は許可・推奨されます）。
- **第三者ソフトウェア表示 ([`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md))**:
  組み込まれているオープンソースライブラリおよび上流 `NOTICE` の一覧を収録しています。
- **専門領域の免責事項 ([`DISCLAIMER.md`](DISCLAIMER.md))**:
  建築・積算・法令実務への適用に関する免責条件を日英併記で定めています。利用前に必ずお読みください。

---

## フィードバック・貢献 (Feedback & Contributing)

世界中の建築実務者・開発者からのフィードバック、Issue 報告、Pull Request を歓迎します。開発手順と規約は [CONTRIBUTING.md](CONTRIBUTING.md) および [AGENTS.md](AGENTS.md) を参照してください。
