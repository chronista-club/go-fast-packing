# 04. 案件表示の制御と失敗通知

> **Status**: Draft
> **Related**: 設計記録、[共通基盤](01-estimate-foundation.md)、[PDF実行制御](03-pdf-execution.md)
> **対象**: `gfp-app/src/app/case_view.rs`、`gfp-app/src/sources/service.rs`、`web-bundle/src/project-view.ts`、`gfp-estimate/src/estimate_session/mcp/reply.rs`

## 責務

`app.rs` はwindow・IPC入口・Chatの接続を組み立てる。案件の資料・工程・図面の読取と通知は
`app::case_view` に分離する。`ViewHost` は画面設定の保存キューと描画枠を所有する。
`EchoesRuntime` に資料スキャンの状態を置かない。

`App.tsx` はDOM listenerと描画componentの配線を持つ。案件表示の状態遷移は
`project-view.ts` が担当し、Chatのfold・engine・認証・DOMへ依存しない。

## 切替と応答の寿命

- 案件の切替経路を`activateProject`へ揃える。以前の画面pin・チャットの開閉・ページ画像・描画中の印を
  引き継がない。チャットの左右は既存規約どおり好みとして引き継ぐ。復元まで画面は新案件の工程に追従する。
- 描画はWebViewごとの乱数prefixと連番からなる`request_id`を付け、nativeが成功/失敗の両方で返す。
  active project・現在の要求番号が一致した応答だけ採用する。切替、再試行、WebView再生成前の応答は捨てる。
- 受領図のsnapshot IDが変われば、同名PDFの画像と未完了要求を無効化する。
- 図面描画の実行枠はblocking taskが保持する。UI側で応答を無効化しても実作業は継続し、
  PNGのディスクキャッシュを利用できる。強制中断や新たなqueue上限は今回追加しない。

## 保存と失敗

画面設定の書込は`ViewHost`のキューで受付順に実行する。`ProjectStore::set_pane_state`は
候補を保存した後だけメモリへ反映し、失敗と未知の案件をResultで返す。
`gfp:pane-saved`は`project_id`・`request_id`・`error`を運ぶ。画面には保存失敗と再試行を出し、
該当する最新の保存成功だけでエラーを消す。古い成功通知で新しい失敗を消さない。
既存paneコマンドのrequest_idは省略可能とし、旧入力も読める。新しいbundleとnativeは同時更新する。

`SourcesLedger::load`は不在だけを空台帳とし、I/O・構文・新しすぎる版の失敗を返す。
読取の副作用だった自動退避/再生成を止め、人が確定した情報を元の場所に残す。
自動修復は行わず、元ファイルを保ったまま明示的に修復して再読取する。

`sources::service`は同一プロセス内の台帳更新（読取→変更→保存）を直列化する。
高コストのスキャンはロック外で行い、保存前に読み直して、人が更新した受領日などを保持する。
保存失敗は成功のsnapshotとして通知しない。UIは前回の表示を残してエラーを示す。
スキャンの二重起動guardは実作業が所有し、正常終了・失敗・panicで解放する。
複数プロセス間の排他やディレクトリの外部変更までを保証するものではない。

工程の資料/積算/納品読取エラーは既存の`store_error`へ集約する。不正な納品行は理由を示し、
読めた行を保持する。workerの失敗や未接続の案件フォルダも、正常な空案件へ変換しない。
共通の工程エラー表示を置き、積算画面以外でも失敗を見えるようにする。

## 共通MCPのツール結果

MCPは`ToolReply::Success` / `Failure`で本文と成否を持ち、`CallToolResult`への変換で
失敗を`isError=true`にする。本文の「Error:」やJSONのキーを解析して成否を推測しない。
既存の本文JSON・テキストと正常な画像応答は維持する。読めない一覧、未知の対象、入力拒否、
保存/抽出/描画の失敗が対象。CSVが既に確定した後の台帳警告や、削除の確認プレビューは
成功した操作の補足として維持し、自動再試行による重複納品を誘発しない。

## 検証と限界

回帰は純粋な状態遷移と実ファイルのI/O障害で確認する。既存のnative/TSテストも維持する。
`mise run check`は必須。実機の案件切替・画面設定の再起動復元・エラー表示の見た目は別途確認する。
Chatのattach/replay順序、エンジン制御、Codex固有の接続は後段。
REST/MCP/Unisonの業務処理全体の共通化もこの設計には含めない。

## やってはいけない

- 失敗を`unwrap_or_default`で正常な空案件に変換しない。
- 読取だけで資料台帳を退避・削除しない。保存できない候補を復元値にしない。
- 表示対象のproject IDだけで過去の描画応答を受け付けない。
- 画面設定の保存結果を、画面stateの再適用として返さない。後着した応答で人の選択を戻さない。
- scan guardを重複時に生成して捨てない（`then_some`の先行評価で同じMutexへ再入した）。

## Status log

- 2026-09-14: ユーザーの「1、2を進めよう」でapp/UI制御と失敗通知を整理。第1〜3便はnightlyへマージ済み。
