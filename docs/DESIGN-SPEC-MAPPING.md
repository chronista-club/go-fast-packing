# Design-Spec ↔ cad-core Mapping (中庭スタジオ sample)

## 現在の対応と今回の区切り

2026-10-28、C1/C2で現行コード・警告・テストを照合した。対象は
`sample/courtyard-house/design-spec.kdl` → `gfp-program` → `cad-core::Project` の配置生成経路。
建築CADの編集・保存の主導線 `plan.gfp` は別の文書である（[design 16](design/16-cad-plan.md)）。
変換契約と検証範囲は [design 21](design/21-program-cad-contract.md) を参照。

配置エンジン、4戦略の候補生成、隣接改善は既に実装されている。C1/C2では
中庭の空隙表現と保存・集計・出力を整合させ、視線の未解決/遮蔽判定、候補選択を修正する。
既存機能の整合と、追加のCAD機能候補を分けて扱う。

| 項目 | 現在の実装 | 限界・今後の拡張 | 検証の入口 |
|---|---|---|---|
| A1 数値制約 | `solver/report.rs` の面積予算・棟容量、`regulation.rs` の生成後の数値・用途地域の既存照合 | 室面積の近似。高さは地下を含む階のスパン。違反しても診断用の配置を返し、自動縮小や条件変更はしない。斜線・日影・求積の実装/法適合保証ではない | `report`/`regulation`単体、`courtyard_bcr_infeasibility_minus_26_43` |
| A2 設計意図 | isolation/quiet-zone/transitionalをsoft得点化し、4候補の選択に使用。美学・構造意図はNoted | 遮音・振動・美学そのものを評価した意味ではない | `intent`単体、`courtyard_intent_no_penalty_and_aesthetics_noted` |
| A3 スロープ | `connects-to`/`access-via`からRampの端点を保持し、双方向指定を重複排除 | 実際のスロープ形状・勾配の成立、全動線へのno-stairs強制は別の追加機能 | `translate`のrampテスト |
| A4 段差 | `Space.level_range`をmmに正規化しJSONで保持 | このfieldは現在のcad-core KDLではskip。連続床や段差の形状生成は未実装 | `translate`のlevel_range、`space`のJSON互換テスト |
| A5 中庭 | C2でVoid型を追加。JSON/KDL保持、床面積0、GLB/STL床なし、DXF VOID、配置は予約領域・視線は非障害物 | 中央6×6mの近似。地形・深さ・植栽・開放率、他の床からの穴の切抜きは未生成 | `void_space`/`courtyard_void`、既存golden |
| A6 視線軸 | Space/棟/庭の参照解決、任意のfloor指定、障害物の内部通過判定。未解決や長さ0はUnresolvedで全体合格にしない | 整列はsoftで、4候補の順位に軸の結果は入らない。passesは障害物の除外指定で、必ずその空間を通る経路探索ではない | `visual_axis`単体、`solver_contract`、`courtyard_three_axes_pass` |
| A7 棟 | gfp-programのWing集約・棟別配置・視線の棟重心参照が実装済み | cad-core単体の上位グループ保存は未実装。設計条件の棟情報はdesign-spec側が保持する | `wing`/`pack`単体、中庭スタジオの棟内配置 |
| A8 素材 | program別床/壁仕上げ、floor-by-room、primary素材、配布済み素材のforbidden照合 | 外壁形状未生成のためexternal-skin/internal/detailsは未配布。材料名の照合であり材料性能の判定ではない | `translate`/`material_check`/`unsupported`単体 |
| A9 原則・参照 | Project.design_intentにJSONで保持 | 新しい原則別の幾何rubricは未選択。GfpProject/KDLとは粒度が異なる | `courtyard_design_intent_persisted` |
| A10 屋根・遮音・タグ | design-specで読み取り、未対応警告で残る要求を示す | cad-coreへの専用field配布・屋根造形・遮音性能計算は未実装。具体的な利用ケースを選んで追加する | `parse`/`unsupported` |

C1の候補選択は **はみ出し件数 → 隣接距離+意図penalty → 固定戦略順** の順で比較する。
固定の重みで制約違反を相殺しない。`ranking_score`はsoft条件の合計値であり、
単独で並べ替えない。全候補に違反があれば最少違反の配置と診断を返す。大域最適や成立解の存在を保証しない。

今回のC2採用はA5の空隙表現と受け渡しの不整合修正。A7の上位型、A8の全面的な部材生成、
A10の特殊形状は、現在の建築CAD 1stを仕上げるための必須条件にはせず、追加用途で選ぶ。
これらを実装済みに数えない。C1の厳密な制約充足探索とA9の新しい評価軸も同じ扱いとする。

