# 35. 土間の試算候補を明細と分けて保存する

> Status: Implemented（架空実App検証済。実案件・明細採用は対象外）
> Related: spec 35、design 25・27・32・33・34、設計記録
> 対象: gfp-estimate-core/session、gfp-case-store/mutation、gfp-estimate/estimate_session、desktop estimate専用UI/native

## 現行の確認

- `estimate/mod.rs`の概算土間はfloor_area×0.15。入力/控除/検算の保存契約には流用できない。
- `SessionItem::amount`は数量×単価＋基本料。`ancillary_item`は本体額×率を別行の単価へ固定。
  `store::update_item`は選択行と派生flagを変えるが、依存する他行の数量/価格を更新しない。
- U7のBasisは資料/前提/確認事項/対象IDと名称。数量・単価は含めない。
- `gfp-case-store::mutation::execute`が期待版/head・操作ID・排他・履歴・採用PDFを共通処理する。
- 開始時はschema10。追加キーを旧型が落として保存するためschema11へ増分し、旧writerは読取・更新を拒否する。

## 保存契約

`EstimateSession.quantity_calculations: Vec<Calculation>`（空ならserialize省略）、schema11。
明示更新時に共通writerがschema11を書き、起動/閲覧で既存snapshotを変えない。
計算記録以外の既存更新も新版writerの共通版契約に従う。旧履歴はraw snapshotのまま保持する。
レコードは一対象につき一つの安定UUID、item_idは不変。複数対象の一括計算は今回UIに出さない。

- Draft: 入力revision、保存session revision、対象/対象外と理由、長方形モデルの入力、
  入力根拠、確度/仮定、U7 confirmedのsnapshot（または未確定null）。
- Result: 計算IDと結果revision、保存session revision、使用Draft snapshot、
  model=`rectangular_slab`/rule_version=1、主計算の式識別子、控除別体積、正確値、
  別経路検算の方式/値/差/許容差、丸め規則と計上候補、採用不可。
- 下書き訂正後も前のResultを保持し、draft_changedを表示する。
  再計算時はResultが進むが旧結果は既存保存履歴へ残る。
- `inspect`はDraft対Result、使用U7確定版対現確定版、U7の現在上流差分、対象/参照資料の欠落を導出。
  session全revisionの変化だけをstaleにしない。解決/確認済みflagを保存時に消さない。

## モデルと検算

幅/奥行/厚さ、控除のx/y/幅/奥行は整数mm、0〜1,000,000の範囲（寸法は正）。
控除は最大32件。外形内に完全包含、内部面積の重なり禁止、境界接触は許可。
控除相手item_idは現在案の別明細に存在し、同じ相手の重複控除は今回未対応として拒否する。
控除相手の実形状/適用範囲はこのモデルでは照合しない。

主計算: `(W×L−Σ(w_i×l_i))×T`。別経路: 外形と控除の各x/y境界で分割し、
控除外のセルだけを走査して体積を合計する。共通の寸法検証後、計算関数は分ける。
許容差は0 mm³。外部図面読取・入力値・対象適用の独立検証は未実施と表示する。
完全控除による計算結果0は許可する。負数/非整数/NaN/Infinity/範囲外を拒否する。

整数u128で演算し、JSON安全域を越えるmm³と丸め前m³はdecimal stringで保存する。
計上候補は非負の四捨五入でm³小数3桁。整数演算で丸め、表示で再丸めしない。
次単位で採用を開く場合に、単位変換・明細量・金額依存グラフを別途裁定する。

## 更新契約

- `quantity_calculation.save`: id/item_idとDraft入力を受け、検証しcoreが入力revisionと基準snapshotを保存。
- `quantity_calculation.calculate`: idと期待するDraft revisionのみ受ける。保存済み入力からcoreが計算。
  クライアント算出値/検算合格印/基準snapshotを受け入れない。
- `quantity_calculation.adopt`は未提供。未知intentを拒否する。対象外は理由付き下書き保存のみで計算不可。
- U7未確定でも下書きは保存可。計算には同じ確定基準が必要。基準/上流が変われば再確認・再保存する。
  保留前提や出典不足は結果に条件として残し、算術計算の成功と根拠の妥当性を区別する。
- GUI/native/MCPは同じcase-store adapterとmutationを通す。履歴PDFはDraft保存版へ固定。

## 実装パスと検証計画

core session/quantity_calculation新規、Session型/表示snapshot、case-format版、case-store adapter、
estimate MCP/store、native専用IPC/view、Quantities内の計算パネル、SDG35。
共有shell変更を避け、以前同様にauth/case_viewは必要なIPC接続だけとする。

REDは (1) 新保存キーの往復/版gate、(2) 式と独立セル経路/丸め/無効控除、
(3) 下書き訂正/基準変更/数値不変、(4) 共通更新の競合/同一操作再送/旧履歴hash、
(5) UI案/履歴/対象切替・入力保持/遅延応答、(6) MCP共通操作。
旧schema10実バイナリを保持してschema11拒否を実機とは別に検証する。

## やってはいけない

- 式が一致したことを寸法読取/元図面/設計条件まで検証済みと扱う。
- 計算候補を保存数量/数量確度/金額へ暗黙に反映する。
- 資料やU7基準の差替え時に過去結果の入力snapshotを書き換える。
- 不正な形状をclip・重複控除相殺・0へのfallbackで隠す。
