//! 参照の解決と不変条件の検証、面積の報告。
//!
//! 違反は記号名で返す (club-kdl のツリーは位置を持たないので行・列は構文エラーだけ)。
//! 止める違反 (`errors`) と、直すか判断を仰ぐ注意 (`warnings`) を分ける。

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::geom::{
    Pt, collinear_interval, is_simple_polygon, on_segment, same_pt, signed_area, union_length,
};
use crate::model::{Floor, Plan, Wall, WallKind};

/// 1 件の指摘。`message` が人と Agent の両方に読める本文。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Issue {
    pub message: String,
}

impl Issue {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// 部屋の報告
#[derive(Debug, Clone, Serialize)]
pub struct RoomReport {
    pub name: String,
    #[serde(rename = "use")]
    pub use_: Option<String>,
    /// 芯面積 (㎡)
    pub area_m2: f64,
    /// 床面積の内訳に入るか ([`counts_as_floor_area`]。バルコニー等は false)
    pub floor_area: bool,
}

/// 派生に床を作らない空隙の用途。
const VOID_USES: &[&str] = &["void", "吹抜", "吹き抜け"];

/// 床面積に入れないが床を持つ用途。吹抜は別途 [`is_void_use`] で除外する。
const NON_FLOOR_USES: &[&str] = &[
    "balcony",
    "veranda",
    "terrace",
    "deck",
    "porch",
    "バルコニー",
    "ベランダ",
    "テラス",
    "デッキ",
    "ポーチ",
];

/// バルコニー・ポーチなどの床実体を持つ用途と、床を作らない吹抜を区別する。
pub(crate) fn is_void_use(use_: Option<&str>) -> bool {
    use_.is_some_and(|u| VOID_USES.iter().any(|n| u.trim().eq_ignore_ascii_case(n)))
}

/// 部屋の `use` が床面積の内訳に入るか (None や未知の用途は入る)
pub fn counts_as_floor_area(use_: Option<&str>) -> bool {
    if is_void_use(use_) {
        return false;
    }
    match use_ {
        None => true,
        Some(u) => {
            let u = u.trim().to_ascii_lowercase();
            !NON_FLOOR_USES.iter().any(|n| *n == u)
        }
    }
}

/// 階の報告
#[derive(Debug, Clone, Serialize)]
pub struct FloorReport {
    pub name: String,
    /// 外壁の閉じた輪の面積 (㎡)。輪が閉じていなければ None
    pub floor_area_m2: Option<f64>,
    /// Σ部屋面積 (㎡)
    pub rooms_area_m2: f64,
    pub rooms: Vec<RoomReport>,
    /// 通り芯のスパン ("X1-X2", mm)
    pub spans_x: Vec<(String, f64)>,
    pub spans_y: Vec<(String, f64)>,
    /// 下図 ("設計図/01 建築図.pdf p.15")。無ければ None
    pub underlay: Option<String>,
    /// 候補の線 (sketch) の本数
    pub sketch_lines: usize,
    /// 展開図 (実測メモから起こした部屋の面)。無ければ出さない
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub elevations: Vec<crate::elev::ElevationReport>,
}

/// 検証の結果。`errors` が空なら書いてよい。
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub errors: Vec<Issue>,
    pub warnings: Vec<Issue>,
    pub floors: Vec<FloorReport>,
}

impl Report {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// 解決済みの点の表。通り芯の交点と名前付きの点を同じ名前空間で引く。
pub struct Points<'a> {
    grid_x: BTreeMap<&'a str, f64>,
    grid_y: BTreeMap<&'a str, f64>,
    named: HashMap<&'a str, Pt>,
}

impl<'a> Points<'a> {
    /// 点の参照を解決する。`"X3/Y1"` は通り芯の交点、それ以外は名前付きの点。
    pub fn resolve(&self, name: &str) -> Option<Pt> {
        if let Some((x, y)) = name.split_once('/') {
            let (Some(px), Some(py)) = (self.grid_x.get(x), self.grid_y.get(y)) else {
                return None;
            };
            return Some(Pt::new(*px, *py));
        }
        self.named.get(name).copied()
    }
}

