# 43. 額縁を creo-ui の 3x3（Principal Layout）に載せる — Region・直結ナビ・作業場スリム化

> **Status**: Draft
> **Related**: design 43、spec/design 24・38・39、VP doc 87（`87-shell-3x3.md`）、creo-ui `principal-layout.md`（PL-1〜PL-8）
> **対象**: `apps/desktop/ui/src/shell/`、`apps/desktop/ui/src/apps/estimate/`、`apps/desktop/ui/src/apps/cad/`、`apps/desktop/ui/src/workspace/`

## 背景と目的

GFP デスクトップ UI の器（`AppShell`）を `creo-ui`（0.31.0〜）の Principal Layout（3x3 Edge Ring: `upEdge` / `leftEdge` / `center` / `rightEdge`）および pseudo-route 規約に揃え、VP・Creo Memories と共通の空間語彙で扱えるようにする。
あわせて、画面上部の三重見出し・10枚ドロップダウンを経由しないと主要画面を行き来できない導線・全 STEP 上部に常駐していた補助パネルを整理し、中央（`center`）の主役（図面・数量・金額・成果品）が即座に目に入るスッキリした画面にする。

## 要件

1. **3x3 Edge Ring の Region 語彙（PL-2）**
   - 器の4領域に `data-region="upEdge" | "leftEdge" | "center" | "rightEdge"` を付与し、現在の場所と場面を pseudo-route（`data-route` / `data-scene`）として `#root` 配下の `.app-shell` に投影する。
   - 既存のウィンドウ操作（macOS タイトルバーのドラッグ、⌘⇧[ による左領域の開閉、チャットの左右切替と DOM 保持、GPU 図面表示域 `data-plan-viewer="open"`）をすべて維持する。
2. **`upEdge` の主要5画面 1クリック直結ナビ**
   - 案件選択時、`upEdge`（`AppHeader`）に提供済みの主要5画面（`案件ホーム` / `資料` / `CAD` / `積算` / `成果品・納品`）を1クリックで切り替えられる直結ナビ（`nav[aria-label="主要画面"]`）を表示し、現在地を `aria-current="page"` で示す。
   - 既存の全10パッケージ選択メニュー（`ScreenPicker`、準備中5パッケージを含む）もそのまま維持し、どちらから切り替えても同じ画面状態へ遷移する。
3. **中央（`center`）の見出しスリム化と常駐パネル整理**
   - 各作業場（案件ホーム・CAD・積算・成果品）のステージ見出しと STEP 見出しをコンパクトなバーへ整理し、縦方向の余白圧縮によって主コンテンツの表示領域を広げる。
   - 積算（`EstimateWorkspace`）の「確認事項と回答（`Confirmations`）」は、STEP 1（資料確認）・STEP 2（前提整理）では既定で展開し、STEP 3〜6（方針まとめ・数量拾い・金額算定・見積確認）では自動的に折りたたんで主コンテンツの下へ配置する。移動しても入力中の確認事項・回答の下書きは破棄しない。
   - 「作業タスク（`workTasks`）」は CAD 作業場と同様に主コンテンツの下部に配置する。

## Status log

- 2026-11-25: 設計記録 Slice 1 として起票・実装。
- 2026-11-25: 設計記録 Slice 2 — `SCREENS`（`packages.ts`）からの `MAIN_WORKFLOW_SCREENS` 自動導出（二重定義撤去）、3つの Registry（`SHELL_RAILS` / `EDGE_TOOL_RAILS` / `SCREENS`）の契約テスト、Editor 外観フィールドの 3x3 region 対応、成果品・積算フォームの密度整理。
- 2026-11-25: 設計記録 Slice 3 — 左 Edge（`#app-sidebar`）に Rail 列（`nav[aria-label="Rail"]`、`button[data-rail="cases" | "drive" | "settings"]`）と peek コンテナ（`[data-peek="cases"][data-expanded]`）を導入し、選択中 `cases` の再クリックで peek のみを畳む slim モードと右 Edge（`Companion`）の `data-rail="chat"` / `data-peek="chat"` 契約を統一。
