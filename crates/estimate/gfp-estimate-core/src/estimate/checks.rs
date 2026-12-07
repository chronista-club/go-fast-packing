//! 決定論クロスチェックと工種・相場ルール。
use super::*;

// ──────────────────────────────────────────────────────────────────────────
// 決定論クロスチェック (docs/ESTIMATE-EXTRACTION-LOOP.md §5)
//
// ArchitectModel(入力) と EstimateResult(出力) を突き合わせ、confidence 降格 or
// 乖離フラグを検出する純粋関数群。model は書き換えない (提案に留める、批准は step5 の人)。
// 検出結果は対話ループのゲート信号になる。
// ──────────────────────────────────────────────────────────────────────────

/// 全クロスチェックを走らせ、検出フラグを集約する (spec §5)。
pub fn run_cross_checks(model: &ArchitectModel, result: &EstimateResult) -> Vec<CrossCheckFlag> {
    let mut flags = Vec::new();
    check_geometry_deviation(model, &mut flags);
    check_tsubo_rate(model, result, &mut flags);
    check_area_consistency(model, &mut flags);
    check_work_division(model, &mut flags);
    flags
}

/// 1坪 = 3.305785 ㎡
const TSUBO_M2: f64 = 3.305_785;

/// 用途の表示名
fn use_label(u: BuildingUse) -> &'static str {
    u.label()
}

/// 電気の負荷密度 (kVA/㎡) — 用途別。受変電容量の幾何導出に使う (build_electrical と共有)。
pub(super) fn electrical_load_density(use_type: BuildingUse) -> f64 {
    match use_type {
        BuildingUse::Factory => 0.10, // 動力負荷が大
        // 倉庫・店舗・医院は商業の既定値を流用 (校正データ待ち)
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
        // 戸建は下も上も広い (ローコスト〜注文)。青葉様邸の答え合わせで校正する
        BuildingUse::Residence => (400_000, 1_500_000),
    }
}

/// ② 幾何導出 vs 実測の乖離 >10% (spec §5)。
/// 実測を採用したが幾何モデルと大きくズレる工種は、実測 source の確認を促す
/// (confidence を Low へ降格「提案」。実降格は step5 で人が批准)。
fn check_geometry_deviation(model: &ArchitectModel, flags: &mut Vec<CrossCheckFlag>) {
    let p = model.to_building_profile();
    let derived = calculate_quantities(&p);
    let electrical_derived = (p.floor_area_m2 * electrical_load_density(p.use_type)).round();

    // (実測, 幾何導出値, 契約フィールドキー, 表示名, 単位)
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
            continue; // 幾何導出が無い工種は乖離を測れない (ゼロ割回避)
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

/// ① 合計検算 — 坪単価が用途別の想定レンジ外か (spec §5)。
/// 坪単価レンジ判定の core。`(床面積㎡, 合計円, 用途)` から tsubo_rate flag を1つ返す
/// (レンジ内なら None)。ArchitectModel 経路 (`check_tsubo_rate`) と、積算セッションの
/// **明細編集後の再チェック** (`estimate_session::model::recompute_derived_flags`) で共用する。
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
        // レンジを大きく外れる (2倍以上/半分以下) 場合は計算崩れの疑いが強く Critical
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

// ──────────────────────────────────────────────────────────────────────────
// 標準工事種別チェックリスト (B8, ESTIMATE-M003-REVIEW-2026-08-30 §6)
//
// 既存のクロスチェックは **存在する明細行** を入力に取るため、「工事種別が丸ごと
// 生成されていない」欠落は入力ゼロ → 検出ゼロで素通りする (B5「面積と金額が同方向に
// 誤ると坪単価が素通り」と同型の盲点)。内部整合ではなく **外部の必須カテゴリ表との
// 差集合** で検出する。
// ──────────────────────────────────────────────────────────────────────────

// 構造種別 — 必須工事種別チェックリストの分岐軸。案件名からの推定 (`StructureType::infer`) のほか、
// `CreateSession(structure)` / `UpdateSession(patch={structure})` で明示できる (`EstimateSession.structure`)。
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

    /// 表示名 (flag メッセージ・GetSession の building.structure_label)
    pub fn label(self) -> &'static str {
        match self {
            Self::Steel => "鉄骨造",
            Self::Rc => "RC造",
            Self::Wood => "木造",
        }
    }

    /// JSON / MCP スキーマの名前 (serde の lowercase と同じ)
    pub fn json_name(self) -> &'static str {
        match self {
            Self::Steel => "steel",
            Self::Rc => "rc",
            Self::Wood => "wood",
        }
    }

    /// 契約 (`ArchitectModel.project.structure`、自由記述) から解決する: serde 名 (steel / rc / wood) か、
    /// 案件名と同じ推定 (「木造」「RC」「S造」…)。空・不明は Steel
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

/// 必須工事種別 1 件 — 表示名と、既存カテゴリ名に対する同定キーワード。
pub struct RequiredCategory {
    /// flag メッセージに出す標準名
    pub name: &'static str,
    /// 既存カテゴリ名がこのいずれかを含めば「計上済み」と見なす
    pub keywords: &'static [&'static str],
    /// **同じ category 名が**この語を含むなら計上済みと見なさない (別工種の同名を弾く)。
    ///
    /// B-9 (2026-09-05 実機検証): 「外壁工事」の keywords から `外装` を外したら、
    /// 「金属・外装工事」に外壁 628㎡ を計上済みの案件で「外壁工事が未計上」と誤検知した。
    /// 逆に `外装` を残すと「内外装工事」(内装のみ) で黙る。**黙る誤りと鳴りすぎる誤りは
    /// 同じ軸の両端**で、除外語が両方を同時に解く ([`ChecklistItem::exclude`] と同型)。
    ///
    /// ⚠ 判定は **category 名の全体**に対して行われ、keywords 全部に一律で効く。
    /// 「`外装仕上` は内装ではないが `内外装仕上` は内装である」のような **keyword ごとの否定は
    /// 書けない** — `内装仕上工事` の `仕上` が `外部仕上工事` を充足させる問題 (実在する対の見出し)
    /// はこの形では解けず、keywords 側を錨のある語に直す必要がある。
    pub exclude: &'static [&'static str],
}

/// 構造によらず必要な工事種別。
///
/// **「どの建物でも普通は要る」ものに限定**する。空調換気 (倉庫等は無しもある)・昇降機・外構のような
/// スコープ依存の種別はここに入れず、用途別プリセット ([`use_preset`]) で「問う」— 誤検出が続くと
/// info flag 全体が読み飛ばされ、本当の欠落が埋もれるため。
///
/// **B-4 (2026-09-04 答え合わせ #1、架空鉄工所)** で 4 種を足した: 実務の内訳書では独立した工種として
/// 立つのに GFP の明細から丸ごと落ちていたもの — 防水・シーリング (-26 万) / 左官 (-66 万) /
/// 塗装 (表し鉄骨の OP 上塗り -212 万) / 硝子 (建具と分離 -72 万。「鋼製建具はあるが硝子が無い」を
/// 検知するため)。防水はそれまで RC 固有だったが、シーリングは屋根形式によらず要るので共通に。
/// 設計・申請費 (-230 万) は工種ではなく諸経費の 1 行で載ることが多いので、全用途プリセット
/// ([`use_preset`]、明細行の粒度) の側に置いた。
///
/// キーワードは **category 名の部分一致**なので、別工種の名前に含まれる語は付けない
/// (「外装」は「内外装工事」に、「天井」は「天井クレーン設備工事」に当たって欠落が黙る)。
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
        // 「天井」「ボード」の単独語は 天井クレーン / 鉛ボード で黙るので付けない (レビュー指摘)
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

