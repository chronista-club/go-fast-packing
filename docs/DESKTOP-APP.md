# GFP Desktop — プラットフォーム戦略 + gfp-app アーキテクチャ

**Status**: 記録 — 2026-07-11 の初期設計と実測。本文の未決事項・予定は当時のもの。

現在は `web-bundle/dist/index.html` の埋込みが実装済み。メイン UI はローカル stdio MCP と
Claude / Codex CLI を使い、チャット契約の一部を `agent-chat` と共有している。
現在の仕様は [LOCAL-FIRST](LOCAL-FIRST.md)、[チャット共有設計](design/11-shared-agent-chat.md)、
[デスクトップ配布設計](design/13-desktop-release.md) を参照。以下は歴史記録として残す。
**Scope**: `gfp-app`（tao + wry）、web/app との関係、認証、ChatWindow（VP Echoes Act II 移植）、フォント
**前提 doc**: `docs/ARCHITECTURE.md`（Project = SSOT）、VP `docs/design/32-echoes-act2-gui.md`（別リポ、Echoes Act II 設計）

---

## 0. TL;DR

ユーザーのメイン UI を **デスクトップ（gfp-app、Mac/Win）** に定める。現場（外活動する建築士）向けは iPad/iPhone（後続フェーズ）、**web（app.gfp.works）は補完・支援役**に位置づけ直す。#7 ChatWindow はデスクトップに乗せ、VP Echoes Act II の実装資産（EchoesEvent 語彙 + stream-json 直結 headless claude + chatview）を移植する。認証は埋め込み WebView では**構造的に不成立**（passkey/WebAuthn が WKWebView に存在しない — §8 実測）ため、**システムブラウザ + PKCE + loopback** のネイティブ型に確定。

## 1. プラットフォーム戦略（Why）

| 面 | 役割 | 中身 |
|---|---|---|
| **デスクトップ (gfp-app)** Mac/Win | **メイン UI** — 積算業務の主戦場 | 積算ワークフロー全体 + ChatWindow（AI 積算士）+ 将来 cad-core wgpu overlay + ローカル図面のドラッグ&ドロップ |
| **iPad / iPhone** | **現場** — 外活動する建築士 | 閲覧中心（積算確認・3D 閲覧・現場写真）。後続。VP の apple 資産（doc 25/26/27、swift-unison-client）が先行事例 |
| **web (app.gfp.works)** | **補完・支援** | オンボーディング・課金（Stripe）・共有/閲覧リンク。**相手方（施主・業者）の唯一の接面**（アプリを入れない側の受け皿 — 商流原則「両側のテーブル」と整合） |

**決定の核**: BYO-Claude 原則（アプリ内 LLM 呼び出しはしない）の下で、ブラウザ SPA からユーザー自身の Claude と会話する配管は成立しない（ブラウザはプロセスを spawn できない）。デスクトップならローカルの claude CLI を常駐 spawn でき、VP Echoes Act II と同型の構成が成立する。

## 2. アーキテクチャ

```
gfp-app (tao + wry, Rust)
 ├─ WebView: web/app SPA
 │    dev  = GFP_APP_DEV_URL=http://localhost:5173 （実装済）
 │    prod = 未決（§7: bake-in / app.gfp.works リモート / ローカル bundle）
 ├─ ネイティブ層の責務（「ネイティブが権限と接続を持ち、WebView は描画に徹する」）
 │    ├─ 認証ブローカ: システムブラウザ + PKCE + Keychain（§3）
 │    ├─ EchoesHost 相当: headless claude 常駐 spawn（§4）
 │    └─ 将来: cad-core wgpu overlay（lib.rs Phased Plan E/F）
 └─ IPC: WebView ⇄ Rust
      console bridge（実装済、§8）/ token 注入（予定）/ echoes_submit（予定）
```

- 既存の Phased Plan（`gfp-app/src/lib.rs`）の Phase C2 = web-bundle bake-in は温存。本 doc は「フル UI = web/app を load する」路線を追加する（両者の関係は §7 未決）。
- web/app の SolidJS 資産は web とデスクトップで共有される。デスクトップ固有面（chat / 3D / ローカルファイル）だけネイティブ + 専用 pane で足す。

