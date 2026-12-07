# 02. 招待・ロール・承認のJSON保存

> **Status**: Retired（ローカルファースト純化に伴い旧 HTTP 層の招待・ロール・承認 store と `json_file` を撤去）
> **Related**: 設計記録、[共通基盤](01-estimate-foundation.md)

## 問題

3つのstoreはメモリのwrite lockを外した後にsnapshotを作り、固定の `.tmp` へ保存していた。
並行要求は一時ファイルや保存順序を競合させる。保存失敗時にもメモリ上の招待消費・権限・承認が残る。
Approvalのopenは既存データも無条件に書き直していた。

## 責務

`gfp-estimate::json_file::JsonFile<T>` が読取・保存・同一instance内の更新排他を所有する。
各storeは型と業務操作だけを持つ。用途固有の入力判定・並び順・時刻は各storeに残す。
JSONは既存のmap/listをそのまま使う。積算sessionsの版・flock・移行方式は変更しない。

更新はwrite lockの内側で現在値を複製し、候補を変更する。変更不要なら書かない。
候補は保存先と同じディレクトリの一意なtempへ書き、sync後に原子的に置換する。
成功後だけ候補をメモリへ公開する。この間は読取もcommit完了を待つため、対象は小規模storeに限定する。I/Oとserializationはblocking poolで実行する。
開始済みのcommitは呼出元のキャンセルから独立して保存とメモリ公開まで進める。
失敗は呼出元へ返し、候補とtempを破棄する。失敗した操作の再試行を妨げない。

openは既存ファイルを変更しない。空ファイルは空のstate、無いファイルも通常は空のstate。
Approvalだけはファイルが無い場合に従来の3件のseedを保存する。読取不能・不正JSONはエラー。

## 保証の範囲

mainが1つずつopenしてArcで共有する、現在の単一サーバ構成を対象にする。
別instance/別プロセスから同じpathを変更すること、複数storeを跨ぐ一括commitは保証しない。
renameの原子性に依存し、電源断に対するディレクトリエントリの永続性までは保証しない。

## 検証

- 保存先が書けないとき、招待消費・権限変更・承認がメモリに反映されず、復旧後に再試行できる。
- 並行grantは全件成功し、再open後も全ユーザーが残る。
- commit中の呼出元キャンセルでも保存とメモリが一致する。
- 既存Approvalファイルをopenしてもbytesを変えない。欠損seedと既存round-tripを維持する。

## やってはいけない

- メモリ公開と保存を別々の排他区間に分けない。
- 一時ファイル名を保存先の拡張子置換だけで作らない。
- 書込エラーを成功や空データへ変換しない。
- この仕組みを複数プロセス向けのlockとして流用しない。

## Status log

- 2026-09-13: 共通整理の第2便として着手。第1便PR #101のCIはRust/Webとも成功。
- 2026-09-13: 保存失敗・並行更新・openの副作用の5件と、commit中キャンセル1件の失敗を先に確認。
  修正後のbackend全体は139件成功（9 ignored）。既存JSONと公開APIを維持。
  CI対象に親 `refactor/**` branch向けPRも加え、native stackの各差分を検証する。
  Clippyは終了コード0。共通 `json_file` の診断は無し、既存のsort_by/dead_code等の警告は残る。
  変更したRustファイルのformat、CI YAML構文、差分検査も通過。
