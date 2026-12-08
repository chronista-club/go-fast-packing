# GFP Architecture — 現在の構成

Go Fast Packing (GFP) は、建築設計・積算・法規照合を**ローカルファースト**かつ**決定論的**に扱うオープンソース・ワークスペース基盤です。

## 1. 主導線と全体構成

デスクトップの `gfp-app` + `apps/desktop/ui` が、利用者自身の Agent（Claude Code / Codex / Gemini CLI）に手元のローカル stdio MCP（`gfp-estimate` / `gfp-plan` / `gfp-law`）を注入します。案件資料・積算セッション・図面文書はすべて利用者の手元の案件フォルダ（`<案件>/GFP/`）に KDL / JSONL として保存され、外部クラウドへ送信されません。

```mermaid
flowchart LR
  App["gfp-app / apps/desktop/ui"] --> Agent["Claude / Codex / Gemini CLI"]
  Agent --> Estimate["gfp-estimate (stdio MCP)"]
  Agent --> Plan["gfp-plan (stdio MCP)"]
  Agent --> Law["gfp-law (stdio MCP)"]
  Estimate <--> Sessions[("GFP/estimate/sessions.kdl")]
  Plan <--> Document[("GFP/plan.gfp")]
  Plan --> Bridge["cad-core Building"]
  Bridge --> Export["cad-dxf / cad-gltf"]
  Plan --> Render["cad-render (wgpu) / SVG / A3 PDF"]
  Estimate --> Core["gfp-estimate-core"]
  App --> Core
  App --> Sources[("GFP/sources.kdl")]
  Estimate --> PDF["cad-pdf / Poppler"]
  Plan --> PDF
```

図面文書の正本は `<案件>/GFP/plan.gfp`（KDL）です。`cad-plan::bridge` は文書を `cad_core::Building` に一方向に写し、DXF / GLB / JSON 出力へ渡します。平面図・アクソメ・展開図の SVG / PNG、清書 A3 PDF、展開図からの仕上げ数量算出も `cad-plan` が単一の正本から決定論的に導きます。詳細は [建築 CAD 設計](design/16-cad-plan.md) と [操作ガイド](guide/16-cad-plan.md) を参照してください。

---

## 2. 状態と責務の分離

| 所有するもの | 実装・置き場 | 境界 |
|---|---|---|
| **建築 CAD の編集状態・描画** | `cad-plan`、`<案件>/GFP/plan.gfp` | 点を共有する KDL 文書を検証・編集・保存。平面/立体/展開図の表示リスト生成・SVG/PDF 出力・展開図数量算出を担う |
| **平面図の GPU 描画** | `cad-render` | `cad-plan::display_list` を受け取り wgpu で線・塗り・文字を描画。描画データの構築は純関数として分離（[design 41](design/41-cad-render.md)） |
| **積算の計算・モデル・CSV・版契約** | `gfp-estimate-core` | 数量計算・決定論クロスチェック・CSV 生成・保存スキーマ契約。ファイル書込や GUI・プロセス実行などの I/O を一切持たない（[design 01](design/01-estimate-foundation.md)） |
| **積算セッションの保存・MCP 実行** | `gfp-estimate`、`<案件>/GFP/estimate/sessions.kdl` | `gfp-case-store` を通じた排他制御・原子的保存・履歴アーカイブ（[design 27](design/27-estimate-history-archive.md)）と stdio MCP ツール群 |
| **案件 KDL 形式・原子的保存基盤** | `gfp-case-format` / `gfp-case-store` | 純粋な KDL エンコード/デコード層（`gfp-case-format`）とロック・分割参照・履歴保全を担うファイル I/O 層（`gfp-case-store`）（[design 23](design/23-case-kdl.md)、[design 26](design/26-session-kdl-references.md)） |
| **資料台帳と受領スナップショット** | `gfp-app::sources`、`<案件>/GFP/sources.kdl` | 案件内 PDF の相対パスと SHA-256。積算セッションは受領スナップショットを pin して再現性を保つ |
| **工程・明細の表示とデスクトップ統合** | `gfp-app`、`apps/desktop/ui` | `sessions.kdl` を読んで各画面へ投影。金額計算は常に `gfp-estimate-core` を通す |
| **建築ドメインモデルと汎用フォーマット出力** | `cad-core`、`cad-gltf`、`cad-dxf`、`gfp-program` | `Building` / `Floor` / `Wall` / `Space` / `Opening` 等から 3D メッシュ・glTF 2.0 (`.glb`) / STL・DXF を決定論的に生成 |
| **図面 PDF 読取と外部プロセス管理** | `cad-pdf` | Poppler（`pdfinfo` / `pdftotext` / `pdftoppm`）による文字・表・領域画像抽出と `pdf_oxide` によるベクタ幾何抽出。タイムアウト・同時実行制御は `cad-pdf::process` / `gfp-estimate::pdf_jobs`（[design 03](design/03-pdf-execution.md)） |
| **建築関連法令の階層探索** | `gfp-law` | 法令コーパスの階層ツリー探索と条文参照を提供するローカル stdio MCP（[design 45](design/45-law-pageindex-mcp.md)） |

