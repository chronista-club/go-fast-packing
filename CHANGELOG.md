# Changelog

GFPのデスクトップアプリ・積算・建築CADとBlueprint仕様の主な変更を記録します。

Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) 準拠。

## [Unreleased]

## [0.6.1] — 2026-12-26

Windows 向けネイティブ GPUI 版インストーラーの正本切り替え（Direct3D 11・WebView2 不要化・日本語セットアップ画面・アイコン埋込・同梱 Poppler 和文 CMap 修正）と、Bun + TypeScript によるクロスプラットフォーム開発・検証・配布タスク基盤（`bun run <task>`）の一本化をまとめた版。

### Added

- **Windows GPUI 正本インストーラー & マルチ解像度アイコン埋込**: Windows インストーラー（`GFP-<ver>-x86_64-pc-windows-msvc.exe`）の本体を GPUI ネイティブ版（`gfp-gpui.exe`、Direct3D 11 描画）へ切り替え、WebView2 Bootstrapper 同梱を廃止。日本語ウィザード・デスクトップショートカット作成オプション・旧 `gfp-app.exe` の自動掃除、および公式アイコン（16〜256px）の Win32 リソース埋込を追加。
- **Windows エクスプローラー連携の一元化**: 案件フォルダや成果品ファイルを開く・選択表示する操作を OS 別ファイルマネージャ抽象（macOS `Finder` / Windows `エクスプローラー` / Linux `xdg-open`）に統一。
- **Windows はじめてガイド & ルート `package.json` タスク正本化**: [`docs/guide/51-windows-getting-started.md`](./docs/guide/51-windows-getting-started.md) と依存ゼロのルート `package.json` を追加し、`mise` や Python が未導入の環境でも `bun run doctor` / `bun run app` / `bun run check` / `bun run bundle-win` だけで環境診断から起動・検証・インストーラー生成まで完結する構成に統一。

### Changed

- **開発・健全性・配布スクリプトの Bun + TypeScript 完全移行**: `scripts/dev.ts`・`scripts/health.ts`・`scripts/release/*.ts` をすべて Bun + TypeScript へ移行し、Windows での Visual Studio Build Tools 同梱 CMake / Windows SDK 自動検出に対応。`mise.toml` は `bun run <task>` への 1 行委譲エイリアスとして互換維持。

### Fixed

- **Windows 同梱 Poppler の和文 PDF CJK CMap 解決修正**: 同梱 Poppler の配置階層（`poppler/Library/bin` + `poppler/share/poppler`）を維持して `Adobe-Japan1` 文字マップ欠落による和文テキスト脱落を解消し、インストーラースモーク検証（`smoke_windows.ps1`）に和文 PDF 抽出検査を追加。

## [0.6.0] — 2026-12-26

ネイティブ GPUI 版デスクトップアプリ（全 5 画面・3D 写実透視図法・確認版保存/復元・Creo Memories 連携・公開ポータル刷新）と Apache-2.0 オープンソース公開をまとめた版。

### Added

- **ネイティブ GPUI デスクトップ（全 5 画面）**: 案件ホーム・資料・CAD（2D / 3D）・積算・成果品/納品を `gpui` + `creo-ui-gpui` + `wgpu` でネイティブ化。
- **「数量を拾う」と「見積もる」の分離 & 確認版保存・CSV 出力・過去版復元**: CAD 数量算定・数量台帳と単価/金額見積を明確に分離し、条件付き確認版の 2 ステップ保存、版固定 CSV 出力、過去版の読取専用閲覧および非破壊復元を実装。
- **3D 写実透視図法 & 太陽位置・周辺環境レイヤー**: 場所・日時指定の決定論的太陽位置計算、夜景/薄明スカイドーム、3D 方位コンパス、マテリアル調整に対応。
- **Creo Memories 連携 & 3 系統 Agent チャット**: Claude / Gemini / Codex のモデル・思考レベル・モード切替と案件別 Creo Atlas 紐づけに対応。

### Changed

- **Apache-2.0 オープンソース公開とローカルファースト純化**: ライセンスを **Apache License 2.0** へ変更し、派生配布物における帰属表示（[`NOTICE`](./NOTICE)）・商標ポリシー（[`TRADEMARK.md`](./TRADEMARK.md)）・建築/積算/法規ドメイン免責事項（[`DISCLAIMER.md`](./DISCLAIMER.md)）およびアプリ内の免責確認バナー・設定表示を追加。凍結していた旧クラウド HTTP / Web / 課金層および休眠プロトタイプを撤去し、手元の案件フォルダと stdio MCP（`gfp-gpui` / `gfp-estimate` / `gfp-plan` / `gfp-law`）で完結する構成に純化。
- **公開ポータル（`gfp.works`）刷新**: 山岳風景写真背景・CAD 後処理線画・5 道具構成へ刷新。

