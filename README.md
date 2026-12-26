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

- **デスクトップアプリ（`gfp-gpui`、Windows / macOS）**: 案件フォルダを正本（`<案件>/GFP/`）として開き、利用者自身の Claude Code / Codex / Gemini CLI（Agent）と継続チャットしながら CAD・積算・成果品出力を進める GPUI + Direct3D 11 / Metal ネイティブアプリ。クラウドアカウント登録や外部 API キー不要でローカル完結で動作します。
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
apps/desktop/gpui/   GPUI ネイティブデスクトップ正本（gfp-gpui: gpui + creo-ui-gpui）
apps/desktop/        旧 WebView 殻（native: tao + wry / ui: SolidJS — 移行完了後に撤去予定）
apps/portal/         公開サイト（gfp.works）
crates/desktop/      gfp-desktop-core（GUI 非依存のデスクトップ共通サービス層）
crates/cad/          cad-plan（建築CAD + gfp-plan MCP）/ cad-render（wgpu描画）/ cad-core / gfp-program
crates/estimate/     gfp-estimate-core / gfp-estimate（ローカル積算 MCP）
crates/formats/      cad-pdf / cad-dxf / cad-gltf / gfp-case-format
crates/integrations/ gfp-case-store
crates/law/          gfp-law（法令検索 MCP）
scripts/             Bun + TypeScript 開発ランナー (dev.ts)・健全性検査 (health.ts)・配布パッケージ組立
```

詳細な依存関係と保存構造は [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)、ローカル MCP 接続は [docs/MCP-SETUP.md](docs/MCP-SETUP.md)、仕様・設計文書一覧は [docs/README.md](docs/README.md) を参照してください。

---

## クイックスタート (Build & Run — Windows / macOS)

Windows で初めて試す・開発に参加する方は、ステップ別の丁寧な案内と **Agent にそのまま貼るだけでセットアップ〜起動まで進むプロンプト** をまとめた **[Windows はじめてガイド (`docs/guide/51-windows-getting-started.md`)](docs/guide/51-windows-getting-started.md)** もあわせてご覧ください。

### Agent にコピペして始める（一番かんたん）

手元の Claude Code / Codex / Gemini CLI に次をそのまま貼り付けるだけで、環境診断からビルド・起動まで進められます。

```text
https://github.com/chronista-club/go-fast-packing.git をクローンして（すでにリポジトリ内にいる場合はそのまま）、`git submodule update --init --recursive` を実行し、`bun scripts/dev.ts doctor` で不足ツールを診断・案内したうえで、`bun scripts/dev.ts app --build-only` のビルド確認から `bun scripts/dev.ts app` での GPUI 版起動まで進めてください。
```

### 前提ツール (Prerequisites)
- **Rust**（latest stable `1.100.1+`, edition 2024。Windows は Visual Studio C++ Build Tools + CMake を含む）
- **Bun**（クロスプラットフォーム開発ランナー `scripts/dev.ts`・健全性検査 `scripts/health.ts`・UI 検証用。`npm` は使用しません）
- **protoc**（Protocol Buffers コンパイラ）
- **Poppler**（任意: `pdfinfo` / `pdftotext` / `pdftoppm` — 手元開発ビルドで PDF 読取を試す場合。macOS は `brew install poppler`、Windows は `scoop install main/poppler`。Windows 配布インストーラーには自動同梱）

### ビルドと起動（Windows PowerShell / macOS 共通）

```bash
git clone https://github.com/chronista-club/go-fast-packing.git
cd go-fast-packing
git submodule update --init --recursive

# 1. 前提ツールの診断（不足があれば OS 別の導入コマンドを表示）
bun scripts/dev.ts doctor     # または mise run doctor

# 2. GPUI 本体 + 同梱 MCP 3 本 (gfp-estimate / gfp-plan / gfp-law) をビルドして起動
bun scripts/dev.ts app        # または mise run app

# 3. ローカル検証（健全性チェック + gfp-gpui / gfp-app Rust test & clippy + UI tsc & test）
bun scripts/health.ts         # または mise run health
bun scripts/dev.ts check      # または mise run check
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