以下は導入時の設計履歴。古い「未実装」「完全準拠」「PDF/IFC提出対応」などの記述を
現在の実装・審査適合・検証済みの根拠として使わない。

<details>
<summary>2026-04-27の対応表と、その後P5/P6までの追記</summary>

**Status**: Mapping snapshot (2026-04-27)
**Source**: `sample/courtyard-house/design-spec.kdl` (Claude.ai 設計対話で生成、242 行)
**Target**: `crates/cad-core/` (BIM 図面審査入出力基準 完全準拠、commit 2026-04-17)
**Source memory**: 設計記録 (中庭スタジオハウス 設計仕様 v1)

---

## Context — GFP の 3 層 architecture

GFP を「パッキングソルバー (仕様 → 配置生成)」として定義し直すと、明確な 3 層が
浮上する。本 sample (`sample/courtyard-house/`) は **前段** のリアル世界 input。

```
┌─ 前段: design-spec (program / constraint / intent) ────────┐
│  KDL で表現。人間 or LLM が書く設計仕様。                    │
│  例: principles[10], character "alien-insertion",          │
│      visual-axes[3], connects-to via="ramp",              │
│      courtyard.function="none", level-end-m (range)       │
│  実体: sample/courtyard-house/design-spec.kdl (242 行)             │
└────────────────────┬─────────────────────────────────────┘
                     │ solver (中段、P6 で v1 実装済 — gfp-program::solver)
                     │   - region-fit 矩形 + obstacle avoid + 面積降順 pack (P6.1/P6.2)
                     │   - feasibility 報告: BCR/FAR/wing capacity (P6.3)
                     │   - adjacency/facing swap 局所改善 (P6.4)
                     │   - 出力: cad-core::Project + SolverReport
                     │   - 残: 候補 ranking (P5 intent layer) / 大域最適化
                     ▼
┌─ 後段: cad-core BIM (実物、完成済) ──────────────────────┐
│  Rust 16 ファイル、Site/Floor/Space/Wall/Slab/Opening 等。  │
│  「BIM 図面審査入出力基準 意-001〜019」完全準拠 (令和8年版)。 │
│  PDF/DXF/IFC 出力可、bimpermit.jp 提出対応 (2026-04 開始)。  │
└──────────────────────────────────────────────────────────┘
```

**含意**: design-spec.kdl を直接 cad-core::Project に流し込むことは出来ない (層が違う)。
**新層 `gfp-program` crate を作って前段を受け、solver が cad-core に翻訳する** 構造が
clean。本 doc はその架け橋となる突合表。

---

## 突合表

### A. 完全一致 (約 15%)

| design-spec | cad-core | 備考 |
|------------|---------|------|
| `project "courtyard-studio-house"` | `Project { name }` | string 直 map |
| `metadata.location` | `Site.address: Option<String>` | 直 map |
| `program.opening` | `Opening` (意-011) | 構造完全対応 (full-height-glass / minimal 等) |
| `program.material-floor` | `Space.finishes: SpaceFinishes` | 既存 field、enum mapping |
| `materials.internal` (wall-base/accent/ceiling) | `Wall.finish / Ceiling.finish` | 既存 |
| `section.floor.levels-m [-4, -2.5, 0, 0.6]` | `Floor.level: f64` を 4 つ chain | Building.floors に 4 instance |

### B. 軽い変換で済む (約 35%)

| design-spec | cad-core | 変換内容 |
|------------|---------|---------|
| `site.area-tsubo 100` / `area-sqm 330.578` | `Site.boundaries → site_area()` | 18×18m の rectangular polygon を生成 |
| `site.dimensions w=18 d=18` | 同上 | 4 点 boundary 自動生成 |
| `site.access-side "north"` | `Boundary { kind: RoadBoundary, points }` | 北側辺を RoadBoundary でマーク |
| `programs.program "ldk"` | `Space { use_type: SpaceUseType, finishes }` | enum mapping (LDK→LivingRoom 等) |
| `program.area-tsubo 20` | `Space.boundaries` で目標面積 | solver target、polygon は solver 出力 |
| `program.level-m 0.0` | 該当 Floor を `Building.floors` から検索 | level → Floor 紐付け |
| `program.ceiling-height-m 4.5` | `Ceiling { height_mm }` (意-010) | mm 換算 (4500) |
| `program.facing "courtyard"` | Space 隣接性 (cad-core 側 metadata) | solver の adjacency hint |
| `materials.external-skin face=N/S/E/W` | `Wall { finish }` 4 面別 | 4 wall に finish 個別設定 |
| `metadata.owner-archetype` | Project metadata に追加 | 新 field 追加可 |