## 3. 認証 — システムブラウザ + PKCE（確定）

**埋め込み WebView での Auth0 ログインは本実装に採用しない**。根拠は §8 実測: Google ログインの passkey（Bluetooth hybrid transport）要求に WKWebView が無反応。Apple は WebAuthn を Safari / ASWebAuthenticationSession / entitlement 持ちブラウザに限定しており、wry の素 WebView では構造的に動かない。さらに Google は埋め込み WebView の OAuth を UA 判定でブロックする方針（disallowed_useragent）で、非 WebAuthn 経路が今動いても将来の安定性がない。

**本実装（Auth0 公式推奨のネイティブ型）**:

```
gfp-app                          システムブラウザ（ユーザーの普段の環境）
  │ 1. /authorize を open ────→  既存 Google セッション + passkey がフルに動く
  │ 2. ←─ callback ───────────  loopback http://127.0.0.1:<port>/callback
  │ 3. PKCE でトークン交換（Auth0 Native クライアント、client secret 不要）
  │ 4. Keychain（Win: Credential Manager）に保存 → WebView 内 SPA へ IPC 注入
```

- Auth0 側に **Native application「GFP Desktop」** を追加登録済み（既存 SPA クライアントは不変）。client_id は公開情報として `crates/gfp-app/src/auth/broker.rs` に焼き込み（env `GFP_APP_AUTH0_{DOMAIN,CLIENT_ID,AUDIENCE,ORG_ID}` で上書き可）。callbacks = loopback 3 港（18110/18111/18112）、grants = authorization_code + refresh_token、rotation ON
- **トークン注入方式 = native auth mode（D2 で確定・実装）**: localStorage 直書きも auth0-spa-js 統合もせず、専用の IPC 契約で access token と表示用 claims だけを WebView に渡す。refresh token は WebView にも IPC にも一切流さず Keychain が SSOT。web/app は `window.__GFP_NATIVE__` を見て `src/auth/native.ts` 経路へ分岐し、`authStore` の公開 interface（`AuthGuard` / `fetchWithAuth`）は不変

**IPC 契約（凍結）**:

| 向き | 形 |
|---|---|
| WebView → Rust | `window.ipc.postMessage(JSON.stringify({kind:"auth", cmd, id}))`（cmd = `status`/`login`/`logout`/`get_token`）。console bridge も同じ envelope `{kind:"console", level, host, msg}` |
| Rust → WebView | evaluate_script で `window.__gfpNativeAuth.resolve({id, ok, payload})`。**真の状態遷移（login 完了 / logout）時のみ** `CustomEvent("gfp:auth-changed")` を発火（query = status/get_token では発火しない — SPA の購読側 `applyStatus`→status と無限 feedback loop になるため） |

- 実装モジュール: `crates/gfp-app/src/auth/`（`pkce.rs` S256 / `broker.rs` フロー制御・loopback・token 交換・refresh / `store.rs` keyring `works.gfp.app`）。IPC dispatch と `app.rs` の EventLoop 配線（tokio spawn → `EventLoopProxy` user event → `evaluate_script`）
- access token はメモリ保持で失効 60s 前に lazy refresh（get_token 時、rotation 時は新 refresh token を Keychain へ）。再起動時は Keychain の refresh token で自動ログイン。SPA は `gfp:auth-changed` を購読し、login 完了を実行中ページへ反映する（refresh のスケジューラは JS 側に置かず Rust に一本化）
- **dev 注意**: WebView からの認証 IPC は 20s（login は長め）で timeout する。gfp-app を再ビルドすると macOS Keychain のバイナリ ACL が変わり、初回 refresh token アクセスで許可プロンプトが出る。これを 20s 以内に許可しないと最初の status/get_token が timeout し得る（許可後の再操作、または `gfp:auth-changed` で回復）

## 4. ChatWindow = VP Echoes Act II 移植

VP doc 32 の決定（**ACP adapter 不採用・stream-json 直結・EchoesEvent 語彙凍結**）をそのまま継承する。GFP に持ち込むと「Node runtime 非同梱でユーザーの claude を使う」= BYO-Claude をバイナリレベルで維持できる。