---

## 3. 保存構造（2 層分離）とローカル MCP 運用契約

| 層 | パス解決 | 保存対象と責務 |
|---|---|---|
| **案件フォルダ（正本・持ち運び可能）** | `<案件>/GFP/`（チャット起動時の `cwd`。`roots[0]` は絶対パスを書かず `GFP/` の親として導出） | `project.kdl`（案件識別・名称）、`sources.kdl`（受領スナップショット台帳）、`plan.gfp`（CAD 文書）、`estimate/sessions.kdl`（積算案）、`estimate/deliveries.jsonl`（納品台帳）、`tasks.kdl`（作業タスク）、`creo.kdl`（任意 Atlas 紐づけ）、`CLAUDE.md`（案件固有指示）、成果物 `見積_YYYYMMDD.csv`（同日 2 回目以降は `_2` 等の枝番を `create_new` で採番し既存 CSV を上書きしない） |
| **マシン領域（ローカル作業状態）** | `dirs::data_local_dir()/works.gfp.app/`（※ Windows で Roaming AppData を指す `data_dir()` は使用禁止） | `settings.kdl`（全体設定・`references`）、`rules/estimate.md`（全案件共通の初期指示）、`projects/<uuid>/echoes.kdl`・`sessions/`（会話メタ・replay log）、`estimate/docs/<sha256>.pdf`（案件外 PDF の原本コピー）、`locks/`（プロセス間排他 flock）、`cache/pages/`（図面 PNG キャッシュ、上限 512 MB） |

- **ローカル MCP バイナリ解決と版突合**: `gfp-app` は `GFP_*_BIN` → `canonicalize(current_exe())` の隣 → アプリサポート `bin/` → `PATH` の順で `gfp-estimate` / `gfp-plan` / `gfp-law` を解決し、`--version` で自身の版と突合する（不一致時は警告し GUI に表示）。
- **スキーマ版と鍵集合ピン留め**: 積算セッションの内部スキーマ版は `gfp_case_format::SESSIONS_VERSION`（`crates/formats/gfp-case-format/src/lib.rs`）を唯一の正本とし、未知の未来版に対する書込は拒否してデータを保全する。永続化対象の構造体にキーを追加した際は `sessions_key_set_is_pinned` テストが版上げを強制し、旧バイナリによる未知キー消失を防ぐ。

---

## 4. 設計原則

1. **Pure Core / Imperative Shell（純関数コアと I/O の分離）**:
   数量・金額計算、クロスチェック、図面の表示リスト・SVG・DXF・GLB 生成はすべて副作用のない決定論的関数として実装し、ファイル保存・プロセス起動・MCP 通信・WebView IPC と明確に分離します。
2. **人間が読める単一正本（Human-Readable KDL SSOT）**:
   案件内の正本データ（`plan.gfp`、`sources.kdl`、`sessions.kdl` 等）はバイナリ DB ではなく構造化テキスト（KDL）で保持し、Git 管理や差分監査・長期アーカイブに耐える形式とします。
3. **単位系の統一**:
   高さ・平面座標を含むすべての寸法はミリメートル（`mm`）、面積は平方メートル（`m²`）に統一します。
4. **人間の専門家による最終判断（Human-in-the-Loop）**:
   Agent の推論や自動抽出の曖昧さは隠蔽せず、要確定フラグ・根拠座標・確認事項（Confirmations）として構造化して提示し、有資格者・実務担当者による確認・確定を経て初めて成果品へ反映します（[`DISCLAIMER.md`](../DISCLAIMER.md)）。

関連ドキュメント:
- ローカル MCP 接続・環境変数: [`MCP-SETUP.md`](MCP-SETUP.md)
- KDL 保存契約・バックアップ保全: [`design/23-case-kdl.md`](design/23-case-kdl.md) / [`guide/23-case-kdl.md`](guide/23-case-kdl.md)
- パッケージ・ワークスペース設計: [`design/22-package-workspace.md`](design/22-package-workspace.md)
- デスクトップ配布設計: [`design/13-desktop-release.md`](design/13-desktop-release.md) / [`guide/desktop-release.md`](guide/desktop-release.md)