/// 階の点の表 (描画など、検証以外が参照を引くため)。重複は後勝ち。違反は [`check`] が返す。
pub fn points<'a>(plan: &'a Plan, floor: &'a Floor) -> Points<'a> {
    let mut sink = Vec::new();
    let (grid_x, grid_y) = grid_tables(plan, &mut sink);
    Points {
        grid_x: grid_x
            .into_iter()
            .map(|(k, v)| (leak_name(plan, &k), v))
            .collect(),
        grid_y: grid_y
            .into_iter()
            .map(|(k, v)| (leak_name(plan, &k), v))
            .collect(),
        named: named_points(floor, &mut sink),
    }
}

/// 通り芯名の文字列を plan 内の借用に戻す (表のキーに plan の寿命を付けるため)
fn leak_name<'a>(plan: &'a Plan, name: &str) -> &'a str {
    plan.building
        .grid
        .as_ref()
        .and_then(|g| {
            g.x.iter()
                .map(|a| a.name.as_str())
                .chain(g.y.iter().map(|a| a.name.as_str()))
                .find(|n| *n == name)
        })
        .unwrap_or("")
}

/// 文書全体を検証して報告する。
pub fn check(plan: &Plan) -> Report {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let (grid_x, grid_y) = grid_tables(plan, &mut errors);
    let spans_x = spans(&grid_x);
    let spans_y = spans(&grid_y);

    let mut dup_floors: HashMap<&str, usize> = HashMap::new();
    for f in &plan.building.floors {
        *dup_floors.entry(f.name.as_str()).or_default() += 1;
    }
    for (name, n) in dup_floors.iter().filter(|(_, n)| **n > 1) {
        errors.push(Issue::new(format!("階 {name} が {n} 回定義されている")));
    }

    let mut floors = Vec::new();
    for floor in &plan.building.floors {
        let named = named_points(floor, &mut errors);
        let points = Points {
            grid_x: grid_x.iter().map(|(k, v)| (k.as_str(), *v)).collect(),
            grid_y: grid_y.iter().map(|(k, v)| (k.as_str(), *v)).collect(),
            named,
        };
        floors.push(check_floor(
            floor,
            &points,
            &spans_x,
            &spans_y,
            &mut errors,
            &mut warnings,
        ));
        // 平面から起こした展開図 (room あり) と平面の照合
        let (mut link_errors, mut link_warnings) = (Vec::new(), Vec::new());
        crate::unfold::check_links(plan, floor, &mut link_errors, &mut link_warnings);
        errors.extend(link_errors.into_iter().map(Issue::new));
        warnings.extend(link_warnings.into_iter().map(Issue::new));
    }

    // 他の階・展開図やroom参照も含め、文書全体の検証成功後だけ数量範囲を算出する。
    // qtyからcheckを呼び戻さず、既存analyzeの解を共有関数へ渡す。
    if errors.is_empty() {
        for (floor, report) in plan.building.floors.iter().zip(&mut floors) {
            for (elev, report) in floor.elevations.iter().zip(&mut report.elevations) {
                let analysis = crate::elev::analyze(floor, elev);
                report.quantity_scope =
                    crate::qty::scope_for_elevation(plan, floor, elev, &analysis);
            }
        }
    }
    Report {
        errors,
        warnings,
        floors,
    }
}

/// 通り芯の並び (名前, 位置 mm)
type Axes = Vec<(String, f64)>;

/// 通り芯の表 (名前 → 位置)。重複は違反。
fn grid_tables(plan: &Plan, errors: &mut Vec<Issue>) -> (Axes, Axes) {
    let mut x = Vec::new();
    let mut y = Vec::new();
    if let Some(grid) = &plan.building.grid {
        for a in &grid.x {
            if x.iter().any(|(n, _): &(String, f64)| n == &a.name) {
                errors.push(Issue::new(format!("通り芯 {} (x) が重複している", a.name)));
            }
            x.push((a.name.clone(), a.position.0));
        }
        for a in &grid.y {
            if y.iter().any(|(n, _): &(String, f64)| n == &a.name) {
                errors.push(Issue::new(format!("通り芯 {} (y) が重複している", a.name)));
            }
            y.push((a.name.clone(), a.position.0));
        }
    }
    (x, y)
}

