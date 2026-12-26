# 22. 業務ごとの責務と配布物を分ける

> **Status**: Active — 配置整理・共通4/専門6の画面入口・共通「成果品・納品」画面を実装。KDL保存切替は [design 23](23-case-kdl.md)
> **Related**: [spec 22](../spec/22-package-workspace.md)、[design 01](01-estimate-foundation.md)、[design 14](14-kdl-serialization.md)、[design 16](16-cad-plan.md)、[design 39](39-cad-workspace.md)
> **対象**: `apps/desktop/`、`apps/portal/`、`crates/`、ビルド・CI・配布設定

> 画面の区分は共通 4 機能・専門 6 パッケージの 10 項目（旧課金構想 `design 38` は Retired）。

## 配置と責務

```text
apps/
  desktop/
    native/                   gfp-app。OS、WebView、起動と業務入口の組立
    ui/src/
      App.tsx                 画面・状態・通知の組立
      shell/                  共通枠、ヘッダ、サイドバー、全体設定
      workspace/              案件表示、資料、成果品・納品、業務タスクの接続
      apps/estimate/          積算6 STEP表示と工程
      apps/cad/               建築CAD 6 STEP作業場・平面/立体表示
      integrations/agent-chat/ 会話・エンジン設定・承認のadapter
      shared/                 テーマ、パス表示、Markdown等の共用表示
  portal/                     公開サイト（gfp.works）
crates/
  estimate/{gfp-estimate-core,gfp-estimate}/
  cad/{cad-core,cad-plan,cad-render,gfp-program}/
  formats/{cad-pdf,cad-dxf,cad-gltf,gfp-case-format}/
  integrations/{gfp-case-store}/
  law/                        gfp-law（法令探索 stdio MCP）
```

全12のRust crate（+ `apps/desktop/native` の `gfp-app` で計13 workspace member）と各binary名を維持する。
`vendor/agent-chat` は独立workspaceのsubmoduleのまま。
`docs`、`sample`、`scripts`、`assets` はルートに保つ。

この分類は現行の依存を隠さない。`gfp-estimate-core → cad-core`、
`cad-plan → cad-pdf/cad-dxf/cad-gltf` は引き続き存在する。
`cad-pdf` の概算・推定、`gfp-estimate` のstdio MCP・KDL保存は
既存crate内に残し、将来の分割は実際の利用境界から判断する。
建築、自由形状、土木の意味モデルを一つの巨大な共通モデルに押し込まない。

## UIの移動

既存の部品と純関数を責務ごとのフォルダへ移し、相対importを更新する。
テストは対象コードとともに移す。部品のprops、イベント名、IPC envelopeを保つ。
`App.tsx` は構成の入口として残し、継続チャットを工程画面のmount/unmountへ巻き込まない。
共通枠から積算の工程を表示する現在の接続は維持する。アプリregistryと6STEPへの
置換は機能の変更として別途テストする。

## 正本の所有とKDL移行方針

| 対象 | 現在 | 移行先 | 所有 |
|---|---|---|---|
| 建築CAD文書 | `GFP/plan.gfp`（KDL） | 同じ | cad-plan |
| 積算 | `GFP/estimate/sessions.json` | `GFP/estimate/sessions.kdl` | 読取・モデルはestimate-core、保存はestimate |
| 資料台帳 | `GFP/sources.json` | `GFP/sources.kdl` | 案件資料のサービス、積算は参照 |
| 案件モデル | `GFP/project.json` | `GFP/project.kdl` | 既存Projectの所有者 |

表の移行先は配置整理では変更せず、[design 23](23-case-kdl.md)で新規保存・明示切替を実装した。
`club-kdl` は自分たちが開発する基盤として優先する。必要な表現が不足するときは
ライブラリの拡張を検討し、現在の制約だけを理由に正本をJSONへ戻さない。
型と版、ID、数値、配列順序、資料への参照をKDLの構造に表現する。
JSON通信のserde表現とKDL文書の読取・書込をadapterで分ける。
資料抽出結果の任意構造もJSON文字列として埋め込まず、型を失わずに扱う。

移行はJSONのバックアップ、変換結果の再読取、正本切替を別の状態として記録する。
KDLが壊れている場合に旧JSONへ黙って戻らない。両形式があるときは移行記録と
元データのhashを照合し、旧writerによる変更を見落とさない。
既存sessionsの排他・原子的保存・未知版拒否を維持する。
複数形式・複数ファイルの切替途中で停止しても再開または保全できる手順をfixtureで検証する。
旧writerの拒否、案件単位の適用入口、中断再開の詳細はdesign 23に記載する。
IPC/MCP、HTTP、設定、会話履歴、納品の追記ログを今回のKDL正本移行へ一律に含めない。

## パスの変更で追随するもの

