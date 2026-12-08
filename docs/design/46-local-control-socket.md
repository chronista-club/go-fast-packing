# 46. gfp-app の Unison Control チャネル（`gfp-app-control.kdl`）

> **Status**: Draft
> **Related**: spec 46、設計記録
> **対象**: `apps/desktop/native/gfp-app-control.kdl`、`apps/desktop/native/src/control.rs`、`apps/desktop/native/src/app.rs`、`apps/desktop/native/src/main.rs`、`apps/desktop/native/Cargo.toml`

## 構成

- `apps/desktop/native/gfp-app-control.kdl`: `club-unison` の KDL スキーマとして `"control"` チャネルの 5 リクエスト（`Status`, `OpenCase`, `Attach`, `Navigate`, `Submit`）を定義。
- `apps/desktop/native/src/control.rs`:
  - `ProtocolServer::with_identity("gfp-app", env!("CARGO_PKG_VERSION"), "works.gfp.app")` を構築し、`enable_discovery(include_str!("../gfp-app-control.kdl"))` を有効化。
  - `"control"` チャネルを登録し、受信したリクエストを `app.rs` の `ControlSender`（mpsc チャネル）へ中継して `echoes_create_project` / `echoes_attach` / `echoes_submit` / `PaneState` 更新を実行する。
  - `run_cli(args)`: `gfp-app --control <Method> [<json>]` で `<app_support>/unison-control.addr`（または `--addr` / `GFP_CONTROL_ADDR`）へ `ProtocolClient` で接続し、`"control"` チャネルを叩いて応答を出力する。

## やってはいけない

- ループバック以外の外部インターフェース（`0.0.0.0` や `[::]`）で `"control"` チャネルをリッスンしない。
- WebView 側の表示更新を飛ばして裏の store だけを書き換えない（必ず `echoes_attach` / `pane_navigate_to_js`（`navigate: true` 付き `gfp:pane-state`）/ `EchoesEvent::UserMessage` を通して画面と状態を一致させる。初回復元用の `pane_state_to_js` を `Navigate` に流用すると WebView の `paneRestored` ガードに弾かれるため区別する）。

## Status log

- 2026-11-29: 設計記録。`club-unison` + `gfp-app-control.kdl` による `"control"` チャネルと `gfp-app --control` クライアントを実装。
- 2026-12-08: `Navigate` 配信を `navigate: true` 付き `gfp:pane-state`（`pane_navigate_to_js`）に分離し、初回 attach 完了後（`paneRestored === true`）でも画面遷移が即時反映されるよう修正。
