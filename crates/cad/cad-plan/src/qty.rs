//! 展開図からの数量 — 積算への接続 (spec 16 REQ-PLAN-014)。
//!
//! 積算セッションの通常明細への引継ぎ候補として返す: 工事種別・名称・仕様・
//! 数量・単位・数量の確度と、その式。単価は持たない (積算の単価 DB・相場で決める)。gfp-plan と
//! gfp-estimate はつながず、Agent が運ぶ (別々に変更できる状態を保つ)。
//!
//! 行にするのは、工事の範囲として書いてあるものだけ: 仕上は `finish` に書いた部位、建具は
//! `keep=#false` (交換・新設) の開口。書いていなければ行を作らず、聞くことを `to_confirm` に返す
//! (寸法しか無いメモから工事を決めつけない)。開口は扱いによらず壁・幅木から引く。
//!
//! 未記入の差引・列の合計の全幅・仮置きに頼る数量は推定 (`assumed`) にし、理由を `assumptions` に並べる。
//! 平面から起こした展開図 (`room` あり) の天井・床は、その部屋の内法の輪の面積 (矩形とみなさない)。

use std::collections::BTreeMap;

use serde::Serialize;

use crate::elev::{
    ElevAnalysis, FINISH_PARTS, FaceAnalysis, OpeningGeom, analyze, direction, guesses, mm,
};
use crate::model::{Elevation, FaceOpening, Floor, Plan};

/// 数量の確度 (積算の `quantity_confidence` と同じ語)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    /// 測った値だけから出た
    Confirmed,
    /// 差引・列の合計・仮置き・面の幅の平均に頼る
    Assumed,
}

/// 積算の明細行 1 つ分の数量
#[derive(Debug, Clone, Serialize)]
pub struct QuantityItem {
    /// 工事種別 (積算の category。"内装仕上工事" / "建具工事")
    pub category: String,
    pub name: String,
    pub spec: String,
    /// 数量 (小数 2 桁に丸め)
    pub quantity: f64,
    pub unit: String,
    pub quantity_confidence: Confidence,
    /// 数量の式 (積算の note に書く)
    pub basis: String,
    /// 推定にした理由 (`"東: 左から 1 つ目の (890) は全幅 2,950 との差引"`)
    pub assumptions: Vec<String>,
}

/// 数量と、積算の前に利用者に聞くこと
#[derive(Debug, Clone, Default, Serialize)]
pub struct Quantities {
    pub items: Vec<QuantityItem>,
    /// 文書に書かれていない工事の範囲・仕様・建具の扱い (`"和室: 工事の範囲と仕上が書かれていない …"`)
    pub to_confirm: Vec<String>,
}

/// 展開図の工事範囲・建具の記入状況。数量・採用状態ではない。
/// 検証エラー時のReportでは算出せず、全配列が空の既定値を返す。
#[derive(Debug, Clone, Default, Serialize)]
pub struct QuantityScopeReport {
    pub finishes: Vec<FinishStatus>,
    pub openings: Vec<OpeningStatus>,
    pub to_confirm: Vec<String>,
}

/// 展開図全体の部位指定。未指定は「対象外を確認済み」の意味ではない。
#[derive(Debug, Clone, Serialize)]
pub struct FinishStatus {
    pub part: String,
    pub specified: bool,
    pub spec: Option<String>,
}

/// 面内の開口の扱い。ordinalはその面の記入順（1始まり）、永続IDではない。
#[derive(Debug, Clone, Serialize)]
pub struct OpeningStatus {
    pub face: String,
    pub ordinal: usize,
    pub name: Option<String>,
    pub span: u32,
    pub keep: Option<bool>,
}

fn fitting_label(o: &FaceOpening) -> String {
    o.kind
        .clone()
        .or_else(|| o.name.clone())
        .unwrap_or_else(|| "開口".to_string())
}