- Cargo workspace members、crate間とvendorへのpath依存。
- native `build.rs` とHTML埋込、fixture/rulesを読むパス。
- UIのfile依存とlockfile、ソースimport、WKWebView検証スクリプト。
- mise、GitHub Actions、Dependabot、Docker COPY、配布時のicon・HTML探索。
- 現行のREADME・アーキテクチャ・操作ガイド。

公開の `/app/`・`/viewer/`、live service名、環境変数、CLI・MCPの名前はそのまま。
古いパスの互換symlinkは残さず、入口を新しい配置へ更新する。

## 検証

配置だけの変更に形を写したテストを追加しない。既存の振る舞いのテスト、Cargo解決、
型検査、WebView生成、native検証、配布物組立テストを使う。
KDL等の新しい振る舞いは別変更で失敗するテストから始める。
実際に実行した結果はPRと起票memoryへ記録し、稼働アプリ・実案件への適用と区別する。

## 公開サイト（Portal）とアプリ（App）の分離

2026-11-13。利用者の裁定（原文）: 「ポータルを自立させよう」「Creoみたいに、AppとPortalをきちんと分けよう」。

- Portal（`apps/portal`、`gfp.works`）はデスクトップ App（`apps/desktop`）から独立させる。
  ページが読むもの（3D モデル・script・CSS）はすべて `apps/portal/public/` に置き、他のコンテナが配るパスを参照しない。
- image は `apps/portal` だけを build context にする（`apps/portal/Dockerfile`。context の外は COPY できない）。
  build では何も取りに行かない（`RUN` なし）。`tokens.css` は `bun.lock` の版の creo-ui と同じ内容を置き、ずれはテストが止める。
- 配備も App と分ける。`mise run portal-image` が image と受け渡しの archive を作り、live への配備は 運用環境で行う。
- 固定: `apps/portal/portal.test.ts`（CI の web job と `mise run ci-web`）。実ブラウザの表示は
  `apps/portal/scripts/check-webview.mjs`（macOS・手動。WebGL の canvas にモデルが描かれるかまで見る）。
- きっかけ: 2026-11-11 に gfp-api / gfp-web を止めたとき、トップの 3D モデル（`/viewer/models/…`）と使い方のリンク
  （`/viewer/samples.html`）が gfp-web のパスを指していて 502 になった。ページ自体は 200 のままで、外形監視では見えなかった。
- やってはいけない: Portal から `/viewer/`・`/api/`・`/app/`・`app.gfp.works` などを参照する。アプリ側の提供形態が変わったとき、
  公開面が黙って欠ける。文面は実装・実証済みのものだけ（2026-07-08 の方針）。
- トップの 3D は**線画**で描く（2026-11-13、利用者「線画とかだとみやすさと、form が表せるね」「いいね。いいと思う。」）。
  面は奥行きだけを書いて色を出さず、稜線だけを画面の px 幅の線で描く（隠線処理）。背景が透けるので上の文字が読め、
  形は線で伝わる。稜線は頂点の位置から求まるので、法線を持たない cad-gltf の `.glb` でそのまま描ける。
  建物の全体が収まる距離に置き、横長の画面（aspect > 1.2）では右へ寄せ、それ以外では文字の後ろで下へ寄せて淡くする。
  奥の線は霧で背景に溶かす。霧の範囲は今の距離から毎フレーム決める（固定すると、引いたときに建物が見えなくなる）。
  機能の一覧（chip）と提供形態の表示は背景を不透明寄りにして、後ろを通る線で文字が読みにくくならないようにする。
  それまでは、素材を差し替えたときに陰影の設定が落ち、公開時から暗い影絵として描かれていた。白模型に直すと
  画面いっぱいの明るい面で文字が読めなかった。
- 未決: edge で `gfp.works` の一部の path を App 側のコンテナへ回す設定の整理、ダウンロードページ（design 13）。

## Status log

- 2026-10-30: 全体像boardにGO。案件正本はJSONからKDLへ揃える裁定を反映。
  画面・配置整理と、保存形式・新機能の変更を分けて着手。
- 2026-10-30: desktop native/UI、Rust workspace crate 群、portal を再配置。
  UIは共通枠・案件・積算・CAD・会話adapter・共用表示に分けた。
  `mise run check`、`ci-rust`、`ci-web`、追加のintegration crateのcheck、
  実WKWebViewと疑似IPCの9本を通過。実案件を開くアプリ起動・Windows実機・配布は未実施。
  公開rules/manifestの不在を黙ってスキップするテストを修正し、2件のRED→GREENを確認。
  WKWebViewの作業画面fixtureには既存コードでも必須のplanが欠けていたため補った。

