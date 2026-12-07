# 36. 数量採用・金額依存・旧writerの境界

> Status: Implemented（独立レビュー・架空実App検証済み、未リリース）
> Related: spec 36、design 25・27・35、設計記録
> 対象: crates/estimate/gfp-estimate-core/src/session、crates/integrations/gfp-case-store/src、crates/estimate/gfp-estimate/src/estimate_session、apps/desktop/native/src/estimate*.rs、apps/desktop/ui/src/apps/estimate

## 調査結果

| 現在のコード | 確認したこと | 必要な境界 |
|---|---|---|
| core `session.rs:SessionItem::amount` | f64数量×整数単価をroundし基本料を加算、飽和あり | 新管理行は整数/固定小数で円丸め、上限超過は拒否 |
| core `lib.rs:item_amount`、native `estimate.rs` | nativeは別の共通関数で再計算、core SessionItemとは重複 | 新しい明細量の表現と算術を両経路で一致させる |
| core `estimate/mod.rs:ancillary_item` | 本体×率の結果をquantity=1/unit_priceへコピー、率と対象IDなし | 旧noteを解析せず新規依存契約を明示保存 |
| core `session/strategy.rs` / `quantity_calculation.rs` | U7と数量の上流は資料/前提/回答/対象。単価だけでは数量計算は古くならない | 数量の有効性と価格依存の有効性を分ける |
| estimate `store.rs:with_write` | 全案decode→変更→履歴準備→CaseFile transaction | 他案を保持し、管理対象への旧明細操作を共通guardで拒否 |
| estimate `AddItem/UpdateItem/DeleteItem` | 各行と派生flagだけ更新。REST/MCP/channelは同じstoreへ到達 | 新モデル導入済み案の旧経路を安全に閉じる |
| estimate `DeleteSession` | 期待revisionと履歴はあるが案を削除可能 | 新モデル導入済み案は今回旧削除操作を拒否 |
| case-store `mutation::execute` | 期待revision/head、操作ID、排他、履歴を共通処理 | 新操作も同じ単位で全依存先を更新 |
| case-store `CaseFile::{save,transaction_optional}` | schema/codec/境界は検査するが金額依存の遷移検査なし | 保存前後の値を用いる共通の遷移guardを追加 |
| native `estimate_workspace` / `history::Archive` | 履歴は閲覧とsnapshot保持。積算import/restore業務APIは今回調査範囲では存在しない | 架空の既存APIを追加せず、低層save/transactionで旧snapshot上書きを拒否 |
| native `case_setup` | 既存KDLの検査と未作成正本の準備 | 既存管理案の上書き導線として流用しない |

## 保存型

schema12。未導入案では新キーを省略。読取でschemaを進めない。旧schema11実バイナリを保持し、
schema11読取とschema12拒否、実行前後のhash不変を検証する。

`EstimateSession.costing: Option<Costing>` は1案1土間モデルとする。

- `Draft`: 安定UUID、revision/saved_revision、土間calculation_id、材料/打設/固定/率ノード、
  全行の分類と理由、単価/基本料/率の根拠、包含範囲、通貨JPY、ルール版。
- ノード: item_idを一意に持つ。quantity源は土間結果、同量材料参照、固定1のいずれか。
  率ノードは明示した対象ID集合とrate_bp。名前/spec/noteは依存判定に使わない。
- `Adopted`: ID/revision/saved_revision、採用Draft snapshot、土間Result snapshotと参照版、
  U7 snapshot、各行の単価根拠snapshot、円金額と計算基礎、変更前後diff。
  最新採用を1件保持し、過去は既存の変更不能な保存履歴へ残す。
- `Adopted.retained_exact`: 旧管理行を理由付き非連動へ移した場合の採用元IDと正確値snapshot。
  数量・単価・基本料・金額を変えず、旧floatへ変換しない。継続採用でも元の由来を保持する。
- `Review`: Draft対Adopted、数量Resultの現在有効性、明細集合/保護対象の不一致、
  単価・根拠・包含範囲の変化を導出。`未記録/未採用/現条件に対応/要見直し/不正`を区別する。