**再利用資産**（VP は MIT/Apache dual → proprietary GFP への取り込み可）:

| 資産 | 規模 | 内容 |
|---|---|---|
| `echoes/{event,translate,host,transcript}.rs` + `process/echoes_pump.rs` | ~1.6k 行 Rust | headless claude 常駐 spawn・stream-json → EchoesEvent 翻訳・transcript |
| `chatview.tsx` | 576 行 SolidJS | streaming 描画・thinking 折りたたみ・plan ウィジェット |

**構成**: gfp-app がユーザーの claude CLI を headless 常駐 spawn（`claude -p --input-format stream-json --output-format stream-json`）→ その claude が **gfp-estimate MCP（API キー）に接続 = AI 積算士**。既存の estimate-surveyor skill / MCP 経路がそのまま窓の中身になる。

- **二層モデル**: claude CLI 導入済みユーザー → ChatWindow フル体験。未導入（claude.ai / Desktop のみ）→ 従来どおり外部 MCP 接続の案内。ChatWindow は導入ガイドを表示
- 切り出し方式 = **コピーで確定**（D3 実装済、2026-07-11）。VP と独立進化。剥がした seam は `crates/gfp-app/src/echoes/mod.rs` 冒頭に記録
- セッション永続化・管理（**project_id 単位** + LRU 常駐）の設計 SSOT: [`docs/ECHOES-SESSIONS.md`](./ECHOES-SESSIONS.md)
  — 同 doc の「セッション単位 = cwd」は P1（2026-07-19）で `ProjectId` 主キーへ反転済み（冒頭の改訂注記を参照）。
  cwd の実体は [`docs/PROJECT-LAYOUT.md`](./PROJECT-LAYOUT.md) §4.1 で `<案件フォルダ>/GFP/` になる

## 5. フォント（2026-07-11 採用決定）

| 用途 | フォント | 根拠 |
|---|---|---|
| UI 本文 | **Gen Interface JP** | 設計決定。web/app `--typography-family-sans` 先頭に設定済み（fallback = creo-ui 既定） |
| 等幅 / CAD / 積算グリッド | **UDEV Gothic NF**（無印 1:2） | slash-zero（寸法値 0/O 誤読防止）・BIZ UD 字形（候補中唯一の UD 系）・厳密 2:1 幅・OFL 1.1。`--typography-family-mono` 先頭に設定済み |
| 予備 | PlemolJP | 8 ウェイトのラベル階層が要る場面で追加検討 |

- **wgpu 実装時の原則**: 1 個の TTF を SSOT にして WebView（`@font-face`）と glyphon（`FontSystem` メモリロード）で共有 — レンダラ間の字形差と PUA 豆腐化を構造的に防ぐ。WOFF2 は cosmic-text 不可、SSOT は TTF
- ライセンス注意: OFL 1.1 で未改変 bundle は自由。改変（サブセット化）時は RFN により要リネーム。Nerd Fonts の Pomicons グリフ（CC-BY-NC-ND）は bundle 時にサブセット除去を検討
- 調査詳細: Purple Haze レポート（2026-07-11、6 候補比較）

## 6. 開発パス（直列 PR）

Act II Epic と同じ型: 最深部の外部要因リスクを先に潰し、以降は純粋な加算にする。

