# 34. 同じ保存版から数量の記録有無を表示する

> Status: Implemented（保存済み結果の読取単位）
> Related: spec 34、design 24・27・32・33

## 保存型と読取

schema10を変更しない。SessionItemはquantity/unit/quantity_confidence/price_basis/note/sourcesを持つが、
モデル・式・入力・控除・独立検算と算定状態の構造化欄は持たない。
既存native ItemViewのquantityは欠落時0へdefaultするため、数量拾い画面はその既定値だけで判断しない。

project_sessionが同じraw snapshotからItemView.quantity_evidenceを投影する。
value/unit/confidence/legacy_confidenceをOptionで受け、欠落を0や確定へ昇格させない。
表示専用でありSessionItem/CaseFileの保存内容は変えない。

## UI

Quantitiesは対象一覧と選択詳細を持つ。選択は案件ID/案ID/表示版で分け、名称で合併しない。
数量欄が存在すれば保存値を表示する。0は保存値0、未算定/対象外の状態は記録なし。
根拠メモは原文のまま表示し、式らしい文字列も構造化済みとは扱わない。

旧quantity_confirmation等のflagはfieldがitems.<完全ID>.quantity等に一致する時だけ対象へ結ぶ。
対象非特定flagは案全体として分ける。履歴導入前の既存snapshot内flag導出は維持し、
履歴は当時の保存flagを使う。表示で再計算/解除/保存を実行しない。

U6の対象IDとU7のbasis.itemsのIDは関連の根拠であり、数量計算が依存した版の証拠ではない。
U7固定基準と現在上流の比較結果を表示するが、その基準で数量を算定済みとは言わない。
PDFは既存DocumentViewerと保存版の境界検証を通す。

## 試験

欠落と0、明示/旧共通確度、メモ内式の非構造化、完全ID照合、同名対象、案/履歴切替、
遅延応答、PDF不足/頁不正、正本bytes不変と更新IPCなしを検証する。
架空実Appで対象/根拠/PDF/不足/現在と履歴/再起動を観測する。

## 後続の土間計算で決めること

対象IDと計算記録ID/版、モデル・式・ルール版、入力寸法と単位、控除相手/範囲、丸め前と計上値、
検算の独立経路、U7基準への依存参照と再計算範囲、明示採用、schema互換/旧writer拒否。
今回その保存型を先取りしない。

## やってはいけない

- 欠落を0へ、0を未算定/対象外へ読み替える。
- 自由記述の数式/寸法/控除を計算記録へ昇格する。
- 数量確度を単価確度で代用する。
- 項目名の一致や部分IDで前提/flag/基準を別対象へ結ぶ。
- 保存された確認待ちを閲覧操作で解除する。
