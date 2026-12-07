//! 展開図 — 手描きの実測メモから清書する (spec 16 REQ-PLAN-013)。
//!
//! 部屋の面 (`face`) を寸法の列 (`chain`、部屋の内側から壁を見て左から) で起こす。開口・柱・
//! 書き込みは列の区間 (`span`、1 始まり) に乗るので、列を直せば一緒に動く (平面の「点の共有」と
//! 同じ考え)。書いていない値は正直に描き分ける: 未記入 (`#null`) は全幅との差引で出して (数値) と
//! 書き、仮置き (`guess`) は破線にして寸法を付けず、要確認 (`note check=#true`) は面の横に並べる。
//! 向かい合う面の幅が合わなくても合わせない (注意で知らせる)。
//!
//! 図は A3 の 1 枚に面を 2 列で並べ、全ての面が収まる最大の縮尺 (1:20, 1:25, 1:30 …) で描く。
//! SVG の寸法は mm なので、原寸で印刷すると縮尺どおりになる。

use std::fmt::Write as _;

use serde::Serialize;

use crate::model::{Elevation, Face, Floor, Plan};
use crate::svg::RenderError;

/// 展開図の報告 (検証の報告 `FloorReport.elevations` に入る)
#[derive(Debug, Clone, Serialize)]
pub struct ElevationReport {
    pub name: String,
    /// 明示された同じ階の平面の部屋。名前一致では補わない。
    pub room: Option<String>,
    /// 工事範囲と建具の記入状況。文書全体の検証成功時のみ算出する。
    pub quantity_scope: crate::qty::QuantityScopeReport,
    /// 天井高 (mm)
    pub height_mm: f64,
    pub faces: Vec<FaceReport>,
    /// 壁の面積の合計 (㎡、開口を含む)
    pub wall_gross_m2: f64,
    /// 開口の面積の合計 (㎡)
    pub openings_m2: f64,
    /// 壁の正味 (㎡、開口を引いた分)
    pub wall_net_m2: f64,
    /// 要確認の一覧 (`"東: 左から 1 つ目の (890) は全幅 2,950 との差引"`)。利用者に確かめる材料
    pub to_confirm: Vec<String>,
}

/// 面の報告
#[derive(Debug, Clone, Serialize)]
pub struct FaceReport {
    pub name: String,
    pub width_mm: f64,
    /// 全幅が書いていなくて、寸法の列の合計を全幅にした
    pub width_from_chain: bool,
    pub height_mm: f64,
    /// 区間の長さ (左から、未記入は差引で埋めた値)
    pub chain_mm: Vec<f64>,
    /// 差引で出した区間 (1 始まり)
    pub derived_segments: Vec<usize>,
    pub openings: usize,
    pub gross_m2: f64,
    pub openings_m2: f64,
    pub net_m2: f64,
}

/// 解決した面の幅と区間
#[derive(Debug, Clone)]
pub(crate) struct FaceGeom {
    pub(crate) width: f64,
    pub(crate) width_from_chain: bool,
    pub(crate) height: f64,
    pub(crate) segs: Vec<f64>,
    /// 差引で出した区間 (0 始まり)
    pub(crate) derived: Vec<usize>,
    /// 区間の境 (左端 0 から、segs.len() + 1 個)
    pub(crate) ticks: Vec<f64>,
}

impl FaceGeom {
    /// 区間 (1 始まり) の左右の位置。区間の外なら None
    pub(crate) fn span(&self, span: u32) -> Option<(f64, f64)> {
        let i = span as usize;
        (i >= 1 && i <= self.segs.len()).then(|| (self.ticks[i - 1], self.ticks[i]))
    }
}

/// 開口の位置と高さ (高さを省いた開口は上の帯の下端まで)
#[derive(Debug, Clone)]
pub(crate) struct OpeningGeom {
    pub(crate) x0: f64,
    pub(crate) x1: f64,
    pub(crate) sill: f64,
    pub(crate) height: f64,
    /// 高さを差引で出したときの式 (`"天井高 2,320 − 上部 230"`)
    pub(crate) derived: Option<String>,
}

/// 面を調べた結果 (検証と描画の両方が使う)
pub(crate) struct FaceAnalysis<'a> {
    pub(crate) face: &'a Face,
    /// 幅が決まらなければ None (理由は `problem`)
    pub(crate) geom: Option<FaceGeom>,
    /// `face.openings` と同じ並び。位置か高さが決まらない開口は None
    pub(crate) openings: Vec<Option<OpeningGeom>>,
    problem: Option<String>,
    /// 面の横に書く要確認 (短い文。報告では `"東: …"` にする)
    confirm: Vec<String>,
    /// 向かいの面との幅の差 (図では両方の面の横に書き、報告では 1 回だけ)
    pair: Vec<String>,
}

/// 展開図を調べた結果
pub(crate) struct ElevAnalysis<'a> {
    height: f64,
    pub(crate) faces: Vec<FaceAnalysis<'a>>,
    /// 向かい合う面の幅の差 (`"東・西: …"`、報告の要確認に 1 回)
    pair_confirm: Vec<String>,
    errors: Vec<String>,
    warnings: Vec<String>,
}

const OPENING_GUESS: &[&str] = &["span", "height", "sill"];
/// 仕上げる部位 (`finish` の 1 つ目)。数量の行の順もこの順
pub(crate) const FINISH_PARTS: &[&str] = &["壁", "天井", "床", "廻り縁", "幅木"];
const COLUMN_GUESS: &[&str] = &["span"];
const BAND_GUESS: &[&str] = &["depth"];
const LINE_GUESS: &[&str] = &["tick", "span", "y"];

