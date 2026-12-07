# cad-core データモデル設計（openBIMサブセット）

## 設計方針

国交省「BIM図面審査における入出力基準（初版 令和8年3月24日版）」の意匠分野（意-001〜019）を**gfpサブセット**として実装する。

**原則:**
1. **openBIM準拠** — IFC 2.3.0.1 (IFC2×3) に将来マッピング可能な属性体系
2. **積算直結** — 各オブジェクトの属性が「数量×単価」の根拠になる
3. **BIM図面審査対応** — 確認申請図書表現標準の凡例システムをサポート
4. **段階拡張** — Phase 1: 意匠、Phase 2: 構造、Phase 3: 設備

## 階層構造

```
Project
  └─ Site                      # 敷地（意-001〜003）
      ├─ Boundary[]            # 敷地境界線
      ├─ GroundLevel           # 地盤面・平均地盤面
      ├─ North                 # 方位
      └─ Building[]
          ├─ GridSystem        # 通り芯（意-004）
          ├─ Floor[]           # 各階（意-005）
          │   ├─ LevelLine     # 各階基準線
          │   ├─ Wall[]        # 壁（意-006/007）
          │   ├─ Column[]      # 柱（意-008）※新規
          │   ├─ Slab[]        # 床・屋根・庇（意-009）※新規
          │   ├─ Ceiling[]     # 天井（意-010）※新規
          │   ├─ Opening[]     # 開口部（意-011/017/018）
          │   ├─ Railing[]     # 手すり（意-019）※新規
          │   ├─ Space[]       # 空間/部屋（意-012）※Room を Space に改名
          │   ├─ AreaZone[]    # 求積領域（意-013/014）※新規
          │   └─ Compartment[] # 防火区画/防煙区画（意-015/016）※新規
```

## オブジェクト定義

### Site（敷地）

```rust
pub struct Site {
    pub id: Uuid,
    pub name: String,
    /// 敷地境界線（意-001）
    pub boundaries: Vec<Boundary>,
    /// 地盤面（意-002）
    pub ground_level: GroundLevel,
    /// 方位（意-003）
    pub north_direction: f64,  // 真北からの角度（度）
    /// 建物
    pub buildings: Vec<Building>,
    /// 敷地面積（求積から算出）
    pub site_area: Option<f64>,  // sqm
}

pub struct Boundary {
    pub id: Uuid,
    /// 境界線の種別
    pub kind: BoundaryKind,
    /// 境界線の形状（直線の場合は2点、曲線の場合は頂点列）
    pub points: Vec<Point2D>,
    /// 符号（"A", "B", "1" 等）
    pub symbol: String,
}

pub enum BoundaryKind {
    RoadBoundary,     // 道路境界線
    NeighborBoundary, // 隣地境界線
    RiverBoundary,    // 河川境界線
    Other(String),
}

pub struct GroundLevel {
    /// 地盤面の高さ (mm, GL基準)
    pub elevation: f64,
    /// 平均地盤面（算出値）
    pub average_elevation: Option<f64>,
    /// 符号
    pub symbol: String,
}
```

### Wall（壁）※拡張

```rust
pub struct Wall {
    pub id: Uuid,
    pub start: Point2D,
    pub end: Point2D,
    pub thickness: f64,
    pub height: Option<f64>,
    pub material: WallMaterial,
    pub finish_interior: Option<String>,
    pub finish_exterior: Option<String>,
    /// 壁の種別（意-006/007）
    pub kind: WallKind,
    /// 防火区画の属性（意-015）
    pub fire_compartment: Option<FireCompartment>,
    /// 防煙壁区画の属性（意-016）
    pub smoke_compartment: bool,
    /// 開口部 ID（このウォールに属する）
    pub opening_ids: Vec<Uuid>,
}

pub enum WallKind {
    Exterior,         // 外壁（意-006）
    Partition,        // 間仕切壁（意-007）
    FirePartition,    // 防火上主要な間仕切壁
    PartyWall,        // 界壁
}

pub struct FireCompartment {
    /// 区画種別
    pub kind: FireCompartmentKind,
    /// 区画符号
    pub symbol: String,
    /// 区画面積 (sqm)
    pub area: Option<f64>,
}

pub enum FireCompartmentKind {
    Area,               // 面積区画（令112）
    UseType,            // 異種用途区画
    MainStructure,      // 主要構造部
    Stairwell,          // 竪穴区画
}
```

### Column（柱）※新規