/// 構造種別ごとの追加必須工事種別。
fn structure_required(structure: StructureType) -> &'static [RequiredCategory] {
    const STEEL: &[RequiredCategory] = &[
        RequiredCategory {
            name: "鉄骨工事",
            keywords: &["鉄骨"],
            exclude: &[],
        },
        // 基礎・土間の配筋/型枠は鉄骨造でも必ず出る (S造でも基礎は RC)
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
                // 「金属・外装工事」に外壁を計上する実案件があるので「外装」も見る。
                // ただし「内外装工事」(内装のみ) では黙らないよう exclude で弾く (B-9)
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
    // 防水は B-4 で共通 (防水・シーリング工事) へ移した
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

/// 構造種別に対する必須工事種別の一覧 (共通 + 構造固有)。
pub fn required_categories(
    structure: StructureType,
) -> impl Iterator<Item = &'static RequiredCategory> {
    COMMON_REQUIRED.iter().chain(structure_required(structure))
}

/// **B8: 標準工事種別チェックリストとの突合。** 明細に存在するカテゴリ名の集合と
/// 必須表の差集合を取り、欠けている種別ごとに info flag を 1 件返す。
///
/// 同定は **カテゴリ名のみ** に対する部分一致で行う (明細行の name まで見ると
/// 「鉄筋型枠足場」= 直接仮設工事の 1 行 が 鉄筋工事/型枠工事 を計上済みと誤認し、
/// 欠落が黙って消える — 検出したい当のものを潰す)。別工種の同名は
/// [`RequiredCategory::exclude`] で弾く (B-9)。
///
/// severity は Info 固定。単価DB の生成対象外という構造的な事情であり、
/// 「計算が壊れている」warn/critical とは性質が違う (ただし積算士は 1 件ずつ
/// 計上 or 対象外の裁定を残すこと — MCP の tool 説明で誘導している)。
/// 住宅の硝子は建具への包含を確認する (B-15)。建具があるだけで充足とは扱わない。
pub fn missing_category_flags<'a>(
    categories: impl Iterator<Item = &'a str>,
    structure: StructureType,
    use_type: BuildingUse,
) -> Vec<CrossCheckFlag> {
    let present: Vec<&str> = categories.collect();
    if present.is_empty() {
        return Vec::new(); // 明細ゼロ (空案件・抽出前) は判定しない
    }
    required_categories(structure)
        .filter(|req| {
            // 同じ category 名が keywords に当たり、かつ exclude に当たらないこと (B-9)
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

// ──────────────────────────────────────────────────────────────────────────
// B-4: 用途別プリセット (2026-09-04 答え合わせ #1)
//
// `category_checklist` が工事種別 (section) の粒度で「丸ごと無い」を見るのに対し、こちらは
// **明細行**の粒度で「その用途なら必ず問う」項目を見る。架空鉄工所 (工場) では 2.8t ホイスト
// クレーン 545 万円が、平面図とクレーン梁図に実体があるのに「範囲表に無い＝別途」で落ちた。
// 工種として立たない (重量物設備は電気・鉄骨の中に埋まる) ので category_checklist では捕まらない。
// ──────────────────────────────────────────────────────────────────────────

/// 「必ず問う」明細の 1 項目 — 用途別プリセット ([`use_preset`], B-4) と付帯・役物テンプレート
/// ([`ANCILLARY_TEMPLATES`], B-2) で共用する。
///
/// category か name のどちらかがキーワードを含めば「問うた」と見なす — 動力設備は電気設備工事の
/// 1 行、ホイストクレーンは重量物設備の 1 行、というように工種の中に埋まるものが多いため。
/// キーワードは**別の実在する行名に含まれない語**にする (アスファルト防水 ≠ 外構、吹付タイル ≠ 断熱、
/// 仮設トイレ ≠ 住宅設備、ファンコイル ≠ 換気 …)。誤充足 = 黙る = 答え合わせ #1 で −50% を作った当の
/// 型なので、余計に問う側の誤りより重い。
pub struct ChecklistItem {
    /// flag メッセージに出す名前
    pub name: &'static str,
    /// category / name のいずれかがこのどれかを含めば計上済み
    pub keywords: &'static [&'static str],
    /// **同じ行が**この語を含むなら計上済みと見なさない (別工種の同名行を弾く)。
    /// キーワードを削ると本命を拾えず、残すと別工種で黙る — という板挟みの穴埋め:
    /// 「胴縁」は鉄骨の最大項目なので keywords から外せないが、内装の「木胴縁」で黙ってはいけない。
    pub exclude: &'static [&'static str],
    /// どこを見れば実体が分かるか (flag メッセージに出す。B-5「図面の実体 ↔ 明細」の手掛かり)
    pub hint: &'static str,
}

/// 明細行 (category, name) の集合に対し、この項目が「計上済み」か。
/// 判定は**行単位**: 同じ行が keywords に当たり、かつ [`ChecklistItem::exclude`] に当たらないこと。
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
        // B-11 (青葉様邸): 人見積の工種名「設計申請」、中黒で切れた行名「設計・申請・納付金」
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

/// 用途ごとの「必ず問う」明細。**問うだけ** (info) — 含む / 別途は人が裁定する。
/// 設計・申請費は全用途に入る (工種としてではなく諸経費の 1 行で載ることが多いので、この粒度で問う)。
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
    // 用途が読めない案件もここ — 「どの建物でも問う価値がある」3 つに絞る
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

/// **B-4: 用途別プリセットとの突合。** 明細行 (category, name) の集合に対し、用途の「必ず問う」項目で
/// どの行にも掛からないものを info flag で 1 件ずつ名指しする。明細ゼロなら判定しない
/// ([`missing_category_flags`] と同じ。空案件で flag が埋まるのを避ける)。
///
/// `inferred` = 用途が案件名からの推定なら、メッセージ末尾で `UpdateSession` での訂正を促す
/// (推定が外れたまま「店舗の看板」を工場に問い続けない)。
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

// ──────────────────────────────────────────────────────────────────────────
// B-2: 付帯・役物の展開テンプレート (2026-09-04 答え合わせ #1)
//
// 「本体は計上したが付帯を丸ごと落とす」型。架空鉄工所では鉄骨 2,613 万のうち**付帯が 1,540 万
// (59%)** で、GFP は本体しか見ていなかった。単価DB の付帯係数 (`ancillary_rate`) は
// 「鉄骨 本体付帯 = 主材費 × 50%」という**金額の当たり**を 1 行で付けるだけで、何が抜けているかは
// 言えない。ここは**内訳を名指し**する (積算士が 1 件ずつ図面で確かめて置き換えられるように)。
//
// `use_preset` (用途 → 明細) と違い、**本体行の存在が軸**。本体を計上していない工種は問わない
// (木造案件に鉄骨の付帯を問わない)。flag は **1 テンプレート = 1 件**にまとめる — 付帯は 1 工種
// あたり 5〜7 項目あり、1 項目 1 flag にすると info が 25 件に膨れて読み飛ばされるため
// (`COMMON_REQUIRED` の doc コメントと同じ懸念)。
// ──────────────────────────────────────────────────────────────────────────

/// 本体を計上したら必ず問う付帯・役物のテンプレート (B-2)。
pub struct AncillaryTemplate {
    /// この構造のときだけ展開する (None = 構造によらない)。鉄骨の付帯を木造・RC に問わない
    pub structure: Option<StructureType>,
    /// 本体行の検知キーワード — **category のみ**に当てる。
    /// name まで見ると「鉄骨足場」(仮設工事の 1 行) で鉄骨のテンプレートが起動し、逆に語を絞ると
    /// 「躯体工事 / H形鋼」のような書き方で起動しない。`missing_category_flags` が同じ理由で
    /// category のみに絞っているのと同じ規律で、構造の gate と組み合わせて両方を防ぐ。
    pub trigger: &'static [&'static str],
    /// flag メッセージに出す本体の呼び名
    pub label: &'static str,
    /// 実案件でどれだけ効くか (flag の末尾に出して優先度の判断材料にする)
    pub weight_note: &'static str,
    /// 付帯・役物
    pub items: &'static [ChecklistItem],
    /// 構造を限定する付帯・役物 (B-12)。テンプレートは構造によらず起動するが、項目だけは
    /// 特定の構造でしか要らないもの (仮設の躯体足場は S / RC のみ、木造の建方は外部足場で足りる)
    pub gated: &'static [GatedItem],
}

