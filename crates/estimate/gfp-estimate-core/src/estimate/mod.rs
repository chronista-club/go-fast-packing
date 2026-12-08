use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
pub struct EstimateItem {
    pub category: String,
    pub name: String,
    pub spec: String,
    pub quantity: f64,
    pub unit: String,
    pub unit_price: i64,
    pub base_price: i64,
    pub amount: i64,
    pub source: String,
}

#[derive(Debug, Serialize)]
pub struct EstimateSection {
    pub number: u32,
    pub name: String,
    pub items: Vec<EstimateItem>,
    pub subtotal: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlagSeverity {
    Info,
    Warn,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossCheckFlag {
    pub check: String,
    pub severity: FlagSeverity,
    pub message: String,
    pub field: Option<String>,
    pub suggest_confidence: Option<Confidence>,
}

#[derive(Debug, Serialize)]
pub struct EstimateResult {
    pub project_name: String,
    pub floor_area_m2: f64,
    pub sections: Vec<EstimateSection>,
    pub total: i64,
    pub discount: i64,
    pub discount_reason: String,
    pub quoted: i64,
    pub flags: Vec<CrossCheckFlag>,
}

impl EstimateResult {
    #[allow(dead_code)]
    pub fn with_discount(mut self, amount: i64, reason: impl Into<String>) -> Self {
        self.discount = amount;
        self.discount_reason = reason.into();
        self.quoted = self.total - amount;
        self
    }
}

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

pub struct BuildingProfile {
    pub floor_area_m2: f64,
    pub width_mm: f64,
    pub depth_mm: f64,
    pub stories: u32,
    pub use_type: BuildingUse,
    pub structure: StructureType,
}

fn steel_intensity(p: &BuildingProfile) -> f64 {
    match (p.use_type, p.stories) {
        (BuildingUse::Factory | BuildingUse::Warehouse, 0 | 1) => 0.079,
        (BuildingUse::Factory | BuildingUse::Warehouse, _) => 0.095,
        (BuildingUse::Office, _) => 0.115,
        (
            BuildingUse::Commercial
            | BuildingUse::Retail
            | BuildingUse::Medical
            | BuildingUse::Residence,
            _,
        ) => 0.108,
    }
}

struct UnitPrice {
    name: &'static str,
    unit: &'static str,
    price: i64,
    basis: QuantityBasis,
    ancillary_rate: f64,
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

const NO_ANCILLARY: f64 = 0.0;

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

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
    UnitPrice {
        name: "鉄骨 本体",
        unit: "t",
        price: 420000,
        basis: QuantityBasis::SteelTonnage,
        ancillary_rate: 0.50,
        ancillary_desc: "柱脚・二次部材(胴縁/母屋/下地)・建方検査",
    },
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

fn build_electrical(p: &BuildingProfile, kva_override: Option<f64>) -> EstimateSection {
    let cat = "C.電気設備工事";
    let mut items = Vec::new();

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

fn build_geometry_sections(
    quantities: &Quantities,
    structure: StructureType,
) -> Vec<EstimateSection> {
    const STEEL_ONLY: &[&str] = &["鉄骨足場", "鉄骨 本体", "外壁ALC t100"];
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
            continue;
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

pub fn generate_estimate_from_model(model: &ArchitectModel) -> EstimateResult {
    let p = model.to_building_profile();
    let quantities = calculate_quantities_with(model);

    let mut sections = build_geometry_sections(&quantities, p.structure);
    let kva = model.measured.electrical_kva.as_ref().and_then(|m| m.value);
    sections.push(build_electrical(&p, kva));
    if let Some(scope) = build_use_scope(p.floor_area_m2, &model.scope) {
        sections.push(scope);
    }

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
        assert_eq!(m.measured.electrical_kva.as_ref().unwrap().value, None);
        assert_eq!(m.scope.heavy_shutters, 2);
        assert_eq!(m.measured.fittings.len(), 1);
    }

    #[test]
    fn 批准前は計算開始不可で批准後は可() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        assert!(!m.is_ratified());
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
        let mut m2 = m.clone();
        m2.scope = ScopeFlags::default();
        let r2 = generate_estimate_from_model(&m2);
        assert!(!r2.sections.iter().any(|s| s.name == "工場用途スコープ"));
    }

    #[test]
    fn 実測が幾何と近ければ乖離フラグは出ない() {
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let r = generate_estimate_from_model(&m);
        assert!(r.flags.iter().all(|f| f.check != "geometry_deviation"));
    }

    #[test]
    fn 実測が幾何から10パーセント超乖離すると警告とconfidence降格提案() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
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
        assert_eq!(f.suggest_confidence, Some(Confidence::Low));
    }

    #[test]
    fn 整合した面積では面積フラグは出ない() {
        let m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        let r = generate_estimate_from_model(&m);
        assert!(r.flags.iter().all(|f| f.check != "area_consistency"));
    }

    #[test]
    fn 面積矛盾_建築面積が延床を超えるとcritical() {
        let mut m: ArchitectModel = serde_json::from_str(SAMPLE).unwrap();
        m.geometry.building_area_m2 = 2000.0;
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
        m.project.stories = 1;
        let r = generate_estimate_from_model(&m);
        assert!(
            r.flags
                .iter()
                .any(|f| f.check == "area_consistency" && f.severity == FlagSeverity::Warn)
        );
    }

    #[test]
    fn 工事区分の計上外指定が注意フラグになる() {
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
        m.geometry.floor_area_m2 = 20.0;
        let r = generate_estimate_from_model(&m);
        assert!(r.flags.iter().any(|f| f.check == "tsubo_rate"));
    }

    #[test]
    fn 実案件サンプルは坪単価レンジ内で致命フラグを出さない() {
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
        assert!(steel(&単層工場) < steel(&多層工場));
        assert!(steel(&多層工場) < steel(&商業));
        assert!((steel(&単層工場) - 1320.0 * 0.079).abs() < 1.0);
    }

    #[test]
    fn 電気は受変電固定費と面積変動費に分解される() {
        let r = generate_estimate("○○工場", &profile(BuildingUse::Factory, 1));
        let e = section(&r, "電気設備工事");
        let juden = e.items.iter().find(|i| i.name == "高圧受変電設備").unwrap();
        assert_eq!(juden.unit, "kVA");
        assert!(juden.amount > (juden.quantity * juden.unit_price as f64) as i64);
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
        assert!(r.total > r.quoted);
    }
}