新管理行に限り `SessionItem.quantity_decimal: Option<String>`（非負、小数3桁）を加える。
既存quantityは互換表示値として保持するが、金額はdecimalを整数千分量へ変換し算出する。
decimalとquantityの対応を保存・読取で検査し、不整合を旧float式で救済しない。
core SessionItem・CSV・native表示で同じ算術を使う。未導入行の算術と保存値は変更しない。
金額のoverrideを保存して別の正本を増やす方式は採らない。

管理行の数量は0〜1e9、単価/基本料は0〜1e12円の既存上限以内で、各金額/集計が
JavaScriptの安全整数上限以内に収まることをさらに要求する。i128のchecked演算を使い、
千分量×単価は1000、bp率は10000を分母に非負四捨五入。負値、桁超過、飽和は拒否する。
率行はquantity=1/式、unit_priceを計算済み円額、base_priceなしで公開する。
その数を「率の単価根拠」と捏造せず、costing内の率・対象基礎・出典から説明する。

## 読取・操作

- `costing.save`: 依存/価格Draftだけ保存。分類未完や未設定価格は保存できるが採用は不可。
  不正参照/循環/重複は理由を出す。旧Adoptedと明細値は維持する。
- `PreviewCosting`: 保存Draftと指定Resultから純関数で再計算した差分を返す読取。
  案件/案、revision/head、Draft版、Result ID/版、before/afterとdigestを返す。
  GUIとMCPで同じ結果を使い、保存を伴わない。単価訂正案もこのpreviewに渡せる。
- `costing.adopt`: previewに使用した期待版・Draft版・Result ID/版・digestを指定。
  排他下で有効性と差分を再計算して一致を要求し、全管理行とAdoptedを1revisionで保存する。
  別案/無関係行は更新せず、旧結果・上流不一致・欠落参照を拒否する。
- `costing.reprice`: 有効なAdoptedと同じ数量Resultを使う、単価/基本料とPriceBasisの訂正。
  preview→期待版照合後、訂正行と到達経費のみ更新。未採用の依存Draft変更がある場合は拒否し、
  新モデルを勝手に採用しない。数量の入力/結果版・数量確度は変えない。

同じ操作IDの再送は既存AlreadyAppliedを使う。digestは操作時点の差分確認用であり、
アクセス権や「人が確認した」証明とはしない。クライアントからafter金額を受け取らない。
未回答と手動flagを保持し、派生flag再計算の前後を試験する。採用を数量確定へ読み替えない。

## 旧writerの保護案

CaseFileのsessions保存前後にcoreの遷移検査を共用する。普通のsave/transactionからは、
costingの導入/除去/書換え、管理案の削除、全明細の追加/削除と数量/単価/基本料/単位/仕様/
単価根拠/正確数量の変更を拒否する。未分類行や非連動行でも既存金額編集は新経路へ案内する。
別案の旧操作は従来どおり。理由はUI/MCPへ返し、黙って書込成功にしない。

新costing adapterだけがcase-store内部の専用遷移モードを使用できるようにする。
外部JSONのbooleanやintent文字列だけでguardを解除しない。新モードもcore検証、期待版、
履歴を省略せず、変更集合が承認したdiffと一致することを検査する。
通常mutationでの資料/前提/回答/数量候補の変更は許可し、Adoptedを変更せずReviewで古さを示す。
資料削除が行sourcesを刈る場合は、参照変化を要見直しに反映する。

モデル入り文書はschema12未満・裸mapでの公開も拒否する。
CaseFile公開前に履歴の型、現在snapshotと案の一致、旧head/currentまでの鎖を検証する。
同じ版のポインタ除去だけでなく、名称変更・revision増分に混ぜた履歴破損や新baselineへの切替も拒否する。

直接のファイル改変を防ぐOS権限システムを作るものではない。ただし読み込んだ依存/数値の
不整合はエラー/要見直しにし、現在額が整合済みと表示しない。
今後のimport/restoreは普通のsaveを迂回せず、この遷移契約を実装するまで管理案の上書きを拒否する。

