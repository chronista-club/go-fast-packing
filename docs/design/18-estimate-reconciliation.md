# 18. 出典を持つ照合記録

> **Status**: Draft
> **Related**: [spec 18](../spec/18-estimate-reconciliation.md)、[design 01](01-estimate-foundation.md)、設計記録
> **対象**: `crates/gfp-estimate-core/src/session/`、`crates/gfp-estimate-core/src/storage.rs`、`crates/gfp-estimate/src/estimate_session/`、`crates/gfp-estimate/gfp-estimate.kdl`

## 所有と実装単位

`EstimateSession.reconciliation` に対象ごとの記録を置く。セッションが資料の版と明細を束ねる
既存の保存単位なので、別のscope.jsonやPDFのextractへの自由なキー追加は行わない。
図面の形を表すcad-core::Projectとも分け、見積ごとの工事範囲を他の見積へ自動伝播させない。

実装は次の二単位に分ける。同じ設計と共通型を使い、判定を各入口へ複写しない。

1. 出典付きの読取・判断・明細対応の保存、版上げ、入力検証、MCPでの編集と読取。
2. 現在の記録と明細からの照合、再確認、積算士への案内、MCP経路での検証。

## 保存するもの

対象はUUID v7のIDと名前を持つ。IDは明細IDとも資料IDとも別で、名称を変えても保つ。

| フィールド | 内容 |
|---|---|
| `drawings[]` | 図面にある機器・除却物の読取 |
| `scope[]` | 工事範囲の読取とincluded / excluded / blank / not_listed / unreadable |
| `links[]` | 対応明細IDと、対応を記録した時のcategory / name / spec / unit / sources |
| `decision` | 確認後のincluded / excluded、空でない理由、資料がある場合の出典 |

読取には既存の`SourceRef`、text / vision / manualの方法、読んだ内容、clear / uncertainの
読取確度を保存する。clearは記録者の読取判定であり、人による批准や数量の確定を表さない。
画像は重複保存せず、資料ID・ページ・領域から既存のRenderRegionへ戻れるようにする。
空欄の読取内容には、空欄と判断した行・列などを記す。not_listedには確認した表の範囲を記す。
資料を探していない状態をnot_listedで代用しない。

`SourceRef`の資料ID・1始まりページ・領域比率を検証する。現在のSourceRefと同じく
ページ総数までの検証は行わない。文書IDは資料のsha256へつながり、差替資料は新しいIDになる。

範囲表のA/B/C工事等をincluded/excludedへ読む時は、この見積が担当する区分を確認する。
その対応が分からない場合はuncertainとし、勝手にincludedへ変換しない。

## 対応関係と再確認

Agent が名前や仕様を読んで対象を同定し、明細IDを明示する。保存側がその時点の明細の名前・仕様・
工種・単位・出典を写す。読取時にいずれかが変わっていたらリンクを未確認として扱う。
数量・単価だけの変更は対象の同定を変えないため、このリンクは保つ。数量不足の判定は別の作業。
一つのまとめ行が複数の対象を含む場合も、各対象で明示して対応を記録する。

資料の読取と確認後の判断は別物にする。name / drawings / scopeの変更時は古いdecisionを外す。
name / drawingsの変更時は以前のlinksも外す。同じ更新のitem_idsで再対応できる。
同じ更新でdecisionを新しく明示した場合だけ、新しい読取に対する判断として保存する。
資料参照切れの読取・判断は判定の根拠にせず、参照切れをwarnで知らせる。明細の削除も同様。

## 編集の契約

既存UpdateSessionのpatch.reconciliationにaction=add / update / deleteと変更内容を渡す。
変更にはGetSessionのexpected_revisionを要求し、flock内で読み直したセッションと一致しなければ
無変更で拒否する。セッション全体の配列を後勝ちで置き換えず、対象一件を編集する。
入力の未知キー・不正なenum・空の対象名・読取内容・判断理由・未所属の出典・明細IDを拒否する。
出典sourceと領域regionの未知キーも、照合編集の入口で検査する。