/// Reportと数量出力で共有する、範囲・仕様・建具の問いの正本。
/// 幾何は既存analyzeの結果を使う。文書の検証と永続化は呼び手の責務。
pub(crate) fn scope_for_elevation(
    plan: &Plan,
    floor: &Floor,
    elev: &Elevation,
    analysis: &ElevAnalysis<'_>,
) -> QuantityScopeReport {
    let mut scope = QuantityScopeReport {
        finishes: FINISH_PARTS
            .iter()
            .map(|part| {
                let finish = elev.finishes.iter().find(|f| f.part == *part);
                FinishStatus {
                    part: (*part).to_string(),
                    specified: finish.is_some(),
                    spec: finish.and_then(|f| f.spec.clone()),
                }
            })
            .collect(),
        openings: elev
            .faces
            .iter()
            .flat_map(|face| {
                face.openings
                    .iter()
                    .enumerate()
                    .map(|(index, opening)| OpeningStatus {
                        face: face.name.clone(),
                        ordinal: index + 1,
                        name: opening.name.clone(),
                        span: opening.span,
                        keep: opening.keep,
                    })
            })
            .collect(),
        to_confirm: Vec::new(),
    };
    // 面が無い場合は既存のquantities同様、数量の問いを生成しない。
    if !analysis.faces.iter().any(|f| f.geom.is_some()) {
        return scope;
    }
    let room = crate::elev::elevation_label(plan, &floor.name, &elev.name);
    if elev.finishes.is_empty() {
        scope.to_confirm.push(format!(
            "{room}: 工事の範囲と仕上が書かれていない — {}のどれを何で仕上げるか",
            FINISH_PARTS.join("・")
        ));
    }
    for finish in &scope.finishes {
        if finish.specified && finish.spec.is_none() {
            scope.to_confirm.push(format!(
                "{room}: {}の仕上 (仕様) が書かれていない",
                finish.part
            ));
        }
    }
    for f in analysis.faces.iter().filter(|f| f.geom.is_some()) {
        for (o, og) in f.face.openings.iter().zip(&f.openings) {
            let Some(og) = og else { continue };
            if o.keep.is_some() {
                continue;
            }
            let called = match (&o.name, &o.kind) {
                (Some(n), Some(k)) if n != k => format!("{n} ({k})"),
                _ => fitting_label(o),
            };
            let ask = format!(
                "{room} {}: {called} W{}×H{} は交換するか、そのままか",
                f.face.name,
                mm((og.x1 - og.x0).round()),
                mm(og.height.round())
            );
            if !scope.to_confirm.contains(&ask) {
                scope.to_confirm.push(ask);
            }
        }
    }
    scope
}

const FINISH: &str = "内装仕上工事";
const FITTINGS: &str = "建具工事";

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// 式の中の数の表示 (数量と同じ丸めで小数 2 桁。式と数量の末尾がずれないように)
fn m2(v: f64) -> String {
    format!("{:.2}", round2(v) + 0.0)
}

/// 開口の呼び名 (名前が無ければ区間で)
fn opening_who(name: Option<&str>, span: u32) -> String {
    name.map(str::to_string)
        .unwrap_or_else(|| format!("開口 (左から {span} つ目) "))
}

/// 建具の 1 まとまり (種類と内法が同じ開口)
#[derive(Default)]
struct Group {
    count: u32,
    faces: Vec<String>,
    why: Vec<String>,
}

fn item(
    category: &str,
    name: String,
    spec: String,
    quantity: f64,
    unit: &str,
    basis: String,
    mut assumptions: Vec<String>,
) -> QuantityItem {
    assumptions.dedup();
    QuantityItem {
        category: category.to_string(),
        name,
        spec,
        quantity: round2(quantity),
        unit: unit.to_string(),
        quantity_confidence: if assumptions.is_empty() {
            Confidence::Confirmed
        } else {
            Confidence::Assumed
        },
        basis,
        assumptions,
    }
}

