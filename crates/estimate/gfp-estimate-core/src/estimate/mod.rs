//! 積算エンジン — 建物データから数量を算出し、単価を適用して積算書を生成
//!
//! ## 実案件検証 (架空製作所第1工場 2026-06-29) で判明した死角と、その実装
//! 協力施工会社の112頁契約見積と突合し、「主材×単価」だけの積算が抱える死角を特定。
//! 以下を構造的に解消した:
//!
//! 1. **付帯係数 (`ancillary_rate`)** — 主材に物理的に随伴する付帯工事 (コン打設/ポンプ/目地、
//!    ALC定規アングル/シーリング/開口補強) を独立行で自動計上 (コン+26% / ALC+63% / 鉄骨+50%)。
//! 2. **設備の固定費/変動費分解 (`build_electrical`)** — 受変電=容量ベース固定費、
//!    幹線=面積変動費、照明=器具拾い、弱電=面積。受変電キュービクルは面積按分の死角だった。
//! 3. **用途テンプレート (`build_use_scope`)** — 用途=工場のとき圧縮空気配管・大型床置PAC・
//!    重量シャッターを既定注入。用途特有スコープは原単位に入らない死角だった。
//! 4. **原単位の用途×階数分岐 (`steel_intensity`)** — 単層効率フレーム0.079 vs 多層重量0.108 t/㎡。
//!
//! 係数・原単位は人間値へのフィッティングではなく、物理的必然を実案件から定量化したもの。

use serde::{Deserialize, Serialize};

/// 積算明細行
#[derive(Debug, Serialize)]
pub struct EstimateItem {
    pub category: String,
    pub name: String,
    pub spec: String,
    pub quantity: f64,
    pub unit: String,
    pub unit_price: i64,
    /// 基本料 (円)。「基本料 ＋ 従量」型の単価で数量に依らず掛かる固定費。
    /// 0 = 基本料なし (= amount が数量×単価の単純積)。受変電・仮設電気・揚重・
    /// 重機回送など建築積算では頻出 (B6, MCP-FEEDBACK-2026-08-30)。
    pub base_price: i64,
    /// 金額 (円) = base_price + 数量 × 単価。**この不変条件は
    /// `生成した明細は基本料と従量の和に一致する` テストで担保**（amount を直接書くと
    /// `items_from_estimate` で SessionItem に落とした瞬間に差額が消える = B6 の再演）
    pub amount: i64,
    pub source: String,
}

/// 積算セクション
#[derive(Debug, Serialize)]
pub struct EstimateSection {
    pub number: u32,
    pub name: String,
    pub items: Vec<EstimateItem>,
    pub subtotal: i64,
}

/// 決定論クロスチェックの重大度 (spec §5)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlagSeverity {
    /// 情報 (確認推奨、計算は続行可)
    Info,
    /// 警告 (批准前に確認すべき乖離・レンジ外)
    Warn,
    /// 重大 (計算前提が破綻の可能性)
    Critical,
}

/// 決定論クロスチェックの検出フラグ (spec §5)。
///
/// `run_cross_checks` が返す純粋な検出結果。`ArchitectModel` は書き換えず、
/// confidence の降格は `suggest_confidence` で「提案」に留める (批准は step5 の人)。
/// `EstimateSession` に載せて永続化するため Deserialize も持つ。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossCheckFlag {
    /// チェック種別 (tsubo_rate / geometry_deviation / area_consistency / work_division)
    pub check: String,
    pub severity: FlagSeverity,
    /// 人が読むメッセージ
    pub message: String,
    /// 関連する契約フィールドキー (WebUI が該当行に紐付ける。例 "measured.steel_tonnage_t")
    pub field: Option<String>,
    /// confidence 降格の提案先 (該当 measured を下げるべき先。step5 で人が批准)
    pub suggest_confidence: Option<Confidence>,
}

/// 積算結果。
///
/// `total` は **真コスト** (AI/決定論が出す客観コスト = Σ section.subtotal)。
/// `discount`/`quoted` は **関係性・戦略の層** (spec §6)。値引きは会社同士の付き合いで
/// 人が決めるもので、AIは計算しない (照らすだけ)。既定では discount=0 / quoted=total。
/// `flags` は決定論クロスチェック (spec §5) の検出結果 (対話ループのゲート信号)。
#[derive(Debug, Serialize)]
pub struct EstimateResult {
    pub project_name: String,
    pub floor_area_m2: f64,
    pub sections: Vec<EstimateSection>,
    /// 真コスト (Σ section.subtotal、税抜)
    pub total: i64,
    /// 値引き (関係性・戦略の調整。人が入力、AIは計算しない)。既定 0
    pub discount: i64,
    /// 値引きの理由メモ (任意: なぜこの客先にこの額か)
    pub discount_reason: String,
    /// 提示額 = total − discount
    pub quoted: i64,
    /// 決定論クロスチェックの検出フラグ (spec §5、対話ループのゲート信号)
    pub flags: Vec<CrossCheckFlag>,
}

impl EstimateResult {
    /// 関係性・戦略の値引きを適用する (spec §6、人の領域)。
    /// AIは真コストを差し出すだけ。値引きは担当者が客先との関係で決める。
    /// 対話UX (step5) / セッションの値引き入力で消費する。
    #[allow(dead_code)]
    pub fn with_discount(mut self, amount: i64, reason: impl Into<String>) -> Self {
        self.discount = amount;
        self.discount_reason = reason.into();
        self.quoted = self.total - amount;
        self
    }
}