## [0.5.2] — 2026-12-02

iPhone カメラ既定の HEIC / HEIF 手書き図面写真の純 Rust 自動 JPEG 変換（回転補正・全 Agent 視覚読取・Windows 原図プレビュー対応）と CAD 編集の原文無損失往復を安定化した版。

### Added

- **iPhone 既定 HEIC / HEIF 手書き図面写真の純 Rust 自動 JPEG 変換**: 「写真・PDFを取り込む」またはドラッグ＆ドロップで `.heic` / `.heif` を選んだ際、C 依存なしの純 Rust（`heic-decoder` + `image`）でコンテナの回転・反転・切り抜き（`irot` / `imir` / `clap`）を適用（透過チャンネルがある場合は白背景合成）し、JPEG（品質 92）・拡張子 `.jpg` として案件フォルダへ自動保存。Windows（WebView2）の原図プレビューと Claude / Codex / Gemini 全 Agent の視覚読取を変換操作なしで両立。
- **案件フォルダ直置き画像（HEIC / HEIF / TIFF / BMP）の原図プレビュー**: フォルダへ直接置かれた `.heic` / `.heif` および `.tif` / `.tiff` / `.bmp` も、元ファイルを書き換えずにメモリ上で変換して「手書き原図プレビュー」に表示。

### Fixed

- **CAD 図面編集の原文無損失往復と CI 緑化**: `kdl` 6.6 以降の子ブロック末尾空白破棄による `cad-plan::edit` 原文一致検査失敗を、`kdl = "=6.5.0"` 固定により解消。
- **手書き図面取り込みの拡張子・連番衝突判定**: macOS / Windows のケース非依存ファイルシステムでの大小文字衝突回避、拡張子と実体バイト列が食い違う HEIF 写真の `.jpg` 正規化、および非 PDF 形式が `pdftoppm` に流れないガードを追加。

## [0.5.1] — 2026-11-30

手書き図面から建築CADに落とし込む初手フローの一本道化（自動連番取り込み・原図プレビュー・基準グリッド選択）と Windows 版インストーラー自動リリース基盤をまとめた版。

### Added

- **手書き図面から CAD に落とし込む一本道フロー（STEP 1「手書き・下図」）**: CAD 作業場の STEP 1 を「手書き・下図」とし、まだ CAD 図面が無いときは空の図面枠を出さず「手書き図面から CAD に落とし込む（初回・撮り直し）」カードと手書き原図プレビューを最上段の主役に配置。3 ステップ導入ガイド、初回書き起こし／撮り直し差分のボタン自動切替、平面 STEP への移動導線、案件ホーム（STEP 2 · CAD）からのワンクリック初手相談ボタンを追加。
- **「写真・PDFを取り込む」（ドラッグ＆ドロップ＋自動連番保存）**: ファイル選択またはカードへのドラッグ＆ドロップにより、選んだファイルの拡張子を保ったまま推奨連番名（例：`sketch-1F-001.jpg` → `sketch-1F-002.png`）で案件フォルダへ上書きなし新規保存し、資料台帳の自動再スキャンと最新ファイル選択まで自動実行する `import_sketch` を追加。
- **手書き原図プレビューと基準グリッド選択**: 選択中の手書き画像（`.jpg` / `.png` / `.webp` / `.gif` は Poppler 不要で直接表示）および PDF 1 頁目をカード内にプレビュー表示し、起こされた CAD 平面図と同画面で見比べ可能に。通り芯の基準グリッド（910 mm 尺モジュール / 1000 mm メーターモジュール / 指定なし）のワンクリック選択を追加。
- **Windows 版インストーラー自動リリース (`.github/workflows/release-windows.yml`)**: GitHub Release 公開を起点に Windows runner 上で 4 バイナリ（`gfp-app`・`gfp-estimate`・`gfp-plan`・`gfp-law`）・同梱 Poppler・WebView2 Bootstrapper を含む Inno Setup インストーラーをビルド・スモーク検証して Release に自動添付するワークフローを追加。

## [0.5.0] — 2026-11-29

v0.4.0以降の日本法令PageIndex MCP・Gemini (`agy`) 対応・チャットパネルActivityTree折り畳み・建築CAD直接編集・3x3 Edge Ringワークスペースをまとめた版。

### Added

