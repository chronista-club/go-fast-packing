# 03. PDF実行制御

> **Status**: Draft（A4: 目次用の寸法取得をPDF単位に集約）
> **Related**: 設計記録、設計記録、設計記録、[共通基盤](01-estimate-foundation.md)
> **対象**: `crates/gfp-estimate/src/{pdf_jobs,pdf_worker,extract,main}.rs`、`crates/gfp-estimate/src/estimate_session/{mod,mcp}.rs`、`crates/cad-pdf/src/{process,index_sheets,render,table}.rs`

## 問題と責務

従来はPopplerの終了待ち・出力読取に上限がなく、RESTと一部のMCP/Unison入口では重いPDF処理を
async runtime上で直接実行していた。共通runnerとサーバの4枠・120秒の受付制御で、この境界を揃えた。
ただしpdf_oxideの抽出はblocking thread内で継続し、応答timeout後も停止できなかった。
4件ともハングすると全枠が戻らず、後続PDFも受付期限で失敗する。B3はこの抽出処理を回収可能にする。

`cad-pdf::process` は直接の子プロセスの起動・監視・回収を担当する。
`gfp-estimate::pdf_jobs` はサーバのPDF作業の受付・blocking poolへの移動・応答期限と取消を担当する。
`gfp-estimate::pdf_worker` はpdf_oxideによる抽出を別プロセスで行い、その終了と回収を担当する。
抽出アルゴリズム、座標、DPI、PNG、資料保存・台帳pinは各既存moduleに残す。

## Poppler

- コマンド1回の期限は60秒。stdinは閉じ、stdoutは16MiB、stderrは256KiBまで。
- pipeの満杯/EOF待ちを避け、stdout/stderrを一時ファイルへ流す。10ms間隔でサイズと終了を確認する。
- 終了後も上限+1 byteだけを読み、超過を成功や切り詰めたデータにしない。
- timeout・超過・監視I/O失敗では直接の子をkill/waitで回収する。一時ファイルはdropで掃除する。
- `ExecutionLimit` はIndexSheetsでvision fallbackへ変換せず、目次の走査を中断する。
- 通常のページ読取失敗は従来どおりneeds_visionを返す。

### 目次用のページ寸法

未キャッシュのIndexSheetsは、ページ数の取得に1回、走査範囲の寸法取得に1回のpdfinfoを使う。
後者は `-f start -l end` でまとめて取得し、ページ番号をキーにMediaBox寸法と回転角を結ぶ。
親から継承した/RotateもPopplerが解決する。ページの文字抽出には回転後の表示寸法を渡し、
タイトル欄の比率を従来と同じ座標へ換算する。pdftotextはページごとに1回ずつ使う。
正常なNページの走査でpdfinfoはN+1回から2回、Poppler全体は2N+1回からN+2回となる。
空の走査範囲はページ数取得だけで終わる。公開の単ページAPIとsha256目次キャッシュは変更しない。

一括取得の通常失敗、または特定ページの寸法が出力にない場合、そのページは従来どおり
pdftotextのbbox寸法を使う。ページ番号を詰めず、追加のpdfinfoも起動しない。
このfallbackでは回転ページの領域がずれうるという既存の制約が残る。
一方、寸法取得のExecutionLimitは走査全体を中断する。従来word層が握りつぶしていた
このエラーも、IndexSheetsでは通常の読取失敗へ変換しない。

## サーバのPDF作業

積算サーバの全PDF入口で同じ4枠を共有し、PDF作業1回の受付待ちを含めて120秒で応答を返す
（既存CreateSessionの期限を基準）。抽出は1資料ごと、readerは1呼出ごとで、複数資料の
要求全体や原本保存を含めた時間上限ではない。
枠は実際のblocking taskが所有する。timeout/cancelで応答が終わっても、childの回収前に枠を返さない。
入力のNamedTempFileも作業へ渡し、childの終了前に呼出元のdropで消えないようにする。
容量が埋まれば待ち、受付期限を過ぎた作業は開始しない。
エラー応答は既存REST/MCP/Unisonの形へ各adapterが変換する。

### pdf_oxideの抽出

`extract_upload` / `extract_path` は、実行中の `gfp-estimate` 自身を `--pdf-extract-worker <input> <output>`
で起動する。追加の配布バイナリやPATH探索は使わない。workerは認証・store・HTTP・MCPを初期化せず、
既存 `extract_drawing` をそのまま呼ぶ。1件の抽出が終われば終了し、常駐poolにはしない。
RESTのextract/estimate/session、MCPのCreateSession/AddDocument、UnisonのAddDocumentは共通入口を通る。

JSON結果は親が作るprivate一時ファイルへ書く。親はchildが成功終了した後だけ結果をデコードする。
stdout/stderrも一時ファイルへ流し、pipeのEOF待ちを作らない。結果は64MiB、stdout/stderrは各256KiBを上限とし、
超過・不正JSON・起動失敗・非zero終了を抽出エラーとして扱う。結果を切り詰めた成功や空の積算へ変換しない。
結果の一時ファイルは親が所有するため、workerを強制終了しても清掃できる。