// 建物用途 — 原単位・スコープ分岐の軸 (死角③④の修正基盤)。**B-4 (2026-09-04 答え合わせ #1)** からは
// 用途別プリセット (`use_preset`、「その用途なら必ず問う」明細) の軸でもある。
//
// 案件名からの推定 (`BuildingUse::infer`) は簡易で外れる (「サンプル商業施設SC-01」= 店舗、は読めない)
// ので、積算士は `CreateSession(use_type)` / `UpdateSession(patch={use_type})` で明示できる
// (`EstimateSession.use_type`)。JSON / MCP スキーマは lowercase の英語名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BuildingUse {
    Factory,
    Warehouse,
    Commercial,
    Retail,
    Office,
    Residence,
    Medical,
}

impl BuildingUse {
    /// 全用途 (MCP の説明文・テストで列挙するため。variant を足したらここと [`Self::label`] /
    /// [`use_preset`] も足す)
    pub const ALL: [Self; 7] = [
        Self::Factory,
        Self::Warehouse,
        Self::Commercial,
        Self::Retail,
        Self::Office,
        Self::Residence,
        Self::Medical,
    ];

    /// 案件名から用途を推論する (UI 未対応でも機能を live にするための簡易推論)。判別不能なら Commercial。
    /// 順番に意味がある: 「工場」は「工場棟事務所」でも工場、「店」は「店舗兼事務所」でも店舗。
    pub fn infer(project_name: &str) -> Self {
        let has = |kws: &[&str]| kws.iter().any(|k| project_name.contains(k));
        if has(&["工場"]) {
            Self::Factory
        } else if has(&["倉庫", "物流"]) {
            Self::Warehouse
        } else if has(&["邸", "住宅", "戸建"]) {
            Self::Residence
        } else if has(&[
            "医院",
            "クリニック",
            "病院",
            "診療所",
            "外科",
            "内科",
            "歯科",
            "皮膚科",
            "眼科",
            "小児科",
            "耳鼻",
        ]) {
            Self::Medical
        } else if has(&["店舗", "ストア", "ショップ"])
            || (has(&["店"]) && !has(&["支店", "本店"]))
            || (has(&["マート"]) && !has(&["スマート"]))
        {
            Self::Retail
        } else if has(&["事務所", "オフィス"]) {
            Self::Office
        } else {
            Self::Commercial
        }
    }

    /// 表示名 (flag メッセージ・GetSession の building.use_label)
    pub fn label(self) -> &'static str {
        match self {
            Self::Factory => "工場",
            Self::Warehouse => "倉庫",
            Self::Commercial => "商業施設",
            Self::Retail => "店舗",
            Self::Office => "事務所",
            Self::Residence => "住宅",
            Self::Medical => "医院・クリニック",
        }
    }

    /// JSON / MCP スキーマの名前 (serde の lowercase と同じ。エラー文の許容値列挙に使う)
    pub fn json_name(self) -> &'static str {
        match self {
            Self::Factory => "factory",
            Self::Warehouse => "warehouse",
            Self::Commercial => "commercial",
            Self::Retail => "retail",
            Self::Office => "office",
            Self::Residence => "residence",
            Self::Medical => "medical",
        }
    }
}

/// 建物プロファイル — 積算エンジンの入力パラメータ
pub struct BuildingProfile {
    pub floor_area_m2: f64,
    /// 平面の幅 (mm)
    pub width_mm: f64,
    /// 平面の奥行 (mm)
    pub depth_mm: f64,
    pub stories: u32,
    pub use_type: BuildingUse,
    /// 構造種別 (B-4)。単価DB の幾何セクションは鉄骨造前提なので、木造 / RC では鉄骨・ALC・鉄骨足場の
    /// 行を立てない (躯体は category_checklist が「木工事 / 鉄筋 / 型枠 が未計上」と問う)
    pub structure: StructureType,
}

/// 鉄骨原単位 (t/㎡) — 用途×階数で分岐 (死角④)。
/// 単層効率フレームは軽く、多層・重量用途ほど重い。
fn steel_intensity(p: &BuildingProfile) -> f64 {
    match (p.use_type, p.stories) {
        // 単層効率フレーム (実案件109.2t÷1,392㎡で校正)。倉庫も同じ架構
        (BuildingUse::Factory | BuildingUse::Warehouse, 0 | 1) => 0.079,
        (BuildingUse::Factory | BuildingUse::Warehouse, _) => 0.095, // 多層工場
        (BuildingUse::Office, _) => 0.115,
        // 商業 / 店舗 / 医院 / 住宅は多層重量フレームの既定値を流用。鉄骨行は `BuildingProfile.structure`
        // が Steel のときだけ立つ (木造 / RC では使われない)。住宅は青葉様邸の答え合わせで校正する
        (
            BuildingUse::Commercial
            | BuildingUse::Retail
            | BuildingUse::Medical
            | BuildingUse::Residence,
            _,
        ) => 0.108,
    }
}

/// 単価エントリ
struct UnitPrice {
    name: &'static str,
    unit: &'static str,
    price: i64,
    basis: QuantityBasis,
    /// 付帯係数: 主材費に対する付帯工事の比率。`> 0.0` で付帯行を独立計上 (死角①)。
    ancillary_rate: f64,
    /// 付帯の内容 (付帯行の spec に出す)。
    ancillary_desc: &'static str,
}

#[derive(Clone, Copy)]
enum QuantityBasis {
    FloorArea,
    ExtWallArea,
    SlabVolume,
    SlabVolumeSub,
    FoundationVolume,
    SteelTonnage,
}

/// 算出数量
struct Quantities {
    floor_area: f64,
    ext_wall_area: f64,
    slab_volume: f64,
    slab_volume_sub: f64,
    foundation_volume: f64,
    steel_tonnage: f64,
}