### C. 未対応 — GFP 拡張要 (約 50%)

10 項目。新層 `gfp-program` crate (or cad-core 拡張) で実装する候補:

#### A1. 法規 / zoning constraint (高優先) — ✅ validator 対応済 (P3.1 / P3.10 / P4.3)

- `site.zoning "type-1-low-residential"`
- `site.bcr 0.5` (建ぺい率)、`site.far 1.0` (容積率)、`site.height-limit-m 10.0`
- **対応済**: `ZoningKind` enum 13 種 (P3.10)、`check_regulation` post-translate
  validator (P3.1: bcr/far/height 実測照合)、**statutory check** (P4.3:
  `ZoningKind::bcr_options/far_options/absolute_height_options_m` で spec 値が
  建基法 52/53/55 条の法定選択肢に含まれるか照合、違反は all_passed に fold)
- **残**: translate 段階の hard constraint (違反配置の防止)。斜線制限 (56 条)・
  日影規制 (56 条の 2) は birdcage = 旧 volume study (`attic/gfp-core` / `attic/kernel`) の幾何領域 (本クレート対象外)

#### A2. プログラム intent / character (中優先) — ✅ 対応済 (P5.2)

- 5 種: `"alien-insertion"` (茶室)、`"transitional"` (玄関)、`"primary-workspace"`
  (アトリエ)、`"quiet-zone"` (寝室)、`"monolith-os"` (地下)
- `isolation "high"` / `"floating-slab"` (隣接禁止 / 振動絶縁)
- **対応済 (P5.2)**: `solver::intent::check_intent` — 測定可能な宣言は penalty (mm)
  に変換 (isolation high = 同 level gap / quiet-zone = 騒音源 gap / transitional =
  道路側近接)、美学的宣言 (alien-insertion 等) は `IntentStatus::Noted` で記録。
  penalty は P5.3 の候補 ranking に組み込まれる

#### A3. 接続 via 種別 (高優先 — design-spec の核)

- `connects-to "studio-basement" via="ramp"` (アトリエ → 地下、**階段では不可**)
- `access-via "ramp"`、`section.floor.no-stairs true` / `gradient-only true`
- → cad-core に Stair はあるが **Slope/Ramp 概念なし**:
  - `pub enum Connector { Stair { steps }, Ramp { gradient_pct, length_m }, Doorway }`

#### A4. レベル範囲 (level range) — ✅ 対応済 (P4.1)

- `program.level-m 0.0` + `level-end-m 0.6` (LDK 内に段差レンジ許容)
- **対応済**: `cad_core::Space.level_range: Option<(f64, f64)>` (mm, GL 基準、
  正規化済 min/max)。`translate::build_space` が m → mm 変換して設定

#### A5. 中庭 = 純粋 void (高優先 — design-spec の核)

- `courtyard { topology "valley", center-depth-m -2.5, function "none", viewable-from "all-rooms" }`
- → cad-core Space は use_type enum で表現するが **"Void"** が無い
  - 案 1: `SpaceUseType::Void` を enum に追加
  - 案 2: 独立 node `pub struct Courtyard { topology, depth_m, sky_open_pct, elements }`
- `elements` (楓 / 水盤 / 踏み石 / 苔砂利) は新概念 (Landscape 層、Phase 後送り)

#### A6. 視覚軸 (visual axes、高優先 — design-spec の核)

- `axis "east-west" from="west-wing" to="east-wing" passes="courtyard"` 等 3 本
- → cad-core に概念なし。**solver が保持すべき hard constraint** (配置候補が axis
  上の障害物を作らないこと):
  - `pub struct VisualAxis { from: SpaceRef, to: SpaceRef, passes: Vec<SpaceRef> }`

#### A7. wing grouping (中優先)

- `wing "north" / "west" / "east"` (北棟・西棟・東棟、コの字配置)
- → cad-core に grouping なし。AreaZone の上位概念:
  - `pub struct Wing { name: String, direction: CardinalDirection, spaces: Vec<SpaceRef> }`

#### A8. 素材戦略の上位概念 (中優先) — ✅ 部分対応済 (P4.2a / P4.2b)

- `materials.primary "cedar-formwork-concrete"` (1 種類を全外壁で変奏)
- `materials.forbidden { material "siding" / "vinyl" / ... }` (negative constraint)
- **対応済 (P4.2a)**: 床・壁 finish の Space 配布 (優先順: program 個別
  material-floor/-walls > materials.floor-by-room > None)、primary は
  `BuildingMetadata.primary_material` に persist