/// 構造を限定した付帯・役物 (B-12、答え合わせ #2 = 青葉様邸)。木造住宅に鉄骨建方の足場を問うていた。
/// `ChecklistItem` は用途プリセット・工種チェックとも共有するので、構造の欄はこちらにだけ持たせる。
pub struct GatedItem {
    /// この構造のどれかのときだけ問う
    pub structures: &'static [StructureType],
    pub item: ChecklistItem,
}

/// 付帯・役物テンプレート。実績は答え合わせ #1 (架空鉄工所工場新築工事、鉄骨造 364㎡ 平屋) の
/// 御見積書 §8 から。金額は「その規模ならこの桁」を示す目安で、単価そのものは B-1 (実勢単価 DB) の担当。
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
                // 内装の木胴縁・胴縁下地は外壁胴縁ではない (「胴縁」は鉄骨の最大項目なので外せない)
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
                // 建替えの「母屋解体」、木造の「母屋・垂木」は鉄骨の二次部材ではない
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
                // 屋上点検タラップ (金属工事) と仮設の安全対策費は建方の仮設金物ではない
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
                // 「開口補強筋」は鉄筋工事の行 (基礎・腰壁の配筋) で、鉄骨の開口下地ではない
                exclude: &["開口補強筋", "補強筋"],
                hint: "大型開口 (シャッター) の鉄骨下地。建具表の開口寸法から (架空鉄工所 5000×5000 で 31 万)",
            },
            ChecklistItem {
                name: "柱脚天端 無収縮モルタル",
                keywords: &["無収縮", "グラウト"],
                // 地業の薬液注入グラウトは柱脚天端の無収縮モルタルではない
                exclude: &["薬液注入", "注入グラウト"],
                // B-12: 構造によらないコンクリートのテンプレートにあったため木造住宅でも問うていた
                hint: "柱脚の天端均し。ベースプレート下に必ず出る",
            },
        ],
        gated: &[],
    },
    AncillaryTemplate {
        // category のみ。「防水工事 / 屋根アスファルト防水」「塗装工事 / 屋根塗装」では起動しない。
        // 陸屋根・瓦でも起動しうるので、メッセージは「折板屋根なら」と条件を添える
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
                // 「見切」「エプロン」「水止」は内装見切縁・外構エプロン・土工の水止めに当たるので、
                // 折板固有の「面戸」1 語に絞る (3 種が別行なのは hint で言えば足りる)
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
                // 「ドレン」単体は空調の冷媒・ドレン配管に当たるので屋根側の語に絞る
                keywords: &["樋", "とい", "ルーフドレン", "自在ドレン", "落し口"],
                exclude: &[],
                hint: "軒樋・竪樋・自在ドレン。いずれも金具共の単価 (架空鉄工所 軒樋 @8,930/m・竪樋 @6,040/m・ドレン 5 箇所)",
            },
        ],
        gated: &[],
    },
    AncillaryTemplate {
        // category のみ。「外構工事 / コンクリートブロック塀」「外構工事 / コンクリート平板敷」では
        // 起動しない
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
                // 「ポンプ」単体は給排水の給水/排水/消火ポンプ・ヒートポンプに当たる。給排水衛生設備工事は
                // 必須工種なのでほぼ全案件に現れ、この項目が常に黙っていた (レビュー指摘)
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
            // 木造は基礎が低く、建方は外部足場で足りる (青葉様邸の人見積にも行が無い)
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

/// **B-2: 付帯・役物テンプレートとの突合。** 明細行 (category, name) に本体があるテンプレートだけを
/// 展開し、未計上の付帯を **1 テンプレート = 1 件**の info flag にまとめる。
///
/// 本体を計上していない工種は問わない (木造案件に鉄骨の付帯を問わない) — `category_checklist` が
/// 「工種が丸ごと無い」を担当し、こちらは「本体はあるが付帯が無い」を担当する。
///
/// `structure` は明示 or 案件名からの推定 (`EstimateSession::resolved_structure`)。構造固有の
/// テンプレート (鉄骨) はこれで gate する。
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
            // 1 行 1 項目にする — 7 項目 × hint を「 / 」で繋ぐと括弧が三重に入れ子になって読めない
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

// ──────────────────────────────────────────────────────────────────────────
// B-1: 実勢単価レンジ (2026-09-04 答え合わせ #1)
//
// 数量が合っているのに金額が半分になった最大の要因。実績との倍率は 照明 4.1× /
// ベースパック 3.0× / 埋戻し 2.1× と系統的に安く、一方で折板屋根は 0.7× (GFP が高い —
// 役物を本体単価に込みにしたため) と**両方向に外れる**。
//
// ⚠ 出典は **1 案件**(国内地方都市 / 鉄骨造 平屋 約360㎡ 工場の参考見積事例)。
// これを「正しい単価」として狭いレンジで縛ると、地域・時期・規模の違う案件で誤検出が出て
// warn 全体が読み飛ばされる。**目的は「単価を当てる」ではなく「単価が外れていることに気づく」**で、
// 坪単価レンジ (`tsubo_rate_flag`) と同じ思想 — 実績の 0.6〜1.8 倍という広い幅で桁を守る。
// 2 案件目 (青葉様邸) が入ったら絞る。
// ──────────────────────────────────────────────────────────────────────────

/// 単価の適用範囲 — 同じ工種でも「本体のみ」と「役物・付帯込み」で倍近く違う。
/// 答え合わせ #1 の折板屋根 0.7× は、GFP が役物を本体単価に込みにしたことが原因だった。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceScope {
    /// 本体のみ (役物・付帯は別行。B-2 の `ancillary` が別行を促す)
    BodyOnly,
    /// 役物・付帯・金具を込みにした単価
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

/// 実勢単価の 1 行 (B-1)。
pub struct MarketPrice {
    /// 明細の name / spec がこのどれかを含めば該当 (category は見ない — 単価は行の中身で決まる)
    pub keywords: &'static [&'static str],
    /// 同じ行がこれを含むなら該当させない ([`ChecklistItem::exclude`] と同じ穴埋め)
    pub exclude: &'static [&'static str],
    pub label: &'static str,
    /// 単位。明細の単位がこれと違えば判定しない (㎡ と m³ を突き合わせない)
    pub unit: &'static str,
    /// 実績単価 (円)
    pub actual: i64,
    pub scope: PriceScope,
    /// この用途の案件でだけ照合する (None = 用途によらない)。工場の高天井照明のように、
    /// 同じ「照明器具」でも用途で単価の桁が変わる項目に使う
    pub use_type: Option<BuildingUse>,
    /// **出典案件での数量**。単価は規模で動く (施工図原寸費・検査費・回送費は小ロットほど薄く
    /// 割れない) ので、明細の数量がこれと桁で違うときは flag に「出典は N」と添えて人に渡す。
    ///
    /// 当初は「小ロットなら上限を 2.5 倍に緩める」補正を入れていたが、**閾値をすべて出典数量の
    /// 約 2 倍に置いていたため、既に小ロット価格である `actual` にさらに割増を掛ける二重計上**に
    /// なっていた (レビュー指摘)。1 案件しか無いという前提には、規模を告げて人に判断させる方が忠実。
    /// None = 規模の影響が小さい項目
    pub lot_ref: Option<f64>,
}