impl Quantities {
    fn get(&self, basis: QuantityBasis) -> f64 {
        match basis {
            QuantityBasis::FloorArea => self.floor_area,
            QuantityBasis::ExtWallArea => self.ext_wall_area,
            QuantityBasis::SlabVolume => self.slab_volume,
            QuantityBasis::SlabVolumeSub => self.slab_volume_sub,
            QuantityBasis::FoundationVolume => self.foundation_volume,
            QuantityBasis::SteelTonnage => self.steel_tonnage,
        }
    }
}

/// 付帯なしのショートハンド
const NO_ANCILLARY: f64 = 0.0;

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// 単価DB（商業店舗積算書から学習 ＋ 付帯係数・鉄骨原単位は架空製作所第1工場検証由来）
const UNIT_PRICES: &[UnitPrice] = &[
    UnitPrice {
        name: "水盛遣り方",
        unit: "㎡",
        price: 170,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "型板墨出し",
        unit: "㎡",
        price: 230,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "外部足場 枠組",
        unit: "㎡",
        price: 2050,
        basis: QuantityBasis::ExtWallArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "内部足場 脚立",
        unit: "㎡",
        price: 230,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "内部足場 ローリング",
        unit: "㎡",
        price: 680,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "鉄筋型枠足場",
        unit: "㎡",
        price: 430,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "鉄骨足場",
        unit: "㎡",
        price: 800,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "養生費",
        unit: "㎡",
        price: 230,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "片付け清掃費",
        unit: "㎡",
        price: 460,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "発生材処分費",
        unit: "㎡",
        price: 340,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "土間防湿シート",
        unit: "㎡",
        price: 170,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "捨コンクリート",
        unit: "m³",
        price: 21000,
        basis: QuantityBasis::SlabVolumeSub,
        ancillary_rate: 0.10,
        ancillary_desc: "打設費",
    },
    UnitPrice {
        name: "基礎コンクリート",
        unit: "m³",
        price: 21400,
        basis: QuantityBasis::FoundationVolume,
        ancillary_rate: 0.26,
        ancillary_desc: "打設・ポンプ圧送・打継処理",
    },
    UnitPrice {
        name: "土間コンクリート",
        unit: "m³",
        price: 21000,
        basis: QuantityBasis::SlabVolume,
        ancillary_rate: 0.26,
        ancillary_desc: "打設・ポンプ圧送・カッター目地・止水板",
    },
    // 鉄骨本体: 数量は用途×階数で分岐した原単位 (死角④)。付帯は柱脚/二次部材/検査 (死角①)。
    UnitPrice {
        name: "鉄骨 本体",
        unit: "t",
        price: 420000,
        basis: QuantityBasis::SteelTonnage,
        ancillary_rate: 0.50,
        ancillary_desc: "柱脚・二次部材(胴縁/母屋/下地)・建方検査",
    },
    // ALC: panel に定規アングル・シーリング・開口補強・荷揚げが随伴 (材料費の約63%)
    UnitPrice {
        name: "外壁ALC t100",
        unit: "㎡",
        price: 10100,
        basis: QuantityBasis::ExtWallArea,
        ancillary_rate: 0.63,
        ancillary_desc: "定規アングル・版間シーリング・開口補強・荷揚げ",
    },
    UnitPrice {
        name: "軽鉄天井下地 19型",
        unit: "㎡",
        price: 2130,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
    UnitPrice {
        name: "天井断熱材 GW t50",
        unit: "㎡",
        price: 1940,
        basis: QuantityBasis::FloorArea,
        ancillary_rate: NO_ANCILLARY,
        ancillary_desc: "",
    },
];

fn calculate_quantities(p: &BuildingProfile) -> Quantities {
    let perimeter_m = 2.0 * (p.width_mm + p.depth_mm) / 1000.0;
    // 軒高は用途で分岐 (工場は天井が高い)
    let building_height_m = match p.use_type {
        BuildingUse::Factory | BuildingUse::Warehouse => 6.5,
        _ => 5.5,
    };

    Quantities {
        floor_area: p.floor_area_m2,
        ext_wall_area: round1(perimeter_m * building_height_m),
        slab_volume: round1(p.floor_area_m2 * 0.15),
        slab_volume_sub: round1(p.floor_area_m2 * 0.05),
        foundation_volume: round1(perimeter_m * 0.4 * 0.7),
        steel_tonnage: round1(p.floor_area_m2 * steel_intensity(p)),
    }
}

/// 主材行に随伴する付帯行を生成する (付帯係数が 0 なら None)。
fn ancillary_item(up: &UnitPrice, main_amount: i64) -> Option<EstimateItem> {
    if up.ancillary_rate <= 0.0 {
        return None;
    }
    let amount = (main_amount as f64 * up.ancillary_rate).round() as i64;
    Some(EstimateItem {
        category: "A.建築工事".to_string(),
        name: format!("{}付帯", up.name),
        spec: format!(
            "{}（主材費×{:.0}%）",
            up.ancillary_desc,
            up.ancillary_rate * 100.0
        ),
        quantity: 1.0,
        unit: "式".to_string(),
        unit_price: amount,
        base_price: 0,
        amount,
        source: "付帯係数 (実案件検証 2026-06-29)".to_string(),
    })
}

/// 電気設備を「固定費＋面積変動費＋器具拾い」に分解する (死角①)。
/// 受変電キュービクルは容量(kVA)ベースの固定費で、面積按分では捉えられない。
fn build_electrical(p: &BuildingProfile, kva_override: Option<f64>) -> EstimateSection {
    let cat = "C.電気設備工事";
    let mut items = Vec::new();

    // 1) 高圧受変電 — 容量ベース固定費 (基本費 ＋ ¥70,000/kVA)
    // 受変電図の実測容量があればそれを優先、無ければ用途別負荷密度で導出 (override-or-derive)
    let load_density = electrical_load_density(p.use_type);
    let kva = match kva_override {
        Some(v) => v,
        None => (p.floor_area_m2 * load_density).round(),
    };
    const JUDEN_BASE: i64 = 6_000_000;
    const JUDEN_PER_KVA: i64 = 70_000;
    let juden = JUDEN_BASE + (kva * JUDEN_PER_KVA as f64) as i64;
    items.push(EstimateItem {
        category: cat.to_string(),
        name: "高圧受変電設備".to_string(),
        spec: format!("キュービクル {kva:.0}kVA（基本¥{JUDEN_BASE}＋¥{JUDEN_PER_KVA}/kVA）"),
        quantity: kva,
        unit: "kVA".to_string(),
        unit_price: JUDEN_PER_KVA,
        base_price: JUDEN_BASE,
        amount: juden,
        source: "容量ベース固定費 (死角①修正)".to_string(),
    });

    // 2) 幹線・動力・配線 — 面積変動費
    let wiring = (p.floor_area_m2 * 11_000.0).round() as i64;
    items.push(EstimateItem {
        category: cat.to_string(),
        name: "幹線・動力・配線".to_string(),
        spec: "幹線・動力盤・ケーブルラック・配線".to_string(),
        quantity: p.floor_area_m2,
        unit: "㎡".to_string(),
        unit_price: 11_000,
        base_price: 0,
        amount: wiring,
        source: "面積変動費".to_string(),
    });

    // 3) 照明 — 器具拾い概算 (約8㎡/台、器具＋工事 ¥35,000/台)
    let fixtures = (p.floor_area_m2 / 8.0).ceil();
    let lighting = (fixtures * 35_000.0) as i64;
    items.push(EstimateItem {
        category: cat.to_string(),
        name: "照明器具".to_string(),
        spec: "LED器具＋取付工事 (約8㎡/台)".to_string(),
        quantity: fixtures,
        unit: "台".to_string(),
        unit_price: 35_000,
        base_price: 0,
        amount: lighting,
        source: "器具拾い概算".to_string(),
    });

    // 4) 弱電・防災 — 面積変動費 (自火報・放送・ITV・LAN・非常灯)
    let weak = (p.floor_area_m2 * 11_000.0).round() as i64;
    items.push(EstimateItem {
        category: cat.to_string(),
        name: "弱電・防災設備".to_string(),
        spec: "自火報・放送・ITV・LAN・非常灯".to_string(),
        quantity: p.floor_area_m2,
        unit: "㎡".to_string(),
        unit_price: 11_000,
        base_price: 0,
        amount: weak,
        source: "面積変動費".to_string(),
    });

    let subtotal = items
        .iter()
        .map(|i| i.amount)
        .fold(0i64, i64::saturating_add);
    EstimateSection {
        number: 30,
        name: "電気設備工事".to_string(),
        items,
        subtotal,
    }
}

/// 用途から既定の用途スコープを導く (契約 (model) 無しの後方互換シム用)。
fn default_scope(p: &BuildingProfile) -> ScopeFlags {
    if p.use_type == BuildingUse::Factory {
        ScopeFlags {
            compressed_air_piping: true,
            large_floor_pac: (p.floor_area_m2 / 200.0).ceil() as u32,
            heavy_shutters: 2,
        }
    } else {
        ScopeFlags::default()
    }
}

/// 用途特有スコープを注入する (死角②)。スコープは契約の `ScopeFlags` で駆動する。
/// 工場の圧縮空気配管・大型床置PAC・重量シャッターは原単位に入らないため明示計上する。
fn build_use_scope(floor_area: f64, scope: &ScopeFlags) -> Option<EstimateSection> {
    let cat = "工場用途スコープ";
    let mut items = Vec::new();

    // 圧縮空気配管 (生産用、面積ベース概算)
    if scope.compressed_air_piping {
        let air = (floor_area * 4_500.0).round() as i64;
        items.push(EstimateItem {
            category: cat.to_string(),
            name: "圧縮空気配管".to_string(),
            spec: "SGP配管・バルブ・架台 (生産設備用)".to_string(),
            quantity: floor_area,
            unit: "㎡".to_string(),
            unit_price: 4_500,
            base_price: 0,
            amount: air,
            source: "工場テンプレート (死角②)".to_string(),
        });
    }

    // 大型床置パッケージエアコン (員数は契約 or 用途から)
    if scope.large_floor_pac > 0 {
        let pac = scope.large_floor_pac as f64;
        items.push(EstimateItem {
            category: cat.to_string(),
            name: "大型床置パッケージエアコン".to_string(),
            spec: "25kW級 床置形".to_string(),
            quantity: pac,
            unit: "台".to_string(),
            unit_price: 1_200_000,
            base_price: 0,
            amount: (pac * 1_200_000.0) as i64,
            source: "工場テンプレート (死角②)".to_string(),
        });
    }

    // 電動重量シャッター (搬入口)
    if scope.heavy_shutters > 0 {
        let sh = scope.heavy_shutters as f64;
        items.push(EstimateItem {
            category: cat.to_string(),
            name: "電動重量シャッター".to_string(),
            spec: "W5,000×H5,000 水圧開放装置付".to_string(),
            quantity: sh,
            unit: "か所".to_string(),
            unit_price: 1_320_000,
            base_price: 0,
            amount: (sh * 1_320_000.0) as i64,
            source: "工場テンプレート (死角②)".to_string(),
        });
    }

    if items.is_empty() {
        return None;
    }
    let subtotal = items
        .iter()
        .map(|i| i.amount)
        .fold(0i64, i64::saturating_add);
    Some(EstimateSection {
        number: 50,
        name: "工場用途スコープ".to_string(),
        items,
        subtotal,
    })
}

/// 幾何駆動セクションを単価DBから組む (override-or-derive 済みの数量を受け取る)。
fn build_geometry_sections(
    quantities: &Quantities,
    structure: StructureType,
) -> Vec<EstimateSection> {
    // 鉄骨造にしか無い行 (B-4)。木造 / RC の躯体 (木工事 / 鉄筋 / 型枠) は単価DB に無いので、
    // 幻の鉄骨を積むより立てずに category_checklist へ渡す
    const STEEL_ONLY: &[&str] = &["鉄骨足場", "鉄骨 本体", "外壁ALC t100"];
    // 幾何駆動セクション (単価DB × 数量)
    let sections_def: &[(&str, u32, &[&str])] = &[
        (
            "直接仮設工事",
            1,
            &[
                "水盛遣り方",
                "型板墨出し",
                "外部足場 枠組",
                "内部足場 脚立",
                "内部足場 ローリング",
                "鉄筋型枠足場",
                "鉄骨足場",
                "養生費",
                "片付け清掃費",
                "発生材処分費",
            ],
        ),
        ("土・地業工事", 2, &["土間防湿シート"]),
        (
            "コンクリート工事",
            4,
            &["捨コンクリート", "基礎コンクリート", "土間コンクリート"],
        ),
        ("鉄骨工事", 5, &["鉄骨 本体"]),
        ("ALC工事", 6, &["外壁ALC t100"]),
        (
            "内外装工事",
            16,
            &["軽鉄天井下地 19型", "天井断熱材 GW t50"],
        ),
    ];

    let mut sections = Vec::new();

    for (section_name, number, item_names) in sections_def {
        let mut items = Vec::new();
        for item_name in *item_names {
            if structure != StructureType::Steel && STEEL_ONLY.contains(item_name) {
                continue;
            }
            let up = UNIT_PRICES.iter().find(|p| p.name == *item_name).unwrap();
            let qty = quantities.get(up.basis);
            let amount = (qty * up.price as f64).round() as i64;

            items.push(EstimateItem {
                category: "A.建築工事".to_string(),
                name: up.name.to_string(),
                spec: String::new(),
                quantity: qty,
                unit: up.unit.to_string(),
                unit_price: up.price,
                base_price: 0,
                amount,
                source: "図面自動算出".to_string(),
            });

            if let Some(anc) = ancillary_item(up, amount) {
                items.push(anc);
            }
        }

        if items.is_empty() {
            continue; // 鉄骨工事 / ALC工事 が丸ごと空 (木造 / RC)
        }
        let subtotal = items
            .iter()
            .map(|i| i.amount)
            .fold(0i64, i64::saturating_add);
        sections.push(EstimateSection {
            number: *number,
            name: section_name.to_string(),
            items,
            subtotal,
        });
    }

    sections
}

/// 実測オーバーライドを適用した数量 (override-or-derive, spec §4)。
/// 読めた実測 (measured) は幾何からの導出に勝つ。
fn calculate_quantities_with(model: &ArchitectModel) -> Quantities {
    let p = model.to_building_profile();
    let mut q = calculate_quantities(&p);
    if let Some(v) = model
        .measured
        .steel_tonnage_t
        .as_ref()
        .and_then(|m| m.value)
    {
        q.steel_tonnage = v;
    }
    if let Some(v) = model
        .measured
        .ext_wall_alc_m2
        .as_ref()
        .and_then(|m| m.value)
    {
        q.ext_wall_area = v;
    }
    q
}

/// 契約 (`ArchitectModel`) から積算する — ②抽出 の本線エントリ。
/// 実測があれば幾何導出に勝ち、受変電は容量実測を優先、用途スコープは契約フラグで注入する。
pub fn generate_estimate_from_model(model: &ArchitectModel) -> EstimateResult {
    let p = model.to_building_profile();
    let quantities = calculate_quantities_with(model);

    let mut sections = build_geometry_sections(&quantities, p.structure);
    // 死角① 設備の固定費/変動費分解 (受変電容量は実測を優先)
    let kva = model.measured.electrical_kva.as_ref().and_then(|m| m.value);
    sections.push(build_electrical(&p, kva));
    // 死角② 用途特有スコープ (契約フラグで注入)
    if let Some(scope) = build_use_scope(p.floor_area_m2, &model.scope) {
        sections.push(scope);
    }

    // total = 真コスト。値引き (関係性の層) は人が with_discount で後付けする (AIは出さない)。
    let total = sections
        .iter()
        .map(|s| s.subtotal)
        .fold(0i64, i64::saturating_add);
    let mut result = EstimateResult {
        project_name: model.project.name.clone(),
        floor_area_m2: p.floor_area_m2,
        sections,
        total,
        discount: 0,
        discount_reason: String::new(),
        quoted: total,
        flags: Vec::new(),
    };
    // 決定論クロスチェック (spec §5) — confidence 降格 or 乖離フラグを載せる
    result.flags = run_cross_checks(model, &result);
    result
}

/// 積算書を自動生成 (後方互換シム)。
/// `BuildingProfile` から既定の契約を組み、本線 `generate_estimate_from_model` へ委譲する。
pub fn generate_estimate(project_name: &str, p: &BuildingProfile) -> EstimateResult {
    let model = ArchitectModel::from_profile(project_name, p);
    generate_estimate_from_model(&model)
}

mod checks;
mod model;
use checks::electrical_load_density;
pub use checks::*;
pub use model::*;

#[cfg(test)]
mod contract_tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "project": { "name": "架空製作所第1工場", "use": "factory", "stories": 1, "structure": "S" },
      "geometry": { "floor_area_m2": 1391.69, "building_area_m2": 1390.0, "perimeter_m": 158.0, "eave_height_m": 6.92, "ceiling_height_m": 5.0 },
      "measured": {
        "steel_tonnage_t": { "value": 109.2, "source": "S-130", "confidence": "high" },
        "ext_wall_alc_m2": { "value": 1093, "source": "立面", "confidence": "medium" },
        "electrical_kva": { "value": null, "source": "E-14", "confidence": "low" },
        "fittings": [ { "mark": "SS-1", "kind": "重量シャッター", "count": 2, "source": "A-100" } ]
      },
      "scope": { "compressed_air_piping": true, "large_floor_pac": 7, "heavy_shutters": 2 },
      "context": {
        "price_basis": { "as_of": "2026-06", "source": "全国標準", "confidence": "medium" },
        "region_factor": { "pref": "群馬", "labor": 1.0, "transport": 1.05, "confidence": "medium" },
        "regulations": [ { "name": "多雪地域", "applies": true, "source": "多雪地域自治体", "confidence": "high" } ],
        "ratified_by": null
      },
      "notes": ["工事区分Cは計上外"],
      "open_questions": ["受変電容量がkVA明示なし"]
    }"#;

    #[test]
    fn 契約jsonがデシリアライズできる() {
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        assert_eq!(m.project.use_type, BuildingUse::Factory);
        assert_eq!(m.geometry.floor_area_m2, 1391.69);
        assert_eq!(
            m.measured.steel_tonnage_t.as_ref().unwrap().value,
            Some(109.2)
        );
        // 読めない値は None → エンジンが幾何から導出する印
        assert_eq!(m.measured.electrical_kva.as_ref().unwrap().value, None);
        assert_eq!(m.scope.heavy_shutters, 2);
        assert_eq!(m.measured.fittings.len(), 1);
    }

    #[test]
    fn 批准前は計算開始不可で批准後は可() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        assert!(!m.is_ratified()); // ratified_by: null
        m.context.ratified_by = Some("佐藤".into());
        assert!(m.is_ratified());
    }

    #[test]
    fn building_profileが外周を再現する() {
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let p = m.to_building_profile();
        assert_eq!(p.use_type, BuildingUse::Factory);
        assert_eq!(p.floor_area_m2, 1391.69);
        let perimeter = 2.0 * (p.width_mm + p.depth_mm) / 1000.0;
        assert!((perimeter - 158.0).abs() < 1e-6);
    }

    #[test]
    fn 用途は小文字でシリアライズされる() {
        assert_eq!(
            serde_json::to_string(&BuildingUse::Factory).unwrap(),
            "\"factory\""
        );
    }

    // ── 契約経路 (override-or-derive, spec §4) ──

    #[test]
    fn 実測が原単位に勝つ_鉄骨() {
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let r = generate_estimate_from_model(&m);
        let steel = r
            .sections
            .iter()
            .find(|s| s.name == "鉄骨工事")
            .unwrap()
            .items
            .iter()
            .find(|i| i.name == "鉄骨 本体")
            .unwrap()
            .quantity;
        // measured.steel_tonnage_t = 109.2 が幾何導出(≈109.9)を上書きする
        assert_eq!(steel, 109.2);
    }

    #[test]
    fn 受変電容量の実測が優先される() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        m.measured.electrical_kva = Some(Measurement {
            value: Some(200.0),
            source: "E-14".into(),
            confidence: Confidence::High,
        });
        let r = generate_estimate_from_model(&m);
        let kva = r
            .sections
            .iter()
            .find(|s| s.name == "電気設備工事")
            .unwrap()
            .items
            .iter()
            .find(|i| i.name == "高圧受変電設備")
            .unwrap()
            .quantity;
        assert_eq!(kva, 200.0);
    }

    #[test]
    fn 用途スコープは契約フラグで注入される() {
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let r = generate_estimate_from_model(&m);
        assert!(r.sections.iter().any(|s| s.name == "工場用途スコープ"));
        // スコープを空にすると注入されない
        let mut m2 = m.clone();
        m2.scope = ScopeFlags::default();
        let r2 = generate_estimate_from_model(&m2);
        assert!(!r2.sections.iter().any(|s| s.name == "工場用途スコープ"));
    }

    // ── 決定論クロスチェック (spec §5) ──

    #[test]
    fn 実測が幾何と近ければ乖離フラグは出ない() {
        // SAMPLE: 鉄骨109.2≈導出109.9(-0.7%)、ALC1093≈導出1027(+6.4%) いずれも10%未満
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let r = generate_estimate_from_model(&m);
        assert!(r.flags.iter().all(|f| f.check != "geometry_deviation"));
    }

    #[test]
    fn 実測が幾何から10パーセント超乖離すると警告とconfidence降格提案() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        // 導出≈109.9t に対し 140t は +27% 乖離
        m.measured.steel_tonnage_t = Some(Measurement {
            value: Some(140.0),
            source: "S-130鉄骨部材リスト".into(),
            confidence: Confidence::High,
        });
        let r = generate_estimate_from_model(&m);
        let f = r
            .flags
            .iter()
            .find(|f| f.check == "geometry_deviation")
            .expect("鉄骨の乖離フラグが出るはず");
        assert_eq!(f.severity, FlagSeverity::Warn);
        assert_eq!(f.field.as_deref(), Some("measured.steel_tonnage_t"));
        // 実測は疑わしいので confidence を Low へ降格「提案」(適用は step5 の人)
        assert_eq!(f.suggest_confidence, Some(Confidence::Low));
    }

    #[test]
    fn 整合した面積では面積フラグは出ない() {
        // SAMPLE: building1390 ≤ 延床1391.69 ≤ 1390×1×1.05=1459.5 いずれも整合
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let r = generate_estimate_from_model(&m);
        assert!(r.flags.iter().all(|f| f.check != "area_consistency"));
    }

    #[test]
    fn 面積矛盾_建築面積が延床を超えるとcritical() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        m.geometry.building_area_m2 = 2000.0; // 延床1391.69 < 建築2000 は矛盾
        let r = generate_estimate_from_model(&m);
        let f = r
            .flags
            .iter()
            .find(|f| f.check == "area_consistency")
            .expect("面積矛盾フラグが出るはず");
        assert_eq!(f.severity, FlagSeverity::Critical);
    }

    #[test]
    fn 面積矛盾_延床が建築面積かける階数を超えると警告() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        m.geometry.floor_area_m2 = 3000.0;
        m.geometry.building_area_m2 = 1000.0;
        m.project.stories = 1; // 延床3000 > 建築1000×1階×1.05 は矛盾
        let r = generate_estimate_from_model(&m);
        assert!(
            r.flags
                .iter()
                .any(|f| f.check == "area_consistency" && f.severity == FlagSeverity::Warn)
        );
    }

    #[test]
    fn 工事区分の計上外指定が注意フラグになる() {
        // SAMPLE notes: "工事区分Cは計上外" が計上外マーカーに一致
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let r = generate_estimate_from_model(&m);
        let f = r
            .flags
            .iter()
            .find(|f| f.check == "work_division")
            .expect("計上外の注意フラグが出るはず");
        assert_eq!(f.severity, FlagSeverity::Info);
    }

    #[test]
    fn 坪単価が想定レンジ外だとフラグが立つ() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        // 面積を極小にすると受変電などの固定費支配で坪単価が跳ね上がる
        m.geometry.floor_area_m2 = 20.0;
        let r = generate_estimate_from_model(&m);
        assert!(r.flags.iter().any(|f| f.check == "tsubo_rate"));
    }

    #[test]
    fn 実案件サンプルは坪単価レンジ内で致命フラグを出さない() {
        // 架空製作所第1工場の実データは健全 = Critical フラグが出ないことを回帰で固定
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let r = generate_estimate_from_model(&m);
        assert!(r.flags.iter().all(|f| f.severity != FlagSeverity::Critical));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(use_type: BuildingUse, stories: u32) -> BuildingProfile {
        BuildingProfile {
            floor_area_m2: 1320.0,
            width_mm: 55000.0,
            depth_mm: 24000.0,
            stories,
            use_type,
            structure: StructureType::Steel,
        }
    }

    /// B-4 (レビュー S1): 構造が明示されたら初期積算に効く — 木造 / RC では鉄骨・ALC・鉄骨足場の行を
    /// 立てない (幻の鉄骨で坪単価が「レンジ内」に化けるのを止める)。仮設・基礎は残る。
    #[test]
    fn 木造と鉄筋コンクリート造は鉄骨の行を立てない() {
        let mut p = profile(BuildingUse::Residence, 2);
        p.floor_area_m2 = 120.0;
        for st in [StructureType::Wood, StructureType::Rc] {
            p.structure = st;
            let r = generate_estimate("住宅", &p);
            let sections: Vec<&str> = r.sections.iter().map(|s| s.name.as_str()).collect();
            let names: Vec<&str> = r
                .sections
                .iter()
                .flat_map(|s| s.items.iter().map(|i| i.name.as_str()))
                .collect();
            assert!(
                !sections.contains(&"鉄骨工事") && !sections.contains(&"ALC工事"),
                "{st:?}: {sections:?}"
            );
            assert!(!names.contains(&"鉄骨足場"), "{st:?}: {names:?}");
            assert!(
                names.contains(&"外部足場 枠組") && names.contains(&"基礎コンクリート"),
                "仮設・基礎は残る: {names:?}"
            );
        }
        p.structure = StructureType::Steel;
        let r = generate_estimate("鉄骨", &p);
        assert!(r.sections.iter().any(|s| s.name == "鉄骨工事"));
        // 契約 (ArchitectModel) 経由でも同じ: project.structure の文字列から解決する
        let mut m = ArchitectModel::from_profile("住宅", &p);
        assert_eq!(m.project.structure, "steel");
        m.project.structure = "木造 2階建".into();
        let r = generate_estimate_from_model(&m);
        assert!(!r.sections.iter().any(|s| s.name == "鉄骨工事"));
    }

    #[test]
    fn 契約の構造文字列を解決する() {
        for (s, expected) in [
            ("wood", StructureType::Wood),
            ("W", StructureType::Wood),
            ("木造 2階建", StructureType::Wood),
            ("rc", StructureType::Rc),
            ("SRC造", StructureType::Rc),
            ("steel", StructureType::Steel),
            ("", StructureType::Steel),
            ("不明", StructureType::Steel),
        ] {
            assert_eq!(StructureType::parse_lenient(s), expected, "{s:?}");
        }
    }

    fn 商業相当() -> EstimateResult {
        generate_estimate("商業ビル", &profile(BuildingUse::Commercial, 1))
    }

    fn section<'a>(r: &'a EstimateResult, name: &str) -> &'a EstimateSection {
        r.sections.iter().find(|s| s.name == name).unwrap()
    }

    // ── 付帯係数 (死角①の一部) ──
    #[test]
    fn 付帯係数がコン工事に独立行として計上される() {
        let r = 商業相当();
        let con = section(&r, "コンクリート工事");
        let n = con
            .items
            .iter()
            .filter(|i| i.name.ends_with("付帯"))
            .count();
        assert_eq!(n, 3, "コン付帯行が想定数と一致しない: {n}");
    }

    #[test]
    fn 付帯金額は主材費に係数を掛けた値() {
        let r = 商業相当();
        let con = section(&r, "コンクリート工事");
        let 基礎 = con
            .items
            .iter()
            .find(|i| i.name == "基礎コンクリート")
            .unwrap();
        let 基礎付帯 = con
            .items
            .iter()
            .find(|i| i.name == "基礎コンクリート付帯")
            .unwrap();
        assert_eq!(基礎付帯.amount, (基礎.amount as f64 * 0.26).round() as i64);
        assert_eq!(基礎付帯.unit, "式");
    }

    #[test]
    fn alc工事に付帯が計上され主材より高い() {
        let r = 商業相当();
        let alc = section(&r, "ALC工事");
        let panel = alc.items.iter().find(|i| i.name == "外壁ALC t100").unwrap();
        let 付帯 = alc
            .items
            .iter()
            .find(|i| i.name == "外壁ALC t100付帯")
            .unwrap();
        assert_eq!(付帯.amount, (panel.amount as f64 * 0.63).round() as i64);
        assert!(alc.subtotal > panel.amount);
    }

    #[test]
    fn 付帯なし主材は付帯行を生まない() {
        let r = 商業相当();
        let 仮設 = section(&r, "直接仮設工事");
        assert!(仮設.items.iter().all(|i| !i.name.ends_with("付帯")));
    }

    // ── 死角④ 原単位の用途×階数分岐 ──
    #[test]
    fn 鉄骨原単位が用途と階数で分岐する() {
        let steel = |r: &EstimateResult| {
            section(r, "鉄骨工事")
                .items
                .iter()
                .find(|i| i.name == "鉄骨 本体")
                .unwrap()
                .quantity
        };
        let 単層工場 = generate_estimate("○○工場", &profile(BuildingUse::Factory, 1));
        let 多層工場 = generate_estimate("○○工場", &profile(BuildingUse::Factory, 2));
        let 商業 = 商業相当();
        // 単層工場(0.079) < 多層工場(0.095) < 商業(0.108)
        assert!(steel(&単層工場) < steel(&多層工場));
        assert!(steel(&多層工場) < steel(&商業));
        assert!((steel(&単層工場) - 1320.0 * 0.079).abs() < 1.0);
    }

    // ── 死角① 設備の固定費/変動費分解 ──
    #[test]
    fn 電気は受変電固定費と面積変動費に分解される() {
        let r = generate_estimate("○○工場", &profile(BuildingUse::Factory, 1));
        let e = section(&r, "電気設備工事");
        let juden = e.items.iter().find(|i| i.name == "高圧受変電設備").unwrap();
        assert_eq!(juden.unit, "kVA");
        // 受変電は基本費を含むので「容量×単価」を上回る = 固定費の証拠
        assert!(juden.amount > (juden.quantity * juden.unit_price as f64) as i64);
        // 照明は器具拾い (台)、幹線・弱電は面積 (㎡)
        assert!(
            e.items
                .iter()
                .any(|i| i.name == "照明器具" && i.unit == "台")
        );
        assert!(
            e.items
                .iter()
                .any(|i| i.name == "幹線・動力・配線" && i.unit == "㎡")
        );
    }

    // ── 死角② 用途テンプレート ──
    #[test]
    fn 工場用途スコープが工場のみ注入される() {
        let 工場 = generate_estimate("○○工場", &profile(BuildingUse::Factory, 1));
        let 商業 = 商業相当();
        assert!(工場.sections.iter().any(|s| s.name == "工場用途スコープ"));
        assert!(!商業.sections.iter().any(|s| s.name == "工場用途スコープ"));
        let scope = section(&工場, "工場用途スコープ");
        assert!(scope.items.iter().any(|i| i.name.contains("圧縮空気配管")));
        assert!(
            scope
                .items
                .iter()
                .any(|i| i.name.contains("重量シャッター"))
        );
    }

    #[test]
    fn 用途はプロジェクト名から推論される() {
        assert_eq!(
            BuildingUse::infer("架空製作所第1工場新築工事"),
            BuildingUse::Factory
        );
        assert_eq!(BuildingUse::infer("△△事務所"), BuildingUse::Office);
        assert_eq!(BuildingUse::infer("□□ビル"), BuildingUse::Commercial);
    }

    // ── 真コスト × 関係性 (spec §6) ──

    #[test]
    fn 既定では値引きゼロで提示額は真コストに等しい() {
        let r = generate_estimate("○○工場", &profile(BuildingUse::Factory, 1));
        assert_eq!(r.discount, 0);
        assert_eq!(r.quoted, r.total);
        assert!(r.discount_reason.is_empty());
    }

    #[test]
    fn 値引きを適用すると提示額が真コストを下回る() {
        let r = generate_estimate("○○工場", &profile(BuildingUse::Factory, 1))
            .with_discount(1_000_000, "客先A 長期取引");
        assert_eq!(r.discount, 1_000_000);
        assert_eq!(r.quoted, r.total - 1_000_000);
        assert_eq!(r.discount_reason, "客先A 長期取引");
        // 真コスト自体は不変 (AIは値引きを計算しない、照らすだけ)
        assert!(r.total > r.quoted);
    }
}