addはnameと読取、updateはidと変更フィールド、deleteはidを受ける。item_idsは保存側でlinksに変換する。
GetSessionは記録そのものと導出flagを返し、UpdateSessionも編集後の記録一覧を返す。
Readは保存を変更しない。書込成功時は既存の
SessionChangedを通知する。KDLとMCPの説明は揃える。凍結中のWeb画面やREST編集APIは増やさない。
既存の資料削除は読取記録を保持し、参照切れを導出する。削除の応答では影響する記録も伝える。

## 判定

coreの純関数をsession::derived_flagsから呼ぶ。新しいcheckをDERIVED_CHECKSに登録し、
読取と書込の両方で再計算する。全て`field=reconciliation.<id>`とし、対象と出典をmessageへ含める。

| check | 意味 |
|---|---|
| `drawing_item_missing` | 図面に実体があるが対応明細が未確認、範囲の記録もない |
| `scope_undefined` | 範囲が空欄・該当行なし・判読不能、または明細対応済みだが範囲未読 |
| `scope_conflict` | 含むと別途の競合、別途と図面実体の併存、別途対象の計上 |
| `scope_item_missing` | 含む対象の対応明細が未確認 |
| `reconciliation_reference` | 資料参照切れ、対応明細の削除・同定内容の変更 |
| `reconciliation_reading` | 読取が不確かで確認を要する |

有効なdecisionがあればそれを使う。なければclearな範囲の記載を使い、含むと別途があれば競合とする。
空欄は含む指定を否定しない。明確な範囲指定がないとき、空欄・該当行なし・判読不能は未定義にする。
excludedの記載と図面実体が共存する場合は、理由付きのdecisionがあるまで確認を残す。
decision=excludedでも対応明細が残っていれば計上範囲の確認を出す。
uncertainな読取は実体や範囲の確定に使わず、別の読取確認を出す。

## 保存版と検証

永続化キーを加えるためsessions.jsonをv5からv6へ上げる。旧版は空のreconciliationとして読み、
既存の起動時移行でv6へ保存する。v5までのアプリはv6の書込を拒否するため、配布時は
gfp-appとgfp-estimateを同じ版へ揃える。既存の版保護・キー固定テストも更新する。

REDはJSON経由で追加記録が落ちること、必要な指摘が出ないことから確認する。
コアの状態表に加え、storeの保存・競合・失敗時無変更と、MCPの編集→読取→再確認を検証する。
図面読取の網羅性や人の判断の正しさを決定論チェックで保証したとは報告しない。

## Status log

- 2026-10-27: 元のB-5/B-6と現行実装を照合。ユーザーが「記録と照合から進める（推奨）」を選択。
  保存と検出を二単位に分け、共通設計に着手。キーワード自動収集は対象外。
- 2026-10-27: B2-1の保存・検証と、
  B2-2の導出チェックを実装。
  追加テストで失敗を確認してから実装し、コア180件・サーバ159件が成功（既存の外部DB等9件はignore）。
  コアClippyは警告をエラーにして成功。サーバClippyは終了コード0、新規モジュールの警告なし。
  架空データを使った実stdio MCPで、v5移行、記録・照合、古いrevisionの拒否、再起動、資料削除を確認。
  インストール済みのv5対応バイナリがv6の読取・書込を拒否し、ファイルを変えないことも確認した。
  実案件での読取の網羅性、新しい機能のGUI表示、配布アプリへの反映は未確認・未実施。
- 2026-10-27: team-bのMoody Bluesレビューで、対応明細だけが参照する資料を外した際の
  影響件数漏れと、出典・領域の未知キーを黙って落とす経路を修正。
  回帰テスト2件のRED→GREENを確認し、コア180件・サーバ161件が成功（既存ignore 9件）。
  実stdio MCPでも影響件数1件と、図面・範囲表・判断それぞれの不正な出典入力を
  ファイル無変更で拒否する9通り、正規フィールドの保存を確認した。