- 2026-10-30: design 23で `gfp-case-format` / `gfp-case-store` を追加（計14package）。
  既存JSONの互換読取を維持し、新規保存と明示移行後の正本をKDLへ揃えた。

## 左サイドバーのキーボード操作

2026-11-06 / 設計記録: 本体の `AppShell` が `Cmd+Shift+[` を受け、タイトルバーの開閉ボタンと同じ `sidebarOpen` を切り替える。Shiftで `key` が `{` になる配列も受け付ける。Chatへの入力中も使え、DOMと入力内容を保持する。キーリピート・IME変換中・他の修飾キー・処理済みイベントでは切り替えない。listenerはShellの破棄時に解除する。外観Editorの別窓にはShellを置かないため、このキーを処理しない。

## パッケージ切替の第一単位

起票: 設計記録。`shell/packages.ts` が画面の名称、入口画面、
利用可能範囲と提供区分の定義を持つ（2026-11-07以降は共通4・専門6の10項目、design 38）。
`AppHeader` 内の`ScreenPicker`は一つの選択欄から入口へ遷移し、
`screenEntry` で現在の `ShellState.screen` から選択表示を導く。
別の「選択パッケージ」状態は持たず、既存導線や復元との食い違いを避ける。

積算の入口は `estimate-v2`、CADは `cad`、共通の成果品・納品は `delivery`（`DeliveryScreen.tsx` / `workspace/delivery.ts` — CAD 清書物一覧・清書依頼、積算の条件付き確認版 CSV 直接出力 `review_export`、および `GFP/estimate/deliveries.jsonl` 台帳表示を統合。ファイルや出力履歴の存在は検収・承認済みとは扱わず、送信時は `[成果品・納品の閲覧対象]` 見出しを単一付与）。未実装の共通画面は `drawing-review`、
未実装の専門パッケージは `bim-cim` / `model` / `survey` / `site` とし、
`PackageEntry` が区分と準備中の案内を表示する。旧積算工程と積算タスクも積算に対応づける。
案件ホーム・資料を含む10項目を同じ選択欄へまとめ、積算の入口は一つにする。
旧 `estimate-tool` / `extract` / `estimate` / `refine` / `deliver` の復元・遷移は
Appで `estimate-v2` へ正規化する。既存の案ID・STEP・チャット設定を引き継ぐ。
旧工程画面と別の「積算タスク」への入口は表示しない。

作業タスクは6STEP画面内の折りたたみパネルへ統合する。`ProjectWorkflow` が
ホーム・CAD・積算を通じて一つの台帳、保存要求、案件/ツール別下書きを保持し、
積算画面へタスクUIを渡す。ホームの既存積算タスク選択とCADからの引き継ぎは
積算へ移動してパネルを開く。資料参照・元タスクID・revision付き保存を保持し、
画面移動や保存失敗で下書きを消さない。業務データの自動変換・保存は行わない。

既存の `screen_changed` / `PaneState.last_screen` を使う。nativeは画面名を文字列として
保存し、GUIが既知の値だけを復元する契約のまま。保存schemaや業務正本は変更しない。
切替は `screen` と `pinned` だけを変え、積算案ID・STEP・チャット状態を保持する。
`ProjectWorkflow` とチャットは画面切替でunmountしない。積算画面は再入場時に選択案を
読み直すため、資料プレビューや比較元の版等の画面内部状態までの保持は保証しない。

共通枠の役割は、creo-uiの構成でいうupEdge=ヘッダ、leftEdge=案件/資料、
center=パッケージ、rightEdge=継続チャットに対応する。この変更は既存のCSS gridで実装し、
Scene（名前付き配置）・Pane・Layout・FrameのAPI導入とパッケージ登録を混同しない。
幅1000px以下では全パッケージでチャットを下へ配置し、左右の設定値自体は維持する。

### 検証と境界

- Bunのヘッダ操作と画面設定の往復で、選択表示・未選択案件・既存導線との整合を確かめる。
- `node apps/desktop/ui/scripts/test-package-switcher.mjs [PNG保存先] [幅]` は実AppをWKWebViewへ
  載せ、IPC境界に専用fixtureを置く。10項目と区分グループ、準備中表示と区分、共通画面への復帰、案件別復元、
  再mount、チャット下書き・実行中表示・積算案/STEPの保持、更新命令が出ないことを検証する。
- fixtureは実案件・会話エンジンを動かさない。実native保存の検証は `mise run check` の
  既存PaneState保存テストと区別する。常用アプリの差替え・配布はこの変更の到達点に含めない。

2026-11-05: lead laneで8種類の登録と切替・入口を追加。狭幅の上下配置を全パッケージへ適用。

2026-11-06: 利用者の画像指定で、案件名の直後に共通3画面と8パッケージを一つのセレクトとして配置。常設の共通画面ボタンと「パッケージ」の表示ラベルを外し、アクセシブル名を「画面を切り替え」とした。画面IDと案件別保存契約は維持。

