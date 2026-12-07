# GFP Blueprint v0.1 — Specification

**Name**: GFP Blueprint (旧称: GFP Data Model / GDM、2026-04-21 改称)
**Version**: 0.1 (draft) — see `CHANGELOG.md` for history
**Status**: Draft — stabilization target **v1.0**
**License**: Proprietary — All Rights Reserved (ソースコード・文書) + Trademark 保留 ("GFP Blueprint" / "GFP Certified") — 詳細は `LICENSE` / `TRADEMARK.md`
**GFP Format**: KDL (KDL Document Language v2, https://kdl.dev) — unison-kdl を reference parser とする
**Layered Structure**:
- **GFP Schema** — 型・構造の定義 (この文書の §2-§4)
- **GFP Format** — 物理表現 (KDL、拡張子 `.kdl` / 将来 `.gfp`)
- **GFP Model** — 特定プロジェクトのデータ実体 (instance)
**Reference parser**: `unison-kdl` v0.3 (chronista-club/unison-kdl) via `#[derive(KdlDeserialize, KdlSerialize)]`
**Reference implementation**: `crates/cad-core` (Rust) in this repository
**Design axis**: 我々の定義 (C1) × 日本 BIM/法令 (C2) × 世界基準 (C3 reserved) × Visualization (C4 derivation)
**Purpose**: GFP の Project を SSOT (Single Source of Truth) として成文化し、外部連携の共通契約とする。

---

## Table of Contents

1. [Design Philosophy](#1-design-philosophy)
2. [Schema Structure Overview](#2-schema-structure-overview)
3. [Dependency Graph](#3-dependency-graph)
4. [Entity Catalog](#4-entity-catalog)
5. [Phase Partitioning](#5-phase-partitioning)
6. [Open Questions](#6-open-questions)
7. [Full Example](#7-full-example)
8. [Next Steps](#8-next-steps)
9. [GFP Format (.gfp) Bundle Structure](#9-gfp-format-gfp-bundle-structure)

---

## 1. Design Philosophy

### 1.1 2 つの現実軸

Project schema は **2 つの「現実」で同時にワークする** 必要がある:

| 軸 | 意味 | 要件例 |
|---|---|---|
| **A. GFP の現実** | 我々のプロダクトとして動く | LLM 解釈メタ, source PDF 参照, revision 履歴, MCP tool の操作対象 |
| **B. 現実世界の現実** | 建築業務として動く | 建築基準法準拠, 見積に使える数量, 確認申請用の数値, 既存 CAD/BIM との連携 |

どちらか一方ではなく **両方を同時に満たす** 必要がある。片方を犠牲にすると、「使えないツール」か「独自路線に閉じたプロダクト」になる。

### 1.2 考慮軸 (Concerns) — 線形優先度ではない

従来「優先度」と呼んでいたものは、実は **異なる関心軸 (concerns)** であり、それぞれが schema に異なる要件を持ち込む。軸間には **dependency (依存関係)** が存在する。

| 軸 | 役割 | 軸で定義される語彙 |
|---|---|---|
| **C1. GFP Foundation** | プロダクトの独自価値 | `project`, `llm-interpretation`, `source`, `revision`, コアエンティティ |
| **C2. Japan BIM/法令** | 国内業務の現実 | 用途地域, 建築基準法別表, 令第 XXX 条, 尺貫法/メートル法 |
| **C3. World Standards** | 国際連携の現実 | IFC GUID, IfcClass, glTF material |
| **C4. Visualization** | 派生物描画の現実 | USD prim path, purpose, glTF scene hierarchy |

### 1.3 Dependency (依存関係)

軸間は**線形優先度ではなく、dependency graph**:

```mermaid
graph TB
    C1["C1. GFP Foundation<br/>(project/building/wall/space)"]
    C2["C2. Japan BIM/法令<br/>(usage-zone/article/primary-use)"]
    C3["C3. World Standards<br/>(ifc-guid/ifc-type)"]
    C4["C4. Visualization<br/>(usd-prim-path/gltf-material)"]

    C1 --> C2
    C1 --> C3
    C2 --> C3
    C1 --> C4
    C2 --> C4
    C3 --> C4

    style C1 fill:#4ea1ff,color:#fff
    style C2 fill:#8ef0b2,color:#333
    style C3 fill:#e8d88a,color:#333
    style C4 fill:#c898e8,color:#333
```

**読み方**: 矢印元 → 矢印先が依存。C1 (独自) の上に C2 (日本) が乗り、C2 の上に C3 (世界) が乗り、すべての上に C4 (視覚化) が乗る。

**結果**:
- C1 は schema の **必須骨格**
- C2 は C1 に **property として付加** (1 級市民、省略可能だが頻用)
- C3 は C1+C2 から **派生可能な optional** (schema には reserved フィールドのみ)
- C4 は schema に**入れない** (派生 crate の責務)

### 1.4 必要十分の判定軸

Phase 1 で実装する schema は、**以下のフェーズをワークさせる最小十分集合** とする:

| フェーズ | 目的 | 必要な schema 範囲 |
|---|---|---|
| **A. 企画** | 敷地確認・建物概要検討 | C1 骨格 + C2 (site.usage-zone, metadata.primary-use) |
| **B. 基本設計** | 平面図レベルの整合 | C1 骨格 + C2 (壁種別, 仕上粗) |
| **D. 確認申請入口** | 建蔽率/容積率計算 | C2 (site.coverage-limit, area-zone 基本) |
| **E. 積算入口** | 数量拾い | C1 骨格 (壁/床/天井面積は派生可) |

C (実施設計) / F (運用) / その他は Phase 2+ で追加。

### 1.5 Layered Structure — Blueprint / Schema / Format / Model (2026-04-21 追加)

"GFP Blueprint" は **umbrella 概念** であり、実装レイヤーで 3 つに分離する:

```
GFP Blueprint — プロジェクトの青写真 (umbrella 概念)
 ├─ GFP Schema — 型・構造の定義 (この文書 §2〜§4)
 ├─ GFP Format — 物理表現 (KDL、拡張子 .kdl / .gfp、§9)
 └─ GFP Model  — 特定プロジェクトのデータ実体 (instance)
```

**使い分け**:
- 「KDL schema を拡張したい」→ **GFP Schema** の話
- 「ファイル拡張子は？」→ **GFP Format** の話
- 「このプロジェクトのデータ」→ **GFP Model** の話
- それらを束ねた総称 → **GFP Blueprint**

**アナロジー** (責務分離パターン):

| 標準 | Schema | Format | Model |
|---|---|---|---|
| JSON 系 | JSON Schema | JSON | JSON document |
| 建築 IFC | IFC Schema (EXPRESS) | IFC-STEP / IFC-XML | IFC model |
| **GFP** | **GFP Schema** | **GFP Format (KDL)** | **GFP Model** |

この 4 層は §1.2〜§1.4 の concerns 軸 (C1〜C4) とは直交する概念。concerns は
「どんな情報を格納すべきか」を決め、Blueprint 階層は「どこに格納するか」を決める。

---

## 2. Schema Structure Overview

### 2.1 Entity ツリー

```
gfp-project  (document-level version marker)
└── project (C1)
    ├── source ───────── PDF/DXF/photo 参照     (C1)
    ├── llm-interpretation ── LLM 建築家メタ      (C1)
    ├── revision [] ───── 編集履歴               (C1)
    ├── site ──────────── 敷地                    (C1+C2)
    │   ├── boundary
    │   ├── usage-zone                            (C2)
    │   ├── coverage-limit-pct                    (C2)
    │   └── far-limit-pct                         (C2)
    └── building (C1+C2)
        ├── metadata                              (C2 primary)
        │   ├── primary-use                       (C2)
        │   └── structure                         (C2)
        ├── grid (optional)                       (C2)
        └── floor []
            ├── wall []
            │   └── [fire-resistance, article]    (C2)
            ├── opening []
            │   └── [fire-rated]                  (C2)
            └── space []
                ├── boundary → point []
                └── [fire-compartment, evacuation-distance]  (C2, Phase 2)
```

### 2.2 KDL 表現の 3 つの選択 (決定済)

| 決定 | 選択 | 理由 |
|---|---|---|
| 座標単位 | **mm** (Rust 内部と一致) | 整数扱い可、換算は派生側で |
| 座標表記 | `point x=... y=...` (property) | 可読性、将来の z 軸追加容易 |
| Enum 値表記 | **英語 snake-case** (例: `"sales-floor"`) | 文字長・タイポ耐性、comment で日本語併記 |
| Enum 例外 | `usage-zone` だけ **日本語** (例: `"商業地域"`) | 建築基準法条文そのままの表記が業務実用上正 |

---

## 3. Dependency Graph

### 3.1 エンティティ間の依存

```mermaid
graph LR
    Project --> Source
    Project --> Llm[LlmInterpretation]
    Project --> Rev[Revision]
    Project --> Site
    Project --> Building
    Site --> SiteBoundary[boundary/point]
    Building --> Metadata
    Building --> Grid
    Building --> Floor
    Floor --> Wall
    Floor --> Opening
    Floor --> Space
    Wall --> WallEnd[start/end]
    Space --> SpaceBoundary[boundary/point]
    Opening --> WallRef[wall-ref → Wall.symbol]
```

### 3.2 C2 (Japan BIM) の付加先

日本 BIM/法令の要素は C1 エンティティに property として付加される:

```mermaid
graph LR
    Site[Site C1] --> UZ["usage-zone (C2)"]
    Site --> CL["coverage-limit-pct (C2)"]
    Site --> FL["far-limit-pct (C2)"]
    Metadata[Metadata C1] --> PU["primary-use (C2)"]
    Metadata --> Struct["structure.kind (C2)"]
    Wall[Wall C1] --> WK["kind + article + fire-resistance (C2)"]
    Space[Space C1] --> ST["use-type (C2) + is-habitable"]
    Opening[Opening C1] --> FR["fire-rated + fire-minutes (C2)"]
```

### 3.3 C3 (World Standards) の付加先 (Phase 3 予約)

```mermaid
graph LR
    Wall[Wall C1+C2] -.予約.-> IG1["ifc-guid (C3)"]
    Wall -.予約.-> IT1["ifc-type (C3)"]
    Space[Space C1+C2] -.予約.-> IG2["ifc-guid (C3)"]
    Building[Building C1+C2] -.予約.-> IG3["ifc-guid (C3)"]
```

C3 フィールドは **`#[kdl(property, default)]` で optional として後追加可能** なので、Phase 1 時点では schema に書かない。

### 3.4 C4 (Visualization) は派生層の責務

```mermaid
graph LR
    Project --> CadGltf["cad-gltf crate"]
    Project --> CadUsdz["cad-usdz crate (Phase 5)"]
    CadGltf --> GlbBytes[".glb"]
    CadUsdz --> UsdzBytes[".usdz"]

    style CadGltf fill:#9d9
    style CadUsdz fill:#ddd
```

USD 固有の概念 (prim path, purpose, variant) は schema には露出させず、`cad-usdz` crate の内部詳細として扱う。

---

## 4. Entity Catalog

必要十分な属性を全列挙する。`C*` タグは由来軸。

### 4.1 `gfp-project` (document)

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `version` argument | ✅ | C1 | schema バージョン ("0.1") |
| `generator` property | 推奨 | C1 | 生成ツール名 |

### 4.2 `project` (top-level)

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `id` property | ✅ | C1 | UUIDv7 |
| `name` property | ✅ | C1 | プロジェクト名 (日本語 OK) |
| `created-at` property | 推奨 | C1 | ISO 8601 |
| `updated-at` property | 推奨 | C1 | ISO 8601 |
| `source` child | optional | C1 | 原資料参照 → §4.3 |
| `llm-interpretation` child | optional | C1 | LLM 解釈メタ → §4.4 |
| `revision` children | optional, 複数 | C1 | 編集履歴 → §4.5 |
| `site` child | optional | C1+C2 | 敷地 → §4.6 |
| `building` child | ✅ | C1 | 建物 → §4.7 |

### 4.3 `source`

| 子ノード | 必須 | 由来 | 説明 |
|---|---|---|---|
| `pdf path page-index` | optional | C1 | 原 PDF |
| `dxf path` | optional | C1 | 原 DXF |
| `photo path date` | optional | C1 | 現況写真 |

### 4.4 `llm-interpretation`

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `scale-mm-per-pt` property | optional | C1 | PDF スケール検出 |
| `detected-module-mm` property | optional | C1 | モジュール検出 |
| `confidence` property | optional | C1 | 0.0-1.0 |
| `model` child, unwrap_arg | optional | C1 | "claude-opus-4-7" |
| `iteration` child, unwrap_arg | optional | C1 | 回数 |
| `note` child, unwrap_arg | optional | C1 | 自由テキスト |

### 4.5 `revision`

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `at` property | ✅ | C1 | ISO 8601 |
| `author` property | ✅ | C1 | 人間名 or モデル名 |
| `note` property | optional | C1 | 編集内容 |

### 4.6 `site` (敷地)

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `area-m2` property | 推奨 | C1+C2 | 敷地面積 |
| `address` property | 推奨 | C1+C2 | 住所 |
| `boundary` child | optional | C1 | 敷地境界 polygon |
| `usage-zone` child, unwrap_arg | 推奨 | **C2** | §4.6.1 enum |
| `coverage-limit-pct` child, unwrap_arg | 推奨 | **C2** | % |
| `far-limit-pct` child, unwrap_arg | 推奨 | **C2** | % |
| `height-district` child, unwrap_arg | optional | C2 | 高度地区 |
| `fire-prevention-area` child, unwrap_arg | optional | C2 | 防火地域/準防火地域 |
| `road-access` children | optional, 複数 | C2 | 接道 |

#### 4.6.1 `usage-zone` enum (建築基準法第48条・日本語表記)

```
第一種低層住居専用地域 / 第二種低層住居専用地域
第一種中高層住居専用地域 / 第二種中高層住居専用地域
第一種住居地域 / 第二種住居地域 / 準住居地域 / 田園住居地域
近隣商業地域 / 商業地域
準工業地域 / 工業地域 / 工業専用地域
```

### 4.7 `building`

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `name` property | ✅ | C1 | 建物名 |
| `metadata` child | ✅ | C1+C2 | §4.8 |
| `grid` child | optional | C2 | §4.9 |
| `floor` children | ✅ | C1 | §4.10 |

### 4.8 `metadata`

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `primary-use` property | ✅ | **C2** | 建築基準法別表第一・§4.8.1 |
| `structure.kind` + `structure.grade` | ✅ | **C2** | §4.8.2 |
| `stories-above-ground` property | 推奨 | C2 | 地上階数 |
| `stories-below-ground` property | optional | C2 | 地下階数 |
| `max-height-mm` property | 推奨 | C2 | 建物高さ |
| `max-eave-height-mm` property | optional | C2 | 軒高 |
| `application-date` property | optional | C2 | 確認申請日 |

#### 4.8.1 `primary-use` (建築基準法別表第一抜粋)

```
一戸建ての住宅 / 長屋 / 共同住宅 / 寄宿舎
物品販売業を営む店舗 / 飲食店 / 事務所
病院・診療所 / 学校 / ホテル・旅館
工場 / 倉庫 / 自動車車庫
…
```

#### 4.8.2 `structure.kind`

```
Wood / Steel / ReinforcedConcrete / SRC / CB / Other
```

### 4.9 `grid` (通り芯)

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `x-axis name position` children | optional, 複数 | C2 | 通り芯 X |
| `y-axis name position` children | optional, 複数 | C2 | 通り芯 Y |

### 4.10 `floor`

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `name` property | ✅ | C1+C2 | "1F" / "B1F" / "PH" 等 |
| `level` property | ✅ | C1 | FL (mm) |
| `height` property | ✅ | C1 | 階高 (mm) |
| `ceiling-height` property | 推奨 | C1 | 天井高 (mm) |
| `is-mechanical` property | optional | C2 | 機械室階 (容積率不算入) |
| `is-parking` property | optional | C2 | 駐車場階 |
| `wall` children | ✅ | C1 | §4.11 |
| `opening` children | optional | C1 | §4.12 |
| `space` children | ✅ | C1 | §4.13 |

### 4.11 `wall`

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `symbol` property | ✅ | C1 | 識別子 ("EW-S" 等) |
| `start` child (x, y) | ✅ | C1 | 壁芯始点 |
| `end` child (x, y) | ✅ | C1 | 壁芯終点 |
| `thickness` property | ✅ | C1 | mm |
| `height` property | optional | C1 | 壁高 (省略時は階高) |
| `kind` property | ✅ | **C2** | §4.11.1 |
| `material` property | 推奨 | C2 | "RC" / "LGS" / "Wood" / "ALC" / "CB" |
| `fire-resistance-minutes` property | optional | **C2** | 耐火時間 |
| `article` property | optional | **C2** | "令第114条第1項" 等 |
| `finish-interior` child | optional | C1+C2 | 内装仕上 |
| `finish-exterior` child | optional | C1+C2 | 外装仕上 |
| `ifc-guid` property | **予約** | C3 | Phase 3+ |
| `ifc-type` property | **予約** | C3 | Phase 3+ |

#### 4.11.1 `wall.kind`

| enum | 法令参照 | C2 由来 |
|---|---|---|
| `exterior` | 意-006 | 外壁 |
| `partition` | 意-007 | 間仕切壁 |
| `party-wall` | 令第114条第1項 | 界壁 |
| `fire-partition` | 令第114条第2項 | 防火上主要な間仕切壁 |
| `separation-wall` | 令第114条第3項 | 隔壁 |
| `load-bearing` | — | 耐力壁 (構造) |

### 4.12 `opening`

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `wall-ref` property | ✅ | C1 | 壁 symbol |
| `position` property | ✅ | C1 | 壁始点からの距離 (mm) |
| `width` property | ✅ | C1 | mm |
| `height` property | ✅ | C1 | mm |
| `sill-height` property | 推奨 | C1 | 腰高 mm |
| `kind` property | ✅ | C1 | §4.12.1 |
| `fire-rated` property | optional | **C2** | 防火設備 #true/#false |
| `fire-minutes` property | optional | **C2** | 20/60/90 分 |

#### 4.12.1 `opening.kind`

```
single-door / double-door / sliding-door
swing-window / sliding-window / fixed-window / shutter
```

### 4.13 `space` (室)

| 属性 | 必須 | 由来 | 説明 |
|---|---|---|---|
| `name` property | ✅ | C1 | 室名 (日本語 OK) |
| `boundary` child | ✅ | C1 | polygon (point children) |
| `use-type` property | ✅ | C1+C2 | §4.13.1 |
| `is-habitable` property | 推奨 | C2 | 居室 (採光・換気対象) |
| `ceiling-height` property | optional | C1 | 室個別天井高 (mm) |
| `interior-fire-restriction` property | optional | **C2** | 内装制限 |
| `finishes.floor` / `finishes.wall` / `finishes.ceiling` | optional | C1+C2 | 仕上 |
| `wall-ids` children, unwrap_args | optional | C1 | 周囲壁 ID |
| `daylight-area-m2` property | Phase 2 | **C2** | 採光 (令第19条) |
| `ventilation-area-m2` property | Phase 2 | **C2** | 換気 (令第20条) |
| `smoke-exhaust-area-m2` property | Phase 2 | **C2** | 排煙 (令第126条の2) |
| `evacuation-distance-m` property | Phase 2 | **C2** | 避難距離 (令第120条) |

#### 4.13.1 `space.use-type`

```
居住系:
  living-room, bedroom, children-room, kitchen, dining
  bathroom, washroom, toilet, entrance, entrance-hall
  hallway, stairway, storage
商業系:
  sales-floor (売場), backyard (バックヤード), warehouse (倉庫)
  office, meeting-room, machine-room
設備系:
  parking-space, pipe-space, electrical-shaft, duct-space, elevator-shaft
その他:
  other (name フィールドで詳細)
```

---

## 5. Phase Partitioning

### Phase 1 (今すぐ = このドキュメント範囲)

**含める**: §2.1 ツリー全体 (必須 + 推奨マーク付き). 商業 SC・住宅の実証サンプルをこの schema で完全表現できる.

**除外**: column, beam, slab, ceiling, area-zone, fire-compartment, evacuation-route, daylight-area-m2 等

### Phase 2 (基本設計深化 + 確認申請核心)

- `column` / `beam` / `slab` / `ceiling` (構造/天井)
- `area-zone` (求積領域: 建築面積/床面積)
- `fire-compartment` (防火区画: 令第112条)
- `evacuation-route` (避難経路: 令第120-128条)
- `space.daylight-area-m2` / `ventilation-area-m2` / `smoke-exhaust-area-m2` / `evacuation-distance-m`
- `stair` (階段詳細)

### Phase 3 (実施設計 + IFC 連携)

- `fixture` (建具詳細) / `furniture` / `signage`
- C3 (IFC) フィールド実装: `ifc-guid`, `ifc-type`

### Phase 4+ (設備/計算/USD)

- `hvac` / `plumbing` / `electrical` / `sprinkler`
- `structure-calc` / `daylight-calc` / `ventilation-calc`
- C4 (USD): `cad-usdz` crate 内で完結、schema には触れない

---

## 6. Open Questions

| # | 論点 | 提案決定 |
|---|---|---|
| S1 | `id` を `#[kdl(property)]` で serialize or `#[kdl(skip)]` か | **property** — round-trip 性、空なら v7 生成 |
| S2 | top-level に `gfp-project version` 必要か | **必要** — schema version 判定 |
| S3 | 座標単位は mm / m どちらで KDL 表記 | **mm** — Rust 内部と一致、換算は派生側 |
| S4 | `space.boundary` の頂点ノード名 | **`point`** — z 軸追加余地 |
| S5 | `usage-zone` の KDL 値は日本語/英語 | **日本語** — 建築基準法条文そのまま |
| S6 | `wall.kind` の KDL 値は日本語/英語 | **英語 snake-case** — 文字長・タイポ耐性 |
| S7 | `Project` 型を新設 vs `Building` を top-level に | **`Project` 新設** — LLM メタ/source を正しく乗せられる |
| S8 | `finish` 型は material だけ / 細分 (下地/色/仕上) か | **Phase 1 は material のみ**、細分は Phase 3 |

---

## 7. Full Example

```kdl
gfp-project version="0.1" generator="cad-core 0.1"

project id="019da6cb-8597-79e2-906d-35eb854897b1" name="サンプル商業施設 (SC-01)" {
    created-at "2026-04-20T02:15:00Z"

    source {
        pdf path="sample/fixtures/commercial/sc-01/意匠図一式.pdf" page-index=22
    }

    llm-interpretation scale-mm-per-pt=94.5 detected-module-mm=900 confidence=0.95 {
        model "claude-opus-4-7"
        iteration 1
        note "矩形 58 ペアを SSOT 採用。残り通路は Phase 2"
    }

    revision at="2026-04-20T02:15:00Z" author="opus-4.7" note="初版 D1 phase 2"

    site area-m2=3500 address="〇〇県〇〇市..." {
        usage-zone "商業地域"
        coverage-limit-pct 80
        far-limit-pct 600
    }

    building name="サンプル商業施設 (SC-01)" {
        metadata primary-use="物品販売業を営む店舗" \
                 stories-above-ground=1 \
                 max-height-mm=7500 {
            structure kind="Steel" grade="SN400B"
        }

        floor name="1F" level=0 height=5500 ceiling-height=3500 {
            // --- 外壁 (C1 骨格 + C2 kind) ---
            wall symbol="EW-S" kind="exterior" thickness=200 material="LGS" {
                start x=0 y=0
                end x=36618 y=0
            }
            wall symbol="EW-E" kind="exterior" thickness=200 material="LGS" {
                start x=36618 y=0
                end x=36618 y=59128
            }
            // ... 他の外壁 2 本

            // --- 内壁 (抜粋) ---
            wall symbol="IW-62" kind="partition" thickness=150 material="LGS" {
                start x=4460 y=0
                end x=4460 y=50646
            }
            // ... 他の内壁 25 本

            // --- 売場 (C1+C2 use-type) ---
            space name="Cm売場" use-type="sales-floor" is-habitable=#true {
                boundary {
                    point x=21118 y=8813
                    point x=32555 y=8813
                    point x=32555 y=24898
                    point x=21118 y=24898
                }
            }

            // --- バックヤード ---
            space name="バックヤード" use-type="backyard" is-habitable=#false {
                boundary {
                    point x=21118 y=48803
                    point x=33434 y=48803
                    point x=33434 y=55828
                    point x=21118 y=55828
                }
            }
        }
    }
}
```

---

## 8. Next Steps

1. **このスペックをレビュー・承認**
2. `cad-core` に Rust 型追加:
   - `Project` 新設 (id, name, source, llm_interpretation, revisions, site, building)
   - `Source` / `LlmInterpretation` / `Revision` / `Site` 新設
   - 既存 `Building` / `Floor` / `Wall` / `Space` / `Opening` に `#[derive(KdlDeserialize, KdlSerialize)]` + `#[kdl(...)]`
3. `unison-kdl` を workspace dependency 追加
4. round-trip test (サンプル JSON → Project → KDL → Project → JSON 一致)
5. round-trip example で検証 (`cargo run -p cad-core --example residence14_kdl_roundtrip`)
6. `cad-mcp` に `cad_save_kdl` / `cad_load_kdl` tool 追加

---

## 9. GFP Format (.gfp) Bundle Structure

`.gfp` は **KDL superset** として定義される GFP-aware な拡張子。単一テキスト
ファイルに **複数 top-level group を並べる** ことで、zip 化せず bundle 表現が
可能 (IFC-STEP と同じ哲学)。

### 9.1 拡張子と MIME type

| 拡張子 | MIME type | 用途 |
|---|---|---|
| `.kdl` | `application/kdl` | 単体 project (dev / debug) |
| `.gfp` | `application/vnd.gfp+kdl` | GFP-aware bundle (流通・公式形式) |

`.gfp` は pure KDL parser でも **無害に読める**。GFP 特有の top-level groups を
認識できるのは GFP-aware parser (cad-core) のみ。

### 9.2 Top-level Groups

```kdl
// hello.gfp — 最小形 (project 1 本)
project { ... }    // §7 の Full Example と同じ構造
```

```kdl
// project-full.gfp — bundle 形 (zip 相当をテキストで)
project { ... }    // §2-§7 で定義された Blueprint data

assets {                                       // 派生物の pointer (多形式対応)
    model-ref format="glb"  path="..." sha256="..."  // Web 3D (軽量、既定)
    model-ref format="usdz" path="..." sha256="..."  // iOS AR / Vision Pro / Omniverse
    model-ref format="ifc"  path="..." sha256="..."  // 他 BIM (Revit / ArchiCAD 相互運用)
    drawing-ref format="pdf" path="..."
    drawing-ref format="dxf" path="..."
}

legal {                                        // 法規参照 (制縁の in-file 表現)
    article law="建築基準法" number="第53条" title="建蔽率制限" compliance="pass"
    article law="都市計画法" number="商業地域" compliance="pass"
}

history {                                      // revision chain (時縁 + Axis B 承認)
    revision id=1 at="2026-04-15T10:00:00Z" by="LLM 建築家" {
        change type="initial" summary="..."
        metric name="建築面積" value-m2=2165.2 diff-pct=+0.06
    }
    revision id=2 at="2026-04-20T14:30:00Z" by="森 (建築家)" {
        change type="review" summary="承認"
    }
}

metadata {                                     // ファイル自体の情報
    name "サンプル商業施設 (SC-01)"
    slug "sc-01"
    blueprint-version "0.1"
    gfp-format "KDL"
    gfp-format-version 2
    created-at "..." updated-at "..."
}
```

### 9.3 Top-level group 一覧 (Phase 1)

| group | 責務 | 必須 | 補足 |
|---|---|---|---|
| `project` | Blueprint core data (§4 の Entity tree) | ✅ | §2-§7 仕様と同一 |
| `assets` | 派生物 pointer (glb/usdz/ifc/dxf/pdf 等) | optional | sha256 で integrity 保証可、多形式サポート |
| `legal` | 法規 article 参照 | optional | compliance="pass/fail/review-required/not-applicable" |
| `history` | revision chain (AI/人間混在) | optional | Axis B 承認の物理形 |
| `metadata` | file レベル情報 | optional | slug, version, timestamps |

### 9.3.1 Asset format 対応状況 (多形式派生物)

GFP は 1 つの Blueprint から複数の派生物を吐けるよう設計。`assets` group に
以下の形式を列挙可能:

| format | 用途 | 出力 crate | 状態 |
|---|---|---|---|
| `glb` / `gltf` | Web 3D ビューワ (model-viewer, Three.js) | `cad-gltf` | ✅ 既定 (Phase 1) |
| `usdz` / `usd` | iOS Quick Look AR / Vision Pro / Omniverse / DCC 相互運用 | `cad-usdz` | 🟡 Phase 2 計画 |
| `ifc` | 他 BIM (Revit, ArchiCAD) 相互運用 | — (未実装) | 🔴 Phase 5+ |
| `dxf` / `dwg` | AutoCAD / 2D 製図ツール | `cad-dxf` | ✅ Phase 1 |
| `pdf` | 意匠図原本 (source として) | — (引用のみ) | ✅ 引用可 |

USD (`.usdz` / `.usd`) は特に AR / Vision Pro 対応で重要 — 建築提案を施主に
"スマホの Quick Look で体験" させる導線として Axis C (縁) の視野を広げる。
`cad-usdz` crate は本線 Phase 2 で実装予定。

### 9.4 拡張規則 (Phase 2+)

- 新しい top-level group (例: `simulation`, `cost-estimate`, `permission`)
  を追加する時は、本文書に登録してから実装
- 未知の top-level group は GFP-aware parser で **警告 + skip** (fail-open)
- `gfp-format-version` 偶数 = 公式、奇数 = 実験/他者 (JSON Schema registry パターン)

### 9.5 サンプル

公開サンプル:

- `viewer/samples/residence14.gfp` (74.5 m² 住宅)

実案件由来のサンプル 3 本 (商業 2,165 / 1,781 / 739.5 m²) は 2026-08-29 に
git 管理外 (`user_data/viewer-models/`) へ退避した (ローカルファースト方針)。

公開 URL: `https://gfp.works/viewer/samples/{slug}.gfp`