```rust
pub struct Column {
    pub id: Uuid,
    /// 位置（通り芯交点 or 座標）
    pub position: Point2D,
    /// 断面形状
    pub section: ColumnSection,
    /// 材料種別
    pub material: StructuralMaterial,
    /// 符号（"C1", "C2" 等）
    pub symbol: String,
}

pub enum ColumnSection {
    Rectangular { width: f64, depth: f64 },  // 矩形
    Circular { diameter: f64 },              // 円形
    HSection { h: f64, b: f64, tw: f64, tf: f64 },  // H形鋼
}

pub enum StructuralMaterial {
    RC { concrete_grade: String, rebar_grade: String },
    Steel { grade: String },
    Wood { species: String, grade: String },
    SRC { concrete_grade: String, steel_grade: String },
}
```

### Slab（床・屋根・庇）※新規

```rust
pub struct Slab {
    pub id: Uuid,
    pub kind: SlabKind,
    /// 輪郭（閉じたポリゴン）
    pub boundary: Vec<Point2D>,
    /// 厚さ (mm)
    pub thickness: f64,
    /// 高さ (mm, FL基準)
    pub elevation: f64,
    /// 材料
    pub material: StructuralMaterial,
    /// 開口部（床開口）
    pub openings: Vec<SlabOpening>,
}

pub enum SlabKind {
    Floor,        // 床
    Roof,         // 屋根
    Eave,         // 軒
    Canopy,       // 庇
    Balcony,      // バルコニー
    Veranda,      // ベランダ
    Parapet,      // パラペット
}

pub struct SlabOpening {
    pub id: Uuid,
    pub boundary: Vec<Point2D>,
}
```

### Ceiling（天井）※新規

```rust
pub struct Ceiling {
    pub id: Uuid,
    /// 輪郭
    pub boundary: Vec<Point2D>,
    /// 天井高 (mm, FL基準)
    pub height: f64,
    /// 仕上げ
    pub finish: Option<String>,
    /// 下地
    pub substrate: Option<String>,
    /// 内装制限（不燃/準不燃/難燃）
    pub fire_resistance: Option<InteriorFireResistance>,
}

pub enum InteriorFireResistance {
    NonCombustible,       // 不燃
    SemiNonCombustible,   // 準不燃
    FlameResistant,       // 難燃
}
```

### Opening（開口部）※拡張

```rust
pub struct Opening {
    pub id: Uuid,
    pub wall_id: Uuid,
    pub position: f64,
    pub width: f64,
    pub height: f64,
    pub sill_height: f64,
    pub kind: OpeningKind,
    pub spec: Option<String>,
    /// 防火設備の属性（意-017）
    pub fire_rating: Option<FireRating>,
    /// 非常用進入口（意-018）
    pub emergency_entrance: Option<EmergencyEntranceKind>,
    /// 採光・換気・排煙の有効面積計算用
    pub effective_ratio: EffectiveRatio,
}

pub struct FireRating {
    /// 防火設備の種別
    pub kind: FireRatingKind,
    /// 閉鎖方式
    pub closure: ClosureMode,
    /// 遮煙性能
    pub smoke_seal: bool,
    /// 遮熱性能
    pub heat_shield: bool,
}

pub enum FireRatingKind {
    SpecificFireDoor,    // 特定防火設備（令112-1）
    FireDoor,             // 防火設備（法2-9-2ロ）
    Shutter,              // 防火シャッター
    NonCombustibleDoor,   // 不燃戸
    StandardDoor,         // 一般戸
    Rated10Minutes,       // 10分間防火設備
}

pub enum ClosureMode {
    AlwaysClosed,   // 常時閉鎖式
    AutoClosed,     // 随時閉鎖式（煙感知器/熱感知器連動）
    NotOperating,   // 作動しない
}

pub enum EmergencyEntranceKind {
    Primary,    // 非常用進入口（▼赤色）
    Alternate,  // 代替進入口（△白抜き）
}

pub struct EffectiveRatio {
    /// 採光有効面積率
    pub daylight: Option<f64>,
    /// 換気有効面積率
    pub ventilation: Option<f64>,
    /// 排煙有効面積率
    pub smoke_exhaust: Option<f64>,
}
```

### Space（空間/部屋）※Room から改名・拡張

