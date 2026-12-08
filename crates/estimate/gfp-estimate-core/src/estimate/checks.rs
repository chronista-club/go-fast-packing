use super::*;

pub fn run_cross_checks(model: &ArchitectModel, result: &EstimateResult) -> Vec<CrossCheckFlag> {
    let mut flags = Vec::new();
    check_geometry_deviation(model, &mut flags);
    check_tsubo_rate(model, result, &mut flags);
    check_area_consistency(model, &mut flags);
    check_work_division(model, &mut flags);
    flags
}

const TSUBO_M2: f64 = 3.305_785;

fn use_label(u: BuildingUse) -> &'static str {
    u.label()
}

pub(super) fn electrical_load_density(use_type: BuildingUse) -> f64 {
    match use_type {
        BuildingUse::Factory => 0.10,
        BuildingUse::Warehouse
        | BuildingUse::Commercial
        | BuildingUse::Retail
        | BuildingUse::Medical => 0.06,
        BuildingUse::Office | BuildingUse::Residence => 0.05,
    }
}

/// 用途別の坪単価 想定レンジ (円/坪、税抜・真コスト)。
/// 相場の精密判定ではなく、桁違い・計算崩れを捕まえるための広めのレンジ。
fn tsubo_rate_range(use_type: BuildingUse) -> (i64, i64) {
    match use_type {
        BuildingUse::Factory | BuildingUse::Warehouse => (300_000, 1_200_000),
        BuildingUse::Commercial | BuildingUse::Retail | BuildingUse::Medical => {
            (500_000, 1_500_000)
        }
        BuildingUse::Office => (500_000, 1_400_000),
        BuildingUse::Residence => (400_000, 1_500_000),
    }
}

fn check_geometry_deviation(model: &ArchitectModel, flags: &mut Vec<CrossCheckFlag>) {
    let p = model.to_building_profile();
    let derived = calculate_quantities(&p);
    let electrical_derived = (p.floor_area_m2 * electrical_load_density(p.use_type)).round();

    let checks: [(&Option<Measurement>, f64, &str, &str, &str); 3] = [
        (
            &model.measured.steel_tonnage_t,
            derived.steel_tonnage,
            "measured.steel_tonnage_t",
            "鉄骨数量",
            "t",
        ),
        (
            &model.measured.ext_wall_alc_m2,
            derived.ext_wall_area,
            "measured.ext_wall_alc_m2",
            "外壁ALC",
            "㎡",
        ),
        (
            &model.measured.electrical_kva,
            electrical_derived,
            "measured.electrical_kva",
            "受変電容量",
            "kVA",
        ),
    ];

    for (measured, derived_val, field, label, unit) in checks {
        let Some(m) = measured else { continue };
        let Some(value) = m.value else { continue };
        if derived_val <= 0.0 {
            continue;
        }
        let deviation = (value - derived_val) / derived_val;
        if deviation.abs() > 0.10 {
            let src = if m.source.is_empty() {
                "不明".to_string()
            } else {
                m.source.clone()
            };
            flags.push(CrossCheckFlag {
                check: "geometry_deviation".to_string(),
                severity: FlagSeverity::Warn,
                message: format!(
                    "{label} 実測 {value:.1}{unit} が幾何導出 {derived_val:.1}{unit} と {:+.0}% 乖離。実測source({src})を確認",
                    deviation * 100.0
                ),
                field: Some(field.to_string()),
                suggest_confidence: Some(Confidence::Low),
            });
        }
    }
}

pub fn tsubo_rate_flag(
    floor_area_m2: f64,
    total: i64,
    use_type: BuildingUse,
) -> Option<CrossCheckFlag> {
    let tsubo = floor_area_m2 / TSUBO_M2;
    if tsubo <= 0.0 {
        return None;
    }
    let rate = (total as f64 / tsubo).round() as i64;
    let (lo, hi) = tsubo_rate_range(use_type);
    if rate < lo || rate > hi {
        let severity = if rate > hi * 2 || rate < lo / 2 {
            FlagSeverity::Critical
        } else {
            FlagSeverity::Warn
        };
        Some(CrossCheckFlag {
            check: "tsubo_rate".to_string(),
            severity,
            message: format!(
                "坪単価 ¥{rate} は{}の想定レンジ(¥{lo}〜¥{hi})外。数量・単価・面積を確認",
                use_label(use_type)
            ),
            field: None,
            suggest_confidence: None,
        })
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StructureType {
    Steel,
    Rc,
    Wood,
}

impl StructureType {
    /// 全構造 (MCP の説明文・テストで列挙するため)
    pub const ALL: [Self; 3] = [Self::Steel, Self::Rc, Self::Wood];

    pub fn label(self) -> &'static str {
        match self {
            Self::Steel => "鉄骨造",
            Self::Rc => "RC造",
            Self::Wood => "木造",
        }
    }

    pub fn json_name(self) -> &'static str {
        match self {
            Self::Steel => "steel",
            Self::Rc => "rc",
            Self::Wood => "wood",
        }
    }

    pub fn parse_lenient(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "steel" | "s" => Self::Steel,
            "rc" | "src" => Self::Rc,
            "wood" | "w" => Self::Wood,
            _ => Self::infer(s),
        }
    }

    /// 案件名から構造種別を推定する。判別不能なら Steel
    /// (単価DB の幾何セクションが鉄骨造前提のため、既定を揃える)。
    pub fn infer(project_name: &str) -> Self {
        let n = project_name;
        if n.contains("木造") || n.contains("W造") {
            Self::Wood
        } else if n.contains("鉄骨") || n.contains("S造") || n.contains("Ｓ造") {
            Self::Steel
        } else if n.contains("RC") || n.contains("ＲＣ") || n.contains("鉄筋コンクリート")
        {
            Self::Rc
        } else {
            Self::Steel
        }
    }
}

pub struct RequiredCategory {
    pub name: &'static str,
    pub keywords: &'static [&'static str],
    pub exclude: &'static [&'static str],
}

const COMMON_REQUIRED: &[RequiredCategory] = &[
    RequiredCategory {
        name: "仮設工事",
        keywords: &["仮設", "足場"],
        exclude: &[],
    },
    RequiredCategory {
        name: "土工事",
        keywords: &["土工", "根切", "掘削", "埋戻", "残土", "山留"],
        exclude: &[],
    },
    RequiredCategory {
        name: "地業・基礎工事",
        keywords: &["地業", "杭", "基礎"],
        exclude: &[],
    },
    RequiredCategory {
        name: "コンクリート工事",
        keywords: &["コンクリート", "生コン"],
        exclude: &[],
    },
    RequiredCategory {
        name: "屋根・板金工事",
        keywords: &["屋根", "折板", "板金", "とい", "樋"],
        exclude: &[],
    },
    RequiredCategory {
        name: "防水・シーリング工事",
        keywords: &["防水", "シーリング", "シール", "コーキング"],
        exclude: &[],
    },
    RequiredCategory {
        name: "左官工事",
        keywords: &["左官", "モルタル"],
        exclude: &[],
    },
    RequiredCategory {
        name: "塗装工事",
        keywords: &["塗装", "塗り"],
        exclude: &[],
    },
    RequiredCategory {
        name: "建具工事",
        keywords: &["建具", "サッシ", "シャッター", "ドア"],
        exclude: &[],
    },
    RequiredCategory {
        name: "硝子工事",
        keywords: &["硝子", "ガラス"],
        exclude: &[],
    },
    RequiredCategory {
        name: "内装仕上工事",
        keywords: &[
            "内装",
            "内外装",
            "仕上",
            "クロス",
            "石膏ボード",
            "天井仕上",
            "天井下地",
        ],
        exclude: &[],
    },
    RequiredCategory {
        name: "電気設備工事",
        keywords: &["電気", "受変電", "動力", "照明", "弱電"],
        exclude: &[],
    },
    RequiredCategory {
        name: "給排水衛生設備工事",
        keywords: &["給排水", "衛生", "給水", "排水"],
        exclude: &[],
    },
    RequiredCategory {
        name: "諸経費",
        keywords: &["諸経費", "経費", "共通仮設", "現場管理", "一般管理"],
        exclude: &[],
    },
];

fn structure_required(structure: StructureType) -> &'static [RequiredCategory] {
    const STEEL: &[RequiredCategory] = &[
        RequiredCategory {
            name: "鉄骨工事",
            keywords: &["鉄骨"],
            exclude: &[],
        },
        RequiredCategory {
            name: "鉄筋工事",
            keywords: &["鉄筋"],
            exclude: &[],
        },
        RequiredCategory {
            name: "型枠工事",
            keywords: &["型枠"],
            exclude: &[],
        },
        RequiredCategory {
            name: "外壁工事",
            keywords: &[
                "外壁",
                // 「金属・外装工事」を拾いつつ「内外装工事」（内装のみ）で誤通過しないよう exclude で除外する。
                "外装",
                "ALC",
                "ＡＬＣ",
                "サイディング",
                "金属パネル",
                "カーテンウォール",
            ],
            exclude: &["内外装", "内・外装"],
        },
    ];
    const RC: &[RequiredCategory] = &[
        RequiredCategory {
            name: "鉄筋工事",
            keywords: &["鉄筋"],
            exclude: &[],
        },
        RequiredCategory {
            name: "型枠工事",
            keywords: &["型枠"],
            exclude: &[],
        },
    ];
    const WOOD: &[RequiredCategory] = &[
        RequiredCategory {
            name: "木工事",
            keywords: &["木工", "木造", "造作"],
            exclude: &[],
        },
        RequiredCategory {
            name: "外壁工事",
            keywords: &["外壁", "サイディング", "モルタル", "板張"],
            exclude: &[],
        },
    ];
    match structure {
        StructureType::Steel => STEEL,
        StructureType::Rc => RC,
        StructureType::Wood => WOOD,
    }
}

pub fn required_categories(
    structure: StructureType,
) -> impl Iterator<Item = &'static RequiredCategory> {
    COMMON_REQUIRED.iter().chain(structure_required(structure))
}

pub fn missing_category_flags<'a>(
    categories: impl Iterator<Item = &'a str>,
    structure: StructureType,
    use_type: BuildingUse,
) -> Vec<CrossCheckFlag> {
    let present: Vec<&str> = categories.collect();
    if present.is_empty() {
        return Vec::new();
    }
    required_categories(structure)
        .filter(|req| {
            !present.iter().any(|cat| {
                req.keywords.iter().any(|kw| cat.contains(kw))
                    && !req.exclude.iter().any(|kw| cat.contains(kw))
            })
        })
        .map(|req| CrossCheckFlag {
            check: "category_checklist".to_string(),
            severity: FlagSeverity::Info,
            message: if use_type == BuildingUse::Residence && req.name == "硝子工事" {
                "硝子工事が建具工事に含まれるか確認してください (住宅)。\
                 含まれない場合は別途計上し、含まれる場合は建具明細の note に根拠を残すこと"
                    .to_string()
            } else {
                format!(
                    "{}が未計上 (標準工事種別チェックリスト)。図面・現場条件から要否を判断し、\
                     必要なら AddItem で計上、不要なら対象外の理由を note に残すこと",
                    req.name
                )
            },
            field: None,
            suggest_confidence: None,
        })
        .collect()
}