/// 位置順に並べた隣り合う通り芯の間隔 ("X1-X2", mm)
fn spans(axes: &[(String, f64)]) -> Vec<(String, f64)> {
    let mut sorted: Vec<&(String, f64)> = axes.iter().collect();
    sorted.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    sorted
        .windows(2)
        .map(|w| (format!("{}-{}", w[0].0, w[1].0), (w[1].1 - w[0].1).abs()))
        .collect()
}

fn named_points<'a>(floor: &'a Floor, errors: &mut Vec<Issue>) -> HashMap<&'a str, Pt> {
    let mut named = HashMap::new();
    for p in &floor.points {
        if p.name.contains('/') {
            errors.push(Issue::new(format!(
                "階 {} の点 {} の名前に '/' は使えない (通り芯の交点の書き方)",
                floor.name, p.name
            )));
        }
        if named
            .insert(p.name.as_str(), Pt::new(p.x.0, p.y.0))
            .is_some()
        {
            errors.push(Issue::new(format!(
                "階 {} の点 {} が重複している",
                floor.name, p.name
            )));
        }
    }
    named
}

/// 解決済みの壁 (芯の両端)
struct ResolvedWall<'a> {
    wall: &'a Wall,
    a: Pt,
    b: Pt,
}

impl ResolvedWall<'_> {
    fn length(&self) -> f64 {
        self.a.dist(self.b)
    }
}