/// レンジの下限・上限の倍率。**桁を守るための広い幅**で、相場の精密判定ではない。
const PRICE_RANGE_LOW: f64 = 0.6;
const PRICE_RANGE_HIGH: f64 = 1.8;
/// 明細の数量が出典の何倍から「規模が違う」と告げるか (下は逆数)
const LOT_SCALE_FACTOR: f64 = 2.0;

/// 実勢単価の出典 (flag に必ず添える — 1 案件のデータであることを隠さない)
const MARKET_PRICE_SOURCE: &str =
    "国内地方都市 / 鉄骨造 平屋 約360㎡ 工場の参考見積事例 (1案件ベース)";

/// 実勢単価表 (答え合わせ #1 §8)。keywords は **name / spec** に当てる。
pub const MARKET_PRICES: &[MarketPrice] = &[
    // ── 鉄骨 ──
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
        // 付帯 (胴縁・柱脚・ガーダー・検査費 …) は**含まない**。答え合わせ #1 の鉄骨 2,613 万のうち
        // 付帯が 1,540 万で、本体 1,073 万 ÷ 27.2t = 394,485 ≒ この単価 (レビューの算術指摘)。
        // WithAccessories と書くと「付帯を本体単価に込みにしてよい」と読めて B-2 と真逆になる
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
    // ── 屋根・板金 ──
    MarketPrice {
        keywords: &["折板", "折版", "角馳"],
        // 役物と、断熱付き二重折板 (12,000〜16,000/㎡ 級) は本体単価と別物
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
    // ── 鉄筋・コンクリート ──
    MarketPrice {
        keywords: &["鉄筋加工", "加工組立"],
        // kg の単価空間には鉄筋 (59/kg) と鉄骨系 (胴縁 528 / ガーダー 583) が同居し 10 倍違う。
        // 裸の「加工組立」は工種を特定しないので鉄骨系の語を弾く (#94 の誤充足と同型で向きが反転)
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
    // ── 土工 ──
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
        // 場内運搬 (@800/m³ 級) は場外処分ではない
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
    // ── 仮設 ──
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
        // GFP の単価DB は内部足場を工法別 (脚立 @230 / ローリング @680) に分解して全案件で生成する。
        // 実勢 1,800 は枠組足場 1 行の集計値なので、集計単位が違うものを 1 行ずつ突き合わせない
        // (全セッションが起動直後から warn を 2 行抱えることになっていた。レビュー指摘)
        exclude: &["脚立", "ローリング", "移動式"],
        label: "内部足場 (枠組)",
        unit: "㎡",
        actual: 1_800,
        scope: PriceScope::BodyOnly,
        use_type: None,
        lot_ref: Some(666.0),
    },
    // ── 電気・設備 ──
    MarketPrice {
        // 工場の照明は高天井用で、一般 LED ベースライトとは桁が違う。GFP の単価DB が生成する
        // 行名は素の「照明器具」(@35,000/台) なので、**用途を工場に限って**それも拾う
        // — さもないと答え合わせ #1 の最大の乖離 (4.1 倍) が初期積算では素通りする (レビュー指摘)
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
    // ── 塗装 ──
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

/// 単位の表記ゆれを畳む。**この crate 自身が両方の表記を使っている** (単価DB の電動重量シャッターは
/// 「か所」、実勢表のベースパック・圧接は「箇所」) ので、正規化しないと「ベースパック 10 か所」で
/// 検出が黙る (レビュー指摘)。検出が入力の書き方に依存するのは、表の並び順に依存させないのと同じ
/// 理由で避ける。
fn normalize_unit(unit: &str) -> &str {
    match unit.trim() {
        "か所" | "ヶ所" | "ケ所" | "カ所" | "箇所" | "個所" => "箇所",
        "m2" | "M2" | "m^2" | "㎡" => "㎡",
        "m3" | "M3" | "m^3" | "m³" => "m³",
        other => other,
    }
}

/// 明細行 1 行に対応する実勢単価を探す (name / spec のキーワード + 単位の一致 + 用途)。
///
/// 複数の表が当たるときは **name の先頭により近い方**を採る。「埋戻し 根伐り土」は
/// 「埋戻」(位置 0) が「根伐」(位置 4) に勝ち、埋戻しの単価と比べられる — 表の並び順に
/// 依存させない (並べ替えで判定が変わるのは脆い)。spec 側の一致は name より後ろ扱い。
/// **位置が同じ場合だけ表順**で決まる (現行の表に接頭辞関係のキーワードは無い)。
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

/// **B-1: 実勢単価レンジとの突合。** 明細の単価が実績の 0.6〜1.8 倍を外れた行を
/// **1 件の warn** にまとめる。
///
/// 1 行 1 flag にしないのは、初期積算の単価DB 由来の行が軒並み外れると flag が明細と同じ長さに
/// なり、critical が埋もれるため (`confidence_flags` と同じ判断)。
///
/// 単位が一致しない行は判定しない (㎡ の単価を m³ の実績と比べない。表記ゆれは
/// [`normalize_unit`] で畳む)。数量・単価が 0 以下の行も対象外 (placeholder の仮置き)。
/// `use_type` は用途固有の表 (工場の高天井照明) を gate する。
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
        // 規模の注記 — 単価は数量で動く (施工図原寸費・検査費・回送費は小ロットほど薄く割れない)。
        // 出典の数量と桁で違うときだけ添える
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
            // 高い側は「役物を本体単価に込みにした」ことが多い (折板 0.7× の逆パターン)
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

/// **I3: 確度の可視化。** 納品前に確定が要る明細 (confidence != confirmed) の
/// 件数・金額比率を 1 件の flag にまとめる。
///
/// - placeholder が 1 行でもある → Warn (仮置きのまま納品する事故を防ぐ)
/// - それ以外で未確定がある → Info (総額の何割が推定かを示す)
///
/// 行ごとに flag を立てないのは、初期状態では全行が推定 (単価DB 生成) で
/// flag が明細と同じ長さになり、critical/warn が埋もれるため。詳細は CSV 末尾の
/// 要確定リスト (`session_to_csv`) が担う。
pub fn confidence_flags(
    total_count: usize,
    pending_count: usize,
    placeholder_count: usize,
    pending_amount: i64,
    total_amount: i64,
) -> Vec<CrossCheckFlag> {
    if pending_count == 0 {
        return Vec::new(); // 全行 confirmed = 要確定なし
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

/// **I4: 資料カバレッジの警告。** 積算の土台になった資料の点数と主図面の分野から、
/// 「この積算がどれだけ図面に支えられているか」を可視化する。
///
/// - 資料 1 点のみ → Info (躯体・仕上げは原単位推定にならざるを得ない)
/// - 主図面が意匠図でない → Warn (床面積・外形の信頼度が低い)
///
/// `primary_discipline` は `cad_core::drawing::classify_discipline` の判定値
/// (意匠 / 構造 / 電気 / 機械設備 / 外構)。判別不能 (None) なら分野の flag は立てない。
pub fn document_coverage_flags(
    document_count: usize,
    item_count: usize,
    primary_discipline: Option<&str>,
) -> Vec<CrossCheckFlag> {
    let mut flags = Vec::new();
    if document_count == 0 {
        // 明細がまだ無い空案件は意図的な状態なので黙る。
        // 一方「明細はあるのに資料が 1 点も無い」は数量の裏づけを失った状態で、
        // 資料が薄いほど警告が消えるという逆転を防ぐためここで捕まえる
        // (remove_document は明細を触らないので、最後の 1 枚を消すと到達する)。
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
        return; // 建築面積 未入力(0) は判定不能
    }
    let stories = model.project.stories.max(1) as f64;

    // 建築面積 > 延床 は矛盾 (延床は各階建築面積の総和なので下回れない)
    if building > floor * 1.01 {
        flags.push(CrossCheckFlag {
            check: "area_consistency".to_string(),
            severity: FlagSeverity::Critical,
            message: format!("建築面積 {building:.1}㎡ が延床 {floor:.1}㎡ を超過。矛盾"),
            field: Some("geometry.building_area_m2".to_string()),
            suggest_confidence: None,
        });
    }
    // 延床 > 建築面積 × 階数 は矛盾 (各階は建築面積以下)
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

/// ④ 工事区分の対象外混入 — notes/open_questions の計上外指定を注意喚起 (spec §5)。
/// 工種名マッチによる実混入検出は工種構造化後 (MVP は注意フラグに留める)。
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
    //! 決定論クロスチェックの単体テスト (spec §5)。
    //! 各 check_* を直接呼び、境界値 (on/off point) を挟んで振る舞いを特定する。
    //! 同じ骨格×違う数値のグループは rstest の表 (#[case]) で畳む。
    use super::*;
    use rstest::rstest;

    /// SAMPLE 相当の健全な工場モデル (延床1391.69㎡・外周158m・平屋)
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

    // ── A. check_geometry_deviation (判定 |dev| > 0.10) ──
    // 幾何導出に対する実測の倍率 → フラグ有無。±10% ちょうどは浮動小数点誤差で
    // flaky になるため on point は挟まず 9.5/10.5 で境界を特定する。
    #[rstest]
    #[case(1.095, false)] // +9.5% → 境界内
    #[case(1.105, true)] // +10.5% → 境界外
    #[case(0.89, true)] // -11% → 絶対値で判定 (負方向も警告)
    fn 乖離の検出(#[case] mult: f64, #[case] expect_flag: bool) {
        let mut m = model();
        let derived = calculate_quantities(&m.to_building_profile()).steel_tonnage;
        m.measured.steel_tonnage_t = Some(meas(derived * mult));
        let mut flags = vec![];
        check_geometry_deviation(&m, &mut flags);
        assert_eq!(!flags.is_empty(), expect_flag);
    }

    // ── B. tsubo_rate_flag core (坪単価レンジ判定。ArchitectModel と積算セッション再チェックで共用) ──
    // 100㎡ = 30.25坪、Commercial のレンジは (¥500,000〜¥1,500,000)/坪。
    #[rstest]
    #[case(30_000_000, false)] // ~99万/坪 → レンジ内 → flag 無し
    #[case(17_000, true)] // 極端に低 → flag
    #[case(60_000_000, true)] // ~198万/坪 (>150万) → flag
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
        m.measured.steel_tonnage_t = Some(meas(derived * 1.105)); // +10.5%
        let mut flags = vec![];
        check_geometry_deviation(&m, &mut flags);
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].severity, FlagSeverity::Warn);
        assert_eq!(flags[0].suggest_confidence, Some(Confidence::Low));
        assert_eq!(flags[0].field.as_deref(), Some("measured.steel_tonnage_t"));
    }

    #[test]
    fn 実測がなければ乖離チェックはフラグを出さない() {
        let m = model(); // measured 全て None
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

    // ── B. check_tsubo_rate (用途別レンジ + severity閾値) ──
    // 坪単価 (円/坪) → 検出される severity。工場レンジは lo=¥300,000 / hi=¥1,200,000
    // (tsubo_rate_range)。判定: レンジ外で Warn、hi×2 超 / lo÷2 未満で Critical。
    // rate→total→rate の往復丸めは check 側の round が吸収するため境界ちょうども安全。
    #[rstest]
    #[case(750_000, None)] // レンジ中央 (lo+hi)/2 → 正常
    #[case(1_200_000, None)] // hi ちょうど → レンジ内 (on point)
    #[case(1_440_000, Some(FlagSeverity::Warn))] // hi×1.2 → レンジ外
    #[case(2_400_000, Some(FlagSeverity::Warn))] // hi×2 ちょうど → まだ Warn (on point)
    #[case(3_000_000, Some(FlagSeverity::Critical))] // hi×2.5 → 計算崩れ疑い
    #[case(300_000, None)] // lo ちょうど → レンジ内 (on point)
    #[case(240_000, Some(FlagSeverity::Warn))] // lo×0.8 → レンジ外
    #[case(120_000, Some(FlagSeverity::Critical))] // lo×0.4 (lo÷2未満) → 計算崩れ疑い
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

    // ── C. check_area_consistency ──
    // (延床, 建築面積, 階数) → 検出される severity。未入力/整合/矛盾を1表で挟む。
    #[rstest]
    #[case(1391.69, 0.0, 1, None)] // 建築面積 未入力(0) → 判定不能
    #[case(1000.0, 1000.0, 1, None)] // 平屋で建築≈延床 → 整合
    #[case(1000.0, 1200.0, 1, Some(FlagSeverity::Critical))] // 建築>延床 → 矛盾
    #[case(3000.0, 1000.0, 1, Some(FlagSeverity::Warn))] // 延床>建築×階数 → 矛盾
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

    // ── D. check_work_division ──
    // (notes, open_questions) → フラグ数。マーカー = 計上外/別途/工事区分。
    // 検出フラグは全て Info (実混入検出は工種構造化後、MVP は注意喚起に留める)。
    #[rstest]
    #[case(&["普通のメモ"], &["容量確認"], 0)] // マーカーなし
    #[case(&["工事区分Cは計上外"], &[], 1)] // notes で検出
    #[case(&["外構は別途"], &["解体工事は計上外"], 2)] // 両ソースから各1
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

    // ── E. 標準工事種別チェックリスト (B8) / 資料カバレッジ (I4) ──
    // 「行が無いものは検査されない」盲点への外部参照系。純関数なので入力は
    // カテゴリ名の集合 / 資料点数 + 分野だけ。

    #[rstest]
    #[case("鉄骨造 テスト工場", StructureType::Steel)]
    #[case("S造 倉庫", StructureType::Steel)]
    #[case("RC造 共同住宅", StructureType::Rc)]
    #[case("鉄筋コンクリート造 事務所", StructureType::Rc)]
    #[case("木造 2階建 住宅", StructureType::Wood)]
    #[case("架空製作所第1工場新築工事", StructureType::Steel)] // 判別不能 → 既定 S
    fn 構造種別の推定(#[case] name: &str, #[case] expected: StructureType) {
        assert_eq!(StructureType::infer(name), expected);
    }

    /// 単価DB の初期生成カテゴリ (鉄骨造) に対し、dogfood で丸ごと欠けていた
    /// 6 種 (鉄筋/型枠/屋根/土工/建具/諸経費) が info flag として名指しされる。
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
            // B-4 (答え合わせ #1) で足した 4 種 (設計・申請費は use_preset 側)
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

    /// 明細ゼロ (空案件・抽出前) は判定しない — 全種別が flag で埋まるのを避ける。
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

    /// 構造固有の分岐 — 木造に鉄骨工事は要求しない。
    #[test]
    fn 構造ごとに必須種別が変わる() {
        let names = |st| required_categories(st).map(|r| r.name).collect::<Vec<_>>();
        assert!(names(StructureType::Steel).contains(&"鉄骨工事"));
        assert!(!names(StructureType::Wood).contains(&"鉄骨工事"));
        assert!(names(StructureType::Wood).contains(&"木工事"));
        // 防水は B-4 で共通へ (RC だけでなく S 造でもシーリングは要る)
        for st in StructureType::ALL {
            assert!(names(st).contains(&"防水・シーリング工事"), "{st:?}");
        }
    }

    // ── B-4: 用途の推定・用途別プリセット (2026-09-04 答え合わせ #1) ──

    #[rstest]
    #[case("架空鉄工所工場新築工事", BuildingUse::Factory)]
    #[case("架空精機工場棟増築", BuildingUse::Factory)]
    #[case("○○物流センター倉庫新築", BuildingUse::Warehouse)]
    #[case("青葉様邸新築工事", BuildingUse::Residence)]
    #[case("みどり整形外科新築工事", BuildingUse::Medical)]
    #[case("さくらドラッグニュータウン店新築工事", BuildingUse::Retail)]
    #[case("△△事務所ビル新築", BuildingUse::Office)]
    #[case("サンプル商業施設SC-01", BuildingUse::Commercial)] // 読めない → 既定 (UpdateSession で直す)
    #[case("○○銀行△△支店新築工事", BuildingUse::Commercial)] // 支店は店舗ではない
    #[case("○○スマートオフィス新築", BuildingUse::Office)] // スマート ≠ マート
    #[case("○○店舗兼事務所", BuildingUse::Retail)]
    fn 用途の推定(#[case] name: &str, #[case] expected: BuildingUse) {
        assert_eq!(BuildingUse::infer(name), expected);
    }

    /// variant を足したら表示名・プリセット・ALL を揃える (漏れをここで捕まえる)。
    #[test]
    fn 全用途に表示名とプリセットがある() {
        for u in BuildingUse::ALL {
            assert!(!u.label().is_empty());
            assert!(!use_preset(u).is_empty(), "{u:?} のプリセットが空");
            // JSON は lowercase の英語名 (MCP スキーマと sessions.json で同じ語彙)。json_name と一致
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

    /// 工場は クレーン / 動力 / 高天井照明 / 換気 / シャッター を必ず問う (架空鉄工所で落ちた順)。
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

    /// 明細行の category か name のどちらかで「問うた」と見なす (工種の中の 1 行として計上される
    /// ものが多い)。大文字小文字は区別しない。
    #[test]
    fn プリセットは行名でも工種名でも充足する() {
        let rows = [
            ("重量物設備工事", "2.8t ホイストクレーン 据付共"), // name で充足
            ("動力設備", "動力盤"),                             // category で充足
            ("電気設備工事", "高天井用 LED 器具"),
            ("機械設備工事", "有圧換気扇"),
            ("金属製建具工事", "電動重量シャッター"),
            ("諸経費", "確認申請費"), // 工種ではなく諸経費の 1 行で載る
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

    /// **B-11 (答え合わせ #2、青葉様邸)**: 中黒で語が切れた行名でも設計・申請費は充足する。
    /// 「設計・申請・納付金」を計上済みなのに未計上と出ていた (試験・写真費と同じ型)。
    /// 人見積の工種名「設計申請」でも充足すること。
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
        // 名前の表示どおりに AddItem しても消える
        assert!(!asks_design(&[("諸経費", PRESET_DESIGN_FEES.name)]));
    }

    /// 明示された用途なら訂正の誘導は出ない。明細ゼロなら判定しない。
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

    /// キーワードの部分一致で**黙ってしまう**誤りを防ぐ (レビュー指摘の実在行名で固定):
    /// 亜鉛メッキ ≠ 鉛板、ケーブルラック ≠ パレットラック、非常階段 ≠ 消防、門型 ≠ 門扉、
    /// アスファルト防水 ≠ 外構、吹付タイル ≠ 断熱、仮設トイレ ≠ 住宅設備、フォークリフト ≠ 荷役、
    /// ファンコイル ≠ 換気、窓シャッター ≠ 重量シャッター、設計変更 ≠ 設計料。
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

    // ── B-2: 付帯・役物の展開テンプレート (2026-09-04 答え合わせ #1) ──

    /// 鉄骨本体を計上したら付帯を問う。未計上分は 1 件の flag にまとまり、見る場所と実績の重みが付く。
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
        // B-3: 胴縁は暫定原単位と、その分母 (外壁面積) を添える
        assert!(
            steel.message.contains("16.7 kg/㎡") && steel.message.contains("717.5㎡"),
            "{}",
            steel.message
        );
        // 単価DB の付帯係数と役割が違うことを明示する
        assert!(steel.message.contains("主材費×50%"), "{}", steel.message);
        assert!(
            steel.message.contains("59%"),
            "実績の重み: {}",
            steel.message
        );
        // 1 行 1 項目 (8 項目 × hint を「 / 」で繋ぐと括弧が三重になって読めない)
        assert_eq!(
            steel.message.matches("\n・").count(),
            8,
            "{}",
            steel.message
        );
    }

    /// 本体が無い工種は問わない。構造でも gate する (木造・RC に鉄骨の付帯を問わない)。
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

        // trigger は category のみ: 「直接仮設工事 / 鉄骨足場」で鉄骨のテンプレートは起動しない
        let scaffold = [("直接仮設工事", "鉄骨足場")];
        assert!(
            !ancillary_flags(scaffold.iter().copied(), StructureType::Steel)
                .iter()
                .any(|f| f.message.starts_with("鉄骨本体"))
        );
        // 逆に category に「鉄骨」が出ない書き方でも、S 造なら躯体で拾う
        let frame = [("躯体工事", "H形鋼 SN400B")];
        assert!(
            ancillary_flags(frame.iter().copied(), StructureType::Steel)
                .iter()
                .any(|f| f.message.starts_with("鉄骨本体"))
        );
        // 同じ行でも木造なら構造 gate で問わない
        assert!(
            !ancillary_flags(frame.iter().copied(), StructureType::Wood)
                .iter()
                .any(|f| f.message.starts_with("鉄骨本体"))
        );
    }

    /// 付帯を全部計上したらそのテンプレートは黙る (裁定済みの案件を叱り続けない)。
    /// 表示名そのままで AddItem しても消えること (keywords が自分の name を満たすこと) も見る。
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

        // 全項目が「自分の name で AddItem されたら消える」こと — 表示どおりに計上したのに
        // flag が残り続けるのは、積算士から見ると壊れている (「試験・写真費」が該当していた)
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

    /// **B-12 (答え合わせ #2、青葉様邸)**: 構造の gate はテンプレート単位だけでは足りない。
    /// 構造によらないコンクリート・仮設テンプレートの中に鉄骨専用の項目 (柱脚天端の無収縮モルタル、
    /// 鉄骨建方の躯体足場) があり、木造住宅でも問うていた。柱脚は鉄骨本体へ、躯体足場は S / RC 限定へ。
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
        // RC と S では躯体足場を問う (配筋・型枠 / 鉄骨建方)
        for s in [StructureType::Rc, StructureType::Steel] {
            let temp = msg(s, "仮設");
            assert!(temp.contains("躯体足場"), "{s:?}: {temp}");
        }
        // 無収縮モルタルは鉄骨本体の付帯として問う
        let steel = [("鉄骨工事", "鉄骨 本体")];
        let steel = ancillary_flags(steel.iter().copied(), StructureType::Steel)
            .into_iter()
            .find(|f| f.message.starts_with("鉄骨本体"))
            .expect("鉄骨の付帯 flag")
            .message;
        assert!(steel.contains("無収縮モルタル"), "{steel}");
    }

    /// 屋根・コンクリート・仮設のテンプレート。屋根は役物 5 種、コンクリートは打設・ポンプ・混和剤。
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
        // 柱脚天端の無収縮モルタルは鉄骨本体側 (B-12)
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
        // 鉄骨本体は無いので鉄骨のテンプレートは立たない
        assert!(!flags.iter().any(|f| f.message.starts_with("鉄骨本体")));
    }

    /// **実在する行名で黙らない** (レビュー指摘)。給排水のポンプ・空調のドレン・内装の見切など、
    /// 必須工種として必ず現れる行が別工種の付帯を黙らせていた。誤充足 = 問い漏らしは
    /// 答え合わせ #1 の −50% を作った当の型なので、実在の行名でガードする。
    #[test]
    fn 付帯は実在する別工種の行で黙らない() {
        let rows = [
            ("鉄骨工事", "鉄骨 本体"),
            ("屋根・板金工事", "角馳折板 t0.8"),
            ("コンクリート工事", "基礎コンクリート"),
            ("直接仮設工事", "外部足場 枠組"),
            // ここから下が「黙らせてはいけない」実在行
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
            "ポンプ車",       // 給水/消火/ヒートポンプ で黙らない
            "樋・ドレン",     // 冷媒・ドレン配管 で黙らない
            "面戸",           // アルミ見切縁・エプロン舗装・水止め で黙らない
            "胴縁",           // 木胴縁 下地 で黙らない
            "ブレース",       // 母屋解体 で黙らない
            "開口補強",       // 開口補強筋 で黙らない
            "仮設金物",       // 屋上点検タラップ・安全対策費 で黙らない
            "無収縮モルタル", // 薬液注入 グラウト で黙らない
        ] {
            assert!(all.contains(n), "{n} が黙っている:\n{all}");
        }
    }

    /// 屋根・コンクリートの trigger は category のみなので、別工種の「屋根◯◯」で起動しない。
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

    // ── B-1: 実勢単価レンジ (2026-09-04 答え合わせ #1 §8) ──

    /// テスト用: (name, spec, unit, 数量, 単価) から flag を 1 つ取る (用途は工場)
    fn price_flag(rows: &[(&str, &str, &str, f64, i64)]) -> Option<CrossCheckFlag> {
        unit_price_flags(rows.iter().copied(), BuildingUse::Factory)
            .into_iter()
            .next()
    }

    /// 答え合わせ #1 の実測倍率をそのまま固定する。金額インパクトの大きい 照明 4.1× と
    /// ベースパック 3.0× は捕まえ、1.3〜1.4× は黙る (1 案件のデータで断定するには弱い差)。
    #[rstest]
    // (name, 単位, 数量, GFP の単価) → 捕まえるか
    #[case("高天井用 LED 照明器具", "台", 15.0, 42_000, true)] // 実勢 171,987 の 4.1× 安
    #[case("ベースパック柱脚 H3525", "箇所", 10.0, 88_000, true)] // 実勢 261,000 の 3.0× 安
    #[case("埋戻し 根伐り土", "m³", 136.7, 1_100, true)] // 実勢 2,300 の 2.1× 安
    #[case("軒樋 前高200", "m", 28.1, 4_500, true)] // 実勢 8,930 の 2.0× 安
    #[case("コンクリート打設費", "m³", 149.0, 3_200, true)] // 実勢 6,200 の 1.9× 安
    #[case("残土処分 場外", "m³", 141.0, 3_800, false)] // 1.7× — レンジ内 (下限 3,780)
    #[case("外部足場 枠組", "㎡", 878.0, 1_400, false)] // 1.4× — レンジ内
    #[case("鉄骨 本体", "t", 27.2, 298_000, false)] // 1.3× — レンジ内 (下限 236,580)
    #[case("角馳折板500", "㎡", 377.5, 9_800, false)] // 1.4× 高 — レンジ内 (上限 12,546)
    #[case("角馳折板500", "㎡", 377.5, 20_000, true)] // 2.9× 高 — 役物込みの疑い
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
            // 1 案件のデータであることを隠さない
            assert!(f.message.contains("1案件ベース"), "{}", f.message);
            assert!(
                f.message.contains("レンジ外 = 誤りとは限らない"),
                "{}",
                f.message
            );
        }
    }

    /// 高い側は「役物を本体単価に込みにした」ことが多い (折板 0.7× の逆パターン) ので、そう伝える。
    /// 鉄骨の実勢 394,300/t は**付帯を含まない本体**の単価 (答え合わせ #1: 鉄骨 2,613 万 − 付帯
    /// 1,540 万 = 本体 1,073 万 ÷ 27.2t)。ここを「役物込み」と書くと B-2 と真逆の誘導になる。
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

    /// 規模の注記 — 出典より 2 倍以上小さい / 大きいときだけ添える (小ロット割増を単価に掛けるのは
    /// 二重計上だった: 出典自体が 27.2t の小ロット価格。レビュー指摘)。
    #[test]
    fn 出典と規模が違う行には注記が付く() {
        // 出典 15 台。3 台 (1/5) → 「さらに小規模」
        let small = price_flag(&[("高天井 LED", "", "台", 3.0, 42_000)]).unwrap();
        assert!(
            small.message.contains("よりさらに小規模"),
            "{}",
            small.message
        );
        // 200 台 (13 倍) → 「大口では実勢が下がる」
        let big = price_flag(&[("高天井 LED", "", "台", 200.0, 42_000)]).unwrap();
        assert!(
            big.message.contains("大口では実勢が下がる"),
            "{}",
            big.message
        );
        // 同規模なら注記なし
        let same = price_flag(&[("高天井 LED", "", "台", 15.0, 42_000)]).unwrap();
        assert!(!same.message.contains("出典 ("), "{}", same.message);
        // 小ロットでも上限は緩めない (二重計上をやめた) — 27.2t で ¥800,000/t は上限 709,740 超え
        assert!(
            price_flag(&[("鉄骨 本体", "", "t", 27.2, 800_000)]).is_some(),
            "小ロットでも上限は 1.8 倍のまま"
        );
    }

    /// 単位は表記ゆれを畳む — この crate 自身が「か所」(単価DB) と「箇所」(実勢表) を混在させている。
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

    /// 単位が違う行は判定しない (㎡ の単価を m³ の実績と比べない)。単価 0 / 数量 NaN も対象外。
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
        // spec 側のキーワードでも当たる (name が「屋根材」でも spec に折板があれば折板の単価)
        assert!(
            price_flag(&[("屋根材", "角馳折板 t0.8", "㎡", 100.0, 30_000)]).is_some(),
            "spec で照合"
        );
    }

    /// **実在する別工種の行を誤って比較しない** (#94 と同型、向きが「誤って鳴る」に反転)。
    #[test]
    fn 実勢単価は別工種の行を誤って比較しない() {
        // GFP の単価DB が全案件で生成する内部足場は工法別 (脚立 @230 / ローリング @680) で、
        // 実勢 1,800 は枠組足場 1 行の集計値。集計単位が違うものを突き合わせない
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
        // kg の単価空間は鉄筋 59 と鉄骨系 528〜583 が同居する。裸の「加工組立」で鉄骨系を拾わない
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
        // 場内運搬は場外処分ではない / 断熱二重折板は本体単価ではない
        assert!(price_flag(&[("残土 場内運搬", "", "m³", 100.0, 800)]).is_none());
        assert!(price_flag(&[("断熱二重折板", "", "㎡", 377.5, 14_000)]).is_none());
        // 誘導灯・非常用照明は高天井照明ではない
        assert!(price_flag(&[("誘導灯", "", "台", 10.0, 25_000)]).is_none());
    }

    /// 用途で gate する — 工場の「照明器具」は高天井用だが、事務所の一般 LED は別物。
    /// GFP の単価DB が生成する行名は素の「照明器具」なので、これが無いと最大の乖離 (4.1 倍) が
    /// 初期積算では素通りする。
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

    /// exclude が効く (木胴縁は鉄骨胴縁の単価と比べない)。表に無い行は黙る。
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

    /// 複数の表が当たる行は name の先頭に近い方を採る (表の並び順に依存しない)。
    #[test]
    fn 複数の実勢単価が当たる行は先頭に近い方を採る() {
        // 「埋戻し 根伐り土」= 埋戻し (実勢 2,300) であって根伐り (実勢 1,150) ではない。
        // ¥1,100 は根伐りのレンジ内 (690〜2,070) だが埋戻しのレンジ外 (1,380〜4,140)
        let f = price_flag(&[("埋戻し 根伐り土", "", "m³", 136.7, 1_100)]).expect("埋戻しで判定");
        assert!(f.message.contains("2300"), "{}", f.message);
        // 逆順「根伐り 埋戻し共」なら根伐りが主
        assert!(
            price_flag(&[("根伐り 埋戻し共", "", "m³", 277.7, 1_100)]).is_none(),
            "根伐りのレンジ内"
        );
    }

    /// レンジ外が複数あっても flag は 1 件にまとまる (明細と同じ長さの flag を作らない)。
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

    /// **B-9 (2026-09-05 実機検証)**: 「金属・外装工事」に外壁 628㎡ を計上済みなのに
    /// 「外壁工事が未計上」と誤検知していた。B-4 のレビューで `外装` を keywords から外した結果、
    /// 逆向きの誤りが出た形。除外語で両端を同時に解く。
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
        // 実案件の書き方: 外壁 628㎡ を「金属・外装工事」に計上している
        assert!(
            !missing(&["金属・外装工事"]),
            "外装 = 外壁工事として充足する"
        );
        assert!(!missing(&["外装工事"]));
        assert!(!missing(&["ALC工事"]));
        // 内装だけの「内外装工事」では黙らない (B-4 のレビューで見つかった型)
        assert!(missing(&["内外装工事"]), "内外装は外壁ではない");
        // 中黒入りの見出しも同じ扱い (内訳書では「内・外装工事」も実在する)
        assert!(missing(&["内・外装工事"]), "内・外装も外壁ではない");
        // 両方あれば充足する
        assert!(!missing(&["内外装工事", "金属・外装工事"]));
    }

    /// category_checklist も同じ型の誤りを防ぐ: 内外装工事は外壁工事ではない (B-9 の除外語で分離)、
    /// 天井クレーン設備工事 / 鉛ボード工事 は内装仕上ではない、門扉・フェンス工事は建具ではない。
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

    /// B-4: 建具と硝子は別工種として問う (「鋼製建具はあるが硝子が無い」を検知する)。
    /// 旧名「建具・硝子工事」は両方を満たす (既存セッションの互換)。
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
    // (資料点数, 明細数, 主図面の分野) → (info 件数, warn 件数)
    #[case(0, 0, None, 0, 0)] // 明細も資料も無い空案件は黙る
    #[case(0, 5, None, 0, 1)] // 明細だけ残り資料ゼロ = 出典が辿れない → warn
    #[case(1, 5, Some("意匠"), 1, 0)] // 1 点のみ = info だけ
    #[case(1, 5, Some("機械設備"), 1, 1)] // dogfood の M-003 型
    #[case(3, 5, Some("機械設備"), 0, 1)] // 点数は足りるが主図面が非意匠
    #[case(3, 5, Some("意匠"), 0, 0)] // 健全
    #[case(3, 5, None, 0, 0)] // 分野が判別不能なら分野の flag は立てない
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

    // ── F. 基本料 + 従量の単価モデル (B6) ──
    // amount = base_price + 数量 × 単価。単純積しか表現できないと受変電の基本料
    // ¥6,000,000 が金額から丸ごと落ちる (MCP-FEEDBACK-2026-08-30 B6)。

    /// **不変条件**: 生成した全明細で `amount == base_price + 数量×単価`。
    /// この一致が崩れると `items_from_estimate` で SessionItem に落とした瞬間に
    /// 差額が消える (SessionItem は amount を保持せず再計算するため)。
    /// 新しい明細を足すときも amount を直接書かず base_price 経由にすること。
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

    /// 受変電は「基本 ¥6,000,000 ＋ ¥70,000/kVA」型。基本料が base_price に載る。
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

    /// 従量のみの明細は base_price = 0 (= 基本料なし)。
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

    // ── G. 確度の可視化 (I3) ──

    #[rstest]
    // (全行, 未確定, 仮置き, 未確定額, 総額) → (flag 数, severity)
    #[case(10, 0, 0, 0, 1_000, 0, None)] // 全行 confirmed → 黙る
    #[case(10, 3, 0, 300, 1_000, 1, Some(FlagSeverity::Info))] // 推定のみ
    #[case(10, 3, 1, 300, 1_000, 1, Some(FlagSeverity::Warn))] // 仮置きが混ざる → warn
    #[case(0, 0, 0, 0, 0, 0, None)] // 空案件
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

    /// 金額比率をメッセージに出す (「何割が推定か」が納品可否の判断材料になる)。
    #[test]
    fn 確度フラグは金額比率を出す() {
        let f = &confidence_flags(38, 32, 0, 84_000_000, 100_000_000)[0];
        assert!(f.message.contains("38 行中 32 行"), "{}", f.message);
        assert!(f.message.contains("84%"), "{}", f.message);
        // placeholder が無いときは仮置きの文言を出さない
        assert!(!f.message.contains("仮置き"), "{}", f.message);
    }

    /// 総額 0 (単価未入力) でもゼロ除算しない。
    #[test]
    fn 確度フラグは総額ゼロでも壊れない() {
        let f = &confidence_flags(2, 2, 0, 0, 0)[0];
        assert!(f.message.contains("0%"), "{}", f.message);
    }
}