pub struct ChecklistItem {
    pub name: &'static str,
    pub keywords: &'static [&'static str],
    pub exclude: &'static [&'static str],
    pub hint: &'static str,
}

fn is_covered(item: &ChecklistItem, rows: &[(&str, &str)]) -> bool {
    rows.iter().any(|(cat, name)| {
        let hit = |kw: &&str| cat.contains(*kw) || name.contains(*kw);
        item.keywords.iter().any(hit) && !item.exclude.iter().any(hit)
    })
}

const PRESET_DESIGN_FEES: ChecklistItem = ChecklistItem {
    name: "設計・申請費 (設計料・確認申請・適判・完了検査・手数料)",
    keywords: &[
        "設計料",
        "設計費",
        "設計監理",
        "設計申請",
        "設計・申請",
        "確認申請",
        "申請費",
        "申請手数料",
        "適判",
        "適合判定",
    ],
    exclude: &[],
    hint: "設計者 = 施工者なら請負に内包される (架空鉄工所では 230 万円が丸ごと落ちた)。諸経費の 1 行でもよい。設計事務所が別なら対象外の理由を note に",
};
const PRESET_HVAC: ChecklistItem = ChecklistItem {
    name: "空調換気設備",
    keywords: &["空調", "換気", "エアコン", "パッケージ", "冷暖房"],
    exclude: &[],
    hint: "機械設備図・空調換気系統図。無ければ平面図の室名 (居室があれば空調は要る) と換気計算",
};
const PRESET_VENT: ChecklistItem = ChecklistItem {
    name: "換気設備",
    keywords: &["換気", "排気", "有圧", "ルーフファン"],
    exclude: &[],
    hint: "機械設備図・換気計算書。無ければ壁付有圧換気扇・ルーフファンの有無を立面図・屋根伏図で",
};
const PRESET_FIRE: ChecklistItem = ChecklistItem {
    name: "防災・消防設備",
    keywords: &[
        "消防",
        "防災",
        "火災報知",
        "消火",
        "誘導灯",
        "非常用照明",
        "非常灯",
    ],
    exclude: &[],
    hint: "電気設備図の自火報・誘導灯、消防同意の要否 (延床・用途で消火器〜自火報まで変わる)",
};
const PRESET_EXTERIOR: ChecklistItem = ChecklistItem {
    name: "外構・駐車場",
    keywords: &["外構", "駐車", "舗装", "門扉", "門柱", "塀"],
    exclude: &[],
    hint: "配置図の舗装範囲・駐車区画・門塀。含む / 別途は範囲表だけで決めず人に確認 (概要書より新しい見積で別途に変わった実例あり)",
};
const PRESET_AUTODOOR: ChecklistItem = ChecklistItem {
    name: "自動ドア",
    keywords: &["自動ドア", "自動扉"],
    exclude: &[],
    hint: "建具表の出入口 (店舗・医院の主出入口は自動ドアが通例)",
};
const PRESET_SIGN: ChecklistItem = ChecklistItem {
    name: "サイン・看板工事",
    keywords: &["看板", "サイン", "社名板", "表札"],
    exclude: &[],
    hint: "立面図・配置図の看板 (壁面・ポール)。含む / 別途は人に確認",
};
const PRESET_POWER: ChecklistItem = ChecklistItem {
    name: "動力設備",
    keywords: &["動力"],
    exclude: &[],
    hint: "電気設備図の動力盤・機械設備の負荷一覧 (工場・倉庫は動力負荷が主で、電灯とは別工種)",
};
const PRESET_HIGHBAY: ChecklistItem = ChecklistItem {
    name: "高天井照明",
    keywords: &["高天井", "ハイベイ", "水銀灯"],
    exclude: &[],
    hint: "照明器具表の高天井用 LED (軒高 6m 超)。一般照明の器具単価では 3〜4 倍外れる",
};
const PRESET_SHUTTER: ChecklistItem = ChecklistItem {
    name: "重量・大型シャッター",
    keywords: &[
        "重量シャッター",
        "電動シャッター",
        "大型シャッター",
        "オーバースライダー",
        "オーバードア",
    ],
    exclude: &[],
    hint: "建具表・立面図の大型開口 (電動重量シャッター)。鉄骨の開口下地も付帯で要る",
};
const PRESET_CRANE: ChecklistItem = ChecklistItem {
    name: "重量物・搬送設備 (ホイストクレーン等)",
    keywords: &[
        "ホイスト",
        "天井クレーン",
        "クレーン本体",
        "走行クレーン",
        "搬送設備",
        "製造設備",
    ],
    exclude: &[],
    hint: "平面図の機器名 (例: 2.8t ホイストクレーン) とクレーン梁図 (S-1xx)。クレーンガーダー (鉄骨) とは別に機器本体 (サドル・制御盤・据付共) の行が要る",
};
const PRESET_DOCK: ChecklistItem = ChecklistItem {
    name: "荷役設備 (ドックレベラー・垂直搬送機)",
    keywords: &["ドックレベラー", "垂直搬送", "荷物用", "パレットラック"],
    exclude: &[],
    hint: "平面図のトラックバース・庇、断面図の床レベル差",
};
const PRESET_LAN: ChecklistItem = ChecklistItem {
    name: "通信・LAN 設備",
    keywords: &[
        "LAN配線",
        "LAN工事",
        "LANケーブル",
        "情報コンセント",
        "通信",
        "弱電",
        "電話",
    ],
    exclude: &[],
    hint: "電気設備図の弱電系統 (配管・配線のみか、機器込みか)",
};
const PRESET_HOUSE_EQUIP: ChecklistItem = ChecklistItem {
    name: "住宅設備機器 (キッチン・浴室・洗面・便器・給湯)",
    keywords: &["キッチン", "ユニットバス", "浴室", "洗面", "便器", "給湯"],
    exclude: &[],
    hint: "仕上表・設備機器表の品番。施主支給なら取付費だけ計上",
};
const PRESET_INSULATION: ChecklistItem = ChecklistItem {
    name: "断熱工事",
    keywords: &["断熱", "グラスウール", "現場発泡", "吹付断熱", "吹込"],
    exclude: &[],
    hint: "矩計図・仕上表の断熱仕様 (省エネ適判・等級で厚みが決まる)",
};
const PRESET_AC: ChecklistItem = ChecklistItem {
    name: "空調 (エアコン)",
    keywords: &["エアコン", "空調"],
    exclude: &[],
    hint: "平面図の室ごとのエアコン記号。施主支給なら取付費だけ計上",
};
const PRESET_HOUSE_EXTERIOR: ChecklistItem = ChecklistItem {
    name: "外構 (門・塀・駐車・カーポート)",
    keywords: &[
        "外構",
        "門扉",
        "門柱",
        "塀",
        "駐車",
        "カーポート",
        "フェンス",
    ],
    exclude: &[],
    hint: "配置図・外構図。含む / 別途は人に確認",
};
const PRESET_MEDGAS: ChecklistItem = ChecklistItem {
    name: "医療ガス設備",
    keywords: &["医療ガス", "酸素", "吸引"],
    exclude: &[],
    hint: "設備図のアウトレット (処置室・手術室)。無床診療所でも酸素・吸引はある",
};
const PRESET_XRAY: ChecklistItem = ChecklistItem {
    name: "放射線防護 (X線室の鉛)",
    keywords: &[
        "放射線",
        "X線",
        "Ｘ線",
        "レントゲン",
        "鉛板",
        "鉛当量",
        "鉛ボード",
    ],
    exclude: &[],
    hint: "平面図の X 線室・CT 室。壁・扉・窓の鉛当量 (放射線防護計算書)",
};

pub fn use_preset(use_type: BuildingUse) -> &'static [ChecklistItem] {
    const FACTORY: &[ChecklistItem] = &[
        PRESET_DESIGN_FEES,
        PRESET_CRANE,
        PRESET_POWER,
        PRESET_HIGHBAY,
        PRESET_VENT,
        PRESET_SHUTTER,
    ];
    const WAREHOUSE: &[ChecklistItem] = &[
        PRESET_DESIGN_FEES,
        PRESET_DOCK,
        PRESET_POWER,
        PRESET_HIGHBAY,
        PRESET_VENT,
        PRESET_SHUTTER,
    ];
    const COMMERCIAL: &[ChecklistItem] = &[
        PRESET_DESIGN_FEES,
        PRESET_HVAC,
        PRESET_FIRE,
        PRESET_EXTERIOR,
    ];
    const RETAIL: &[ChecklistItem] = &[
        PRESET_DESIGN_FEES,
        PRESET_HVAC,
        PRESET_SIGN,
        PRESET_AUTODOOR,
        PRESET_FIRE,
        PRESET_EXTERIOR,
    ];
    const OFFICE: &[ChecklistItem] = &[
        PRESET_DESIGN_FEES,
        PRESET_HVAC,
        PRESET_FIRE,
        PRESET_LAN,
        PRESET_EXTERIOR,
    ];
    const RESIDENCE: &[ChecklistItem] = &[
        PRESET_DESIGN_FEES,
        PRESET_HOUSE_EQUIP,
        PRESET_INSULATION,
        PRESET_AC,
        PRESET_HOUSE_EXTERIOR,
    ];
    const MEDICAL: &[ChecklistItem] = &[
        PRESET_DESIGN_FEES,
        PRESET_HVAC,
        PRESET_MEDGAS,
        PRESET_XRAY,
        PRESET_AUTODOOR,
        PRESET_FIRE,
        PRESET_EXTERIOR,
    ];
    match use_type {
        BuildingUse::Factory => FACTORY,
        BuildingUse::Warehouse => WAREHOUSE,
        BuildingUse::Commercial => COMMERCIAL,
        BuildingUse::Retail => RETAIL,
        BuildingUse::Office => OFFICE,
        BuildingUse::Residence => RESIDENCE,
        BuildingUse::Medical => MEDICAL,
    }
}

pub fn use_preset_flags<'a>(
    rows: impl Iterator<Item = (&'a str, &'a str)>,
    use_type: BuildingUse,
    inferred: bool,
) -> Vec<CrossCheckFlag> {
    let rows: Vec<(&str, &str)> = rows.collect();
    if rows.is_empty() {
        return Vec::new();
    }
    let basis = if inferred {
        " [用途は案件名からの推定 — 違えば UpdateSession(patch={use_type}) で直す]"
    } else {
        ""
    };
    use_preset(use_type)
        .iter()
        .filter(|p| !is_covered(p, &rows))
        .map(|p| CrossCheckFlag {
            check: "use_preset".to_string(),
            severity: FlagSeverity::Info,
            message: format!(
                "用途={} プリセット: {} の行が明細に無い。{}。図面に実体があれば AddItem で計上し、\
                 無ければ対象外の理由を note に残すこと (含む / 別途は範囲表だけで決めず人に確認){basis}",
                use_type.label(),
                p.name,
                p.hint
            ),
            field: None,
            suggest_confidence: None,
        })
        .collect()
}

