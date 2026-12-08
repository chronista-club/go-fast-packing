# 21. 設計仕様からCADへの変換契約

> **Status**: Active
> **Related**: 設計記録（C2）、設計記録（C1）、[design 16](16-cad-plan.md)
> **対象**: `crates/cad/cad-core/src/{space,floor}.rs`、`crates/cad/gfp-program/`、`crates/formats/cad-gltf/src/mesh.rs`、`crates/formats/cad-dxf/src/writer.rs`

## 完成の範囲

C1/C2は、既存の設計仕様を配置し、CADへ渡す機能の整合を取る一区切りとする。
建築CADの主導線は引き続き `plan.gfp`（design 16）。この文書の `design-spec.kdl`
は設計条件から配置案を作る別の入力であり、両文書を同じ保存形式へ移行しない。

中庭スタジオサンプルで使う既存の棟配置・スロープ・段差・意図評価を再実装しない。
型や集計の不整合を修正し、対応済み・近似・未対応を、警告とテストに揃える。
屋根造形、造園、外壁生成、遮音性能の計算、設計原則の新しい幾何評価は追加機能として扱う。

## C1: 配置候補と制約の判定

既存の4戦略で配置候補を生成し、次の優先順で採用候補を一つ選ぶ。

1. 配置領域からはみ出した室の件数が少ない。
2. 同数なら、隣接距離と設計意図のpenaltyの合計が小さい。
3. 両方同じなら、既存の固定戦略順で先に生成した候補。

はみ出し件数を固定の重みへ換算しない。敷地や室の寸法が大きくなっても、soft条件の
得点で違反を相殺しない。APIの`ranking_score`は2の合計値を表し、それだけで候補を
並べ替えてはならない。既存fieldの形は維持し、採用結果は`selected`を参照する。
全候補に違反があれば最少件数の候補と診断を返す。大域最適や成立解の存在は保証しない。

視線はfrom/to/passesを既存の順序（Space名、棟、庭）で解決する。未解決の参照や
長さ0の軸は`Unresolved`で、`all_passed`は全軸が`Passed`の場合だけtrueになる。
軸が指定されていない場合もtrueとなるが、検証すべき軸が無いことだけを意味する。

視線の線分が、除外対象でない室の輪郭の内部を通れば`Blocked`とする。
頂点を横切る通過や、線分全体が室の内部にある場合も検出する。辺・頂点への接触だけなら
遮蔽にはしない。Voidは常に除外する。floor指定のmをCADのmmへ揃え、その階だけを調べる。
未指定時は地上全階のXY投影を調べる。
`passes`は障害物からの除外指定であり、その空間を必ず通る経路の条件ではない。

軸への整列はsoftで、視線の検証結果は4候補の順位へ入らない。違反時の自動再設計や
3D視線の追跡は未対応。`SolverReport.infeasibilities`は容量・配置の診断であり、
空でも視線・素材・生成後の数値検証すべてに合格したことにはならない。

## C2: 床を持たない空隙

`SpaceUseType::Void` は中庭・吹抜の配置領域を表す。用途不明の部屋 `Unknown` と区別する。
`Space::area()` は輪郭面積を返し、空隙でも値を保持する。`floor_area()` はVoidで0、
通常の室では輪郭面積を返す。`Floor::total_space_area` と用途別床集計はこの意味に従う。
法定の求積や不算入区分を持つ `AreaZone` の計算は独立したままとする。
cad-pdfの規則DSLでも `space.floor_area_sqm` は床面積、`space.area_sqm` は輪郭面積とする。

`translate` は中庭をVoidで生成し、中庭だけの入力でもGL=0の保持先を作る。
配置では空隙を予約した障害物として避ける。視線判定では実体のないVoidを障害物にしない。
`check_regulation` の室面積による近似値も空隙を除外し、生成前のprogram面積と整合させる。
建築面積の正確な水平投影、容積不算入、斜線・日影などを保証する変更ではない。

GLB/STL共通のメッシュ生成ではVoidの床を作らない。DXFでは名前と `VOID` を表示し、
室床面積を印字しない。モデル中の輪郭は保持される。Voidが無い既存モデルのgoldenは変えない。

JSONは既存のenum表記に従い `"Void"`、KDLは `use-type="void"` とする。
型と輪郭はJSON/KDLの往復で保持する。既存モデルに新しい必須fieldは追加しない。
旧バイナリは未知のenumを読めずエラーにするため、新しいVoid入りモデルを旧版へ戻す互換性はない。

中庭の輪郭は既存の中央6×6m近似を維持する。深さ、地形、植栽、空への開放率を
幾何へ反映したものとは扱わず、未対応警告を残す。建物全体から自動的に穴を切り抜く処理でもない。