/// 区間 (1 始まり) の幅が推定になる理由 (差引の区間か、位置が仮置きか)
fn span_reasons(f: &FaceAnalysis<'_>, span: u32, who: &str, guess: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let Some(g) = &f.geom else { return out };
    let i = span as usize;
    if i >= 1 && g.derived.contains(&(i - 1)) {
        out.push(format!(
            "{}: {who}の幅 ({}) は全幅 {} との差引",
            f.face.name,
            mm(g.segs[i - 1]),
            mm(g.width)
        ));
    }
    if guess.contains(&"span") {
        out.push(format!(
            "{}: {who}の位置 (区間 {span}) は仮置き",
            f.face.name
        ));
    }
    out
}

/// 開口の高さが推定になる理由 (仮置きか、上の帯からの差引か)
fn height_reasons(fname: &str, who: &str, og: &OpeningGeom, guess: &[&str]) -> Vec<String> {
    match &og.derived {
        Some(from) => vec![format!(
            "{fname}: {who}の高さ ({}) は{from} の差引",
            mm(og.height)
        )],
        None if guess.contains(&"height") => {
            vec![format!("{fname}: {who}の高さ {} は仮置き", mm(og.height))]
        }
        None => Vec::new(),
    }
}

/// 文書の展開図から、積算の明細行に渡す数量と、行にする前に聞くことを出す (展開図が無ければ空)
pub fn quantities(plan: &Plan) -> Quantities {
    let mut items = Vec::new();
    let mut to_confirm = Vec::new();
    for floor in &plan.building.floors {
        for elev in &floor.elevations {
            let a = analyze(floor, elev);
            // 同じ名前の部屋が別の階にもあれば「2F WC」（積算対象の選択は別途item_idで行う）
            let room = crate::elev::elevation_label(plan, &floor.name, &elev.name);
            let faces: Vec<&FaceAnalysis<'_>> =
                a.faces.iter().filter(|f| f.geom.is_some()).collect();
            if faces.is_empty() {
                continue;
            }

            let scope = scope_for_elevation(plan, floor, elev, &a);
            to_confirm.extend(scope.to_confirm.iter().cloned());
            // 工事の範囲: 書いた部位だけ行にする (仕様が無ければ聞く)
            let spec_of = |part: &str| -> Option<String> {
                scope
                    .finishes
                    .iter()
                    .find(|f| f.part == part && f.specified)
                    .map(|f| f.spec.clone().unwrap_or_else(|| "仕様未記入".to_string()))
            };

            // --- 壁 (面の総 − 開口 − 柱の見付) と、周長 ---
            let (mut gross, mut openings, mut columns) = (0.0, 0.0, 0.0);
            let mut per_face = Vec::new();
            let mut wall_why = Vec::new();
            let mut width_why = Vec::new();
            let mut perimeter = 0.0;
            let mut floor_openings = 0.0;
            let mut base_why = Vec::new();
            for f in &faces {
                let Some(g) = &f.geom else { continue };
                let fname = &f.face.name;
                if g.width_from_chain {
                    let why = format!("{fname}: 全幅 {} は寸法の列の合計", mm(g.width));
                    wall_why.push(why.clone());
                    width_why.push(why);
                }
                let face_gross = g.width * g.height;
                let mut face_open = 0.0;
                for (o, og) in f.face.openings.iter().zip(&f.openings) {
                    let Some(og) = og else { continue };
                    let guess = guesses(o.guess.as_deref());
                    let who = opening_who(o.name.as_deref(), o.span);
                    face_open += (og.x1 - og.x0) * og.height;
                    let mut why = span_reasons(f, o.span, &who, &guess);
                    why.extend(height_reasons(fname, &who, og, &guess));
                    wall_why.extend(why.iter().cloned());
                    // 床まで届く開口 (腰高 0) は幅木が切れる
                    if og.sill <= 0.0 {
                        floor_openings += og.x1 - og.x0;
                        base_why.extend(span_reasons(f, o.span, &who, &guess));
                        if guess.contains(&"sill") {
                            base_why.push(format!("{fname}: {who}の腰高 (床まで) は仮置き"));
                        }
                    } else if guess.contains(&"sill") {
                        base_why.push(format!(
                            "{fname}: {who}の腰高は仮置き (床まで届くなら幅木が切れる)"
                        ));
                    }
                }
                let mut face_col = 0.0;
                for c in &f.face.columns {
                    let Some((x0, x1)) = g.span(c.span) else {
                        continue;
                    };
                    face_col += (x1 - x0) * g.height;
                    let guess = guesses(c.guess.as_deref());
                    wall_why.extend(span_reasons(
                        f,
                        c.span,
                        c.name.as_deref().unwrap_or("柱"),
                        &guess,
                    ));
                }
                gross += face_gross;
                openings += face_open;
                columns += face_col;
                perimeter += g.width;
                per_face.push(format!(
                    "{fname} {}",
                    m2((face_gross - face_open - face_col) / 1e6)
                ));
            }
            let face_names: Vec<&str> = faces.iter().map(|f| f.face.name.as_str()).collect();
            if let Some(spec) = spec_of("壁") {
                let net = (gross - openings - columns) / 1e6;
                let mut basis = format!(
                    "{}の面の正味: 面の総 {} − 開口 {}",
                    face_names.join("・"),
                    m2(gross / 1e6),
                    m2(openings / 1e6)
                );
                if columns > 0.0 {
                    basis.push_str(&format!(" − 柱の見付 {}", m2(columns / 1e6)));
                }
                basis.push_str(&format!(" = {} ㎡ ({})", m2(net), per_face.join(" / ")));
                items.push(item(
                    FINISH,
                    format!("壁 仕上 ({room})"),
                    spec,
                    net,
                    "㎡",
                    basis,
                    wall_why,
                ));
            }

            // --- 天井・床: 平面から起こした展開図は部屋の内法の輪、実測メモは東西の面の幅 × 南北の面の幅 (矩形とみなす) ---
            let linked = elev.room.as_deref().and_then(|rn| {
                let room = floor.rooms.iter().find(|r| r.name == rn)?;
                crate::unfold::inner_ring(plan, floor, room)
                    .ok()
                    .map(|ring| (rn, ring))
            });
            if let Some((rn, ring)) = &linked {
                let area = ring.area() / 1e6;
                let basis = format!(
                    "平面の部屋 {rn} の内法の面積 {} ㎡ (芯の輪 {} ㎡ から壁の厚さの半分ずつ内側)",
                    m2(area),
                    m2(ring.core_area / 1e6)
                );
                for (part, label) in [("天井", "天井 仕上"), ("床", "床 仕上")] {
                    let Some(spec) = spec_of(part) else { continue };
                    items.push(item(
                        FINISH,
                        format!("{label} ({room})"),
                        spec,
                        area,
                        "㎡",
                        basis.clone(),
                        Vec::new(),
                    ));
                }
            }
            let widths = |dirs: [char; 2]| -> Vec<(&str, f64, bool)> {
                faces
                    .iter()
                    .filter(|f| direction(&f.face.name).is_some_and(|d| dirs.contains(&d)))
                    .filter_map(|f| {
                        f.geom
                            .as_ref()
                            .map(|g| (f.face.name.as_str(), g.width, g.width_from_chain))
                    })
                    .collect()
            };
            let ew = widths(['東', '西']);
            let ns = widths(['南', '北']);
            if linked.is_none() && !ew.is_empty() && !ns.is_empty() {
                let mean = |ws: &[(&str, f64, bool)]| {
                    ws.iter().map(|w| w.1).sum::<f64>() / ws.len() as f64
                };
                let side = |ws: &[(&str, f64, bool)], why: &mut Vec<String>| -> String {
                    let names: Vec<&str> = ws.iter().map(|w| w.0).collect();
                    let lo = ws.iter().map(|w| w.1).fold(f64::INFINITY, f64::min);
                    let hi = ws.iter().map(|w| w.1).fold(f64::NEG_INFINITY, f64::max);
                    for w in ws.iter().filter(|w| w.2) {
                        why.push(format!("{}: 全幅 {} は寸法の列の合計", w.0, mm(w.1)));
                    }
                    if hi - lo >= 0.5 {
                        let each: Vec<String> =
                            ws.iter().map(|w| format!("{} {}", w.0, mm(w.1))).collect();
                        why.push(format!(
                            "{}の幅が {} mm 違う (平均で計算)",
                            names.join("・"),
                            mm(hi - lo)
                        ));
                        format!(
                            "{}の面の幅 {} ({} の平均)",
                            names.join("・"),
                            mm(mean(ws)),
                            each.join(" / ")
                        )
                    } else {
                        format!("{}の面の幅 {}", names.join("・"), mm(mean(ws)))
                    }
                };
                let mut why = Vec::new();
                let a_ns = side(&ns, &mut why);
                let a_ew = side(&ew, &mut why);
                let area = mean(&ns) * mean(&ew) / 1e6;
                let basis = format!("{a_ns} × {a_ew} = {} ㎡。矩形とみなす", m2(area));
                for (part, label) in [("天井", "天井 仕上"), ("床", "床 仕上")] {
                    let Some(spec) = spec_of(part) else { continue };
                    items.push(item(
                        FINISH,
                        format!("{label} ({room})"),
                        spec,
                        area,
                        "㎡",
                        basis.clone(),
                        why.clone(),
                    ));
                }
            }

            // --- 廻り縁 (周長) と幅木 (周長 − 床まで届く開口) ---
            if let Some(spec) = spec_of("廻り縁") {
                items.push(item(
                    FINISH,
                    format!("廻り縁 ({room})"),
                    spec,
                    perimeter / 1000.0,
                    "m",
                    format!(
                        "周長 (面の全幅の合計) {} = {} m",
                        face_names.join(" + "),
                        m2(perimeter / 1000.0)
                    ),
                    width_why.clone(),
                ));
            }
            if let Some(spec) = spec_of("幅木") {
                let mut why = width_why.clone();
                why.extend(base_why);
                items.push(item(
                    FINISH,
                    format!("幅木 ({room})"),
                    spec,
                    (perimeter - floor_openings) / 1000.0,
                    "m",
                    format!(
                        "周長 {} − 床まで届く開口 {} = {} m",
                        m2(perimeter / 1000.0),
                        m2(floor_openings / 1000.0),
                        m2((perimeter - floor_openings) / 1000.0)
                    ),
                    why,
                ));
            }

            // --- 建具 (交換・新設する開口を、種類と寸法ごとの箇所で) ---
            let mut groups: BTreeMap<(String, i64, i64), Group> = BTreeMap::new();
            for f in &faces {
                let fname = &f.face.name;
                for (o, og) in f.face.openings.iter().zip(&f.openings) {
                    let Some(og) = og else { continue };
                    if o.keep != Some(false) {
                        continue;
                    }
                    let label = fitting_label(o);
                    let (w, h) = ((og.x1 - og.x0).round() as i64, og.height.round() as i64);
                    let guess = guesses(o.guess.as_deref());
                    let who = opening_who(o.name.as_deref(), o.span);
                    let mut why = span_reasons(f, o.span, &who, &guess);
                    why.extend(height_reasons(fname, &who, og, &guess));
                    let e = groups.entry((label, w, h)).or_default();
                    e.count += 1;
                    if !e.faces.contains(fname) {
                        e.faces.push(fname.clone());
                    }
                    e.why.extend(why);
                }
            }
            for (
                (label, w, h),
                Group {
                    count: n,
                    faces: on,
                    why,
                },
            ) in groups
            {
                items.push(item(
                    FITTINGS,
                    format!("{label} W{}×H{} ({room})", mm(w as f64), mm(h as f64)),
                    format!("交換・新設 ({}の面)", on.join("・")),
                    n as f64,
                    "箇所",
                    format!(
                        "展開図の開口 {} 箇所 (内法 W{} × H{})",
                        n,
                        mm(w as f64),
                        mm(h as f64)
                    ),
                    why,
                ));
            }
        }
    }
    Quantities { items, to_confirm }
}