pub struct AncillaryTemplate {
    pub structure: Option<StructureType>,
    pub trigger: &'static [&'static str],
    pub label: &'static str,
    pub weight_note: &'static str,
    pub items: &'static [ChecklistItem],
    pub gated: &'static [GatedItem],
}

pub struct GatedItem {
    pub structures: &'static [StructureType],
    pub item: ChecklistItem,
}

pub const ANCILLARY_TEMPLATES: &[AncillaryTemplate] = &[
    AncillaryTemplate {
        // S 造限定。category だけを見るので「直接仮設工事 / 鉄骨足場」では起動せず、
        // 「躯体工事 / H形鋼」のように category に鉄骨が出ない書き方でも構造で拾える
        structure: Some(StructureType::Steel),
        trigger: &["鉄骨", "躯体", "S造"],
        label: "鉄骨本体",
        weight_note: "実案件では鉄骨 2,613 万のうち付帯が 1,540 万 (59%) を占めた。単価DB の『鉄骨 本体付帯』は主材費×50% の当たりで、内訳の代わりにはならない",
        items: &[
            ChecklistItem {
                name: "胴縁",
                keywords: &["胴縁"],
                exclude: &["木胴縁", "胴縁下地"],
                hint: "S-170/S-180 の実配置から拾う。外壁面積÷ピッチの単純式は実績の 1/3 になる (架空鉄工所: 3.81t で計上 → 実績 12.0t)。実配置が読めないうちは外壁面積 × 16.7 kg/㎡ を暫定原単位に — 実績 12.0t ÷ 外壁 717.5㎡ の逆算なので、外壁面積の取り方 (軒高 × 外周) が違えば係数も変わる (B-3)",
            },
            ChecklistItem {
                name: "柱脚 (ベースパック・アンカーボルト・二次加工)",
                keywords: &[
                    "ベースパック",
                    "柱脚",
                    "アンカーボルト",
                    "アンカーフレーム",
                    "テンプレート",
                ],
                exclude: &[],
                hint: "S-130 柱脚リスト。既製柱脚は @26 万/箇所級 (架空鉄工所 10 箇所 261 万)。二次加工費・アンカーボルト・テンプレートはそれぞれ別行",
            },
            ChecklistItem {
                name: "クレーンガーダー (走行梁)",
                keywords: &["ガーダー", "ガーター", "クレーン梁", "走行梁"],
                exclude: &[],
                hint: "S-1xx クレーン梁図。本体鉄骨に混ぜず別行にする (kg 単価が違う。架空鉄工所 6,200kg @583 = 361 万)",
            },
            ChecklistItem {
                name: "ブレース・二次部材",
                keywords: &["ブレース", "筋かい", "母屋", "つなぎ材", "二次部材"],
                exclude: &["母屋解体", "母屋撤去", "既存母屋", "垂木"],
                hint: "S-1xx 軸組図。本体ブレース (M16 等) は本数で拾う (架空鉄工所 64 本 48 万)",
            },
            ChecklistItem {
                name: "仮設金物 (吊金物・歪直し・タラップ・水平ネット)",
                keywords: &[
                    "仮設金物",
                    "吊金物",
                    "歪直し",
                    "タラップ",
                    "親綱",
                    "水平ネット",
                ],
                exclude: &["点検タラップ", "屋上タラップ", "安全対策"],
                hint: "建方に随伴する。図面には描かれないが実務では必ず出る (架空鉄工所 45 万)",
            },
            ChecklistItem {
                name: "検査費 (溶接 UT・HTB 軸力)",
                keywords: &["超音波", "軸力", "溶接検査", "鉄骨検査", "非破壊"],
                exclude: &[],
                hint: "溶接部の超音波探傷 (社内・第三者) と高力ボルト軸力導入試験。図面には出ない (架空鉄工所 51 万)",
            },
            ChecklistItem {
                name: "開口補強・シャッター下地",
                keywords: &["開口補強", "開口下地", "シャッター下地", "まぐさ"],
                exclude: &["開口補強筋", "補強筋"],
                hint: "大型開口 (シャッター) の鉄骨下地。建具表の開口寸法から (架空鉄工所 5000×5000 で 31 万)",
            },
            ChecklistItem {
                name: "柱脚天端 無収縮モルタル",
                keywords: &["無収縮", "グラウト"],
                exclude: &["薬液注入", "注入グラウト"],
                hint: "柱脚の天端均し。ベースプレート下に必ず出る",
            },
        ],
        gated: &[],
    },
    AncillaryTemplate {
        structure: None,
        trigger: &["屋根", "板金"],
        label: "屋根 (折板屋根なら)",
        weight_note: "役物は本体と同額規模になることがある。役物を本体単価に込みにすると単価が跳ねて見え、単価校正が狂う (架空鉄工所では GFP の折板単価が実勢の 1.4 倍だった)",
        items: &[
            ChecklistItem {
                name: "タイトフレーム",
                keywords: &["タイトフレーム", "タイトF"],
                exclude: &[],
                hint: "折板の受け金物。一般部と妻部で別行 (架空鉄工所 140.5m @2,040 + 妻 10 箇所)",
            },
            ChecklistItem {
                name: "面戸 (水止・エプロン・見切)",
                keywords: &["面戸"],
                exclude: &[],
                hint: "水止面戸・エプロン面戸・見切面戸の 3 種が別行で立つのが通例 (架空鉄工所は各 28.1m)",
            },
            ChecklistItem {
                name: "棟包み・ケラバ包み",
                keywords: &["棟包", "むね包", "ケラバ"],
                exclude: &[],
                hint: "t0.5 カラーGL @5,950/m 級 (架空鉄工所 片棟 28.1m + ケラバ 26.9m)",
            },
            ChecklistItem {
                name: "鼻隠し・軒先",
                keywords: &["鼻隠", "軒先", "唐草"],
                exclude: &[],
                hint: "鼻隠しパネル H300 @6,800/m 級 (架空鉄工所 55m)",
            },
            ChecklistItem {
                name: "樋・ドレン",
                keywords: &["樋", "とい", "ルーフドレン", "自在ドレン", "落し口"],
                exclude: &[],
                hint: "軒樋・竪樋・自在ドレン。いずれも金具共の単価 (架空鉄工所 軒樋 @8,930/m・竪樋 @6,040/m・ドレン 5 箇所)",
            },
        ],
        gated: &[],
    },
    AncillaryTemplate {
        structure: None,
        trigger: &["コンクリート", "生コン", "躯体"],
        label: "コンクリート",
        weight_note: "架空鉄工所ではコンクリート 576 万に対し GFP は 364 万 (打設単価・ポンプ・混和剤の落ち)",
        items: &[
            ChecklistItem {
                name: "打設費",
                keywords: &["打設", "圧送"],
                exclude: &[],
                hint: "@6,200/m³ 級。材料 (生コン) と別行にする (架空鉄工所 149m³)",
            },
            ChecklistItem {
                name: "ポンプ車",
                keywords: &["ポンプ車", "コンクリートポンプ", "ポンプ圧送"],
                exclude: &[],
                hint: "据付は台数で拾う @13.1 万/台 (架空鉄工所 4 台)",
            },
            ChecklistItem {
                name: "混和剤",
                keywords: &["混和剤", "減水剤"],
                exclude: &[],
                hint: "AE 減水剤 @2,500/m³ 級",
            },
            ChecklistItem {
                name: "構造体強度補正費",
                keywords: &["強度補正", "補正費"],
                exclude: &[],
                hint: "@730/m³ 級。季節と呼び強度で変わる",
            },
        ],
        gated: &[],
    },
    AncillaryTemplate {
        structure: None,
        trigger: &["仮設", "足場"],
        label: "仮設",
        weight_note: "架空鉄工所では仮設 691 万に対し GFP は 391 万",
        items: &[
            ChecklistItem {
                name: "内部足場",
                keywords: &["内部足場"],
                exclude: &[],
                hint: "枠組 @1,800/㎡ 級 (架空鉄工所 666㎡)。外部足場とは別行",
            },
            ChecklistItem {
                name: "仮設材運搬費",
                keywords: &["仮設材運搬", "仮設運搬", "重機回送", "機械回送"],
                exclude: &[],
                hint: "仮設材・重機の搬入出。一式で 95 万級 (架空鉄工所)",
            },
            ChecklistItem {
                name: "仮設建物 (事務所・トイレ)",
                keywords: &[
                    "仮設事務所",
                    "現場事務所",
                    "仮設建物",
                    "仮設トイレ",
                    "仮設ハウス",
                ],
                exclude: &[],
                hint: "工期に比例する。リース料 + 設置撤去",
            },
            ChecklistItem {
                name: "試験・写真費",
                // 表示名「試験・写真費」で AddItem しても消えるように (中黒があると "試験写真" に当たらない)
                keywords: &["試験写真", "試験・写真", "工事写真", "写真費", "品質記録"],
                exclude: &[],
                hint: "鉄骨 UT・コンクリート供試体などの記録",
            },
        ],
        gated: &[GatedItem {
            structures: &[StructureType::Steel, StructureType::Rc],
            item: ChecklistItem {
                name: "躯体足場 (鉄筋型枠・鉄骨建方)",
                keywords: &["鉄筋型枠足場", "鉄骨足場", "躯体足場"],
                exclude: &[],
                hint: "外部足場とは別に、配筋・型枠と鉄骨建方の足場が要る",
            },
        }],
    },
];