/// `guess` の項目 (空白・カンマ区切り)
pub(crate) fn guesses(g: Option<&str>) -> Vec<&str> {
    g.map(|g| {
        g.split(|c: char| c.is_whitespace() || c == ',' || c == '、')
            .filter(|t| !t.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

/// mm の表示 (`2,950`、端数があれば小数 1 桁)
pub(crate) fn mm(v: f64) -> String {
    let neg = v < 0.0;
    let a = v.abs();
    let (int, frac) = if (a - a.round()).abs() < 0.05 {
        (a.round() as u64, None)
    } else {
        (
            a.trunc() as u64,
            Some(((a.fract() * 10.0).round() as u64).min(9)),
        )
    };
    let digits = int.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        let _ = write!(out, ".{f}");
    }
    if neg { format!("-{out}") } else { out }
}

/// 面の名前が方角なら、その字 (`"東"` / `"東面"` → '東')
pub(crate) fn direction(name: &str) -> Option<char> {
    let n = name.trim().trim_end_matches('面');
    let mut cs = n.chars();
    let c = cs.next()?;
    (cs.next().is_none() && matches!(c, '東' | '西' | '南' | '北')).then_some(c)
}

/// 開口の呼び名 (名前が無ければ区間で呼ぶ)
fn opening_who(name: Option<&str>, span: u32) -> String {
    match name {
        Some(n) => n.to_string(),
        None => format!("開口 (左から {span} つ目) "),
    }
}

/// 幅と区間を決める。決まらなければ理由
fn resolve(face: &Face, height: f64) -> Result<FaceGeom, String> {
    if face.width.is_none() && face.chain.is_empty() {
        return Err("width も chain も無い (幅が決まらない)".into());
    }
    if let Some(w) = face.width
        && w.0 <= 0.0
    {
        return Err(format!("width は 0 より大きい値 (今 {})", w.0));
    }
    if let Some(v) = face.chain.iter().flatten().find(|v| v.0 <= 0.0) {
        return Err(format!("寸法の列に 0 以下の値がある (今 {})", v.0));
    }
    let blanks: Vec<usize> = face
        .chain
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_none())
        .map(|(i, _)| i)
        .collect();
    if blanks.len() > 1 {
        return Err(format!(
            "寸法の列に未記入が {} つある (差引で出せるのは 1 つまで)",
            blanks.len()
        ));
    }
    let known: f64 = face.chain.iter().flatten().map(|v| v.0).sum();
    let (width, width_from_chain, segs) = match (face.width, blanks.first()) {
        (None, Some(_)) => {
            return Err("寸法の列に未記入があるのに全幅 (width) が無い".into());
        }
        (None, None) => (
            known,
            true,
            face.chain.iter().flatten().map(|v| v.0).collect(),
        ),
        (Some(w), None) if face.chain.is_empty() => (w.0, false, vec![w.0]),
        (Some(w), None) => (
            w.0,
            false,
            face.chain.iter().flatten().map(|v| v.0).collect(),
        ),
        (Some(w), Some(&i)) => {
            let rest = w.0 - known;
            if rest <= 0.0 {
                return Err(format!(
                    "未記入の区間の差引が 0 以下 (列の合計 {} が全幅 {} 以上)",
                    mm(known),
                    mm(w.0)
                ));
            }
            let segs: Vec<f64> = face
                .chain
                .iter()
                .enumerate()
                .map(|(j, v)| {
                    if j == i {
                        rest
                    } else {
                        v.map(|v| v.0).unwrap_or(0.0)
                    }
                })
                .collect();
            (w.0, false, segs)
        }
    };
    let mut ticks = vec![0.0];
    for s in &segs {
        ticks.push(ticks.last().copied().unwrap_or(0.0) + s);
    }
    Ok(FaceGeom {
        width,
        width_from_chain,
        height,
        segs,
        derived: blanks,
        ticks,
    })
}

/// 展開図を調べる (違反・注意・要確認・幾何)
pub(crate) fn analyze<'a>(floor: &Floor, elev: &'a Elevation) -> ElevAnalysis<'a> {
    let en = &elev.name;
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let height = elev.height.map(|h| h.0).unwrap_or(floor.height.0);
    if height <= 0.0 {
        errors.push(format!(
            "展開図 {en} の height は 0 より大きい値 (今 {height})"
        ));
    }
    let mut parts: Vec<&str> = Vec::new();
    for f in &elev.finishes {
        let part = f.part.as_str();
        if !FINISH_PARTS.contains(&part) {
            errors.push(format!(
                "{en}: finish \"{part}\" は知らない部位 (使えるのは {})",
                FINISH_PARTS.join(" / ")
            ));
        } else if parts.contains(&part) {
            errors.push(format!("{en}: finish \"{part}\" が 2 回書かれている"));
        }
        parts.push(part);
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut faces = Vec::new();
    for face in &elev.faces {
        let fname = face.name.as_str();
        if seen.contains(&fname) {
            errors.push(format!("{en}: 面 {fname} が 2 回定義されている"));
        }
        seen.push(fname);
        let at = format!("{en} {fname}");
        let fh = face.height.map(|h| h.0).unwrap_or(height);
        if fh <= 0.0 {
            errors.push(format!("{at}: height は 0 より大きい値 (今 {fh})"));
        }
        let geom = match resolve(face, fh) {
            Ok(g) => g,
            Err(why) => {
                errors.push(format!("{at}: {why}"));
                faces.push(FaceAnalysis {
                    face,
                    geom: None,
                    openings: Vec::new(),
                    problem: Some(why),
                    confirm: Vec::new(),
                    pair: Vec::new(),
                });
                continue;
            }
        };
        let n = geom.segs.len();
        let mut confirm = Vec::new();
        for &i in &geom.derived {
            confirm.push(format!(
                "左から {} つ目の ({}) は全幅 {} との差引",
                i + 1,
                mm(geom.segs[i]),
                mm(geom.width)
            ));
        }
        if geom.width_from_chain {
            confirm.push(format!("全幅 {} は寸法の列の合計", mm(geom.width)));
        }
        let chain_sum: f64 = geom.segs.iter().sum();
        if !geom.width_from_chain && (chain_sum - geom.width).abs() >= 0.5 {
            let msg = format!(
                "寸法の列の合計 {} と全幅 {} が {} mm 違う",
                mm(chain_sum),
                mm(geom.width),
                mm((chain_sum - geom.width).abs())
            );
            warnings.push(format!("{at}: {msg} (合わせずに保持)"));
            confirm.push(msg);
        }

        // 名前は面の中で一意 (要確認の一覧で「どの窓か」が分かるように)
        let mut names: Vec<&str> = Vec::new();
        for nm in face
            .openings
            .iter()
            .filter_map(|o| o.name.as_deref())
            .chain(face.columns.iter().filter_map(|c| c.name.as_deref()))
        {
            if names.contains(&nm) {
                errors.push(format!(
                    "{at}: 名前 {nm} が 2 回使われている (要確認で区別できるよう 窓1 / 窓2 のように分ける)"
                ));
            }
            names.push(nm);
        }

        // 高さを省いた開口が届く、上の帯の下端 (帯が重なれば深い方)
        let top_band = face
            .bands
            .iter()
            .filter(|b| b.depth.0 > 0.0 && b.depth.0 < fh)
            .max_by(|a, b| a.depth.0.total_cmp(&b.depth.0))
            .map(|b| (b.name.as_deref().unwrap_or("帯"), b.depth.0));

        // 区間を占めるもの (開口と柱は重ならない)
        let mut taken: Vec<(u32, String)> = Vec::new();
        let mut ops = Vec::new();
        let check_guess = |who: &str, g: &[&str], allowed: &[&str], errors: &mut Vec<String>| {
            for t in g.iter().filter(|t| !allowed.contains(t)) {
                errors.push(format!(
                    "{at}: {} の guess に知らない項目 \"{t}\" (使えるのは {})",
                    who.trim_end(),
                    allowed.join(" / ")
                ));
            }
        };
        for o in &face.openings {
            let who = opening_who(o.name.as_deref(), o.span);
            let g = guesses(o.guess.as_deref());
            check_guess(&who, &g, OPENING_GUESS, &mut errors);
            let Some((x0, x1)) = geom.span(o.span) else {
                errors.push(format!(
                    "{at}: {} の span={} が区間の外 (1〜{n})",
                    who.trim_end(),
                    o.span
                ));
                ops.push(None);
                continue;
            };
            let sill = o.sill.map(|s| s.0).unwrap_or(0.0);
            let (height, derived) = match (o.height, top_band) {
                (Some(h), _) => (h.0, None),
                (None, Some((band, depth))) => {
                    let mut from = format!("天井高 {} − {band} {}", mm(fh), mm(depth));
                    if sill > 0.0 {
                        let _ = write!(from, " − 腰高 {}", mm(sill));
                    }
                    (fh - depth - sill, Some(from))
                }
                (None, None) => {
                    errors.push(format!(
                        "{at}: {} の height が無い (上に band も無い。高さを書くか、上の垂れ壁・小壁を band で書く)",
                        who.trim_end()
                    ));
                    ops.push(None);
                    continue;
                }
            };
            if height <= 0.0 || sill < 0.0 {
                errors.push(format!(
                    "{at}: {} の height は 0 より大きく、sill は 0 以上 (今 height={height} sill={sill})",
                    who.trim_end()
                ));
                ops.push(None);
                continue;
            }
            if sill + height > fh + 1e-6 {
                errors.push(format!(
                    "{at}: {} の上端 {} が天井 {} を超える",
                    who.trim_end(),
                    mm(sill + height),
                    mm(fh)
                ));
            }
            if let Some((_, other)) = taken.iter().find(|(s, _)| *s == o.span) {
                errors.push(format!(
                    "{at}: {other} と {} が同じ区間 {} にある",
                    who.trim_end(),
                    o.span
                ));
            }
            taken.push((o.span, who.trim_end().to_string()));
            if let Some(from) = &derived {
                confirm.push(format!("{who}の高さ ({}) は{from} の差引", mm(height)));
            }
            for t in &g {
                match *t {
                    "span" => confirm.push(format!(
                        "{who}の位置 (左から {} つ目の区間) は仮置き",
                        o.span
                    )),
                    "height" if derived.is_none() => {
                        confirm.push(format!("{who}の高さ {} は仮置き", mm(height)))
                    }
                    "sill" => confirm.push(format!("{who}の腰高 {} は仮置き", mm(sill))),
                    _ => {}
                }
            }
            ops.push(Some(OpeningGeom {
                x0,
                x1,
                sill,
                height,
                derived,
            }));
        }
        for c in &face.columns {
            let who = c
                .name
                .clone()
                .unwrap_or_else(|| format!("柱 (左から {} つ目) ", c.span));
            let g = guesses(c.guess.as_deref());
            check_guess(&who, &g, COLUMN_GUESS, &mut errors);
            if geom.span(c.span).is_none() {
                errors.push(format!(
                    "{at}: {} の span={} が区間の外 (1〜{n})",
                    who.trim_end(),
                    c.span
                ));
                continue;
            }
            if let Some((_, other)) = taken.iter().find(|(s, _)| *s == c.span) {
                errors.push(format!(
                    "{at}: {other} と {} が同じ区間 {} にある",
                    who.trim_end(),
                    c.span
                ));
            }
            taken.push((c.span, who.trim_end().to_string()));
            if g.contains(&"span") {
                confirm.push(format!(
                    "{who}の位置 (左から {} つ目の区間) は仮置き",
                    c.span
                ));
            }
        }
        for b in &face.bands {
            let label = b.name.as_deref().unwrap_or("");
            let g = guesses(b.guess.as_deref());
            let who = if label.is_empty() {
                "帯".to_string()
            } else {
                label.to_string()
            };
            check_guess(&who, &g, BAND_GUESS, &mut errors);
            if b.depth.0 <= 0.0 || b.depth.0 >= fh {
                let shown = if label.is_empty() {
                    "band".to_string()
                } else {
                    format!("band {label}")
                };
                errors.push(format!(
                    "{at}: {shown} の depth は 0 と天井 {} の間 (今 {})",
                    mm(fh),
                    mm(b.depth.0)
                ));
                continue;
            }
            if g.contains(&"depth") {
                confirm.push(format!("{who}の高さ {} は仮置き", mm(b.depth.0)));
            }
        }
        for l in &face.lines {
            let g = guesses(l.guess.as_deref());
            check_guess("line", &g, LINE_GUESS, &mut errors);
            let what = match (l.tick, l.span, l.y) {
                (Some(t), None, None) => {
                    if t as usize > n {
                        errors.push(format!("{at}: line の tick={t} が境の外 (0〜{n})"));
                        continue;
                    }
                    if t == 0 {
                        "左端の縦線".to_string()
                    } else if t as usize == n {
                        "右端の縦線".to_string()
                    } else {
                        format!("左から {t} つ目の区間の右の縦線")
                    }
                }
                (None, Some(sp), Some(y)) => {
                    if geom.span(sp).is_none() {
                        errors.push(format!("{at}: line の span={sp} が区間の外 (1〜{n})"));
                        continue;
                    }
                    if y.0 <= 0.0 || y.0 >= fh {
                        errors.push(format!(
                            "{at}: line の y は 0 と天井 {} の間 (今 {})",
                            mm(fh),
                            mm(y.0)
                        ));
                        continue;
                    }
                    format!("左から {sp} つ目の区間の高さ {} の横線", mm(y.0))
                }
                _ => {
                    errors.push(format!(
                        "{at}: line は tick (区間の境の縦線) か、span と y (区間の幅の横線) のどちらか"
                    ));
                    continue;
                }
            };
            if !g.is_empty() {
                confirm.push(format!("{what}は仮置き"));
            }
        }
        for note in &face.notes {
            if let Some(s) = note.span
                && geom.span(s).is_none()
            {
                errors.push(format!("{at}: note の span={s} が区間の外 (1〜{n})"));
                continue;
            }
            if note.check == Some(true) {
                confirm.push(note.text.clone());
            }
        }
        faces.push(FaceAnalysis {
            face,
            geom: Some(geom),
            openings: ops,
            problem: None,
            confirm,
            pair: Vec::new(),
        });
    }

    // 向かい合う面 (東西・南北) の幅。実測は合わないことがあるので、合わせずに知らせる
    let mut pair_confirm = Vec::new();
    for (a, b) in [('東', '西'), ('南', '北')] {
        let find = |d: char| {
            faces
                .iter()
                .position(|f| direction(&f.face.name) == Some(d) && f.geom.is_some())
        };
        let (Some(ia), Some(ib)) = (find(a), find(b)) else {
            continue;
        };
        let wa = faces[ia].geom.as_ref().map(|g| g.width).unwrap_or(0.0);
        let wb = faces[ib].geom.as_ref().map(|g| g.width).unwrap_or(0.0);
        let d = (wa - wb).abs();
        if d < 0.5 {
            continue;
        }
        let (na, nb) = (faces[ia].face.name.clone(), faces[ib].face.name.clone());
        warnings.push(format!(
            "{en}: {na} {} と {nb} {} が {} mm 違う (向かい合う面。合わせずに保持)",
            mm(wa),
            mm(wb),
            mm(d)
        ));
        faces[ia].pair.push(format!(
            "向かいの{nb}と幅が {} mm 違う ({na} {} / {nb} {})",
            mm(d),
            mm(wa),
            mm(wb)
        ));
        faces[ib].pair.push(format!(
            "向かいの{na}と幅が {} mm 違う ({na} {} / {nb} {})",
            mm(d),
            mm(wa),
            mm(wb)
        ));
        pair_confirm.push(format!(
            "{na}・{nb}: 幅が {} mm 違う ({na} {} / {nb} {})",
            mm(d),
            mm(wa),
            mm(wb)
        ));
    }

    ElevAnalysis {
        height,
        faces,
        pair_confirm,
        errors,
        warnings,
    }
}

/// 階の展開図を検証して報告する (`check` から呼ぶ)。違反・注意は記号名つきの文で返す
pub(crate) fn check_floor(
    floor: &Floor,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
) -> Vec<ElevationReport> {
    let mut seen: Vec<&str> = Vec::new();
    let mut reports = Vec::new();
    for elev in &floor.elevations {
        if seen.contains(&elev.name.as_str()) {
            errors.push(format!(
                "階 {} の展開図 {} が 2 回定義されている",
                floor.name, elev.name
            ));
        }
        seen.push(elev.name.as_str());
        let a = analyze(floor, elev);
        errors.extend(a.errors.iter().cloned());
        warnings.extend(a.warnings.iter().cloned());
        let mut faces = Vec::new();
        let mut to_confirm = Vec::new();
        for f in &a.faces {
            to_confirm.extend(f.confirm.iter().map(|c| format!("{}: {c}", f.face.name)));
            let Some(g) = &f.geom else { continue };
            let openings_mm2: f64 = f
                .openings
                .iter()
                .flatten()
                .map(|o| (o.x1 - o.x0) * o.height)
                .sum();
            let gross = g.width * g.height / 1e6;
            let openings = openings_mm2 / 1e6;
            faces.push(FaceReport {
                name: f.face.name.clone(),
                width_mm: g.width,
                width_from_chain: g.width_from_chain,
                height_mm: g.height,
                chain_mm: g.segs.clone(),
                derived_segments: g.derived.iter().map(|i| i + 1).collect(),
                openings: f.face.openings.len(),
                gross_m2: gross,
                openings_m2: openings,
                net_m2: gross - openings,
            });
        }
        to_confirm.extend(a.pair_confirm.iter().cloned());
        let wall_gross_m2: f64 = faces.iter().map(|f| f.gross_m2).sum::<f64>() + 0.0;
        let openings_m2: f64 = faces.iter().map(|f| f.openings_m2).sum::<f64>() + 0.0;
        reports.push(ElevationReport {
            name: elev.name.clone(),
            room: elev.room.clone(),
            quantity_scope: crate::qty::QuantityScopeReport::default(),
            height_mm: a.height,
            faces,
            wall_gross_m2,
            openings_m2,
            wall_net_m2: wall_gross_m2 - openings_m2,
            to_confirm,
        });
    }
    reports
}

// ---------------------------------------------------------------- 描画

pub(crate) const INK: &str = "#253238";
pub(crate) const GREY: &str = "#68787e";
pub(crate) const LIGHT: &str = "#c9d3d6";
const AMBER: &str = "#9b681d";
const DASH: &str = "1.2 0.8";
/// 書体。和文のある書体を先に並べる (sans-serif だけだと字ごとに別の書体へ落ち、等幅が混じる)
pub(crate) const FONTS: &str =
    "Hiragino Sans, Hiragino Kaku Gothic ProN, Yu Gothic, Meiryo, Noto Sans CJK JP, sans-serif";

/// 用紙 (A3 横、mm)
pub(crate) const PAPER_W: f64 = 420.0;
pub(crate) const PAPER_H: f64 = 297.0;
pub(crate) const MARGIN_X: f64 = 14.0;
pub(crate) const AREA_TOP: f64 = 28.0;
pub(crate) const AREA_BOTTOM: f64 = 286.0;
/// 面の枠のまわり (mm): 左 (開口の高さ寸法)、右 (天井高の寸法)、上 (題と全幅)、下 (寸法の列)
const PAD_L: f64 = 12.0;
const PAD_R: f64 = 18.0;
const PAD_T: f64 = 15.0;
const PAD_B: f64 = 16.0;
/// 面の横の書き込みの欄 (mm)
const NOTES_W: f64 = 44.0;
/// 選ぶ縮尺 (分母)。全ての面が収まる最小の分母
const SCALES: &[f64] = &[
    20.0, 25.0, 30.0, 40.0, 50.0, 60.0, 80.0, 100.0, 150.0, 200.0,
];

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 文字の幅の目安 (mm)。全角は字の大きさ、半角はその 0.55 倍
fn text_w(s: &str, size: f64) -> f64 {
    s.chars()
        .map(|c| if c.is_ascii() { 0.55 } else { 1.0 })
        .sum::<f64>()
        * size
}

/// 欄の幅 (mm) で折り返す。半角の語 (`2,950` や `mm`) は途中で切らず、閉じ括弧・句読点は行頭に置かない
fn wrap(s: &str, size: f64, width: f64) -> Vec<String> {
    // 語: 全角 1 字、半角の空白 1 つ、空白以外の半角の並び
    let mut tokens: Vec<String> = Vec::new();
    for c in s.chars() {
        let ascii_word = c.is_ascii() && !c.is_ascii_whitespace();
        match tokens.last_mut() {
            Some(t)
                if ascii_word && t.chars().all(|d| d.is_ascii() && !d.is_ascii_whitespace()) =>
            {
                t.push(c)
            }
            _ => tokens.push(c.to_string()),
        }
    }
    let no_head = |t: &str| matches!(t, "）" | ")" | "」" | "、" | "。" | "・" | "？");
    let mut lines = Vec::new();
    let mut cur = String::new();
    for t in tokens {
        if !cur.is_empty() && !no_head(&t) && text_w(&format!("{cur}{t}"), size) > width {
            lines.push(cur.trim_end().to_string());
            cur = String::new();
            if t.trim().is_empty() {
                continue;
            }
        }
        cur.push_str(&t);
    }
    if !cur.trim().is_empty() {
        lines.push(cur.trim_end().to_string());
    }
    lines
}

/// 線の色・太さ (mm)・破線
#[derive(Clone, Copy)]
struct Stroke {
    color: &'static str,
    width: f64,
    dash: bool,
}

impl Stroke {
    /// 測った線は墨の実線、仮置きは琥珀の破線
    fn marked(guess: bool, width: f64) -> Self {
        Self {
            color: if guess { AMBER } else { INK },
            width,
            dash: guess,
        }
    }

    fn solid(color: &'static str, width: f64) -> Self {
        Self {
            color,
            width,
            dash: false,
        }
    }
}

fn line(out: &mut String, (x1, y1): (f64, f64), (x2, y2): (f64, f64), s: Stroke) {
    let d = if s.dash {
        format!(r#" stroke-dasharray="{DASH}""#)
    } else {
        String::new()
    };
    let _ = writeln!(
        out,
        r#"<line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="{}" stroke-width="{}"{d}/>"#,
        s.color, s.width
    );
}

fn text(out: &mut String, x: f64, y: f64, s: &str, size: f64, color: &str, anchor: &str) {
    let _ = writeln!(
        out,
        r#"<text x="{x:.2}" y="{y:.2}" font-size="{size}" fill="{color}" text-anchor="{anchor}">{}</text>"#,
        esc(s)
    );
}

/// 建築の寸法の端の斜線
fn tick(out: &mut String, x: f64, y: f64) {
    line(
        out,
        (x - 0.7, y + 0.7),
        (x + 0.7, y - 0.7),
        Stroke::solid(INK, 0.2),
    );
}

/// 縦の寸法線 (x に、y0〜y1)。文字は side が左なら線の左に右寄せ、右なら線の右に
/// 縦の寸法。`color` は文字の色 (差引で出した値は琥珀)
fn vdim(out: &mut String, x: f64, y0: f64, y1: f64, label: &str, color: &str, left: bool) {
    line(out, (x, y0), (x, y1), Stroke::solid(INK, 0.15));
    tick(out, x, y0);
    tick(out, x, y1);
    let ym = (y0 + y1) / 2.0 + 1.0;
    if left {
        text(out, x - 1.0, ym, label, 2.6, color, "end");
    } else {
        text(out, x + 1.0, ym, label, 2.6, color, "start");
    }
}

/// 面の題 (`東` → `東面`)
fn face_title(name: &str) -> String {
    if direction(name).is_some() && !name.trim().ends_with('面') {
        format!("{}面", name.trim())
    } else {
        name.trim().to_string()
    }
}

/// 全ての面が欄に収まる縮尺 (分母)
fn pick_scale(faces: &[&FaceGeom], avail_w: f64, avail_h: f64) -> f64 {
    let max_w = faces.iter().map(|g| g.width).fold(1.0, f64::max);
    let max_h = faces.iter().map(|g| g.height).fold(1.0, f64::max);
    SCALES
        .iter()
        .copied()
        .find(|s| max_w / s <= avail_w + 1e-9 && max_h / s <= avail_h + 1e-9)
        .unwrap_or_else(|| (max_w / avail_w).max(max_h / avail_h).ceil())
}

/// 階の展開図 1 つを SVG に描く (A3 横、mm)。検証に通らない面も、幅が決まれば描く
pub fn render_elevation(plan: &Plan, floor_name: &str, name: &str) -> Result<String, RenderError> {
    let floor = plan
        .building
        .floors
        .iter()
        .find(|f| f.name == floor_name)
        .ok_or_else(|| RenderError::NoSuchFloor(floor_name.to_string()))?;
    let elev = floor
        .elevations
        .iter()
        .find(|e| e.name == name)
        .ok_or_else(|| RenderError::NoSuchElevation(floor_name.to_string(), name.to_string()))?;
    let a = analyze(floor, elev);

    // 面の並べ方: 2〜4 列のうち縮尺が一番大きくなる (分母が小さい) もの。同じなら列が少ない方。
    // 面の多い部屋 (L 字・ホール) は幅の狭い面が多いので、列を増やすと段が減って大きく描ける
    let geoms: Vec<&FaceGeom> = a.faces.iter().filter_map(|f| f.geom.as_ref()).collect();
    let layout = |cols: usize| {
        let rows = a.faces.len().div_ceil(cols).max(2);
        let cell_w = (PAPER_W - 2.0 * MARGIN_X) / cols as f64;
        let cell_h = (AREA_BOTTOM - AREA_TOP) / rows as f64;
        let avail_w = cell_w - PAD_L - PAD_R - NOTES_W;
        let avail_h = cell_h - PAD_T - PAD_B;
        (cols, cell_w, cell_h, pick_scale(&geoms, avail_w, avail_h))
    };
    let (cols, cell_w, cell_h, scale) = (2..=4)
        .map(layout)
        .min_by(|x, y| x.3.total_cmp(&y.3).then(x.0.cmp(&y.0)))
        .unwrap_or_else(|| layout(2));

    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {PAPER_W} {PAPER_H}" width="{PAPER_W}mm" height="{PAPER_H}mm" font-family="{FONTS}">"#
    );
    // 題は図面パネルのタブと同じ呼び名 (別の階にも同じ室名があれば「2F WC」)
    let label = elevation_label(plan, floor_name, &elev.name);
    let _ = writeln!(out, "<title>{} 展開図</title>", esc(&label));
    let _ = writeln!(
        out,
        r#"<rect width="{PAPER_W}" height="{PAPER_H}" fill="white"/>"#
    );

    // 題・縮尺・凡例
    text(
        &mut out,
        MARGIN_X,
        13.0,
        &format!("{label} 展開図"),
        7.0,
        INK,
        "start",
    );
    let mut sub = format!("{}／{}", plan.building.name, floor.name);
    if let Some(src) = &elev.source {
        let _ = write!(sub, "　原資料: {src}");
    }
    if !elev.finishes.is_empty() {
        let parts: Vec<String> = elev
            .finishes
            .iter()
            .map(|f| format!("{} {}", f.part, f.spec.as_deref().unwrap_or("(仕様未記入)")))
            .collect();
        let _ = write!(sub, "　仕上: {}", parts.join("・"));
    }
    text(&mut out, MARGIN_X, 20.5, &sub, 3.0, GREY, "start");
    let right = PAPER_W - MARGIN_X;
    text(
        &mut out,
        right,
        12.0,
        &format!("A3・1:{scale}（原寸印刷）／単位 mm"),
        3.4,
        INK,
        "end",
    );
    text(
        &mut out,
        right,
        19.0,
        "破線＝仮置き（記入なし）　(数値)＝差引で出した値",
        2.8,
        AMBER,
        "end",
    );
    line(
        &mut out,
        (MARGIN_X, 24.5),
        (right, 24.5),
        Stroke::solid(LIGHT, 0.3),
    );

    for (i, f) in a.faces.iter().enumerate() {
        let cx = MARGIN_X + (i % cols) as f64 * cell_w;
        let cy = AREA_TOP + (i / cols) as f64 * cell_h;
        text(
            &mut out,
            cx + 1.0,
            cy + 4.5,
            &format!("{:02}", i + 1),
            2.8,
            GREY,
            "start",
        );
        text(
            &mut out,
            cx + 7.0,
            cy + 4.8,
            &face_title(&f.face.name),
            4.0,
            INK,
            "start",
        );
        let notes_x = cx + cell_w - NOTES_W + 2.0;
        match &f.geom {
            Some(g) => draw_face(&mut out, f, g, cx + PAD_L, cy + PAD_T, scale),
            None => text(
                &mut out,
                cx + PAD_L,
                cy + PAD_T + 6.0,
                &format!("描けない: {}", f.problem.as_deref().unwrap_or("")),
                2.8,
                AMBER,
                "start",
            ),
        }
        // 面の横: 要確認 (琥珀) と、区間に置かない書き込み
        let mut y = cy + PAD_T + 2.0;
        let limit = cy + cell_h - 4.0;
        let plain: Vec<&str> = f
            .face
            .notes
            .iter()
            .filter(|n| n.span.is_none() && n.check != Some(true))
            .map(|n| n.text.as_str())
            .collect();
        let items: Vec<(&str, &str)> = f
            .confirm
            .iter()
            .chain(&f.pair)
            .map(|c| (c.as_str(), AMBER))
            .chain(plain.into_iter().map(|p| (p, GREY)))
            .collect();
        let total = items.len();
        for (k, (s, color)) in items.into_iter().enumerate() {
            let lines = wrap(s, 2.5, NOTES_W - 4.0);
            if y + lines.len() as f64 * 3.5 > limit {
                text(
                    &mut out,
                    notes_x,
                    y,
                    &format!("ほか {} 件", total - k),
                    2.5,
                    GREY,
                    "start",
                );
                break;
            }
            for l in lines {
                text(&mut out, notes_x, y, &l, 2.5, color, "start");
                y += 3.5;
            }
            y += 1.5;
        }
    }

    text(
        &mut out,
        MARGIN_X,
        PAPER_H - 5.0,
        "注: 破線は記入のない値の仮置き、(数値) は差引で出した値。面の横の琥珀色の一覧は要確認。",
        2.4,
        GREY,
        "start",
    );
    out.push_str("</svg>\n");
    Ok(out)
}

/// 面を 1 つ描く。(fx, fy) は面の枠の左上 (mm)、`scale` は縮尺の分母
fn draw_face(out: &mut String, f: &FaceAnalysis<'_>, g: &FaceGeom, fx: f64, fy: f64, scale: f64) {
    let w = g.width / scale;
    let h = g.height / scale;
    let px = |pos: f64| fx + pos / scale;
    let pz = |z: f64| fy + (g.height - z) / scale;
    let fname = &f.face.name;

    let _ = writeln!(out, r#"<g data-kind="face" data-name="{}">"#, esc(fname));
    let _ = writeln!(
        out,
        r#"<rect x="{fx:.2}" y="{fy:.2}" width="{w:.2}" height="{h:.2}" fill="none" stroke="{INK}" stroke-width="0.4"/>"#
    );
    out.push_str("</g>\n");

    // 全幅 (上)
    let yw = fy - 4.5;
    line(out, (fx, yw), (fx + w, yw), Stroke::solid(INK, 0.15));
    for x in [fx, fx + w] {
        line(
            out,
            (x, fy - 1.0),
            (x, yw - 1.2),
            Stroke::solid(LIGHT, 0.12),
        );
        tick(out, x, yw);
    }
    if g.width_from_chain {
        text(
            out,
            fx + w / 2.0,
            yw - 1.2,
            &format!("{}（寸法列合計）", mm(g.width)),
            2.8,
            AMBER,
            "middle",
        );
    } else {
        text(
            out,
            fx + w / 2.0,
            yw - 1.2,
            &mm(g.width),
            2.8,
            INK,
            "middle",
        );
    }

    // 天井高 (右)
    let xh = fx + w + 12.0;
    for y in [fy, fy + h] {
        line(
            out,
            (fx + w + 1.0, y),
            (xh + 1.2, y),
            Stroke::solid(LIGHT, 0.12),
        );
    }
    vdim(out, xh, fy, fy + h, &mm(g.height), INK, false);

    // 帯 (天井から depth)
    for b in &f.face.bands {
        if b.depth.0 <= 0.0 || b.depth.0 >= g.height {
            continue;
        }
        let guess = guesses(b.guess.as_deref());
        let y = fy + b.depth.0 / scale;
        let dashed = guess.contains(&"depth");
        let _ = writeln!(
            out,
            r#"<g data-kind="band" data-name="{}" data-guess="{}">"#,
            esc(b.name.as_deref().unwrap_or("")),
            esc(&guess.join(" "))
        );
        line(out, (fx, y), (fx + w, y), Stroke::marked(dashed, 0.3));
        if let Some(n) = &b.name {
            text(
                out,
                fx + w / 2.0,
                (fy + y) / 2.0 + 0.9,
                n,
                2.4,
                GREY,
                "middle",
            );
        }
        out.push_str("</g>\n");
        if !dashed {
            line(
                out,
                (fx + w + 1.0, y),
                (fx + w + 6.7, y),
                Stroke::solid(LIGHT, 0.12),
            );
            vdim(out, fx + w + 5.5, fy, y, &mm(b.depth.0), INK, false);
        }
    }

    // 柱 (区間いっぱい、床から天井)
    for c in &f.face.columns {
        let Some((a, b)) = g.span(c.span) else {
            continue;
        };
        let guess = guesses(c.guess.as_deref());
        let dashed = !guess.is_empty();
        let (x0, x1) = (px(a), px(b));
        let _ = writeln!(
            out,
            r#"<g data-kind="column" data-name="{}" data-guess="{}">"#,
            esc(c.name.as_deref().unwrap_or("柱")),
            esc(&guess.join(" "))
        );
        let _ = writeln!(
            out,
            r#"<rect x="{x0:.2}" y="{fy:.2}" width="{:.2}" height="{h:.2}" fill="{LIGHT}" fill-opacity="0.35" stroke="none"/>"#,
            x1 - x0
        );
        line(out, (x0, fy), (x0, fy + h), Stroke::marked(dashed, 0.3));
        line(out, (x1, fy), (x1, fy + h), Stroke::marked(dashed, 0.3));
        text(
            out,
            (x0 + x1) / 2.0,
            pz(g.height * 0.06),
            c.name.as_deref().unwrap_or("柱"),
            2.4,
            GREY,
            "middle",
        );
        out.push_str("</g>\n");
    }

    // メモに描いてある線 (区間の境の縦線、区間の幅の横線)
    for l in &f.face.lines {
        let ((x0, y0), (x1, y1)) = match (l.tick, l.span, l.y) {
            (Some(t), None, None) => match g.ticks.get(t as usize) {
                Some(&p) => ((px(p), fy), (px(p), fy + h)),
                None => continue,
            },
            (None, Some(sp), Some(y)) if y.0 > 0.0 && y.0 < g.height => match g.span(sp) {
                Some((a, b)) => ((px(a), pz(y.0)), (px(b), pz(y.0))),
                None => continue,
            },
            _ => continue,
        };
        let guess = guesses(l.guess.as_deref());
        let _ = writeln!(
            out,
            r#"<g data-kind="line" data-guess="{}">"#,
            esc(&guess.join(" "))
        );
        line(
            out,
            (x0, y0),
            (x1, y1),
            Stroke::marked(!guess.is_empty(), 0.25),
        );
        out.push_str("</g>\n");
    }

    // 開口 (区間の幅、sill から height)
    for (o, og) in f.face.openings.iter().zip(&f.openings) {
        let Some(og) = og else { continue };
        let guess = guesses(o.guess.as_deref());
        let dashed = !guess.is_empty();
        let color = if dashed { AMBER } else { INK };
        let sill = og.sill;
        let (x0, x1) = (px(og.x0), px(og.x1));
        let (yt, yb) = (pz(sill + og.height), pz(sill));
        let id = o
            .name
            .clone()
            .unwrap_or_else(|| format!("{fname}-{}", o.span));
        let d = if dashed {
            format!(r#" stroke-dasharray="{DASH}""#)
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            r#"<g data-kind="opening" data-name="{}" data-guess="{}">"#,
            esc(&id),
            esc(&guess.join(" "))
        );
        line(out, (x0, yt), (x1, yb), Stroke::solid(LIGHT, 0.15));
        line(out, (x0, yb), (x1, yt), Stroke::solid(LIGHT, 0.15));
        let _ = writeln!(
            out,
            r#"<rect x="{x0:.2}" y="{yt:.2}" width="{:.2}" height="{:.2}" fill="none" stroke="{color}" stroke-width="0.3"{d}/>"#,
            x1 - x0,
            yb - yt
        );
        let mut label = o
            .name
            .as_deref()
            .or(o.kind.as_deref())
            .unwrap_or("開口")
            .to_string();
        match o.keep {
            Some(true) => label.push_str("（そのまま）"),
            Some(false) => label.push_str("（交換）"),
            None => {}
        }
        let ym = (yt + yb) / 2.0;
        text(out, (x0 + x1) / 2.0, ym + 0.9, &label, 2.6, GREY, "middle");
        let what: Vec<&str> = guess
            .iter()
            .filter_map(|t| match *t {
                "span" => Some("位置"),
                "height" => Some("高さ"),
                "sill" => Some("腰高"),
                _ => None,
            })
            .collect();
        if !what.is_empty() {
            text(
                out,
                (x0 + x1) / 2.0,
                ym + 4.2,
                &format!("{} 仮", what.join("・")),
                2.2,
                AMBER,
                "middle",
            );
        }
        out.push_str("</g>\n");
        // 測った高さと腰高だけ寸法にする (仮置きは寸法にしない)
        let left = (x0 + x1) / 2.0 < fx + w / 2.0;
        let dx = if left { x0 - 3.5 } else { x1 + 3.5 };
        if og.derived.is_some() {
            vdim(
                out,
                dx,
                yt,
                yb,
                &format!("({})", mm(og.height)),
                AMBER,
                left,
            );
        } else {
            // 床から天井まで (壁なし・天井までの戸) は面の高さの寸法と同じなので重ねない
            let full = sill <= 0.0 && og.height >= g.height - 0.5;
            if !guess.contains(&"height") && !full {
                vdim(out, dx, yt, yb, &mm(og.height), INK, left);
            }
        }
        if sill > 0.0 && !guess.contains(&"sill") {
            vdim(out, dx, yb, fy + h, &mm(sill), INK, left);
        }
    }

    // 区間に置いた書き込み。y が無いものは区間の下の方から上へ積む (同じ区間でも重ならない)。
    // 区間の幅 (狭ければ 24 mm) で折り返す
    let mut stacked: Vec<(u32, f64)> = Vec::new();
    for n in &f.face.notes {
        let Some(sp) = n.span else { continue };
        let Some((a, b)) = g.span(sp) else { continue };
        let color = if n.check == Some(true) { AMBER } else { GREY };
        let lines = wrap(&n.text, 2.8, ((b - a) / scale - 1.0).max(24.0));
        let step = 3.6;
        let first = match n.y {
            Some(y) => pz(y.0),
            None => {
                let bottom = stacked
                    .iter()
                    .find(|(s, _)| *s == sp)
                    .map(|(_, y)| *y)
                    .unwrap_or_else(|| pz(g.height * 0.15));
                let first = bottom - (lines.len().saturating_sub(1)) as f64 * step;
                let next = first - step - 1.0;
                match stacked.iter_mut().find(|(s, _)| *s == sp) {
                    Some(e) => e.1 = next,
                    None => stacked.push((sp, next)),
                }
                first
            }
        };
        let _ = writeln!(out, r#"<g data-kind="note">"#);
        for (j, l) in lines.iter().enumerate() {
            text(
                out,
                px((a + b) / 2.0),
                first + j as f64 * step,
                l,
                2.8,
                color,
                "middle",
            );
        }
        out.push_str("</g>\n");
    }

    // 寸法の列 (下)。区間が狭くて文字が入らなければ 1 段下げて引出し線を付ける
    if g.segs.len() > 1 || g.width_from_chain || !f.face.chain.is_empty() {
        let yc = fy + h + 6.0;
        line(
            out,
            (fx, yc),
            (px(*g.ticks.last().unwrap_or(&0.0)), yc),
            Stroke::solid(INK, 0.15),
        );
        for &t in &g.ticks {
            line(
                out,
                (px(t), fy + h + 1.0),
                (px(t), yc + 1.2),
                Stroke::solid(LIGHT, 0.12),
            );
            tick(out, px(t), yc);
        }
        for (i, s) in g.segs.iter().enumerate() {
            let derived = g.derived.contains(&i);
            let label = if derived {
                format!("({})", mm(*s))
            } else {
                mm(*s)
            };
            let color = if derived { AMBER } else { INK };
            let xm = px(g.ticks[i] + s / 2.0);
            let room = s / scale;
            let kind = if derived {
                r#" data-kind="chain-derived""#
            } else {
                ""
            };
            let _ = writeln!(out, "<g{kind}>");
            if text_w(&label, 2.6) <= room - 0.5 {
                text(out, xm, yc + 4.0, &label, 2.6, color, "middle");
            } else {
                line(
                    out,
                    (xm, yc + 0.5),
                    (xm, yc + 5.5),
                    Stroke::solid(LIGHT, 0.12),
                );
                text(out, xm, yc + 8.8, &label, 2.6, color, "middle");
            }
            out.push_str("</g>\n");
        }
    }
}

/// 展開図の呼び名。同じ名前の展開図が別の階にもあれば、階を前に付ける (`"2F WC"`)。図のファイル名
/// (図面パネルのタブ「2F WC 展開図」) と、積算に渡す行の表示名に使う。更新対象は完全item_idで照合する。
pub fn elevation_label(plan: &Plan, floor_name: &str, name: &str) -> String {
    let elsewhere = plan
        .building
        .floors
        .iter()
        .any(|f| f.name != floor_name && f.elevations.iter().any(|e| e.name == name));
    if elsewhere {
        format!("{floor_name} {name}")
    } else {
        name.to_string()
    }
}

/// 階の展開図の名前 (描く順)
pub fn elevation_names(plan: &Plan, floor_name: &str) -> Vec<String> {
    plan.building
        .floors
        .iter()
        .find(|f| f.name == floor_name)
        .map(|f| f.elevations.iter().map(|e| e.name.clone()).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_keeps_numbers_whole_and_closing_marks_off_the_line_head() {
        let lines = wrap("左から 1 つ目の (890) は全幅 2,950 との差引", 2.5, 40.0);
        assert!(lines.iter().all(|l| !l.starts_with(',')), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("2,950")), "{lines:?}");
        let lines = wrap("開口 (左から 6 つ目) の腰高 650 は仮置き", 2.5, 40.0);
        assert!(lines.iter().any(|l| l.contains("650")), "{lines:?}");
        assert!(lines.iter().all(|l| !l.starts_with('）')), "{lines:?}");
    }

    #[test]
    fn mm_groups_thousands() {
        assert_eq!(mm(2950.0), "2,950");
        assert_eq!(mm(890.0), "890");
        assert_eq!(mm(12345.6), "12,345.6");
        assert_eq!(mm(-5.0), "-5");
    }
}