- **対応済 (P4.2b)**: `material_check::check_materials` — 配布済み素材 +
  primary を forbidden と照合 (kebab-case 完全一致)、違反を MaterialViolation で報告
- **残**: external-skin (4 面別 finish) / internal (wall-base 等) / details —
  Wall 実体が translate で未生成のため配布先なし (unsupported::MaterialSurfaces
  warning で可視化)

#### A9. 設計原則 / DNA / influences (低優先 — intent layer) — ✅ 対応済 (P5.1)

- `principles[10]` (program-heterogeneity, void-purity, embedded-otherness 等)
- `references.architect-primary "Tsuyoshi Tane (ATTA)"`
- **対応済 (P5.1)**: `cad_core::Project.design_intent: Option<DesignIntent>`
  (DesignPrinciple { name, dna } / DesignReferences) に persist。
  幾何評価への rubric 化 (principle 別スコア) は将来 phase

#### A10. その他特殊 (低〜中優先)

- `roof.style "gentle-undulating"` + `material "greened"` (緑化 + うねり屋根)
- `soundproofing "D-65"` (室遮音性能)
- `feature "vision-pro-space"` (free-form タグ)
- → 既存 cad-core の Floor/Slab/Space に optional field として追加が現実的

---

## 関連 memory との位置づけ

| memory | 位置づけ |
|--------|---------|
| 本 sample  | **前段の入力 schema sample** |
| **「BIM 図面審査入出力基準」**  | **後段バリデーション**。cad-core は既に準拠済。solver 出力 BIM の PDF が法規審査に通るかは cad-pdf 経由で別 phase |
| **cad-core リデザイン完了**  | **後段の出力 schema**。solver の最終 deliverable がここ |
| **建築確認申請 図面作成要項**  | **後段のさらに後**: PDF 出力後の bimpermit.jp 提出 (2026-04 開始) |
| **GFP State Architecture 3 schema**  | 直交軸 (memory + domain + metric)、本 doc は domain 内の design-spec 部分 |

**気付き**: 関連 memory 群は **法規 / 出力 / 図面審査の "後段"** に集中。本 task の
design-spec は **前段** で、その間を結ぶ **中段 solver が GFP の core 実装課題** と
して浮上した。

---

## ソルバー実行の現状

### 事実

- `crates/cad-core/` は domain model のみ
- 配置を生成する **solver loop / placement engine は未実装**
- 既存 crates (`cad-pdf`, `cad-mcp`, `gfp-estimate`) いずれも constraint solver 持たず

### path 候補

| path | 内容 | 工数 |
|------|-----|-----|
| **P1** | KDL parse + cad-core 部分構築 + 未対応 list 出力 (solver なし) | 半日 |
| **P2** | P1 + grid stub solver (program を rect tile で機械配置) | 1 日 |
| **P3** | P1 + constraint-aware solver (wing+level+adjacency+axis 全対応) | 数日〜週 |

「最小変換でソルバー 1 回走らせる」要求の現実解は **P1**。P2 は配置の見た目を
出すが意味は薄い。

---

## Next Phase (本 doc 後)

1. **本 doc を commit** (snapshot 確定)
2. **拡張 backlog memory を作成** (creo-memories、status="active")、未対応 10 項目を
   追跡。本 doc から逆参照
3. (別 session) `gfp-program` crate scaffold (KDL parse + cad-core 翻訳の thin layer)
4. (別 session) solver design (`docs/SOLVER-DESIGN.md`) を paper で詰める
5. (別 session) P1 stub solver 実装 → sample/courtyard-house/design-spec.kdl で 1 実行

---

## Appendix: design-spec.kdl 構造図

```kdl
project "courtyard-studio-house" {
    metadata { ... }
    site { area-tsubo, bcr, far, height-limit-m, ... }   // A1 法規
    principles { ... 10 原則 ... }                        // A9 intent
    programs {
        program "ldk" {
            level-m, level-end-m,                         // A4 range
            character, isolation,                         // A2 intent
            connects-to ... via="ramp",                   // A3 connector
            ...
        }
    }
    courtyard { topology, center-depth-m, function "none", elements { ... } }  // A5 void
    section { roof, floor.no-stairs, levels-m }          // A10 特殊
    materials { primary, external-skin, forbidden }       // A8 戦略
    visual-axes { axis ... 3 本 }                         // A6 軸
    references { architect-primary, ... }                 // A9 intent
    budget { ... }
    test-objectives { ... }                               // sample メタ
}
```

各 design-spec 要素が突合表 §A〜§C のどこに対応するかを括弧内コードで明示した。

</details>
