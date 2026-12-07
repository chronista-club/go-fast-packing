# 積算の履歴・採用原本

> Status: Active

## 契約

実際の更新を契機に、更新前後の積算案とその採用PDFを案件内へ保存する。
起動・閲覧では移行せず、既存の選択案・版番号を変更しない。旧案の初回更新は
更新前の版をbaselineとして保存する。新規案は初期版を保存する。

`GFP/estimate/sessions.kdl` のschema 7は、sessionsと同じ原子的な索引に
`history`（案ID→current snapshot、head record、deleted）を保持する。
削除済み案の履歴参照も保持する。案のモデル自体には保存I/Oの情報を混ぜない。
履歴導入済み正本を案件指定なしのwriterで更新することは拒否する。

- `history/snapshots/<sha256>.kdl`: target、session、採用資料の内容参照。
  session内に資料ID・元の名前/パス・受領snapshot IDを保持する。
- `history/entries/<uuid>.kdl`: core update契約のentry、previous参照、before/after snapshot参照。
- `source-versions/<sha256>.pdf`: 同じ内容だけ共有し、論理資料IDは統合しない。

既存の原本resolverで取得したfd由来の一時コピーを、期待hash/sizeと照合して保存する。
完成した候補はno-replaceで公開し、全検証後にsessions索引を原子的に置き換える。
途中停止の候補は未採用であり、索引の参照以外から履歴を推測しない。GCは行わない。
CaseFileの排他下で現在値の読取・更新・履歴準備・索引公開を一単位にする。
参照鎖のhash、target、revision、snapshot接続を検証し、破損時は更新を止める。

## 表示

選択した案の採用済みの鎖だけを一覧・閲覧し、任意の二版の数量・単価・金額・範囲を比較する。
過去版の閲覧は読取専用。履歴の採用・復元は今回の対象外。
元PDFが差し替わっても、保管済みPDFの検証に成功すれば過去版を読める。

## Status

- 2026-11-04: 実装。Rust/UI回帰テスト、Moody Bluesレビュー、署名済みmacOSアプリの隔離fixtureで更新・保管・過去版閲覧・比較を検証。実案件120mm案244は保持。Windows実機・複数PC同時更新は未検証。

## U5の閲覧専用metadata経路

`Archive::versions_metadata` は採用鎖・snapshot hash・target・版・資料ID/hash/size対応・hash形式・PDF size上限を検証し、PDF実体の検証のみを分離する（design 29）。
この戻り値はPDF実体未検証。資料ごとの検査結果を表示し、描画前には同じFDから写したbytesを期待hash/sizeで検証する。
`versions` / `snapshot` と更新経路は引き続き全PDFの強検証を行い、欠落・改ざんを拒否する。

## Status log

- 2026-11-05: U5向けの閲覧専用metadata経路を追加。1件のPDF欠落で案と他資料の閲覧を失わず、既存更新の強検証は維持する。