2026-11-06: 積算を6STEPへ一本化。既存作業タスクとCADからの引き継ぎを積算内へ統合し、旧画面の復元を新画面に接続。

2026-11-07: 画面選択を「共通」4項目と「専門パッケージ」6項目の見出し付きグループに分けた（design 38 単位1）。図面レビュー・成果品と納品は共通へ移し準備中のまま。画面IDと案件別保存契約は維持。

### カードによる画面選択

起票: 設計記録。`ScreenPicker`は`SCREENS`の10項目を
縦一列のカードとして表示する（2026-11-07以降は「共通」「専門パッケージ」の見出し付きグループ、design 38）。
名称・説明・準備中表示に加えて、Phosphorの同梱SVGを使い、
外部画像の取得は行わない。現在画面は`screenEntry`から導出し、別の選択状態を持たない。

トリガーは`aria-haspopup="menu"`、項目は`menuitemradio`で選択状態を伝える。
クリックでは現在のカードへ、上下キーで開く場合は先頭・末尾へフォーカスする。
メニュー内は上下・Home・Endで移動し、選択・Escapeでトリガーへ戻る。
Tabは通常のフォーカス順へ戻し、外側のpointerdown・focusin、案件名・画面変更でも閉じる。
listenerは破棄時に解除する。カード内へ操作ボタンを入れ子にしない。

メニューはトリガーの下に固定配置し、幅・高さをviewport内へ制限する。
高さが足りない場合はメニューだけをスクロールし、キーボード移動先を表示範囲へ送る。
`test-package-switcher.mjs [PNG保存先] [幅] [高さ]`で実WKWebViewの縦配置・画面内への収まり・
末尾カードへの到達を検証する。既存のチャット下書き、案件別復元、積算案・STEP保持も同時に確認する。
- 2026-11-13: Portal を App から分離。3D モデルを `apps/portal/public/models/` に同梱、Dockerfile を `apps/portal/` へ移して
  context をこのディレクトリだけに、文面を現状（macOS デスクトップアプリ、一般配布前、自分の Claude / Codex）へ。
  `portal.test.ts` 6 件、実 WKWebView（1280×900 / 390×844、image と public/ の両方）を通過。live への配備は 運用環境で未実施。
- 2026-11-13: トップの 3D を線画（隠線処理）に。実 WKWebView で 1280×900 / 390×844 / 1024×768 / 820×1180 / 1600×900 を
  撮って文字との重なりを確認。面を塗る描き方に戻る・引くと線が見えなくなる、のどちらでも検査が落ちる（見える線の画素の割合）。
- 2026-11-13: Portal の分離版（972fdae、05:44Z）と線画版（b57130a、06:01Z）を 本番環境へ配備。どちらも実 WKWebView で
  `https://gfp.works` を確認して合格、live が配る 7 ファイルが nightly と一致。edge の振り分けの整理は 保留
  （worker の Caddy の再起動が要るため、次の再起動の機会に合わせる）。
- 2026-12-26: Portal（`/` および `/docs/`）を刷新（`mem_1CiNxa9J1oYXu6ZtziQfTb`）。`apps/portal` 単独 context の自己完結契約は維持したまま、山岳写真背景 WebP を `public/backgrounds/` に同梱し、撮影者クレジット `Photo: noraneko (Takanori Sato)` と `Apache-2.0` 対象外の権利境界を `apps/portal/NOTICE.md` に明記。トップの `residence14.glb` は壁の L 字延長・T 字トリム（突き当て小口省略）と `HalfFloatType` 法線＋平面距離（`dot(worldPos, normal)`）後処理輪郭シェーダで CAD 清書と同原理の線画に刷新し、順不同の 5 レンズ（`資料を整える` / `形をつくる` / `数量を拾う` / `見積もる` / `法令を照らす`）と 3 系統 Agent（`Gemini` / `Claude` / `Codex`）、GitHub Releases ダウンロード導線を整備。使い方ページには日付・版を含まない固定スロット `/assets/screens/workspace.webp` と `DISCLAIMER.md` 補助資料境界を配置。
- 2026-12-26: Portal のダウンロード導線を 1 クリック直ダウンロード化（`mem_1CiQUw2y6UMfNL7BfuaQrR`）。`public/assets/releases.js` の純関数 `resolveLatestInstallers` で GitHub 公開 Releases API から macOS（`.dmg`）・Windows（`.exe`）それぞれの最新安定版アセット URL を独立解決し（版つきファイル名を維持したまま直リンク化・`sessionStorage` 15 分キャッシュ）、API 不達時は既定の `releases/latest` ページへ自動フォールバックする構成を追加。