- **日本法令コーパス × PageIndex階層ツリー探索 (`crates/law` / `gfp-law` MCP)**: `Kohei-Wada/houritsu` コーパスを Rust ネイティブの PageIndex 階層ツリー（編・章・節・条・項・号）に構築し、建築基準法・同施行令などの目次閲覧・条文検索・読み仮名検索・`revision_id` 付き根拠照会を行う `gfp-law` MCP サーバーを追加。
- **Gemini (`agy`) Agent 対応と Unison `"control"` チャネル**: `Claude` / `Codex` に加え `Gemini` (`agy`) エンジン選択と案件別 MCP（`gfp-estimate`・`gfp-plan`・`gfp-law`）・行動指針の自動注入に対応。`gfp-app-control.kdl` と `gfp-app --control` CLI による外部オーケストレーションを追加。
- **チャットパネル ActivityTree 折り畳みと 1 段統合ヘッダ**: 連続する `ToolUse` と思考ブロックを VP 流の live root 木構造（`ActivityTree` / `ToolGroupRow`）に折り畳み、対話の視認性を向上。1 段統合ヘッダと上下配置切替可能な `ChatControlBar` を追加。
- **3x3 Edge Ring ワークスペースと共通「成果品・納品」画面**: `creo-ui` 3x3 Edge Ring（左右 Rail + Peek・slim 折りたたみ）、案件ホームの一貫フローダッシュボード、CAD 清書物と積算確認版出力を統合した成果品画面を追加。
- **建築 CAD 直接編集と GPU 平面図描画 (`cad-render`)**: 平面図・立体上での点・通り芯・壁・開口・部屋分割の直接編集と複数回の取り消し・やり直し履歴、手書きスケッチ下図の撮り直し連番更新、`wgpu` による平面図描画 (`cad-render`)、CAD 数量 STEP から積算への引き継ぎ導線を追加。
- **積算（Estimate v2）の精緻化支援**: 条件付き確認版と版復元、土間試算と数量採用、積算案の状況サマリ・CAD 数量連携・要確認明細フィルターを追加。

### Changed

- **SolidJS 2.0 移行**: デスクトップ WebView UI (`apps/desktop/ui`) を SolidJS 2.0 へ移行。
- **MCP / Unison 基盤の更新とスキーマ最適化**: `rmcp 3.12`・`club-unison 2.4`・`agent-client-protocol 5.6` へ更新し、`agy` の `server/discover` ハンドシェイクに対応。`gfp-estimate` 全 36 MCP ツールの JSON schema を 2,150 bytes 以下にスリム化。
- **語彙と開発規約の統一**: `AGENTS.md` を新設し、アシスタント呼称を `Agent`、チャット領域を `チャット` / `チャットパネル` に統一。`install-mac` で起動中アプリの自動停止・再起動に対応。

### Fixed

- 図面文書・工程・積算の配信に順序番号を付与し、古い配信による巻き戻りを防止。
- 片軸の通り芯でも平面図の範囲を有限に保ち、吹抜の床を CAD 派生へ重複生成しないように修正。
- `law_id` の ASCII 検証・UTF-8 文字境界安全化と MCP PDF 抽出取消時の worker 回収テストを `rmcp 3.12` 仕様に整合。

## [0.4.0] — 2026-11-06

v0.3.2以降のデスクトップ・積算・建築CADの変更をまとめた版。

### Added

- **案件ワークスペース**: 案件ホーム・資料・業務パッケージを横長カードで選択。積算の6STEPと継続チャットを統合。
- **積算の保存と検証**: 案の固定読取、確認事項・回答、更新の版照合と再送判定、保存版の履歴比較、採用PDFの保管・閲覧を追加。
- **建築CAD**: `plan.gfp` と図面MCP `gfp-plan`、平面・立体・展開図の表示、PDF下図、通り芯候補、数量拾い、A3清書PDFを追加。
- **Creo Memories連携**: アプリからのOAuth接続・再接続・接続確認と案件Atlas選択。資格情報はOS資格情報ストアへ保存。
- **外観・案件準備**: 独立した外観Editor、名前付き外観、サイドバー開閉、Drive参照先の設定、案件の初期化・旧形式変換。
- **ローカル配布**: アプリ・積算MCP・図面MCPとPopplerをまとめるMac生成・配置手順、Windows installer候補とWebView2導入処理。

### Changed

- **ローカルファースト**: Claude / Codex CLIとstdio MCPを中心に、案件内へ図面・資料台帳・積算・納品記録を保存。旧Web/live経路の新機能追加は凍結。
- **KDL保存**: 案件正本とアプリ管理情報をKDLへ統一。積算セッションを索引と案別ファイルへ分割し、共通CaseFile経由で参照を解決。
- **コード構成**: デスクトップを `apps/desktop`、業務・形式・接続を分類した `crates` 配下へ整理。
- **ライセンス**: Proprietary — All Rights Reservedへ変更。旧GFP Certified認定制度を棚上げし、商標通知を整理。

### Fixed

- 案件が未マウント・設定破損でも、アプリ全体のCreo接続解除・接続確認を実行できるように修正。
- 採用PDFが欠落・不一致の場合に現在原本へ置き換えず、保存版の整合性を保持。
- Codexと積算MCPのファイル操作範囲、PDF処理の時間制限とworker回収、停止した会話の本文保存を改善。
- 中庭の空洞、図面の縮尺・階別表示・展開図、積算の数量確度・単価根拠・図面照合を改善。