## 検証の準備

| RED対象 | 壊し方と期待 |
|---|---|
| 正確数量と丸め | 0.145m³×100円=14.5→15円。旧floatで14円になる例、0.005×100、0、上限、overflow |
| 依存 | 未分類/不明/欠落/自参照/循環/重複ID・対象/単位不一致を1つずつ混入し採用拒否 |
| 率の包含 | 材料+打設+固定の具体値を手計算と照合。率行同士も直接対象IDは一度だけ集計 |
| 採用競合 | preview後に別の更新、別Result、入力訂正、U7/出典変更。無変更で拒否 |
| 再送 | 同一操作同一内容は1回だけ。ID再利用で内容を変えた場合は拒否 |
| 単価訂正 | 数量Result ID/版を保持し、非依存行不変、関連経費だけ変化 |
| 旧経路 | storeのAdd/Update/Delete/DeleteSession、直接CaseFile save/transactionの旧snapshot上書きで無変更拒否 |
| 保存障害 | ロック不成立・競合・公開失敗、旧writer11拒否、旧履歴/PDF・別案不変 |
| UI | 差分未確認/表示後更新/保存中の案・対象切替/遅延返信/履歴閲覧/未保存入力の保持 |
| 実App | 架空例1355→1672→1936、再起動、旧採用結果/単価/履歴/PDF、旧snapshot hash保持 |

率ノードの金額は経費そのものだけであり、対象の元額を含む小計ではない。
材料と、その材料にかかる現場経費を一般経費の対象に含める場合も、直接対象IDの円額を
一度ずつ加える。祖先を再帰的に展開して材料を二重加算しない。小計ノードは今回導入しない。
実際の工事内容が二重に単価へ含まれていないかは包含範囲の人の照合が必要であり、ID検査と区別する。

## 段の提案と実装順

CaseFileの保存遷移と旧writer全経路、金額算術/表示契約が広がるので段Cを提案する。
lead裁定後にRED→共通型/算術→graph/preview/adopt/reprice→guard/旧binary→MCP/native/UI、
独立santa（Moody/Sticky）→checks→架空実App→draft PR/CI→leadレビューへ進む。
merge/releaseはestimateでは行わない。共有shell・他laneは変更しない。

## やってはいけない

- 旧経費を固定費と暗黙分類する、noteから依存を復元済みとする。
- 数量だけ反映する、floatで金額を別計算する、上限超過を飽和/0へ逃がす。
- 単価訂正のために数量計算を再実行する、旧履歴を書き換える。
- 新APIだけ保護して既存writerから同じデータを壊せるままにする。

## 裁定後の追加条件

- 正確値の不正/quantity不一致はcore・native・CSVの読取表示でも拒否しfloatへfallbackしない。
  通常操作によるdecimalだけの導入/削除も拒否する。
- previewの管理行だけでなく案全体before/after/差額/合計を安全整数・overflow検査する。
- before照合と遷移検証を同じ排他下に置く。旧操作の拒否は履歴/PDF/partsを書き込む前に行う。
  CaseFileの最終guardだけに頼らず、archive.prepareの前にも同じ検証を使う。
- 通常save/transactionの裸map・旧snapshot・モデル導入/除去・管理案削除を試験する。
  正規更新の公開失敗で残り得る未参照artifactは、拒否時の不変とは別に記録する。
- UIにモデル保存後の旧編集制限を表示する。資料削除後も旧額を保持し要見直しを示す。
- 基本料/0数量・率0/10000bp・多段経費・丸め境界を既知期待値で検査する。
- santaの文脈独立Moody/Sticky両PASS、関連checks、架空実App、旧11binary拒否を揃え、
  Draft PR/CIからleadレビューと利用者の統合判断へ返す。estimateではmergeしない。

## Status log

- 2026-11-07: ソース調査と具体案。未実装。段C・型/依存/guard契約のlead裁定待ち。
- 2026-11-07: wire `01a1b517-88f0-719b-8005-a0fcb469d15b`で6点承認、段C実装GO。追加条件を上記へ記録。