fn check_floor(
    floor: &Floor,
    points: &Points<'_>,
    spans_x: &[(String, f64)],
    spans_y: &[(String, f64)],
    errors: &mut Vec<Issue>,
    warnings: &mut Vec<Issue>,
) -> FloorReport {
    let fl = &floor.name;

    // --- 壁 ---
    let mut walls: HashMap<&str, ResolvedWall<'_>> = HashMap::new();
    for w in &floor.walls {
        if walls.contains_key(w.name.as_str()) {
            errors.push(Issue::new(format!(
                "階 {fl} の壁 {} が重複している",
                w.name
            )));
            continue;
        }
        let a = points.resolve(&w.from);
        let b = points.resolve(&w.to);
        if a.is_none() {
            errors.push(Issue::new(format!(
                "壁 {} の from=\"{}\" が見つからない",
                w.name, w.from
            )));
        }
        if b.is_none() {
            errors.push(Issue::new(format!(
                "壁 {} の to=\"{}\" が見つからない",
                w.name, w.to
            )));
        }
        if w.thickness.0 <= 0.0 {
            errors.push(Issue::new(format!(
                "壁 {} の thickness は 0 より大きい値 (今 {})",
                w.name, w.thickness.0
            )));
        }
        let (Some(a), Some(b)) = (a, b) else { continue };
        if same_pt(a, b) {
            errors.push(Issue::new(format!(
                "壁 {} の from と to が同じ点 ({} / {})",
                w.name, w.from, w.to
            )));
            continue;
        }
        walls.insert(w.name.as_str(), ResolvedWall { wall: w, a, b });
    }

    // --- 開口 (door と window は同じ名前空間) ---
    struct Op<'a> {
        name: &'a str,
        wall: &'a str,
        at: f64,
        width: f64,
        top: f64,
    }
    let mut openings: Vec<Op<'_>> = Vec::new();
    for d in &floor.doors {
        openings.push(Op {
            name: &d.name,
            wall: &d.wall,
            at: d.at.0,
            width: d.width.0,
            top: d.height.0,
        });
    }
    for w in &floor.windows {
        openings.push(Op {
            name: &w.name,
            wall: &w.wall,
            at: w.at.0,
            width: w.width.0,
            top: w.sill.map(|s| s.0).unwrap_or(0.0) + w.height.0,
        });
    }
    let mut seen: HashMap<&str, ()> = HashMap::new();
    let mut per_wall: HashMap<&str, Vec<(&str, f64, f64)>> = HashMap::new();
    for o in &openings {
        if seen.insert(o.name, ()).is_some() {
            errors.push(Issue::new(format!(
                "階 {fl} の開口 {} が重複している",
                o.name
            )));
            continue;
        }
        if o.width <= 0.0 {
            errors.push(Issue::new(format!(
                "開口 {} の width は 0 より大きい値 (今 {})",
                o.name, o.width
            )));
            continue;
        }
        let Some(w) = walls.get(o.wall) else {
            errors.push(Issue::new(format!(
                "開口 {} の wall=\"{}\" が見つからない",
                o.name, o.wall
            )));
            continue;
        };
        let (lo, hi) = (o.at - o.width / 2.0, o.at + o.width / 2.0);
        let len = w.length();
        if lo < -1e-6 || hi > len + 1e-6 {
            errors.push(Issue::new(format!(
                "開口 {} (at={} width={}) が壁 {} (長さ {:.0}) からはみ出す。at ± width/2 が 0〜{:.0} に収まる値にする",
                o.name, o.at, o.width, w.wall.name, len, len
            )));
            continue;
        }
        let wall_h = w.wall.height.map(|h| h.0).unwrap_or(floor.height.0);
        if o.top > wall_h + 1e-6 {
            errors.push(Issue::new(format!(
                "開口 {} の上端 {:.0} が壁 {} の高さ {:.0} を超える",
                o.name, o.top, w.wall.name, wall_h
            )));
        }
        per_wall.entry(o.wall).or_default().push((o.name, lo, hi));
    }
    for (wall, ops) in per_wall.iter_mut() {
        ops.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        for pair in ops.windows(2) {
            let (n1, _, hi1) = pair[0];
            let (n2, lo2, _) = pair[1];
            if lo2 < hi1 - 1e-6 {
                errors.push(Issue::new(format!(
                    "壁 {wall} の開口 {n1} と {n2} が重なっている ({:.0} mm)",
                    hi1 - lo2
                )));
            }
        }
    }

    // 壁の端が他の壁の開口の中に来る (T 字の取り合いが窓やドアに当たる) — 止めはしないが注意
    for (wname, ops) in &per_wall {
        let Some(w) = walls.get(wname) else { continue };
        let len = w.length();
        if len < 1e-9 {
            continue;
        }
        for (vname, v) in &walls {
            if vname == wname {
                continue;
            }
            for p in [v.a, v.b] {
                if !on_segment(p, w.a, w.b) {
                    continue;
                }
                let t = ((p.x - w.a.x) * (w.b.x - w.a.x) + (p.y - w.a.y) * (w.b.y - w.a.y)) / len;
                let at = if same_pt(p, v.a) {
                    &v.wall.from
                } else {
                    &v.wall.to
                };
                for (oname, lo, hi) in ops {
                    if t > lo + 1.0 && t < hi - 1.0 {
                        warnings.push(Issue::new(format!(
                            "壁 {vname} の端 ({at}) が壁 {wname} の開口 {oname} の中に当たる。壁か開口をずらす"
                        )));
                    }
                }
            }
        }
    }

    // --- 部屋 ---
    let mut rooms = Vec::new();
    let mut room_names: HashMap<&str, ()> = HashMap::new();
    let wall_list: Vec<&ResolvedWall<'_>> = walls.values().collect();
    for r in &floor.rooms {
        if room_names.insert(r.name.as_str(), ()).is_some() {
            errors.push(Issue::new(format!(
                "階 {fl} の部屋 {} が重複している",
                r.name
            )));
            continue;
        }
        if r.corners.len() < 3 {
            errors.push(Issue::new(format!(
                "部屋 {} の corners は 3 点以上 (今 {})",
                r.name,
                r.corners.len()
            )));
            continue;
        }
        let mut poly = Vec::with_capacity(r.corners.len());
        let mut unresolved = false;
        for c in &r.corners {
            match points.resolve(c) {
                Some(p) => poly.push(p),
                None => {
                    unresolved = true;
                    errors.push(Issue::new(format!(
                        "部屋 {} の corner \"{c}\" が見つからない",
                        r.name
                    )));
                }
            }
        }
        if unresolved {
            continue;
        }
        if !is_simple_polygon(&poly) {
            errors.push(Issue::new(format!(
                "部屋 {} の輪が自己交差しているか、同じ点が続いている (corners の順を確認)",
                r.name
            )));
            continue;
        }
        let area_mm2 = signed_area(&poly).abs();
        if area_mm2 < 1e-6 {
            errors.push(Issue::new(format!("部屋 {} の面積が 0", r.name)));
            continue;
        }
        // 辺の下に壁があるか (無ければ注意。オープンな間取りは許す)
        let n = poly.len();
        for i in 0..n {
            let (p, q) = (poly[i], poly[(i + 1) % n]);
            let edge_len = p.dist(q);
            let covered: Vec<(f64, f64)> = wall_list
                .iter()
                .filter_map(|w| collinear_interval(w.a, w.b, p, q))
                .map(|(t0, t1)| (t0.max(0.0), t1.min(edge_len)))
                .collect();
            let under = union_length(covered);
            if under < edge_len - 1.0 {
                let (a, b) = (&r.corners[i], &r.corners[(i + 1) % n]);
                if under > 1.0 {
                    warnings.push(Issue::new(format!(
                        "部屋 {} の辺 {a} → {b} の下に壁が一部しかない ({:.0}%)",
                        r.name,
                        under / edge_len * 100.0
                    )));
                } else {
                    warnings.push(Issue::new(format!(
                        "部屋 {} の辺 {a} → {b} の下に壁がない (オープンな間取りならそのままでよい)",
                        r.name
                    )));
                }
            }
        }
        rooms.push(RoomReport {
            name: r.name.clone(),
            use_: r.use_.clone(),
            area_m2: area_mm2 / 1e6,
            floor_area: counts_as_floor_area(r.use_.as_deref()),
        });
    }

    // --- 寸法 ---
    for d in &floor.dims {
        for (label, name) in [("from", &d.from), ("to", &d.to)] {
            if points.resolve(name).is_none() {
                errors.push(Issue::new(format!(
                    "階 {fl} の dim の {label}=\"{name}\" が見つからない"
                )));
            }
        }
    }

    // --- 下図と候補線 (面積にも輪にも入らない。値の健全性だけ見る) ---
    if let Some(u) = &floor.underlay {
        if u.pdf.trim().is_empty() {
            errors.push(Issue::new(format!("階 {fl} の underlay の pdf が空")));
        }
        if u.page == 0 {
            errors.push(Issue::new(format!(
                "階 {fl} の underlay の page は 1 始まり (今 0)"
            )));
        }
        if !(u.mm_per_pt.0 > 0.0 && u.mm_per_pt.0.is_finite()) {
            errors.push(Issue::new(format!(
                "階 {fl} の underlay の mm-per-pt は 0 より大きい値 (今 {})",
                u.mm_per_pt.0
            )));
        }
    }
    let sketch_lines: usize = floor.sketches.iter().map(|s| s.lines.len()).sum();

    // --- 展開図 ---
    let mut elev_errors = Vec::new();
    let mut elev_warnings = Vec::new();
    let elevations = crate::elev::check_floor(floor, &mut elev_errors, &mut elev_warnings);
    errors.extend(elev_errors.into_iter().map(Issue::new));
    warnings.extend(elev_warnings.into_iter().map(Issue::new));

    // --- 外壁の輪 → 床面積 ---
    // 展開図だけの階 (実測メモ) は平面を持たないので、外壁が無いとは言わない
    let survey_only =
        floor.walls.is_empty() && floor.rooms.is_empty() && !floor.elevations.is_empty();
    let floor_area_m2 = if survey_only {
        None
    } else {
        exterior_loop_area(fl, &wall_list, warnings).map(|a| a / 1e6)
    };
    // 床面積の内訳に入る部屋だけ足す (バルコニー等は除く)。
    // (f64 の Sum は -0.0 から始まるので、部屋が無いとき "-0.00" と出ないよう +0.0)
    let rooms_area_m2: f64 = rooms
        .iter()
        .filter(|r| r.floor_area)
        .map(|r| r.area_m2)
        .sum::<f64>()
        + 0.0;
    if let Some(fa) = floor_area_m2 {
        let diff = (fa - rooms_area_m2).abs();
        if diff > 0.01 && diff > fa * 1e-3 {
            warnings.push(Issue::new(format!(
                "階 {fl}: 部屋の合計 {rooms_area_m2:.2} ㎡ と床面積 {fa:.2} ㎡ の差 {diff:.2} ㎡ — 部屋が覆っていないか重なっている"
            )));
        }
    }

    FloorReport {
        name: floor.name.clone(),
        floor_area_m2,
        rooms_area_m2,
        rooms,
        spans_x: spans_x.to_vec(),
        spans_y: spans_y.to_vec(),
        underlay: floor
            .underlay
            .as_ref()
            .map(|u| format!("{} p.{}", u.pdf, u.page)),
        sketch_lines,
        elevations,
    }
}

