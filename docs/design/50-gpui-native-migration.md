# Design 50: GFP デスクトップの GPUI ネイティブ化（WebView 撤去・Pure Rust 移行）

- **状態**: Phase 0〜4 完了・Phase 5（macOS / Windows 正本切替・配布パイプライン Bun TS 化完了 / WebView 撤去は次段階）
- **対象**: `package.json`・`apps/desktop/gpui`・`crates/desktop/gfp-desktop-core`・`apps/desktop/native`・`apps/desktop/ui`・`crates/cad/cad-render`・`scripts/dev.ts`・`scripts/health.ts`・`scripts/release/{desktop.ts,mac.ts,mac_poppler.ts,windows.iss,smoke_windows.ps1}`
- **関連文書**: [ARCHITECTURE.md](../ARCHITECTURE.md)・[design/11-shared-agent-chat.md](11-shared-agent-chat.md)・[design/40-cad-floor-display-list.md](40-cad-floor-display-list.md)・[design/41-cad-render.md](41-cad-render.md)・[design/42-plan-gpu-viewer.md](42-plan-gpu-viewer.md)・[design/43-shell-3x3.md](43-shell-3x3.md)

---

## 1. 背景と狙い

現行の `gfp-app` は `tao` + `wry`（WebView）＋ SolidJS / TypeScript / Three.js（`apps/desktop/ui`）を殻に持つ構成だが、ドメインロジック（`cad-core` / `cad-plan` / `cad-render` / `cad-pdf` / `gfp-estimate-core` / `gfp-law` / `gfp-case-store`）および Agent 通信基盤（`vendor/agent-chat`）はすでに Rust に集約されている。

WebView 殻を **GPUI 0.3.0 + `creo-ui-gpui`** へ置き換えることで、以下を達成する：

1. **Vantage Point（VP）との UI・チャット・テーマ基盤の一本化**: 3x3 Edge Ring・4 テーマ（OldSchool / Mint / Sora / Contrast）・チャット入力契約（`今すぐ送信` / `応答後に送信`）をネイティブ Rust で揃える。
2. **数 GB 級 CAD を見据えたネイティブ描画性能**: WebView 穴あけ（`CAMetalLayer` / `NSView` ハック）や SVG→base64 `<img>` の二重構造を廃止し、`cad-render`（`wgpu`）を 2D/3D 統一エンジンとして GPUI に直結する。
3. **リポジトリのスリム化**: SolidJS / bun / Three.js / `wry` / `tao` を撤去し、Pure Rust（＋ Lean 4 / Quint 検証）構成へ引き締める。

---

## 2. 全体構成と VP との共通化ライン（Part A）

### 2.1 レイヤー構成（目標像）

```text
[ ドメイン / Pure Core（既存のまま不変） ]
  cad-core / cad-plan / cad-render / cad-pdf / gfp-estimate-core / gfp-law / gfp-case-store
          │
[ デスクトップ共通サービス層（新設: crates/desktop/gfp-desktop-core） ]
  echoes (host / pool / store / replay_log / turn_tracking / preferences)
  sources / plan_view / plan_edit / sketch_state
  estimate / estimate_workspace / estimate_documents / workflow
  box_drive / box_case / box_folders / creo / auth / phases / pages / appearance
  ※ tao / wry 依存ゼロ。イベントは Rust 型（broadcast / mpsc）でやり取りする
          │
[ ネイティブ GUI 殻（新設: apps/desktop/gpui → Phase 5 で gfp-app を置換） ]
  gpui 0.3.0 + gpui_platform + creo-ui + creo-ui-gpui
  - Shell（3x3 Edge Ring / 案件一覧 / 5 画面直結ナビ / 4 テーマ）
  - チャットパネル（vendor/agent-chat ベース）
  - 業務画面（ホーム / 資料 / CAD / 積算 / 成果品・納品）
```

### 2.2 プロセス構成