pub fn ancillary_flags<'a>(
    rows: impl Iterator<Item = (&'a str, &'a str)>,
    structure: StructureType,
) -> Vec<CrossCheckFlag> {
    let rows: Vec<(&str, &str)> = rows.collect();
    if rows.is_empty() {
        return Vec::new();
    }
    ANCILLARY_TEMPLATES
        .iter()
        .filter(|t| t.structure.is_none_or(|s| s == structure))
        .filter(|t| {
            rows.iter()
                .any(|(cat, _)| t.trigger.iter().any(|kw| cat.contains(kw)))
        })
        .filter_map(|t| {
            let gated = t
                .gated
                .iter()
                .filter(|g| g.structures.contains(&structure))
                .map(|g| &g.item);
            let missing: Vec<&ChecklistItem> = t
                .items
                .iter()
                .chain(gated)
                .filter(|i| !is_covered(i, &rows))
                .collect();
            if missing.is_empty() {
                return None;
            }
            let list = missing
                .iter()
                .map(|i| format!("\n・{} — {}", i.name, i.hint))
                .collect::<String>();
            Some(CrossCheckFlag {
                check: "ancillary".to_string(),
                severity: FlagSeverity::Info,
                message: format!(
                    "{}を計上しています。付帯・役物が {} 件未計上:{list}\n{}。図面に実体があれば \
                     AddItem で計上し、無ければ対象外の理由を note に残すこと",
                    t.label,
                    missing.len(),
                    t.weight_note
                ),
                field: None,
                suggest_confidence: None,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceScope {
    BodyOnly,
    WithAccessories,
}

impl PriceScope {
    fn label(self) -> &'static str {
        match self {
            Self::BodyOnly => "本体のみ",
            Self::WithAccessories => "役物・付帯込み",
        }
    }
}

pub struct MarketPrice {
    pub keywords: &'static [&'static str],
    pub exclude: &'static [&'static str],
    pub label: &'static str,
    pub unit: &'static str,
    pub actual: i64,
    pub scope: PriceScope,
    /// この用途の案件でだけ照合する (None = 用途によらない)。工場の高天井照明のように、
    /// 同じ「照明器具」でも用途で単価の桁が変わる項目に使う
    pub use_type: Option<BuildingUse>,
    pub lot_ref: Option<f64>,
}

/// レンジの下限・上限の倍率。**桁を守るための広い幅**で、相場の精密判定ではない。
const PRICE_RANGE_LOW: f64 = 0.6;
const PRICE_RANGE_HIGH: f64 = 1.8;
const LOT_SCALE_FACTOR: f64 = 2.0;

const MARKET_PRICE_SOURCE: &str =
    "国内地方都市 / 鉄骨造 平屋 約360㎡ 工場の参考見積事例 (1案件ベース)";

pub const MARKET_PRICES: &[MarketPrice] = &[
    MarketPrice {
        keywords: &["鋼材費"],
        exclude: &[],
        label: "鋼材費 (SS400)",
        unit: "t",
        actual: 156_000,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(26.6),
    },
    MarketPrice {
        keywords: &["工場加工"],
        exclude: &[],
        label: "鉄骨 工場加工費 (溶接共)",
        unit: "t",
        actual: 82_000,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(26.6),
    },
    MarketPrice {
        keywords: &["建方費"],
        exclude: &[],
        label: "鉄骨 建方費",
        unit: "t",
        actual: 47_000,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(27.2),
    },
    MarketPrice {
        keywords: &["鉄骨 本体", "鉄骨本体", "鉄骨材工"],
        exclude: &[],
        label: "鉄骨 材工建方計 (付帯別)",
        unit: "t",
        actual: 394_300,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(27.2),
    },
    MarketPrice {
        keywords: &["ベースパック", "既製柱脚"],
        exclude: &[],
        label: "既製柱脚 (ベースパック)",
        unit: "箇所",
        actual: 261_000,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(10.0),
    },
    MarketPrice {
        keywords: &["胴縁"],
        exclude: &["木胴縁", "胴縁下地"],
        label: "胴縁 (C形鋼)",
        unit: "kg",
        actual: 528,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(12_000.0),
    },
    MarketPrice {
        keywords: &["折板", "折版", "角馳"],
        exclude: &["タイトフレーム", "面戸", "断熱", "二重", "重ね葺"],
        label: "折板屋根 (本体のみ)",
        unit: "㎡",
        actual: 6_970,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(377.5),
    },
    MarketPrice {
        keywords: &["タイトフレーム"],
        exclude: &[],
        label: "タイトフレーム",
        unit: "m",
        actual: 2_040,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(140.5),
    },
    MarketPrice {
        keywords: &["軒樋"],
        exclude: &[],
        label: "軒樋 (SUS金具共)",
        unit: "m",
        actual: 8_930,
        scope: PriceScope::WithAccessories,
        use_type: None,
        lot_ref: Some(28.1),
    },
    MarketPrice {
        keywords: &["竪樋", "縦樋"],
        exclude: &[],
        label: "竪樋 (SUS金具共)",
        unit: "m",
        actual: 6_040,
        scope: PriceScope::WithAccessories,
        use_type: None,
        lot_ref: Some(42.5),
    },
    MarketPrice {
        keywords: &["鉄筋加工", "加工組立"],
        exclude: &[
            "鉄骨",
            "胴縁",
            "ガーダー",
            "ガーター",
            "クレーン",
            "母屋",
            "ブレース",
            "二次部材",
        ],
        label: "鉄筋加工組立",
        unit: "kg",
        actual: 59,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(17_917.0),
    },
    MarketPrice {
        keywords: &["圧接"],
        exclude: &[],
        label: "圧接 (D25+25)",
        unit: "箇所",
        actual: 620,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(137.0),
    },
    MarketPrice {
        keywords: &["打設"],
        exclude: &[],
        label: "コンクリート打設費",
        unit: "m³",
        actual: 6_200,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(149.0),
    },
    MarketPrice {
        keywords: &["ポンプ車"],
        exclude: &[],
        label: "ポンプ車据付",
        unit: "台",
        actual: 131_000,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(4.0),
    },
    MarketPrice {
        keywords: &["根伐", "根切"],
        exclude: &[],
        label: "根伐り (鋤取り共)",
        unit: "m³",
        actual: 1_150,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(277.7),
    },
    MarketPrice {
        keywords: &["埋戻"],
        exclude: &[],
        label: "埋戻し",
        unit: "m³",
        actual: 2_300,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(136.7),
    },
    MarketPrice {
        keywords: &["残土"],
        exclude: &["場内", "構内"],
        label: "残土処分 (場外)",
        unit: "m³",
        actual: 6_300,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(141.0),
    },
    MarketPrice {
        keywords: &["防湿シート"],
        exclude: &[],
        label: "土間防湿シート",
        unit: "㎡",
        actual: 420,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(364.0),
    },
    MarketPrice {
        keywords: &["外部足場"],
        exclude: &[],
        label: "外部足場 (枠組 シート養生共)",
        unit: "㎡",
        actual: 2_000,
        scope: PriceScope::WithAccessories,
        use_type: None,
        lot_ref: Some(878.0),
    },
    MarketPrice {
        keywords: &["内部足場"],
        exclude: &["脚立", "ローリング", "移動式"],
        label: "内部足場 (枠組)",
        unit: "㎡",
        actual: 1_800,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(666.0),
    },
    MarketPrice {
        keywords: &["高天井", "ハイベイ", "照明器具"],
        exclude: &["誘導灯", "非常用照明", "外灯", "防犯灯"],
        label: "高天井 LED 照明器具",
        unit: "台",
        actual: 171_987,
        scope: PriceScope::BodyOnly,
        use_type: Some(BuildingUse::Factory),
        lot_ref: Some(15.0),
    },
    MarketPrice {
        keywords: &["ホイスト"],
        exclude: &["ホイスト梁", "クレーン梁"],
        label: "ホイストクレーン 2.8t (据付共)",
        unit: "基",
        actual: 5_450_000,
        scope: PriceScope::WithAccessories,
        use_type: None,
        lot_ref: Some(1.0),
    },
    MarketPrice {
        keywords: &["鉄部OP", "鉄部 OP"],
        exclude: &[],
        label: "鉄部 OP (表し鉄骨面)",
        unit: "㎡",
        actual: 1_500,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(1_413.3),
    },
];

fn normalize_unit(unit: &str) -> &str {
    match unit.trim() {
        "か所" | "ヶ所" | "ケ所" | "カ所" | "箇所" | "個所" => "箇所",
        "m2" | "M2" | "m^2" | "㎡" => "㎡",
        "m3" | "M3" | "m^3" | "m³" => "m³",
        other => other,
    }
}

fn market_price_for(
    name: &str,
    spec: &str,
    unit: &str,
    use_type: BuildingUse,
) -> Option<&'static MarketPrice> {
    let unit = normalize_unit(unit);
    MARKET_PRICES
        .iter()
        .filter(|p| p.use_type.is_none_or(|u| u == use_type))
        .filter(|p| {
            let hit = |kw: &&str| name.contains(*kw) || spec.contains(*kw);
            normalize_unit(p.unit) == unit && !p.exclude.iter().any(hit)
        })
        .filter_map(|p| {
            let in_name = p.keywords.iter().filter_map(|kw| name.find(kw)).min();
            let pos = in_name.or_else(|| {
                p.keywords
                    .iter()
                    .filter_map(|kw| spec.find(kw))
                    .min()
                    .map(|i| i + name.len())
            })?;
            Some((pos, p))
        })
        .min_by_key(|(pos, _)| *pos)
        .map(|(_, p)| p)
}

pub fn unit_price_flags<'a>(
    rows: impl Iterator<Item = (&'a str, &'a str, &'a str, f64, i64)>,
    use_type: BuildingUse,
) -> Vec<CrossCheckFlag> {
    let mut out: Vec<String> = Vec::new();
    for (name, spec, unit, quantity, unit_price) in rows {
        if unit_price <= 0 || !quantity.is_finite() {
            continue;
        }
        let Some(p) = market_price_for(name, spec, unit, use_type) else {
            continue;
        };
        let low = (p.actual as f64 * PRICE_RANGE_LOW).round() as i64;
        let high = (p.actual as f64 * PRICE_RANGE_HIGH).round() as i64;
        if unit_price >= low && unit_price <= high {
            continue;
        }
        let direction = if unit_price < low { "安い" } else { "高い" };
        let scale = p.lot_ref.and_then(|r| {
            if r <= 0.0 || quantity <= 0.0 {
                return None;
            }
            if quantity * LOT_SCALE_FACTOR < r {
                Some(format!(
                    " 数量 {quantity:.1} は出典 ({r:.1}{}) よりさらに小規模なので、実勢は上振れしうる。",
                    p.unit
                ))
            } else if quantity > r * LOT_SCALE_FACTOR {
                Some(format!(
                    " 数量 {quantity:.1} は出典 ({r:.1}{}) より大きく、大口では実勢が下がる。",
                    p.unit
                ))
            } else {
                None
            }
        });
        let note = if unit_price > high {
            format!(
                "役物・付帯を本体単価に込みにしていないか確認 (実勢は{})",
                p.scope.label()
            )
        } else {
            format!("実勢は{}の単価", p.scope.label())
        };
        let note = format!("{note}{}", scale.unwrap_or_default());
        out.push(format!(
            "\n・{name} ¥{unit_price}/{unit} は実勢より{direction} — 「{}」実績 ¥{}/{} (レンジ ¥{low}〜¥{high})。{note}",
            p.label, p.actual, p.unit
        ));
    }
    if out.is_empty() {
        return Vec::new();
    }
    let list: String = out.concat();
    vec![CrossCheckFlag {
        check: "unit_price".to_string(),
        severity: FlagSeverity::Warn,
        message: format!(
            "明細 {} 行の単価が実勢レンジを外れています:{list}\n実勢の出典は{}。地域・時期・規模で\
             動くので**レンジ外 = 誤りとは限らない** — 図面と仕様を確かめ、採った単価の根拠を note に\
             残すこと (レンジは実績の {PRICE_RANGE_LOW}〜{PRICE_RANGE_HIGH} 倍で、桁違いを捕まえる\
             広さにしてある。単価は規模でも動くので、出典と数量が桁で違う行にはその旨を添えている)",
            out.len(),
            MARKET_PRICE_SOURCE
        ),
        field: None,
        suggest_confidence: None,
    }]
}

pub fn confidence_flags(
    total_count: usize,
    pending_count: usize,
    placeholder_count: usize,
    pending_amount: i64,
    total_amount: i64,
) -> Vec<CrossCheckFlag> {
    if pending_count == 0 {
        return Vec::new();
    }
    let ratio = if total_amount > 0 {
        (pending_amount as f64 / total_amount as f64 * 100.0).round() as i64
    } else {
        0
    };
    let severity = if placeholder_count > 0 {
        FlagSeverity::Warn
    } else {
        FlagSeverity::Info
    };
    let placeholder_note = if placeholder_count > 0 {
        format!("うち {placeholder_count} 行は仮置き (placeholder) — 納品前に必ず確定すること。")
    } else {
        String::new()
    };
    vec![CrossCheckFlag {
        check: "confidence".to_string(),
        severity,
        message: format!(
            "明細 {total_count} 行中 {pending_count} 行 (総額の {ratio}%、¥{pending_amount}) が未確定。\
             {placeholder_note}図面で裏が取れた行は UpdateItem で confidence=confirmed に上げること \
             (CSV 末尾に要確定リストが出力される)"
        ),
        field: None,
        suggest_confidence: None,
    }]
}

pub fn document_coverage_flags(
    document_count: usize,
    item_count: usize,
    primary_discipline: Option<&str>,
) -> Vec<CrossCheckFlag> {
    let mut flags = Vec::new();
    if document_count == 0 {
        if item_count > 0 {
            flags.push(CrossCheckFlag {
                check: "document_coverage".to_string(),
                severity: FlagSeverity::Warn,
                message: "明細があるのに資料が 1 点も無い。数量の出典が辿れない状態なので、                          AddDocument で根拠図面を戻すか、各行の note に出典を明記すること"
                    .to_string(),
                field: None,
                suggest_confidence: None,
            });
        }
        return flags;
    }
    if document_count == 1 {
        flags.push(CrossCheckFlag {
            check: "document_coverage".to_string(),
            severity: FlagSeverity::Info,
            message: "資料が 1 点のみ。躯体・仕上げは原単位推定であり、意匠図・構造図の追加 \
                      (AddDocument) で数量を確定できる"
                .to_string(),
            field: None,
            suggest_confidence: None,
        });
    }
    if let Some(d) = primary_discipline
        && d != "意匠"
    {
        flags.push(CrossCheckFlag {
            check: "document_coverage".to_string(),
            severity: FlagSeverity::Warn,
            message: format!(
                "主図面が意匠図でない ({d})。床面積・外形はこの図から読んだ値であり信頼度が低い \
                 — 意匠図で確定するか、面積表を ExtractTable で確認すること"
            ),
            field: Some("geometry.floor_area_m2".into()),
            suggest_confidence: None,
        });
    }
    flags
}

fn check_tsubo_rate(
    model: &ArchitectModel,
    result: &EstimateResult,
    flags: &mut Vec<CrossCheckFlag>,
) {
    if let Some(f) = tsubo_rate_flag(result.floor_area_m2, result.total, model.project.use_type) {
        flags.push(f);
    }
}

/// ③ 面積整合 — 建築面積・延床・階数の矛盾 (spec §5、法規の面積整合)。
/// 建蔽率・容積率は契約に敷地面積が無いためスコープ外 (geometry 拡張時に追加)。
fn check_area_consistency(model: &ArchitectModel, flags: &mut Vec<CrossCheckFlag>) {
    let floor = model.geometry.floor_area_m2;
    let building = model.geometry.building_area_m2;
    if building <= 0.0 || floor <= 0.0 {
        return;
    }
    let stories = model.project.stories.max(1) as f64;

    if building > floor * 1.01 {
        flags.push(CrossCheckFlag {
            check: "area_consistency".to_string(),
            severity: FlagSeverity::Critical,
            message: format!("建築面積 {building:.1}㎡ が延床 {floor:.1}㎡ を超過。矛盾"),
            field: Some("geometry.building_area_m2".to_string()),
            suggest_confidence: None,
        });
    }
    if floor > building * stories * 1.05 {
        flags.push(CrossCheckFlag {
            check: "area_consistency".to_string(),
            severity: FlagSeverity::Warn,
            message: format!(
                "延床 {floor:.1}㎡ が 建築面積×階数 {:.1}㎡ を超過。階数({})か建築面積を確認",
                building * stories,
                model.project.stories
            ),
            field: Some("geometry.building_area_m2".to_string()),
            suggest_confidence: None,
        });
    }
}

fn check_work_division(model: &ArchitectModel, flags: &mut Vec<CrossCheckFlag>) {
    const MARKERS: [&str; 3] = ["計上外", "別途", "工事区分"];
    for note in model.notes.iter().chain(model.open_questions.iter()) {
        if MARKERS.iter().any(|m| note.contains(m)) {
            flags.push(CrossCheckFlag {
                check: "work_division".to_string(),
                severity: FlagSeverity::Info,
                message: format!(
                    "対象外の指定あり: 『{note}』。該当工種が積算に混入していないか確認"
                ),
                field: None,
                suggest_confidence: None,
            });
        }
    }
}

#[cfg(test)]
mod cross_check_unit_tests {
    use super::*;
    use rstest::rstest;

    fn model() -> ArchitectModel {
        ArchitectModel::from_profile(
            "テスト工場",
            &BuildingProfile {
                floor_area_m2: 1391.69,
                width_mm: 39500.0,
                depth_mm: 39500.0,
                stories: 1,
                use_type: BuildingUse::Factory,
                structure: StructureType::Steel,
            },
        )
    }

    fn meas(v: f64) -> Measurement {
        Measurement {
            value: Some(v),
            source: "test".into(),
            confidence: Confidence::High,
        }
    }

    fn result_with(floor_area_m2: f64, total: i64) -> EstimateResult {
        EstimateResult {
            project_name: "t".into(),
            floor_area_m2,
            sections: vec![],
            total,
            discount: 0,
            discount_reason: String::new(),
            quoted: total,
            flags: vec![],
        }
    }

    #[rstest]
    #[case(1.095, false)]
    #[case(1.105, true)]
    #[case(0.89, true)]
    fn 乖離の検出(#[case] mult: f64, #[case] expect_flag: bool) {
        let mut m = model();
        let derived = calculate_quantities(&m.to_building_profile()).steel_tonnage;
        m.measured.steel_tonnage_t = Some(meas(derived * mult));
        let mut flags = vec![];
        check_geometry_deviation(&m, &mut flags);
        assert_eq!(!flags.is_empty(), expect_flag);
    }

    #[rstest]
    #[case(30_000_000, false)]
    #[case(17_000, true)]
    #[case(60_000_000, true)]
    fn 坪単価レンジ判定(#[case] total: i64, #[case] expect_flag: bool) {
        let flag = tsubo_rate_flag(100.0, total, BuildingUse::Commercial);
        assert_eq!(flag.is_some(), expect_flag);
        if let Some(f) = flag {
            assert_eq!(f.check, "tsubo_rate");
        }
    }

    #[test]
    fn 坪単価_床面積ゼロは判定不能() {
        assert!(tsubo_rate_flag(0.0, 30_000_000, BuildingUse::Commercial).is_none());
    }

    #[test]
    fn 乖離フラグはwarnでconfidence降格提案と対象フィールドを持つ() {
        let mut m = model();
        let derived = calculate_quantities(&m.to_building_profile()).steel_tonnage;
        m.measured.steel_tonnage_t = Some(meas(derived * 1.105));
        let mut flags = vec![];
        check_geometry_deviation(&m, &mut flags);
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].severity, FlagSeverity::Warn);
        assert_eq!(flags[0].suggest_confidence, Some(Confidence::Low));
        assert_eq!(flags[0].field.as_deref(), Some("measured.steel_tonnage_t"));
    }

    #[test]
    fn 実測がなければ乖離チェックはフラグを出さない() {
        let m = model();
        let mut flags = vec![];
        check_geometry_deviation(&m, &mut flags);
        assert!(flags.is_empty());
    }

    #[test]
    fn 複数工種が乖離すると各工種にフラグが立つ() {
        let mut m = model();
        let q = calculate_quantities(&m.to_building_profile());
        m.measured.steel_tonnage_t = Some(meas(q.steel_tonnage * 1.5));
        m.measured.ext_wall_alc_m2 = Some(meas(q.ext_wall_area * 1.5));
        let mut flags = vec![];
        check_geometry_deviation(&m, &mut flags);
        assert_eq!(flags.len(), 2);
        assert!(
            flags
                .iter()
                .any(|f| f.field.as_deref() == Some("measured.steel_tonnage_t"))
        );
        assert!(
            flags
                .iter()
                .any(|f| f.field.as_deref() == Some("measured.ext_wall_alc_m2"))
        );
    }

    #[rstest]
    #[case(750_000, None)]
    #[case(1_200_000, None)]
    #[case(1_440_000, Some(FlagSeverity::Warn))]
    #[case(2_400_000, Some(FlagSeverity::Warn))]
    #[case(3_000_000, Some(FlagSeverity::Critical))]
    #[case(300_000, None)]
    #[case(240_000, Some(FlagSeverity::Warn))]
    #[case(120_000, Some(FlagSeverity::Critical))]
    fn 坪単価レンジの検出(#[case] rate: i64, #[case] expected: Option<FlagSeverity>) {
        let tsubo = 1391.69 / TSUBO_M2;
        let total = (rate as f64 * tsubo) as i64;
        let r = result_with(1391.69, total);
        let mut flags = vec![];
        check_tsubo_rate(&model(), &r, &mut flags);
        let got = flags
            .iter()
            .find(|f| f.check == "tsubo_rate")
            .map(|f| f.severity);
        assert_eq!(got, expected);
    }

    #[test]
    fn 面積ゼロでは坪単価チェックはゼロ割せずフラグを出さない() {
        let r = result_with(0.0, 100_000_000);
        let mut flags = vec![];
        check_tsubo_rate(&model(), &r, &mut flags);
        assert!(flags.is_empty());
    }

    #[rstest]
    #[case(1391.69, 0.0, 1, None)]
    #[case(1000.0, 1000.0, 1, None)]
    #[case(1000.0, 1200.0, 1, Some(FlagSeverity::Critical))]
    #[case(3000.0, 1000.0, 1, Some(FlagSeverity::Warn))]
    fn 面積整合の検出(
        #[case] floor: f64,
        #[case] building: f64,
        #[case] stories: u32,
        #[case] expected: Option<FlagSeverity>,
    ) {
        let mut m = model();
        m.geometry.floor_area_m2 = floor;
        m.geometry.building_area_m2 = building;
        m.project.stories = stories;
        let mut flags = vec![];
        check_area_consistency(&m, &mut flags);
        let got = flags
            .iter()
            .find(|f| f.check == "area_consistency")
            .map(|f| f.severity);
        assert_eq!(got, expected);
    }

    #[rstest]
    #[case(&["普通のメモ"], &["容量確認"], 0)]
    #[case(&["工事区分Cは計上外"], &[], 1)]
    #[case(&["外構は別途"], &["解体工事は計上外"], 2)]
    fn 計上外マーカーの検出(
        #[case] notes: &[&str],
        #[case] questions: &[&str],
        #[case] expected: usize,
    ) {
        let mut m = model();
        m.notes = notes.iter().map(|s| s.to_string()).collect();
        m.open_questions = questions.iter().map(|s| s.to_string()).collect();
        let mut flags = vec![];
        check_work_division(&m, &mut flags);
        assert_eq!(flags.len(), expected);
        assert!(flags.iter().all(|f| f.severity == FlagSeverity::Info));
    }

    #[rstest]
    #[case("鉄骨造 テスト工場", StructureType::Steel)]
    #[case("S造 倉庫", StructureType::Steel)]
    #[case("RC造 共同住宅", StructureType::Rc)]
    #[case("鉄筋コンクリート造 事務所", StructureType::Rc)]
    #[case("木造 2階建 住宅", StructureType::Wood)]
    #[case("架空製作所第1工場新築工事", StructureType::Steel)]
    fn 構造種別の推定(#[case] name: &str, #[case] expected: StructureType) {
        assert_eq!(StructureType::infer(name), expected);
    }

    #[test]
    fn 必須工事種別の欠落を検出する() {
        let present = [
            "直接仮設工事",
            "土・地業工事",
            "コンクリート工事",
            "鉄骨工事",
            "ALC工事",
            "内外装工事",
            "電気設備工事",
        ];
        let flags = missing_category_flags(
            present.iter().copied(),
            StructureType::Steel,
            BuildingUse::Factory,
        );
        let named: Vec<&str> = flags.iter().map(|f| f.message.as_str()).collect();
        let missing = |n: &str| named.iter().any(|m| m.starts_with(n));

        for expected in [
            "鉄筋工事",
            "型枠工事",
            "屋根・板金工事",
            "土工事",
            "建具工事",
            "硝子工事",
            "給排水衛生設備工事",
            "諸経費",
            "防水・シーリング工事",
            "左官工事",
            "塗装工事",
        ] {
            assert!(missing(expected), "{expected} の欠落を検出する");
        }
        for satisfied in ["仮設工事", "地業・基礎工事", "コンクリート工事", "鉄骨工事"]
        {
            assert!(
                !missing(satisfied),
                "{satisfied} は計上済みなので flag しない"
            );
        }
        assert!(flags.iter().all(|f| f.severity == FlagSeverity::Info));
        assert!(flags.iter().all(|f| f.check == "category_checklist"));
    }

    #[test]
    fn 明細ゼロならチェックリストは走らない() {
        assert!(
            missing_category_flags(
                std::iter::empty(),
                StructureType::Steel,
                BuildingUse::Factory
            )
            .is_empty()
        );
    }

    #[test]
    fn 構造ごとに必須種別が変わる() {
        let names = |st| required_categories(st).map(|r| r.name).collect::<Vec<_>>();
        assert!(names(StructureType::Steel).contains(&"鉄骨工事"));
        assert!(!names(StructureType::Wood).contains(&"鉄骨工事"));
        assert!(names(StructureType::Wood).contains(&"木工事"));
        for st in StructureType::ALL {
            assert!(names(st).contains(&"防水・シーリング工事"), "{st:?}");
        }
    }

    #[rstest]
    #[case("架空鉄工所工場新築工事", BuildingUse::Factory)]
    #[case("架空精機工場棟増築", BuildingUse::Factory)]
    #[case("○○物流センター倉庫新築", BuildingUse::Warehouse)]
    #[case("青葉様邸新築工事", BuildingUse::Residence)]
    #[case("みどり整形外科新築工事", BuildingUse::Medical)]
    #[case("さくらドラッグニュータウン店新築工事", BuildingUse::Retail)]
    #[case("△△事務所ビル新築", BuildingUse::Office)]
    #[case("サンプル商業施設SC-01", BuildingUse::Commercial)]
    #[case("○○銀行△△支店新築工事", BuildingUse::Commercial)]
    #[case("○○スマートオフィス新築", BuildingUse::Office)]
    #[case("○○店舗兼事務所", BuildingUse::Retail)]
    fn 用途の推定(#[case] name: &str, #[case] expected: BuildingUse) {
        assert_eq!(BuildingUse::infer(name), expected);
    }

    #[test]
    fn 全用途に表示名とプリセットがある() {
        for u in BuildingUse::ALL {
            assert!(!u.label().is_empty());
            assert!(!use_preset(u).is_empty(), "{u:?} のプリセットが空");
            let json = serde_json::to_string(&u).unwrap();
            assert_eq!(json, format!("\"{}\"", u.json_name()), "{u:?}");
            assert!(
                use_preset(u)
                    .iter()
                    .any(|p| p.name.starts_with("設計・申請費")),
                "{u:?}: 設計・申請費は全用途で問う"
            );
        }
        for st in StructureType::ALL {
            assert!(!st.label().is_empty());
            let json = serde_json::to_string(&st).unwrap();
            assert_eq!(json, format!("\"{}\"", st.json_name()), "{st:?}");
        }
    }

    #[test]
    fn 工場プリセットはクレーンと動力と高天井照明を問う() {
        let rows = [("鉄骨工事", "鉄骨 本体"), ("電気設備工事", "照明器具")];
        let flags = use_preset_flags(rows.iter().copied(), BuildingUse::Factory, true);
        let msgs: Vec<&str> = flags.iter().map(|f| f.message.as_str()).collect();
        let asks = |n: &str| msgs.iter().any(|m| m.contains(n));
        for n in [
            "設計・申請費",
            "ホイストクレーン",
            "動力設備",
            "高天井照明",
            "換気設備",
            "シャッター",
        ] {
            assert!(asks(n), "{n} を問う: {msgs:?}");
        }
        assert!(
            flags
                .iter()
                .all(|f| f.check == "use_preset" && f.severity == FlagSeverity::Info)
        );
        let crane = msgs
            .iter()
            .find(|m| m.contains("ホイストクレーン"))
            .expect("クレーンの flag");
        assert!(crane.starts_with("用途=工場 プリセット"), "{crane}");
        assert!(
            crane.contains("UpdateSession"),
            "推定なら訂正を促す: {crane}"
        );
        assert!(crane.contains("クレーン梁図"), "見る場所を添える: {crane}");
    }

    #[test]
    fn プリセットは行名でも工種名でも充足する() {
        let rows = [
            ("重量物設備工事", "2.8t ホイストクレーン 据付共"),
            ("動力設備", "動力盤"),
            ("電気設備工事", "高天井用 LED 器具"),
            ("機械設備工事", "有圧換気扇"),
            ("金属製建具工事", "電動重量シャッター"),
            ("諸経費", "確認申請費"),
        ];
        let flags = use_preset_flags(rows.iter().copied(), BuildingUse::Factory, false);
        assert!(
            flags.is_empty(),
            "{:?}",
            flags.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        let office = [
            ("電気設備工事", "LAN配線"),
            ("空調", "x"),
            ("消防", "x"),
            ("外構", "x"),
            ("諸経費", "設計料"),
        ];
        assert!(use_preset_flags(office.iter().copied(), BuildingUse::Office, false).is_empty());
    }

    #[test]
    fn 設計申請は中黒区切りの行名でも充足する() {
        let asks_design = |rows: &[(&str, &str)]| {
            use_preset_flags(rows.iter().copied(), BuildingUse::Residence, false)
                .iter()
                .any(|f| f.message.contains("設計・申請費"))
        };
        assert!(asks_design(&[("木工事", "土台・柱・梁")]), "無ければ問う");
        assert!(!asks_design(&[(
            "諸経費",
            "設計・申請・納付金／現場管理等"
        )]));
        assert!(!asks_design(&[("設計申請", "設計図書作成")]));
        assert!(!asks_design(&[("諸経費", PRESET_DESIGN_FEES.name)]));
    }

    #[test]
    fn 明示した用途では訂正誘導が出ず明細ゼロなら黙る() {
        let rows = [("仮設工事", "外部足場")];
        let flags = use_preset_flags(rows.iter().copied(), BuildingUse::Retail, false);
        assert!(!flags.is_empty());
        assert!(flags.iter().all(|f| !f.message.contains("UpdateSession")));
        assert!(
            flags.iter().any(|f| f.message.contains("看板")),
            "店舗は看板を問う"
        );
        assert!(use_preset_flags(std::iter::empty(), BuildingUse::Retail, true).is_empty());
    }

    #[test]
    fn 似た語で誤って充足しない() {
        let rows = [
            ("鉄骨工事", "溶融亜鉛メッキ"),
            ("電気設備工事", "ケーブルラック"),
            ("鉄骨工事", "非常階段"),
            ("鉄骨工事", "門型フレーム"),
            ("防水工事", "アスファルト防水"),
            ("塗装工事", "吹付タイル"),
            ("仮設工事", "仮設トイレ"),
            ("雑工事", "フォークリフト回送"),
            ("空調設備工事", "ファンコイルユニット"),
            ("建具工事", "窓シャッター"),
            ("諸経費", "設計変更対応"),
        ];
        let asks = |u: BuildingUse, n: &str| {
            use_preset_flags(rows.iter().copied(), u, false)
                .iter()
                .any(|f| f.message.contains(n))
        };
        assert!(asks(BuildingUse::Medical, "放射線防護"), "亜鉛では黙らない");
        assert!(
            asks(BuildingUse::Medical, "防災・消防"),
            "非常階段では黙らない"
        );
        assert!(
            asks(BuildingUse::Medical, "外構"),
            "門型・アスファルト防水では黙らない"
        );
        assert!(
            asks(BuildingUse::Medical, "設計・申請費"),
            "設計変更では黙らない"
        );
        assert!(
            asks(BuildingUse::Warehouse, "荷役設備"),
            "ケーブルラック・フォークリフトでは黙らない"
        );
        assert!(
            asks(BuildingUse::Warehouse, "換気設備"),
            "ファンコイルでは黙らない"
        );
        assert!(
            asks(BuildingUse::Warehouse, "シャッター"),
            "窓シャッターでは黙らない"
        );
        assert!(
            asks(BuildingUse::Residence, "断熱工事"),
            "吹付タイルでは黙らない"
        );
        assert!(
            asks(BuildingUse::Residence, "住宅設備機器"),
            "仮設トイレでは黙らない"
        );
    }

    #[test]
    fn 鉄骨本体を計上したら付帯を問う() {
        let rows = [("鉄骨工事", "鉄骨 本体"), ("鉄骨工事", "鉄骨 本体付帯")];
        let flags = ancillary_flags(rows.iter().copied(), StructureType::Steel);
        let steel = flags
            .iter()
            .find(|f| f.message.starts_with("鉄骨本体"))
            .expect("鉄骨の付帯 flag");
        assert_eq!(steel.check, "ancillary");
        assert_eq!(steel.severity, FlagSeverity::Info);
        for n in [
            "胴縁",
            "柱脚",
            "クレーンガーダー",
            "ブレース",
            "仮設金物",
            "検査費",
            "開口補強",
            "無収縮モルタル",
        ] {
            assert!(steel.message.contains(n), "{n}: {}", steel.message);
        }
        assert!(steel.message.contains("8 件未計上"), "{}", steel.message);
        assert!(
            steel.message.contains("16.7 kg/㎡") && steel.message.contains("717.5㎡"),
            "{}",
            steel.message
        );
        assert!(steel.message.contains("主材費×50%"), "{}", steel.message);
        assert!(
            steel.message.contains("59%"),
            "実績の重み: {}",
            steel.message
        );
        assert_eq!(
            steel.message.matches("\n・").count(),
            8,
            "{}",
            steel.message
        );
    }

    #[test]
    fn 本体が無い工種の付帯は問わない() {
        let wood = [
            ("木工事", "土台・柱・梁"),
            ("仮設工事", "外部足場 枠組"),
            ("鉄筋工事", "異形棒鋼 D13"),
        ];
        let flags = ancillary_flags(wood.iter().copied(), StructureType::Wood);
        assert!(
            !flags.iter().any(|f| f.message.starts_with("鉄骨本体")),
            "{:?}",
            flags.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        assert!(
            flags.iter().any(|f| f.message.starts_with("仮設")),
            "仮設は立っているので問う"
        );
        assert!(ancillary_flags(std::iter::empty(), StructureType::Steel).is_empty());

        let scaffold = [("直接仮設工事", "鉄骨足場")];
        assert!(
            !ancillary_flags(scaffold.iter().copied(), StructureType::Steel)
                .iter()
                .any(|f| f.message.starts_with("鉄骨本体"))
        );
        let frame = [("躯体工事", "H形鋼 SN400B")];
        assert!(
            ancillary_flags(frame.iter().copied(), StructureType::Steel)
                .iter()
                .any(|f| f.message.starts_with("鉄骨本体"))
        );
        assert!(
            !ancillary_flags(frame.iter().copied(), StructureType::Wood)
                .iter()
                .any(|f| f.message.starts_with("鉄骨本体"))
        );
    }

    #[test]
    fn 付帯を計上したら黙る() {
        let rows = [
            ("鉄骨工事", "鉄骨 本体"),
            ("鉄骨工事", "胴縁 C-100×50"),
            ("鉄骨工事", "ベースパック H3525"),
            ("鉄骨工事", "アンカーボルト・テンプレート"),
            ("鉄骨工事", "クレーンガーダー 走行梁"),
            ("鉄骨工事", "本体ブレース M16"),
            ("鉄骨工事", "仮設金物 (吊金物・歪直し)"),
            ("鉄骨工事", "溶接部 超音波探傷試験"),
            ("鉄骨工事", "シャッター開口下地"),
            ("鉄骨工事", "柱脚天端 無収縮モルタル"),
        ];
        let flags = ancillary_flags(rows.iter().copied(), StructureType::Steel);
        assert!(
            !flags.iter().any(|f| f.message.starts_with("鉄骨本体")),
            "{:?}",
            flags.iter().map(|f| &f.message).collect::<Vec<_>>()
        );

        for t in ANCILLARY_TEMPLATES {
            for i in t.items.iter().chain(t.gated.iter().map(|g| &g.item)) {
                let row = [("その他", i.name)];
                assert!(
                    is_covered(i, &row),
                    "{} は自分の表示名で充足しない (keywords: {:?})",
                    i.name,
                    i.keywords
                );
            }
        }
    }

    #[test]
    fn 木造には鉄骨専用の付帯を問わない() {
        let rows = [
            ("コンクリート工事", "基礎コンクリート 24N"),
            ("仮設工事", "外部足場 枠組"),
        ];
        let msg = |structure: StructureType, head: &str| {
            ancillary_flags(rows.iter().copied(), structure)
                .into_iter()
                .find(|f| f.message.starts_with(head))
                .map(|f| f.message)
                .unwrap_or_default()
        };
        let concrete = msg(StructureType::Wood, "コンクリート");
        assert!(concrete.contains("ポンプ車"), "{concrete}");
        assert!(!concrete.contains("無収縮モルタル"), "{concrete}");
        let temp = msg(StructureType::Wood, "仮設");
        assert!(temp.contains("試験・写真費"), "{temp}");
        assert!(!temp.contains("躯体足場"), "{temp}");
        for s in [StructureType::Rc, StructureType::Steel] {
            let temp = msg(s, "仮設");
            assert!(temp.contains("躯体足場"), "{s:?}: {temp}");
        }
        let steel = [("鉄骨工事", "鉄骨 本体")];
        let steel = ancillary_flags(steel.iter().copied(), StructureType::Steel)
            .into_iter()
            .find(|f| f.message.starts_with("鉄骨本体"))
            .expect("鉄骨の付帯 flag")
            .message;
        assert!(steel.contains("無収縮モルタル"), "{steel}");
    }

    #[test]
    fn 屋根とコンクリートと仮設の付帯を問う() {
        let rows = [
            ("屋根・板金工事", "角馳折板 t0.8"),
            ("コンクリート工事", "基礎コンクリート 24N"),
            ("直接仮設工事", "外部足場 枠組"),
        ];
        let flags = ancillary_flags(rows.iter().copied(), StructureType::Steel);
        let msg = |head: &str| {
            flags
                .iter()
                .find(|f| f.message.starts_with(head))
                .unwrap_or_else(|| panic!("{head} の flag: {flags:?}"))
                .message
                .clone()
        };
        let roof = msg("屋根");
        for n in ["タイトフレーム", "面戸", "棟包み", "鼻隠し", "樋"] {
            assert!(roof.contains(n), "{n}: {roof}");
        }
        let concrete = msg("コンクリート");
        for n in ["打設費", "ポンプ車", "混和剤", "構造体強度補正費"] {
            assert!(concrete.contains(n), "{n}: {concrete}");
        }
        assert!(!concrete.contains("無収縮モルタル"), "{concrete}");
        let temp = msg("仮設");
        for n in [
            "内部足場",
            "躯体足場",
            "仮設材運搬費",
            "仮設建物",
            "試験・写真費",
        ] {
            assert!(temp.contains(n), "{n}: {temp}");
        }
        assert!(!flags.iter().any(|f| f.message.starts_with("鉄骨本体")));
    }

    #[test]
    fn 付帯は実在する別工種の行で黙らない() {
        let rows = [
            ("鉄骨工事", "鉄骨 本体"),
            ("屋根・板金工事", "角馳折板 t0.8"),
            ("コンクリート工事", "基礎コンクリート"),
            ("直接仮設工事", "外部足場 枠組"),
            ("給排水衛生設備工事", "給水ポンプユニット"),
            ("給排水衛生設備工事", "エコキュート (ヒートポンプ給湯機)"),
            ("消防設備工事", "消火ポンプ"),
            ("空調設備工事", "冷媒・ドレン配管"),
            ("内装仕上工事", "アルミ見切縁"),
            ("内装仕上工事", "木胴縁 下地"),
            ("解体工事", "母屋解体"),
            ("鉄筋工事", "開口補強筋 D13"),
            ("金属工事", "屋上点検タラップ"),
            ("直接仮設工事", "安全対策費 (親綱・手すり)"),
            ("地業・基礎工事", "薬液注入 グラウト"),
            ("外構工事", "エプロン舗装"),
            ("土工事", "水替・水止め"),
        ];
        let flags = ancillary_flags(rows.iter().copied(), StructureType::Steel);
        let all = flags
            .iter()
            .map(|f| f.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        for n in [
            "ポンプ車",
            "樋・ドレン",
            "面戸",
            "胴縁",
            "ブレース",
            "開口補強",
            "仮設金物",
            "無収縮モルタル",
        ] {
            assert!(all.contains(n), "{n} が黙っている:\n{all}");
        }
    }

    #[test]
    fn 付帯のトリガーは別工種の行で誤起動しない() {
        let rows = [
            ("防水工事", "屋根アスファルト防水"),
            ("塗装工事", "屋根塗装 ウレタン"),
            ("外構工事", "コンクリートブロック塀"),
            ("外構工事", "コンクリート平板敷"),
        ];
        let flags = ancillary_flags(rows.iter().copied(), StructureType::Steel);
        assert!(
            flags.is_empty(),
            "{:?}",
            flags.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
    }

    fn price_flag(rows: &[(&str, &str, &str, f64, i64)]) -> Option<CrossCheckFlag> {
        unit_price_flags(rows.iter().copied(), BuildingUse::Factory)
            .into_iter()
            .next()
    }

    #[rstest]
    #[case("高天井用 LED 照明器具", "台", 15.0, 42_000, true)]
    #[case("ベースパック柱脚 H3525", "箇所", 10.0, 88_000, true)]
    #[case("埋戻し 根伐り土", "m³", 136.7, 1_100, true)]
    #[case("軒樋 前高200", "m", 28.1, 4_500, true)]
    #[case("コンクリート打設費", "m³", 149.0, 3_200, true)]
    #[case("残土処分 場外", "m³", 141.0, 3_800, false)]
    #[case("外部足場 枠組", "㎡", 878.0, 1_400, false)]
    #[case("鉄骨 本体", "t", 27.2, 298_000, false)]
    #[case("角馳折板500", "㎡", 377.5, 9_800, false)]
    #[case("角馳折板500", "㎡", 377.5, 20_000, true)]
    fn 実勢単価レンジの当たり(
        #[case] name: &str,
        #[case] unit: &str,
        #[case] quantity: f64,
        #[case] price: i64,
        #[case] caught: bool,
    ) {
        let rows = [(name, "", unit, quantity, price)];
        let f = price_flag(&rows);
        assert_eq!(f.is_some(), caught, "{name} ¥{price}/{unit}: {f:?}");
        if let Some(f) = f {
            assert_eq!(f.check, "unit_price");
            assert_eq!(f.severity, FlagSeverity::Warn);
            assert!(f.message.contains(name), "{}", f.message);
            assert!(f.message.contains("1案件ベース"), "{}", f.message);
            assert!(
                f.message.contains("レンジ外 = 誤りとは限らない"),
                "{}",
                f.message
            );
        }
    }

    #[test]
    fn 単価が高い側は役物込みを疑わせる() {
        let high = price_flag(&[("角馳折板500", "", "㎡", 377.5, 20_000)]).unwrap();
        assert!(high.message.contains("高い"), "{}", high.message);
        assert!(
            high.message
                .contains("役物・付帯を本体単価に込みにしていないか"),
            "{}",
            high.message
        );
        assert!(
            high.message.contains("実勢は本体のみ"),
            "折板の実勢は本体のみ: {}",
            high.message
        );
        let steel = price_flag(&[("鉄骨 本体", "", "t", 27.2, 900_000)]).unwrap();
        assert!(
            steel.message.contains("実勢は本体のみ"),
            "鉄骨の実勢も本体のみ (付帯 59% は別行): {}",
            steel.message
        );
    }

    #[test]
    fn 出典と規模が違う行には注記が付く() {
        let small = price_flag(&[("高天井 LED", "", "台", 3.0, 42_000)]).unwrap();
        assert!(
            small.message.contains("よりさらに小規模"),
            "{}",
            small.message
        );
        let big = price_flag(&[("高天井 LED", "", "台", 200.0, 42_000)]).unwrap();
        assert!(
            big.message.contains("大口では実勢が下がる"),
            "{}",
            big.message
        );
        let same = price_flag(&[("高天井 LED", "", "台", 15.0, 42_000)]).unwrap();
        assert!(!same.message.contains("出典 ("), "{}", same.message);
        assert!(
            price_flag(&[("鉄骨 本体", "", "t", 27.2, 800_000)]).is_some(),
            "小ロットでも上限は 1.8 倍のまま"
        );
    }

    #[test]
    fn 単位の表記ゆれを畳む() {
        for unit in ["箇所", "か所", "ヶ所", "カ所", "個所"] {
            assert!(
                price_flag(&[("ベースパック柱脚", "", unit, 10.0, 88_000)]).is_some(),
                "{unit} で検出が消えない"
            );
        }
        for unit in ["m³", "m3", "M3"] {
            assert!(
                price_flag(&[("埋戻し", "", unit, 136.7, 1_100)]).is_some(),
                "{unit}"
            );
        }
        assert!(
            price_flag(&[("外部足場", "", "m2", 878.0, 500)]).is_some(),
            "m2 = ㎡"
        );
    }

    #[test]
    fn 単位が違う行と仮置きは判定しない() {
        assert!(
            price_flag(&[("埋戻し", "", "kg", 100.0, 100)]).is_none(),
            "単位違い"
        );
        assert!(
            price_flag(&[("埋戻し", "", "m³", 100.0, 0)]).is_none(),
            "単価 0"
        );
        assert!(
            price_flag(&[("埋戻し", "", "m³", f64::NAN, 100)]).is_none(),
            "数量 NaN"
        );
        assert!(
            price_flag(&[("屋根材", "角馳折板 t0.8", "㎡", 100.0, 30_000)]).is_some(),
            "spec で照合"
        );
    }

    #[test]
    fn 実勢単価は別工種の行を誤って比較しない() {
        for name in ["内部足場 脚立", "内部足場 ローリング"] {
            assert!(
                price_flag(&[(name, "", "㎡", 100.0, 230)]).is_none(),
                "{name} は枠組の実勢と比べない"
            );
        }
        assert!(
            price_flag(&[("内部足場 枠組", "", "㎡", 666.0, 230)]).is_some(),
            "枠組は比較する"
        );
        for name in [
            "クレーンガーダー 加工組立",
            "鉄骨二次部材 加工組立",
            "母屋 加工組立",
        ] {
            assert!(
                price_flag(&[(name, "", "kg", 6_200.0, 583)]).is_none(),
                "{name} は鉄筋の実勢と比べない"
            );
        }
        assert!(
            price_flag(&[("鉄筋 加工組立", "", "kg", 17_917.0, 583)]).is_some(),
            "鉄筋は比較する (9.9 倍高い)"
        );
        assert!(price_flag(&[("残土 場内運搬", "", "m³", 100.0, 800)]).is_none());
        assert!(price_flag(&[("断熱二重折板", "", "㎡", 377.5, 14_000)]).is_none());
        assert!(price_flag(&[("誘導灯", "", "台", 10.0, 25_000)]).is_none());
    }

    #[test]
    fn 用途で実勢単価を切り替える() {
        let row = [(
            "照明器具",
            "LED器具＋取付工事 (約8㎡/台)",
            "台",
            174.0,
            35_000,
        )];
        assert!(
            !unit_price_flags(row.iter().copied(), BuildingUse::Factory).is_empty(),
            "工場なら高天井照明として比較する"
        );
        for u in [
            BuildingUse::Office,
            BuildingUse::Commercial,
            BuildingUse::Retail,
        ] {
            assert!(
                unit_price_flags(row.iter().copied(), u).is_empty(),
                "{u:?} の一般照明は比較しない"
            );
        }
    }

    #[test]
    fn 実勢単価の除外語と未登録行() {
        assert!(
            price_flag(&[("木胴縁 下地", "", "kg", 100.0, 100)]).is_none(),
            "木胴縁は対象外"
        );
        assert!(
            price_flag(&[("胴縁 C-100", "", "kg", 12_000.0, 100)]).is_some(),
            "鉄骨胴縁は実勢 528 に対し安すぎ"
        );
        assert!(
            price_flag(&[("特殊な自社工法", "", "式", 1.0, 999_999)]).is_none(),
            "表に無い行は黙る"
        );
    }

    #[test]
    fn 複数の実勢単価が当たる行は先頭に近い方を採る() {
        let f = price_flag(&[("埋戻し 根伐り土", "", "m³", 136.7, 1_100)]).expect("埋戻しで判定");
        assert!(f.message.contains("2300"), "{}", f.message);
        assert!(
            price_flag(&[("根伐り 埋戻し共", "", "m³", 277.7, 1_100)]).is_none(),
            "根伐りのレンジ内"
        );
    }

    #[test]
    fn 単価の乖離は一件にまとまる() {
        let rows = [
            ("高天井 LED", "", "台", 15.0, 42_000),
            ("ベースパック", "", "箇所", 10.0, 88_000),
            ("埋戻し", "", "m³", 136.7, 1_100),
        ];
        let flags = unit_price_flags(rows.iter().copied(), BuildingUse::Factory);
        assert_eq!(flags.len(), 1);
        assert!(flags[0].message.contains("3 行"), "{}", flags[0].message);
        assert_eq!(flags[0].message.matches("\n・").count(), 3);
        assert!(unit_price_flags(std::iter::empty(), BuildingUse::Factory).is_empty());
    }

    #[test]
    fn 外装と内外装を区別する() {
        let missing = |cats: &[&str]| {
            missing_category_flags(
                cats.iter().copied(),
                StructureType::Steel,
                BuildingUse::Factory,
            )
            .iter()
            .any(|f| f.message.starts_with("外壁工事"))
        };
        assert!(
            !missing(&["金属・外装工事"]),
            "外装 = 外壁工事として充足する"
        );
        assert!(!missing(&["外装工事"]));
        assert!(!missing(&["ALC工事"]));
        assert!(missing(&["内外装工事"]), "内外装は外壁ではない");
        assert!(missing(&["内・外装工事"]), "内・外装も外壁ではない");
        assert!(!missing(&["内外装工事", "金属・外装工事"]));
    }

    #[test]
    fn 工種名の部分一致で欠落が黙らない() {
        let missing = |cats: &[&str], n: &str| {
            missing_category_flags(
                cats.iter().copied(),
                StructureType::Steel,
                BuildingUse::Factory,
            )
            .iter()
            .any(|f| f.message.starts_with(n))
        };
        assert!(
            missing(&["内外装工事"], "外壁工事"),
            "内外装工事では外壁は充足しない"
        );
        assert!(!missing(&["ALC工事"], "外壁工事"));
        assert!(missing(&["天井クレーン設備工事"], "内装仕上工事"));
        assert!(missing(&["鉛ボード工事"], "内装仕上工事"));
        assert!(!missing(&["石膏ボード工事"], "内装仕上工事"));
        assert!(missing(&["門扉・フェンス工事"], "建具工事"));
    }

    #[test]
    fn 建具と硝子は別に問う() {
        let starts =
            |flags: &[CrossCheckFlag], n: &str| flags.iter().any(|f| f.message.starts_with(n));
        let flags = missing_category_flags(
            ["金属製建具工事"].into_iter(),
            StructureType::Steel,
            BuildingUse::Factory,
        );
        assert!(starts(&flags, "硝子工事"));
        assert!(!starts(&flags, "建具工事"));
        let flags = missing_category_flags(
            ["建具・硝子工事"].into_iter(),
            StructureType::Steel,
            BuildingUse::Factory,
        );
        assert!(!starts(&flags, "硝子工事") && !starts(&flags, "建具工事"));
    }

    #[rstest]
    #[case(0, 0, None, 0, 0)]
    #[case(0, 5, None, 0, 1)]
    #[case(1, 5, Some("意匠"), 1, 0)]
    #[case(1, 5, Some("機械設備"), 1, 1)]
    #[case(3, 5, Some("機械設備"), 0, 1)]
    #[case(3, 5, Some("意匠"), 0, 0)]
    #[case(3, 5, None, 0, 0)]
    fn 資料カバレッジの警告(
        #[case] count: usize,
        #[case] items: usize,
        #[case] discipline: Option<&str>,
        #[case] infos: usize,
        #[case] warns: usize,
    ) {
        let flags = document_coverage_flags(count, items, discipline);
        assert!(flags.iter().all(|f| f.check == "document_coverage"));
        assert_eq!(
            flags
                .iter()
                .filter(|f| f.severity == FlagSeverity::Info)
                .count(),
            infos
        );
        assert_eq!(
            flags
                .iter()
                .filter(|f| f.severity == FlagSeverity::Warn)
                .count(),
            warns
        );
    }

    #[test]
    fn 生成した明細は基本料と従量の和に一致する() {
        let r = generate_estimate_from_model(&model());
        let mut checked = 0;
        for section in &r.sections {
            for item in &section.items {
                let expected =
                    item.base_price + (item.quantity * item.unit_price as f64).round() as i64;
                assert_eq!(
                    item.amount, expected,
                    "{} / {} の amount が base_price + 数量×単価 と一致しない",
                    section.name, item.name
                );
                checked += 1;
            }
        }
        assert!(checked > 10, "明細が生成されている ({checked} 行)");
    }

    #[test]
    fn 受変電の基本料が_base_price_に載る() {
        let r = generate_estimate_from_model(&model());
        let juden = r
            .sections
            .iter()
            .flat_map(|s| &s.items)
            .find(|i| i.name == "高圧受変電設備")
            .expect("受変電の明細がある");
        assert_eq!(juden.base_price, 6_000_000);
        assert_eq!(juden.unit_price, 70_000);
        assert_eq!(
            juden.amount,
            6_000_000 + (juden.quantity * 70_000.0) as i64,
            "基本料が金額に乗る"
        );
    }

    #[test]
    fn 従量のみの明細は基本料ゼロ() {
        let r = generate_estimate_from_model(&model());
        let wiring = r
            .sections
            .iter()
            .flat_map(|s| &s.items)
            .find(|i| i.name == "幹線・動力・配線")
            .expect("幹線の明細がある");
        assert_eq!(wiring.base_price, 0);
    }

    #[rstest]
    #[case(10, 0, 0, 0, 1_000, 0, None)]
    #[case(10, 3, 0, 300, 1_000, 1, Some(FlagSeverity::Info))]
    #[case(10, 3, 1, 300, 1_000, 1, Some(FlagSeverity::Warn))]
    #[case(0, 0, 0, 0, 0, 0, None)]
    fn 確度フラグの重大度(
        #[case] total: usize,
        #[case] pending: usize,
        #[case] placeholder: usize,
        #[case] pending_amount: i64,
        #[case] total_amount: i64,
        #[case] count: usize,
        #[case] severity: Option<FlagSeverity>,
    ) {
        let flags = confidence_flags(total, pending, placeholder, pending_amount, total_amount);
        assert_eq!(flags.len(), count);
        if let Some(sev) = severity {
            assert_eq!(flags[0].severity, sev);
            assert_eq!(flags[0].check, "confidence");
        }
    }

    #[test]
    fn 確度フラグは金額比率を出す() {
        let f = &confidence_flags(38, 32, 0, 84_000_000, 100_000_000)[0];
        assert!(f.message.contains("38 行中 32 行"), "{}", f.message);
        assert!(f.message.contains("84%"), "{}", f.message);
        assert!(!f.message.contains("仮置き"), "{}", f.message);
    }

    #[test]
    fn 確度フラグは総額ゼロでも壊れない() {
        let f = &confidence_flags(2, 2, 0, 0, 0)[0];
        assert!(f.message.contains("0%"), "{}", f.message);
    }
}