```rust
pub struct Space {
    pub id: Uuid,
    pub name: String,
    /// 輪郭（閉じたポリゴン）
    pub boundary: Vec<Point2D>,
    /// 用途（意-012）
    pub use_type: SpaceUseType,
    /// 居室/非居室の別
    pub is_habitable: bool,
    /// 天井高 (mm)
    pub ceiling_height: Option<f64>,
    /// 内装制限
    pub interior_fire_restriction: Option<InteriorFireResistance>,
    /// 仕上げ
    pub finishes: SpaceFinishes,
    /// 壁 ID（この空間を囲む）
    pub wall_ids: Vec<Uuid>,
    /// 排煙設備の種別
    pub smoke_exhaust: Option<SmokeExhaustKind>,
    /// 歩行距離（避難計算用）
    pub evacuation_distance: Option<f64>,
}

pub enum SpaceUseType {
    Living,        // 居間
    Bedroom,       // 寝室
    Kitchen,       // 台所
    Bathroom,      // 浴室
    Toilet,        // 便所
    Hallway,       // 廊下
    Stairway,      // 階段
    Entrance,      // 玄関
    Storage,       // 収納
    Office,        // 事務室
    SalesFloor,    // 売場
    MachineRoom,   // 機械室
    ParkingSpace,  // 駐車場
    PipeSpace,     // PS
    ElectricalShaft, // EPS
    DuctSpace,     // DS
    Other(String),
}

pub struct SpaceFinishes {
    pub floor: Option<String>,
    pub wall: Option<String>,
    pub ceiling: Option<String>,
    pub floor_substrate: Option<String>,
    pub wall_substrate: Option<String>,
    pub ceiling_substrate: Option<String>,
}

pub enum SmokeExhaustKind {
    Natural,    // 自然排煙
    Mechanical, // 機械排煙
    Exempt,     // 令126条の2第1項各号による適用除外
}
```

### AreaZone（求積領域）※新規

```rust
pub struct AreaZone {
    pub id: Uuid,
    pub kind: AreaZoneKind,
    /// 領域の輪郭
    pub boundary: Vec<Point2D>,
    /// 符号（"①", "②" 等）
    pub symbol: String,
    /// 容積率対象内外の別
    pub volume_ratio_target: VolumeRatioTarget,
    /// 面積 (sqm, 算出値)
    pub area: Option<f64>,
}

pub enum AreaZoneKind {
    BuildingArea,    // 建築面積（意-013）
    FloorArea,       // 床面積（意-014）
    SiteArea,        // 敷地面積
}

pub enum VolumeRatioTarget {
    Included,                 // イ: 建物全体
    Housing,                  // ワ: 住宅の部分
    ElderlyHome,              // カ: 老人ホーム等
    Basement,                 // ロ: 地階の住宅等
    Elevator,                 // ハ: エレベーター昇降路
    CommonHousing,            // ニ: 共同住宅共用部分
    MechanicalParking,        // ホ: 認定機械室駐車場
    ParkingGarage,            // ヘ: 自動車車庫等
    StorageWarehouse,         // ト: 備蓄倉庫
    BatteryStorage,           // チ: 蓄電池設置
    PrivatePowerGeneration,   // リ: 自家発電設備
    WaterTank,                // ヌ: 貯水槽
    DeliveryBox,              // ル: 宅配ボックス
    NotIncluded,              // ヲ: その他不算入
}

pub struct Railing {
    pub id: Uuid,
    /// 位置（線分として）
    pub start: Point2D,
    pub end: Point2D,
    /// 高さ (mm, 床面から上端まで)
    pub height: f64,
    /// 種別
    pub kind: RailingKind,
}

pub enum RailingKind {
    Handrail,  // 手すり壁
    Fence,     // さく
    WireNet,   // 金網
}
```

## Phase 1 実装優先度

| # | オブジェクト | 新規/拡張 | 優先度 |
|---|------------|---------|-------|
| 1 | Site, Boundary, GroundLevel | 新規 | 高 |
| 2 | Wall（WallKind, FireCompartment追加） | 拡張 | 高 |
| 3 | Column | 新規 | 高 |
| 4 | Slab（床/屋根/庇） | 新規 | 高 |
| 5 | Opening（FireRating, EmergencyEntrance追加） | 拡張 | 高 |
| 6 | Space（Roomから改名 + 用途・排煙追加） | 拡張 | 高 |
| 7 | AreaZone（建築面積/床面積求積領域） | 新規 | 高 |
| 8 | Ceiling | 新規 | 中 |
| 9 | Railing | 新規 | 中 |

## IFC マッピング（将来用）

| gfp | IFC |
|-----|-----|
| Site | IfcSite |
| Building | IfcBuilding |
| Floor | IfcBuildingStorey |
| Wall | IfcWall |
| Column | IfcColumn |
| Slab | IfcSlab / IfcRoof |
| Ceiling | IfcCovering |
| Opening | IfcDoor / IfcWindow |
| Space | IfcSpace |
| AreaZone | IfcZone |
| Railing | IfcRailing |
| GridSystem | IfcGrid |

---

この設計で進めていい？→ 承認後、Phase 1 から順次実装