- **単体インプロセス（daemon なし）を維持**する。
- VP は CLI・複数レーン協調のため常駐 daemon を持つが、GFP はローカルファースト単体アプリのため、`gfp-desktop-core` をインプロセスで保持し、案件データ・MCP・Agent CLI の管理方式をそのまま踏襲する。

### 2.3 VP との共通化境界

| 領域 | 方針 | 理由 |
|---|---|---|
| **UI 基盤・テーマ・Shell** | **共有**（`gpui 0.3.0` + `creo-ui` + `creo-ui-gpui`） | 3x3 Edge Ring・4 テーマ・基本コントロール・トークンは VP と同一クレートを直接参照できる |
| **Agent 通信・会話基盤** | **共有**（`vendor/agent-chat`：`agent-chat-acp` / `host` / `protocol`） | すでに submodule 共有済み |
| **チャットパネル GPUI View** | **まず GFP 内に薄く実装 → 後から `vendor/agent-chat` へ抽出** | VP の `vp-app/src/chat/` は daemon/lane 概念に密結合な部分があるため、GFP 内で VP の `chat/model.rs` パターンを踏襲して立ち上げ、安定後に共通部品を抽出する |
| **業務画面（CAD / 積算 / 資料 / 納品）** | **GFP 独自** | 建築ドメイン固有のため VP に混ぜない |

---

## 3. CAD 2D / 3D・資料の描画方式（Part B）

数 GB 級の DWG / DXF / 設備図（数十万〜数百万ベクタ）を将来扱う前提では、GPUI `canvas()`（毎フレーム CPU テッセレーション）単体ではスケール限界が来る。そのため、既存の `crates/cad/cad-render`（`wgpu`）を核にした **2 層ハイブリッド構成** を採用する。

| 層 | 担当 | 描画方式 | スケール特性 |
|---|---|---|---|
| **底面: 図面本体（2D + 3D 統一）** | 2D 平面・展開図・巨大 DXF/DWG・下図ラスタ・3D 立体（`axo::OrbitScene`） | **`cad-render`（`wgpu`）** で GPU バッファ保持＋オフスクリーン描画 → GPUI `RenderImage` / `surface`（macOS は将来 `IOSurface` ゼロコピー可） | パン・ズーム・回転は GPU のカメラ uniform 更新のみ（O(1)）。巨大図面には空間分割（R-tree / タイル）＋ LOD 間引きを `cad-render` 内に閉じ込め、UI スレッドを止めずに 120fps を維持 |
| **上面: 操作オーバーレイ** | 選択ハイライト・ドラッグゴースト・スナップ十字・通り芯ハンドル・計測ラベル・ツールバー | **GPUI `canvas()` + GPUI ウィジェット** | 常に数十要素のみ。`cad_render::camera::Camera` を Rust で直接共有するため座標ズレが起きない |
| **資料 / PDF / 手書き下図** | 受領図面 PDF・手書き写真 | 既存 `pages.rs` / `cad-pdf` / `heic-decoder` のビットマップを GPUI `RenderImage` で表示 | ページ単位でオンデマンド描画 |

### テーマ連動・出力境界

- 画面表示のダーク／白紙（印刷プレビュー）切替は `cad-render` のパレット uniform 切替で即座に反映する。
- 清書・納品用ファイル（SVG / PDF / PNG）は印刷向けの白紙のまま非破壊で維持する。

---

## 4. 段階的移行ルート（Part C）

現行の WebView 版（`nightly`）を壊さず、並走しながら縦切りで載せ替える 6 段階で進める。

