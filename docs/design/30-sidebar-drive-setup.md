# 30. Drive入口・設定と案件準備の共通化

> **Status**: Draft
> **Related**: spec/guide 30、design 15/23、設計記録
> **対象**: `apps/desktop/native/src/case_setup.rs`, `app/case_open.rs`, `drive_settings.rs`, `box_drive.rs`, `crates/integrations/gfp-case-store/src/store.rs`, `apps/desktop/ui/src/App.tsx`, `shell/components/`, `workspace/components/`

## UIと設定

SidebarはDriveの取得を行わず、フォルダアイコンでBoxDiscoveryをCenterにmountする。
既存の作業画面は非表示にして保持する。歯車には従来の設定に加えStorageとToolStatusを置く。
MCPの異常は歯車の隣の入口から確認できる。

DriveSettingsは開いたときだけ `drivesettings` IPCで現在値を取得する。
OS pickerはメインスレッドで実行し、キャンセルでも状態を返して待機を終える。
`<support>/drive.kdl` に `gfp-preferences version=1`、モデル版1、絶対rootを保存する。
解決順は `GFP_BOX_DRIVE_ROOT` → 保存したroot → OS既定値。環境変数がある場合は
設定の変更を無効にする。保存済み設定が読めない場合、既定値へ黙って戻らない。
起点が変わったら開いていたブラウザを閉じ、古い相対IDを別の起点で使わせない。

## 案件を開く

BoxとOS pickerは `caseopen` IPCを共用する。request_idと、pathまたはfolder_idを渡す。
Boxは起点直下の案件に限定し、OS pickerは絶対パスを使う。最終要素のリンクを拒否し、
実パスを固定する。準備処理はアプリ内で同時に一件だけ実行する。

1. 既存ファイルを読取だけで検査。各モデル、版、積算のmapキーとIDを検証する。
2. 現行ならそのまま、新規なら必要な台帳を準備する。
3. 旧JSONならpath・fingerprintを返し、確認画面を出す。この段階では登録しない。
4. 「変換して開く」はそのpathとfingerprintを付けて再要求する。
5. 準備・読戻し検証が成功した後だけPrepared.register → echoes_attachへ進む。
   同じ実パスの既存行が一つなら再利用し、会話IDとengineを保持する。以前の失敗で読めない行もここで復帰する。複数行が同じパスを指す場合は自動統合せず停止する。

UIはrequest_idが一致する応答だけを受け取る。処理中は確認画面を閉じられない。
エラー時は選択したフォルダを保持して案内を表示する。成功時の保存先表示はproject_idと
結び付け、他案件では表示しない。

## 初期化・変換の保存境界

対象は `GFP/project`、`sources`、`estimate/sessions`、任意の`tasks`、`box-source`。
既存KDLはCaseFileを通して参照解決・検査する。未変換JSONが一件でもあればlegacyとし、
現行KDLとの混在は拒否する。すでにKDLがある場所の旧JSONは通常I/Oと同じく参照しない。
JSONは各64 MiBまで。値をserdeモデルで検査するが、その型へ再シリアライズせず、
元ValueをKDLへ写して未知フィールドも保持する。

fingerprintは実パス・ファイル種別・現在値・旧JSONの元バイト列から作る。
全候補を先にencode/decodeで照合し、次の順で公開する。

- `GFP/.setup-pending` を排他的に新規作成する。
- 旧JSONを `GFP/.setup-backup/<相対パス>.json` へ新規保存し、元ファイルと再照合する。
- 対象ごとの `*.kdl-migration` 停止印を作る。
- `*.setup-new` に書き、読戻しValueが元と一致したものだけno-replace renameで公開する。
  Projectは最後に公開する。既存KDLを置換しない。
- 旧JSONが変わっていないことを再確認し、個別停止印、最後に全体の停止印を外す。

CaseFileは自身の案件境界内の親ディレクトリに `.setup-pending` がある間、読取・保存を
拒否する。公開途中・失敗後の部分的なKDLを正常な案件として扱わない。
失敗時は元JSON・バックアップ・停止印を残し、自動rollbackや自動再開をしない。
Box同期や旧JSON専用の他アプリの書込をロックするものではない。確認後に変わった入力は停止する。
電源断時の永続性・Windowsのファイル操作は別途実機確認が必要。

## やってはいけない

- 失敗したProjectStore.createの戻りIDだけで成功を判定しない。事前検査と保存先一致が必要。
- 変換を資料ブラウザの閲覧、通常read、アプリ起動に隠して実行しない。
- KDL不在・旧データ不明・停止印の残存を、空の案件として初期化しない。
- 元JSONやバックアップを自動削除しない。旧版との並行編集をサポート済みとしない。

## Status log

- 2026-11-06: 共通準備経路、停止印、値照合とバックアップ、Drive設定を実装。
  旧JSONを含む実案件の一時コピーで変換を検証。実案件への適用は未実施。