/// 外壁 (`kind="exterior"`) が作る閉じた輪 (文書座標、複数可)。閉じていなければ理由を返す。
pub fn exterior_loops(plan: &Plan, floor: &Floor) -> Result<Vec<Vec<Pt>>, String> {
    let pts = points(plan, floor);
    let resolved: Vec<ResolvedWall<'_>> = floor
        .walls
        .iter()
        .filter_map(|w| {
            Some(ResolvedWall {
                wall: w,
                a: pts.resolve(&w.from)?,
                b: pts.resolve(&w.to)?,
            })
        })
        .collect();
    let refs: Vec<&ResolvedWall<'_>> = resolved.iter().collect();
    walk_exterior_loops(&floor.name, &refs)
}

/// 外壁が閉じた輪を作っていれば、その面積 (mm²、複数の輪は合計)。閉じていなければ注意を積んで None。
fn exterior_loop_area(
    fl: &str,
    walls: &[&ResolvedWall<'_>],
    warnings: &mut Vec<Issue>,
) -> Option<f64> {
    match walk_exterior_loops(fl, walls) {
        Ok(loops) => Some(loops.iter().map(|l| signed_area(l).abs()).sum()),
        Err(reason) => {
            warnings.push(Issue::new(reason));
            None
        }
    }
}

/// 外壁の輪をたどる。頂点は座標で同一視する (名前付きの点が通り芯の交点と重なっていても繋がる)。
fn walk_exterior_loops(fl: &str, walls: &[&ResolvedWall<'_>]) -> Result<Vec<Vec<Pt>>, String> {
    let ext: Vec<&ResolvedWall<'_>> = walls
        .iter()
        .copied()
        .filter(|w| w.wall.kind == WallKind::Exterior)
        .collect();
    if ext.is_empty() {
        return Err(format!(
            "階 {fl} に外壁 (kind=\"exterior\") がない。床面積を出せない"
        ));
    }
    let key = |p: Pt| ((p.x * 1000.0).round() as i64, (p.y * 1000.0).round() as i64);
    let mut adj: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, w) in ext.iter().enumerate() {
        adj.entry(key(w.a)).or_default().push(i);
        adj.entry(key(w.b)).or_default().push(i);
    }
    for (k, edges) in &adj {
        if edges.len() != 2 {
            let w = ext[edges[0]];
            let at = if key(w.a) == *k {
                &w.wall.from
            } else {
                &w.wall.to
            };
            return Err(format!(
                "階 {fl} の外壁が閉じていない ({at} に外壁が {} 本)。床面積を出せない",
                edges.len()
            ));
        }
    }
    let mut used = vec![false; ext.len()];
    let mut loops = Vec::new();
    for start in 0..ext.len() {
        if used[start] {
            continue;
        }
        let mut poly: Vec<Pt> = Vec::new();
        let mut cur = start;
        let mut at = key(ext[start].a);
        loop {
            used[cur] = true;
            let w = ext[cur];
            let (here, next) = if key(w.a) == at {
                (w.a, w.b)
            } else {
                (w.b, w.a)
            };
            poly.push(here);
            at = key(next);
            let Some(nxt) = adj[&at].iter().copied().find(|&i| i != cur) else {
                break;
            };
            if used[nxt] {
                break;
            }
            cur = nxt;
        }
        loops.push(poly);
    }
    Ok(loops)
}

#[cfg(test)]
mod tests {
    use super::{counts_as_floor_area, is_void_use};

    #[test]
    fn every_void_use_is_excluded_from_floor_area() {
        for use_ in ["void", "吹抜", "吹き抜け", " VOID ", " 吹抜 ", " 吹き抜け "] {
            assert!(is_void_use(Some(use_)), "{use_}");
            assert!(!counts_as_floor_area(Some(use_)), "{use_}");
        }
    }
}
