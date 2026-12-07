# 43. 額縁を creo-ui の 3x3 に載せる — Region・pseudo-route・直結ナビ・作業場スリム化

> **Status**: Draft
> **Related**: spec 43、design 24・38・39・42、VP doc 87（`87-shell-3x3.md`）
> **対象**: `apps/desktop/ui/package.json`、`apps/desktop/ui/scripts/build.mjs`、`apps/desktop/ui/src/shell/route.ts`、`apps/desktop/ui/src/shell/components/AppShell.tsx`、`apps/desktop/ui/src/shell/components/AppHeader.tsx`、`apps/desktop/ui/src/apps/estimate/components/EstimateWorkspace.tsx`、`apps/desktop/ui/src/index.css`

## 1. 3x3 Edge Ring と pseudo-route（`shell/route.ts`）

`@chronista-club/creo-ui` を `^0.31.0` に更新し、`@chronista-club/creo-ui/shells` の region 語彙（`upEdge` / `leftEdge` / `center` / `rightEdge`）と `RailAnchor` 型を導入する。

- **純関数モジュール `src/shell/route.ts`**:
  - `MAIN_WORKFLOW_SCREENS`: `project`（ホーム）、`sources`（資料）、`cad`（CAD）、`estimate-v2`（積算）、`delivery`（成果品・納品）の5画面定義。
  - `shellRouteOf({ projectId, screen, boxOpen, settingsOpen })`:
    - 設定ダイアログ表示中: `/settings`（`scene = "settings"`、rail = `"settings"`）
    - Box Drive 表示中: `/drive`（`scene = "drive"`、rail = `"drive"`）
    - 通常作業場: `/cases` または `/cases/<projectId>/<entryScreen>`（`scene = "workspace"`、rail = `"cases"`）
  - `railOf(route)` / `sceneOf(route)`: `creo-ui/shells` の `selectRailId`（PL-4）と同じ最長 segment prefix 一致規則で導出する（Bun 単体テストでも DOM 不要で実行可能な純関数）。
- **`AppShell.tsx` の DOM 契約**:
  - `.app-shell` に `data-route`・`data-scene`・`data-companion`・`data-sidebar-open` を付与。
  - `header.app-header` に `data-region="upEdge"`、`#app-sidebar.app-sidebar` に `data-region="leftEdge"`、`main.app-stage` に `data-region="center"`、`.app-companion` に `data-region="rightEdge"` を付与。
  - 既存の `.app-shell[data-plan-viewer="open"] > .app-stage`（design 42 の GPU 図面表示域）や `#app-sidebar` の `hidden` 契約をそのまま保つ。

## 2. `upEdge` の主要5画面直結ナビ（`AppHeader.tsx`）

- `.app-header` 内に、従来の `ScreenPicker`（全10機能・準備中パッケージを含むメニュー）に加えて、案件選択時に主要5画面（`ホーム` / `資料` / `CAD` / `積算` / `成果品・納品`）のピル型ボタン列 `<nav class="app-header-quick-nav" aria-label="主要画面">` を並べる。
- 選択判定には `screenEntry(props.screen)?.screen ?? "project"` を使い、旧5工程（`extract` / `estimate` / `refine` / `deliver`）や `estimate-tool` にいるときも「積算」ピルを現在地（`aria-current="page"`）として示す。

## 3. 中央（`center`）のスリム化と常駐パネル整理

- **見出しのスリム化（`index.css`）**:
  - `upEdge` に案件名と現在画面が常時表示されるため、ステージ内の `.workflow-heading`・`.estimate-workspace-heading`・`.cad-workspace-heading` の余白と文字サイズをコンパクトな1行ツールバーへ引き締める。
  - `.estimate-step-heading`・`.cad-step-heading` のパディングと文字サイズを圧縮し、画面を開いた瞬間にファーストビューで図面や明細テーブルが見えるようにする。
- **積算（`EstimateWorkspace.tsx`）の常駐パネル整理**:
  - `<Confirmations />` を `<details class="estimate-confirmations-drawer" open={props.step === "documents" || props.step === "assumptions"}>` で包み、STEP 1（資料確認）・STEP 2（前提整理）では開いた状態、STEP 3〜6 では折りたたんだ状態にする。`<Confirmations />` 自体は unmount しないため、STEP 移動中も入力中の下書きが保持される。
  - `{props.workTasks}`（作業タスク折りたたみ）と確認事項ドロワーを STEP 主コンテンツの下部に配置し、STEP 3〜6 で主コンテンツが最上部に表示されるようにする。

## Status log

- 2026-11-25: 設計記録 Slice 1 実装。
- 2026-11-25: 設計記録 Slice 2 実装。`packages.ts` の `SCREENS` に `shortLabel` / `workflowOrder` を統合して `MAIN_WORKFLOW_SCREENS` を自動導出化し、`EDGE_TOOL_RAILS` と `appearanceRegionOf`（Editor 3x3 region 導出）、`AppearancePanel` の `data-appearance-region` 属性を追加。
- 2026-11-25: 設計記録 Slice 3 実装。`route.ts` に `clickLeftRail`（選択中 `cases` 再クリックで peek のみ開閉する slim ⇄ full 遷移）を追加し、`AppShell.tsx` の `leftEdge` に `nav[aria-label="Rail"]` + `[data-peek="cases"][data-expanded]`、`Companion.tsx` の `rightEdge` に `data-rail="chat"` + `[data-peek="chat"][data-expanded]` を導入。