監視には受付時からの残り期限を渡す。応答futureのdropは取消フラグを立て、blocking taskが10ms間隔で
期限・取消・出力サイズ・終了を確認する。失敗・panicでも直接のchildをkill/waitしてから、結果・入力temp・枠を解放する。
このworker内は子プロセスを起動しないので、Popplerの子孫process群の管理を兼ねない。
Windowsでは既存Popplerと同じCREATE_NO_WINDOWを指定する。

MCPの `notifications/cancelled` はrmcpの `RequestContext.ct` を取り消すだけで、handlerのfutureをdropしない。
CreateSession/AddDocumentは抽出を待っている間にこの通知を選択し、PDF作業のfutureをdropする。
抽出が終わって原本保存・store更新へ進んだ後の処理を、今回の取消で途中放棄しない。

## 限界と後続

スレッド内実行のままのPoppler reader作業は、応答futureが終わっても各コマンドの60秒監視で終了するまで枠を保つ。
今回の強制終了は積算サーバのpdf_oxide抽出に適用する。cad-pdfの直接利用・gfp-plan/gfp-audit等の別入口は変更しない。
Popplerの子孫process群の一括終了、PNG出力ファイル・プロセスの総メモリ量、ディスクのhard quotaは保証しない。
出力サイズの監視はポーリングのため、一時ファイルは検知までに上限を超えて増える場合がある。
Native側は既存のblocking実行を保ち、共通Poppler runnerの期限を適用する。

## 検証

実childを使い、遅延・大量stdout/stderr・非zero終了を検証する。
同期ゲートで裏作業を保持し、timeout/cancel後の枠と入力の寿命、終了後の再受付を確かめる。
抽出workerは実childの停止fixtureでtimeout/cancel、4枠の占有と回復、待機中の取消、異常終了・不正結果・出力上限を確かめる。
MCP取消は実transportの通知から確認する。生成PDFのworker結果は従来の同期抽出と照合し、抽出値を保持する。
生成PDFで実Popplerを動かし、描画PNGの寸法・回転後の座標・領域・目次の契約を確認する。
目次は0/90/180/270度・親からの回転継承・混在用紙寸法を持つ生成PDFで、単ページAPIと結果を照合する。
Unixの隔離test processで実Popplerへの透過wrapperを使い、全頁・範囲指定・空範囲・寸法取得失敗・
寸法欠落・文字抽出失敗・出力上限超過の起動回数を数える。プロセス全体の環境変数は書き換えない。
A4の手元確認では、88ページの生成PDFを案件フォルダの `scan_with_poppler` から読み、
nightly 18a1bc7と資料一覧・88ページの目次が一致した。pdfinfoは89回から2回、pdftotextは
双方88回で、Poppler全体は177回から90回になった。Windows上の計測と実業務図面の比較は未実施。
CIにもPopplerとcad-pdfの必須テストを追加する。業務資料fixtureに依存する既存テストは
資料不在時に内部skipするため、その成功表示を業務図面の互換性確認とは数えない。
デスクトップ実機の描画確認は別途必要。

B3では通常のdebugバイナリも、生成PDF・隔離したstoreと一時ディレクトリで確認した。
stdio MCPで4つの実workerを停止させ、取消通知で全ての終了・回収と後続4件の受付を確認した。
待機中の取消、worker異常終了、不正PDF後の回復、path/base64添付、RESTの抽出・セッション作成・添付、
一時ファイル清掃とローカル原本の不変を含む10項目が通過した。Windows上の実行とUnison実接続は未確認。
この確認は配布済みアプリの更新・UI操作・liveへの配置を含まない。

## やってはいけない

- 応答timeout時点で実行枠を空けない。
- 重いPDF処理をasync workerで直接実行しない。
- 上限エラーを空画像・空目次・needs_vision成功へ変換しない。
- callerが所有するtempへのpathだけをworkerへ渡さない。
- pdf_oxideを親のblocking threadへフォールバックしない。workerの起動失敗をハング可能な経路で隠さない。
- MCPの取消通知がhandlerを自動で中断すると仮定しない。
- 一括寸法の配列位置をページ番号とみなさない。寸法が欠けたページの後へ別ページの値がずれる。
- 一括取得の欠落や失敗で、ページごとのpdfinfo再試行を増やさない。

## Status log

- 2026-09-14: 共通整理の第3便として着手。#101/#102はnightlyへマージ済み。
- 2026-10-27: B3。期限切れ・取消後の受付失敗とMCP取消通知が届かないREDを確認。同一バイナリの抽出workerと親によるkill/waitへ移し、枠が回復することを確認。backendは169 passed / 11 ignored、cad-pdfは148 passed / 2 ignored（child fixtureを含む）。backend clippy・debug build、通常バイナリのMCP/REST 10項目も通過。レビュー・手元アプリへの反映は未実施、liveは変更しない。
- 2026-10-27: A4。4ページでpdfinfoが5回起動するREDと、寸法取得の上限エラーが中断にならないREDを確認。一括取得と表示寸法を受け渡す内部経路を追加し、同じ目次を2回のpdfinfoで返す。単ページAPI・既存の目次キャッシュは維持する。