| PR | 内容 | Exit criteria |
|---|---|---|
| **D1** | スパイク成果の正式化: dev URL mode + console bridge + フォント token + mise.toml store 逃がし（実装済み分） | `GFP_APP_DEV_URL` で web/app が開き console が log に流れる |
| **D2** | 認証ブローカ: システムブラウザ + PKCE + loopback + Keychain + WebView 注入。Auth0 Native client 登録 | gfp-app 起動 → ブラウザで passkey ログイン → WebView 内 Dashboard が認証状態になる |
| **D3** ✅ #25 | Echoes 移植（コピー方式で確定）+ 最小 ChatWindow 配線 | gfp-app 内で headless claude が spawn し EchoesEvent が流れる → **実機 E2E で会話成立** |
| **D4a** ✅ #26 | cwd 単位セッション永続化（SessionCatalog）+ 再起動での resume/replay 復元 | 再起動 → 前回会話が replay 復元 → 送信で resume 継続（実機確認） |
| **D4b** ✅ #28 | LanePool + LRU（複数 cwd の engine 常駐、切替 hit=即時/miss=resume）+ IPC envelope 化 | [`ECHOES-SESSIONS.md`](./ECHOES-SESSIONS.md) §7 D4b チェックリスト（実機通過） |
| **D4c** ✅ #29 | セッション管理 UI（サイドバー一覧・切替・フォルダ選択で新規・削除）+ IME 暴発修正 | 同 §7 D4c チェックリスト（実機通過 2026-07-11） |
| **D5a** | ChatWindow 磨き（thinking 折りたたみ / tool call+result / plan / model バッジ / context ゲージ） | [`ECHOES-CHATVIEW.md`](./ECHOES-CHATVIEW.md) §4 |
| **D5b** | 積算統合 E2E（AI 積算士 = gfp-estimate MCP 接続の headless claude） | 実積算セッション 1 本を ChatWindow の AI 積算士で精緻化できる |
| **MCP-AUTH** | 積算 MCP 接続状態を sidebar「積算 MCP」行に表示（現在は完全ローカル stdio MCP 注入へ移行済み） | ローカル `gfp-estimate --mcp-stdio` の接続確認 |
| 後続 | Win ビルド / 配布（署名・notarize・auto-update）/ iPad・iPhone | — |

## 7. 未決事項

- **prod の web/app load 戦略**: bake-in（オフライン可・更新はアプリ配布）vs app.gfp.works リモート（常に最新・要ネット）vs ローカル bundle + リモート fallback。web-bundle（Phase C2）との役割整理も含む
- 配布チャネル: dmg / msi、auto-update 機構
- フォントの web 配信 bundle（app.gfp.works 閲覧者向け webfont 化）の要否
- iPad/iPhone の技術スタック（VP apple 資産の借用範囲）

## 8. 付録: スパイク実測（2026-07-11）

**環境**: macOS（Darwin 25.5）、wry 0.54.4 / tao 0.34.8、web/app = vite dev :5173、gfp-estimate :18100（`GFP_AUTH_DISABLED=1`、store は /tmp/gfp-dev）

| # | 計測 | 結果 |
|---|---|---|
| 1 | `GFP_APP_DEV_URL` で WebView に web/app SPA を load | ✅ 表示・操作可 |
| 2 | OAuth Universal Login 画面への遷移・表示 | ✅ WebView 内で表示 |
| 3 | Google (Gmail) ログイン → passkey（Bluetooth hybrid）要求 | ❌ **無反応** — WKWebView に WebAuthn なし。ここが埋め込み認証の死点 |
| 4 | 非 WebAuthn 経路でのログイン完走 → Dashboard 認証状態 | ✅ 完走 — Google の **SMS OTP fallback**（電話番号にコード送信）で認証成立。トークン取得・API 呼び出しまで動作 |
| 5 | フォント適用（Gen Interface JP / UDEV Gothic NF、CSS token 上書き） | ✅ vite HMR で即反映 |

**実装した配管**（PR-D1 の中身）:

- `gfp-app/src/app.rs`: `GFP_APP_DEV_URL` dev URL mode + **console bridge**（initialization script で console.log/warn/error・未捕捉エラー・Promise 拒否を `window.ipc` → tracing に転送）
- ⚠️ **console bridge の罠**: initialization script は wry の `window.ipc` 注入より先に実行され得る。起動時ガードで早期 return すると bridge が沈黙する → **send 時に遅延参照**すること
- `mise.toml` dev task: `GFP_ESTIMATE_DOCS_PATH` / `GFP_DELIVERY_STORE_PATH` を /tmp/gfp-dev に追加（repo 直下への遅延生成を防止）
- `web/app/src/index.css`: `--typography-family-sans` / `--typography-family-mono` の :root 上書き

**結論**: 表示・API・フォントは埋め込みで完全に成立。認証だけがネイティブ層の仕事 — §3 の形に確定。