### Upgrade / Distribution

- アプリと同梱MCPは同じ版で使用する。旧JSONだけが残る案件は自動初期化せず、案件を開く際の変換確認へ進む。既存バックアップは保持する。
- BIM/CIM・3Dモデリング・測量/造成・図面レビュー・現場・成果品/納品の専用画面は準備中。選択カードの追加は業務機能の完成を意味しない。
- この版の記録と、公開サイトへの配布は別工程。公開サイトへの掲載は、Windows署名と両OSのクリーン環境検収など `docs/design/13-desktop-release.md` の条件を満たしてから行う。

## [0.1.0] — 2026-04-21 (draft) *GFP Blueprint 正式命名 + .gfp 流通 Phase 1-3*

### Added

- **GFP Blueprint 4 層階層**: umbrella (Blueprint) + Schema / Format / Model の責務分離 (`docs/GFP-BLUEPRINT.md` §1.5)
- **`.gfp` 拡張書式** (multi-group bundle): KDL superset として `project` / `assets` / `legal` / `history` / `metadata` を 1 ファイルに並べる構造 (`docs/GFP-BLUEPRINT.md` §9)
- **.gfp MIME type**: `application/vnd.gfp+kdl` (Caddyfile 宣言、CORS `*`)
- **サンプル Blueprint**: `viewer/samples/residence14.gfp` 等
- **Blueprint viewer**: `gfp.works/viewer/index.html?blueprint={slug}` で .gfp 読込 + metadata/legal/history を overlay 表示
- **Role enum** (`crates/gfp-api/src/invite/model.rs`): 9 variants + half-order `can_invite()` (Invite Chain Accountability 2 ルール)
- **SmartIpKeyExtractor** (`crates/gfp-api/src/api.rs`): Caddy 背後の実クライアント IP で rate limit
- **承認ワークフロー mock** (`web/app/src/pages/Approval.tsx`): Axis B UI demo

### Changed

- **命名**: `GDM` (GFP Data Model) → **`GFP Blueprint`** (建築 "青写真" 直感)
- **ファイル名**: `docs/GFP-DATA-MODEL.md` → `docs/GFP-BLUEPRINT.md` (git rename 97% 類似度)
- **Dockerfile.gfp-api**: `unison-kdl` 空 stub → `git clone` + commit pin (`chronista-club/unison-kdl`)
- **`axum::serve`**: `ConnectInfo<SocketAddr>` inject (tower_governor の peer addr 取得失敗 500 修正)
- **Landing hero**: PDF → 3D 単軸 narrative から 3 軸 (AI 生成 × 承認 × 縁) narrative へ reframe
- **CI paths**: Build Images trigger に `viewer/**` 追加

### Decided (メモリ化、実装は Phase 2+)

- **ライセンス**: MIT + Trademark 保留 — `LICENSE` / `TRADEMARK.md` v0.1 draft を同梱 (粒度 🅑: "GFP Blueprint" + "GFP Certified")
- **サブドメイン戦略**: `gfp.works` 中心、必要時に限り subdomain 追加 (view./docs./api. は当面保留)
- **`.gfp` 公式流通**: Axis C (縁 / Linkage) の具現化として IFC-STEP と同じ "テキスト単一 + multi-top-level" 哲学

### Infrastructure

- CI: `cargo fmt + clippy + test + build` 全 green、Build Images (ghcr) 自動化
- 本番環境で `gfp-web` + `gfp-estimate` + `gfp-portal` コンテナ構成を稼働
- TLS: Cloudflare DNS-01 wildcard cert (`*.gfp.works`)

### 過去の構想（リリース済み機能の一覧ではない）

- `cad-core` に `assets` / `legal` / `history` / `metadata` の Rust 型追加 (derive parse 対応)
- `/api/render/glb-from-kdl` endpoint (.gfp upload → glb rendering)
- **`cad-usdz` crate** (Building → USDZ エクスポータ、iOS Quick Look AR / Vision Pro / Omniverse 導線) — Phase 2
- **`.gfp` の `assets` group で usdz/ifc/dxf を native サポート** (多形式派生物 pointer)
- 全 4 サンプルに完全 `project` KDL 本文を同梱 (`build_sample.rs` 拡張)
- Approval mock → SurrealDB 永続化 + Invite chain cascade
- `LICENSE` / `TRADEMARK.md` の legal review と確定版化 (現在 v0.1 draft)
- IFC ← .gfp importer / IFC → .gfp (他 BIM 相互運用) — Phase 5+
- `.gfp` registry (公開事例 gallery、OSS)

---

このファイルは `docs/GFP-BLUEPRINT.md` の `Version` フィールドから参照される。