| Phase | ゴール | 主な作業 | 完了条件（ゲート） |
|---|---|---|---|
| **Phase 0** | `gfp-desktop-core` 切り出し | `apps/desktop/native/src/` から `tao`/`wry` 非依存モジュールを `crates/desktop/gfp-desktop-core` へ移動。現行 `gfp-app` は薄いアダプタ化 | WebView 版の挙動不変。既存 `gfp-app` 416 テスト＋UI テスト全緑 |
| **Phase 1** | GPUI シェル最小縦切り | `apps/desktop/gpui` を新設。`gpui` + `creo-ui-gpui` で 3x3 Shell・4 テーマ・案件切替・チャットパネル（Claude / Gemini `agy` / Codex、即時 steer + 待ちキュー）を実装 | `vp chain run app-gpui` で起動し、案件選択とチャット送受信・停止が実機動作 |
| **Phase 2** | CAD 2D ビューポート | `cad-render` にオフスクリーン描画出力＋ダーク／白紙パレット切替を追加。GPUI オーバーレイ（選択・ドラッグ編集・スナップ・下部ドック・`SketchState` 下図取込）を実装 | CAD × チャットの日常開発ループが GPUI ネイティブで完結 |
| **Phase 3** | 3D 立体 + 資料・ホーム | `cad-render` に `axo::OrbitScene` の Z-buffer 3D パスを追加（Three.js 卒業）。資料 PDF ビューア＋受領セット確定＋案件ホームを移植 | CAD（2D/3D）＋資料＋ホーム＋チャットが GPUI で完結 |
| **Phase 4** | 積算 + 納品 + 設定 | 積算 6 STEP・確認事項・成果品/納品・設定（Agent / Box Drive / Creo / 外観）を移植 | 全 5 画面の機能パリティ達成 |
| **Phase 5** | 切替 & WebView 撤去 | `gfp-app` バイナリを GPUI 版へ一本化し、`apps/desktop/ui`（SolidJS / Three.js / `wry` / `tao`）を削除 | `bun run ci-local`・配布スモークテスト全緑、GUI の Pure Rust 化完了 |

---

## 5. 不変条件（移行中に守る安全柵）

- **正本契約の維持**: `<案件>/GFP/` の KDL 正本（`CaseFile`, `plan.gfp`, `sketch-state.kdl`, `sources.kdl`, `tasks.kdl`）および Witness Type / Lean 4 / Quint 検証対象には破壊的変更を加えない。
- **語彙規約**: `AGENTS.md` §4（`Agent`・`チャット`・`チャットパネル`・`チャットで頼む`）を GPUI 側にもそのまま適用する。
- **配布・CI・Windows/macOS 共通ランナー整合**: Linux CI の非 GUI 対象方針を維持しつつ、手元の起動・検証・健全性点検・配布組立（`scripts/dev.ts`・`scripts/health.ts`・`scripts/release/*.ts`）はすべて **Bun + TypeScript** に統一して Python 依存を持たない構成に保つ。タスクランナーの正本はルートの依存ゼロ `package.json`（`bun run <task>`）とし、`mise.toml` は `bun run <task>` へ 1 行委譲する互換エイリアスとして維持する（`mise` 未導入の Windows / macOS 環境でも `bun` だけで全タスクが動く）。Windows インストーラー（`windows.iss`）も GPUI 正本（`gfp-gpui.exe` + MCP 3 本 + 同梱 Poppler、Direct3D 11 描画のため WebView2 Bootstrapper 不要、日本語 UI・デスクトップショートカット・旧 `gfp-app.exe` 自動削除対応）として `bun run bundle-win`（および `release-windows.yml`）で組み立て・スモーク検証する。

### やってはいけない（Windows 実機で踏んだ落とし穴）

- **日常開発スクリプトを `.ps1` や `python3` 直叩き、または `mise` 必須前提にしない**: Windows 11 既定の PowerShell `ExecutionPolicy` は `.ps1` 直実行を `PSSecurityException` で拒否し、既定 PATH の `python3.exe`（`WindowsApps\python3.exe`）は Microsoft Store のダミースタブ（終了コード `9009`）になる。クロスプラットフォーム開発タスクはルート `package.json` の `bun run <task>`（実体は `bun scripts/*.ts`）を正本とし、ルート `package.json` には依存関係を持たせない（`scripts/health.ts` で自動検査）。
- **`cmake.exe` が Windows の既定 PATH にあると仮定しない**: Visual Studio Build Tools 同梱の `cmake.exe` は標準の PowerShell PATH に出ないため、`scripts/dev.ts` の `discoverWindowsBuildDirs` で自動検出して `cargo` 実行時の `PATH` に補完する。
