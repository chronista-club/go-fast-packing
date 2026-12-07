# 46. gfp-app の Unison Control チャネル（`gfp-app-control.kdl`）

> **Status**: Draft
> **Related**: spec 24、spec 39、spec 45、design 46、設計記録

起動中の `GFP.app`（`gfp-app`）に対して、外部の開発 Agent や CLI から **KDL（`unison-protocol`）で定義された Unison `"control"` チャネル** 越しに案件の登録・切替・画面移動・チャット指示投入を行えるようにする。

## 要件

### REQ-CTRL-001: KDL プロトコルスキーマと Unison Hailing Discovery
`apps/desktop/native/gfp-app-control.kdl` に `protocol "gfp-app-control"`（`namespace "works.gfp.app"`、`channel "control"`）を KDL で定義し、`unison::ProtocolServer::enable_discovery` に登録する。

### REQ-CTRL-002: ローカルループバック限定とアドレス記録
`ProtocolServer` はローカルループバック（既定 `[::1]:0`、環境変数 `GFP_CONTROL_LISTEN` で上書き可）にバインドし、確定したローカルアドレスを `<app_support>/unison-control.addr` に書き出す。

### REQ-CTRL-003: `"control"` チャネルの 5 リクエスト
1. `Status`: `active_project_id`、各案件の `id` / `name` / `engine` / `case_dir` / `busy` / `pane` を返す。
2. `OpenCase`: `case_dir` と `name`（および任意の `engine`）を受け、既に同じ `case_dir` の案件があればそれを `attach` し、無ければ新規登録して `attach` と資料台帳スキャンを開始する。
3. `Attach`: 指定した `project_id` をアクティブに切り替える。
4. `Navigate`: 指定した画面（`screen`, `estimate_step`, `estimate_session_id`, `cad_step`, `companion_open`）へ `PaneState` を更新し、WebView に即時反映する。
5. `Submit`: 指定した `text` を対象プロジェクトのチャットへ投入（WebView に `UserMessage` を描画したうえで `echoes_submit` を実行）する。

### REQ-CTRL-004: `gfp-app --control` クライアントモード
`gfp-app --control <Method> [<json_payload>]` で `<app_support>/unison-control.addr` を読み、`unison::ProtocolClient` で `"control"` チャネルに接続してリクエストを送受信し、結果の JSON を標準出力へ返す。