## A1〜A10 対応表（`design-spec.kdl` ↔ `cad-core`）

対象は `sample/courtyard-house/design-spec.kdl` → `gfp-program` → `cad-core::Project` の配置生成経路（建築CADの編集正本 `plan.gfp` は [design 16](16-cad-plan.md)）。

| 項目 | 現在の実装 | 限界・今後の拡張 | 検証の入口 |
|---|---|---|---|
| A1 数値制約 | `solver/report.rs` の面積予算・棟容量、`regulation.rs` の生成後の数値・用途地域の既存照合 | 室面積の近似。高さは地下を含む階のスパン。違反しても診断用の配置を返し、自動縮小や条件変更はしない。斜線・日影・求積の実装/法適合保証ではない | `report`/`regulation` 単体、`courtyard_bcr_infeasibility_minus_26_43` |
| A2 設計意図 | `isolation`/`quiet-zone`/`transitional` を soft 得点化し、4候補の選択に使用。美学・構造意図は `Noted` | 遮音・振動・美学そのものを評価した意味ではない | `intent` 単体、`courtyard_intent_no_penalty_and_aesthetics_noted` |
| A3 スロープ | `connects-to`/`access-via` から `Ramp` の端点を保持し、双方向指定を重複排除 | 実際のスロープ形状・勾配の成立、全動線への `no-stairs` 強制は別の追加機能 | `translate` の ramp テスト |
| A4 段差 | `Space.level_range` を mm に正規化し JSON で保持 | 現在の `cad-core` KDL では skip。連続床や段差の形状生成は未実装 | `translate` の `level_range`、`space` の JSON 互換テスト |
| A5 中庭 | `Void` 型を追加。JSON/KDL 保持、床面積 0、GLB/STL 床なし、DXF `VOID`、配置は予約領域・視線は非障害物 | 中央 6×6m の近似。地形・深さ・植栽・開放率、他の床からの穴の切抜きは未生成 | `void_space`/`courtyard_void`、既存 golden |
| A6 視線軸 | `Space`/棟/庭の参照解決、任意の floor 指定、障害物の内部通過判定。未解決や長さ 0 は `Unresolved` で全体合格にしない | 整列は soft で、4候補の順位に軸の結果は入らない。`passes` は障害物の除外指定で、必ず通る経路探索ではない | `visual_axis` 単体、`solver_contract`、`courtyard_three_axes_pass` |
| A7 棟 | `gfp-program` の `Wing` 集約・棟別配置・視線の棟重心参照が実装済み | `cad-core` 単体の上位グループ保存は未実装。設計条件の棟情報は `design-spec` 側が保持 | `wing`/`pack` 単体、中庭スタジオの棟内配置 |
| A8 素材 | program 別床/壁仕上げ、`floor-by-room`、primary 素材、配布済み素材の forbidden 照合 | 外壁形状未生成のため `external-skin`/`internal`/`details` は未配布。材料名の照合であり性能判定ではない | `translate`/`material_check`/`unsupported` 単体 |
| A9 原則・参照 | `Project.design_intent` に JSON で保持 | 新しい原則別の幾何 rubric は未選択。`GfpProject`/KDL とは粒度が異なる | `courtyard_design_intent_persisted` |
| A10 屋根・遮音・タグ | `design-spec` で読み取り、未対応警告で残る要求を示す | `cad-core` への専用 field 配布・屋根造形・遮音性能計算は未実装 | `parse`/`unsupported` |

## 検証

- `gfp-program/tests/solver_contract.rs`: 寸法の拡大でもはみ出し0件を優先する候補選択、未解決参照、長さ0、内部通過と境界接触の区別、正負の非0階での単位変換とfloor選択。
- `cad-core/tests/void_space.rs`: Voidの入出力、輪郭面積、通常のUnknown室との集計の区別。
- `gfp-program/tests/courtyard_void.rs`: 実サンプルのJSON/KDL往復、生成前後の面積、GLB/STL、両DXF、視線、中庭だけの入力。
- 既存 `courtyard_e2e` とGLB/DXF goldenを回帰確認する。`gfp-program` のテストを通常CI/手元ci-rustにも含める。

## やってはいけない

- 空隙を名前 `courtyard` だけで判別したり、用途不明の室を一律に空隙へ変えたりしない。
- 床を消すために輪郭を消さない。配置が必要とする空間と、生成する実体は異なる。
- `all_passed` や未対応警告の有無だけを、設計全体の成立・法適合・出荷可能の証拠にしない。

## Status log

- 2026-10-28: C2の中庭Voidと保存・出力契約を追加。C1の制約判定と対応表の最終整合は後続PRで扱う。
- 2026-10-28: C1の候補順位と視線判定を明確化。A1〜A10の現行対応表を更新し、今回の整合作業と追加機能の境界を記録。
