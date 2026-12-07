//! 規則の `check` 式を解釈する簡易 DSL
//!
//! 対応する構文:
//! - `subject.property OP literal` — 例: `railing.height_mm >= 1100`
//! - OP: `>=`, `<=`, `>`, `<`, `==`, `!=`
//!
//! 評価戦略:
//! - subject が複数要素を持つ場合 (例: railing)、**全要素が条件を満たす** と Pass
//! - 対象要素が空集合なら `NotApplicable` (「該当設備なし」)
//! - モデルにプロパティが存在しない場合は `Unknown` (「モデル未対応」)

use cad_core::Project;

use crate::compliance::CheckStatus;

/// `check` 式を評価
pub fn evaluate_check(project: &Project, expr: &str) -> CheckOutcome {
    let parsed = match parse_check(expr) {
        Some(p) => p,
        None => return CheckOutcome::unsupported("式を解釈できません"),
    };
    evaluate_parsed(project, &parsed)
}

/// 評価結果
#[derive(Debug, Clone)]
pub struct CheckOutcome {
    pub status: CheckStatus,
    pub message: Option<String>,
}

impl CheckOutcome {
    fn pass() -> Self {
        Self {
            status: CheckStatus::Pass,
            message: None,
        }
    }
    fn fail(msg: impl Into<String>) -> Self {
        Self {
            status: CheckStatus::Fail,
            message: Some(msg.into()),
        }
    }
    fn not_applicable(msg: impl Into<String>) -> Self {
        Self {
            status: CheckStatus::NotApplicable,
            message: Some(msg.into()),
        }
    }
    fn unsupported(msg: impl Into<String>) -> Self {
        Self {
            status: CheckStatus::Unknown,
            message: Some(msg.into()),
        }
    }
}

/// パース結果: 左辺 OP 右辺 (両辺は Expr)
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedCheck {
    pub left: Expr,
    pub op: CompareOp,
    pub right: Expr,
}

/// 式の項
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// 数値リテラル
    Literal(f64),
    /// subject.property アクセス
    SubjectProp { subject: String, property: String },
    /// 除算 (最も頻用)
    Div(Box<Expr>, Box<Expr>),
    /// 乗算
    Mul(Box<Expr>, Box<Expr>),
}

impl Expr {
    /// このExpr が参照する subject 名を列挙 (重複あり)
    pub fn referenced_subjects(&self) -> Vec<String> {
        match self {
            Expr::Literal(_) => Vec::new(),
            Expr::SubjectProp { subject, .. } => vec![subject.clone()],
            Expr::Div(a, b) | Expr::Mul(a, b) => {
                let mut v = a.referenced_subjects();
                v.extend(b.referenced_subjects());
                v
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOp {
    Ge,
    Le,
    Gt,
    Lt,
    Eq,
    Ne,
}

impl CompareOp {
    fn apply(&self, left: f64, right: f64) -> bool {
        match self {
            Self::Ge => left >= right,
            Self::Le => left <= right,
            Self::Gt => left > right,
            Self::Lt => left < right,
            Self::Eq => (left - right).abs() < 1e-9,
            Self::Ne => (left - right).abs() >= 1e-9,
        }
    }
}

/// 式文字列を ParsedCheck にパース
///
/// 対応構文:
/// - `subject.property OP expr`
/// - `expr OP subject.property`
/// - `expr` は `literal | subject.property | expr / expr | expr * expr`
///
/// 例: `space.floor_area_sqm >= space.floor_area_sqm / 7`
pub fn parse_check(s: &str) -> Option<ParsedCheck> {
    let s = s.trim();
    let ops: &[(&str, CompareOp)] = &[
        (">=", CompareOp::Ge),
        ("<=", CompareOp::Le),
        ("==", CompareOp::Eq),
        ("!=", CompareOp::Ne),
        (">", CompareOp::Gt),
        ("<", CompareOp::Lt),
    ];
    for (sym, op) in ops {
        if let Some(idx) = s.find(sym) {
            let left_str = s[..idx].trim();
            let right_str = s[idx + sym.len()..].trim();
            let left = parse_expr(left_str)?;
            let right = parse_expr(right_str)?;
            return Some(ParsedCheck {
                left,
                op: *op,
                right,
            });
        }
    }
    None
}

/// Expr をパース (`*` `/` はあるが `+` `-` は非対応、優先度は左結合)
fn parse_expr(s: &str) -> Option<Expr> {
    let s = s.trim();
    // `/` を右から探す (左結合、最外)
    if let Some(idx) = find_top_level_op(s, &['/', '*']) {
        let (op_char, left_str, right_str) = (
            s.as_bytes()[idx] as char,
            s[..idx].trim(),
            s[idx + 1..].trim(),
        );
        let left = parse_expr(left_str)?;
        let right = parse_expr(right_str)?;
        let expr = match op_char {
            '/' => Expr::Div(Box::new(left), Box::new(right)),
            '*' => Expr::Mul(Box::new(left), Box::new(right)),
            _ => return None,
        };
        return Some(expr);
    }
    parse_atom(s)
}

/// 最後 (右端) のトップレベル演算子を探す (左結合のため右から消費)
fn find_top_level_op(s: &str, ops: &[char]) -> Option<usize> {
    let bytes = s.as_bytes();
    for i in (0..bytes.len()).rev() {
        let c = bytes[i] as char;
        if ops.contains(&c) {
            return Some(i);
        }
    }
    None
}

fn parse_atom(s: &str) -> Option<Expr> {
    let s = s.trim();
    // 数値リテラル
    if let Ok(v) = s.parse::<f64>() {
        return Some(Expr::Literal(v));
    }
    // subject.property (property は chained でも可: `openings.len()` 等)
    if let Some((sub, prop)) = s.split_once('.') {
        let subject = sub.trim().to_string();
        let property = prop.trim().to_string();
        if !subject.is_empty() && !property.is_empty() {
            return Some(Expr::SubjectProp { subject, property });
        }
    }
    None
}

/// プロパティ文字列を正規化: `openings.len()` → `openings.len`
fn normalize_property(prop: &str) -> String {
    prop.trim().trim_end_matches("()").to_string()
}

/// パース済みチェックを Project に対して評価
///
/// 戦略:
/// - 両辺の subject 参照を集める
/// - 単一の subject (または subject 参照なし) の場合のみ評価
/// - 各インスタンスごとに左辺・右辺を評価、比較
/// - forall (全インスタンスが満たせば Pass)
fn evaluate_parsed(project: &Project, chk: &ParsedCheck) -> CheckOutcome {
    let subs: std::collections::HashSet<String> = chk
        .left
        .referenced_subjects()
        .into_iter()
        .chain(chk.right.referenced_subjects())
        .collect();

    if subs.len() > 1 {
        return CheckOutcome::unsupported(format!("複数 subject の混在 ({:?}) は非対応", subs));
    }

    let subject = subs.iter().next().cloned();
    match subject.as_deref() {
        None => {
            // 両辺リテラル
            let lv = evaluate_expr(&chk.left, None);
            let rv = evaluate_expr(&chk.right, None);
            match (lv, rv) {
                (Some(l), Some(r)) => {
                    if chk.op.apply(l, r) {
                        CheckOutcome::pass()
                    } else {
                        CheckOutcome::fail(format!("{} not {:?} {}", l, chk.op, r))
                    }
                }
                _ => CheckOutcome::unsupported("式評価失敗"),
            }
        }
        Some("railing") => evaluate_with_railings(project, chk),
        Some("space") => evaluate_with_spaces(project, chk),
        Some("building") => evaluate_with_buildings(project, chk),
        Some("site") => evaluate_with_sites(project, chk),
        Some("floor") => evaluate_with_floors(project, chk),
        Some("corridor") => evaluate_with_corridors(project, chk),
        Some("stair") => evaluate_with_stairs(project, chk),
        Some("fire_compartment") => evaluate_with_fire_compartments(project, chk),
        Some(other) if matches!(other, "opening" | "smoke_zone") => {
            CheckOutcome::not_applicable(format!("subject `{}` は Project に未統合", other))
        }
        Some(other) => CheckOutcome::unsupported(format!("未知の subject `{}`", other)),
    }
}

/// Expr を評価: cur = 現在の subject インスタンス (プロパティ提供者)
fn evaluate_expr(expr: &Expr, cur: Option<&dyn PropFetcher>) -> Option<f64> {
    match expr {
        Expr::Literal(v) => Some(*v),
        Expr::SubjectProp { subject, property } => cur.and_then(|f| f.fetch(subject, property)),
        Expr::Div(a, b) => {
            let av = evaluate_expr(a, cur)?;
            let bv = evaluate_expr(b, cur)?;
            if bv.abs() < 1e-12 {
                return None;
            }
            Some(av / bv)
        }
        Expr::Mul(a, b) => {
            let av = evaluate_expr(a, cur)?;
            let bv = evaluate_expr(b, cur)?;
            Some(av * bv)
        }
    }
}

/// プロパティ取得 trait
trait PropFetcher {
    fn fetch(&self, subject: &str, property: &str) -> Option<f64>;
    fn label(&self) -> String;
}

struct RailingF<'a>(&'a cad_core::Railing);
impl PropFetcher for RailingF<'_> {
    fn fetch(&self, subject: &str, property: &str) -> Option<f64> {
        if subject != "railing" {
            return None;
        }
        match property {
            "height_mm" | "height" => Some(self.0.height),
            _ => None,
        }
    }
    fn label(&self) -> String {
        format!("Railing `{}`", self.0.symbol)
    }
}

struct SpaceF<'a> {
    space: &'a cad_core::Space,
    floor: &'a cad_core::Floor,
}
impl PropFetcher for SpaceF<'_> {
    fn fetch(&self, subject: &str, property: &str) -> Option<f64> {
        if subject != "space" {
            return None;
        }
        match normalize_property(property).as_str() {
            "floor_area_sqm" => Some(self.space.floor_area()),
            "area_sqm" => Some(self.space.area()),
            "ceiling_height_mm" | "ceiling_height" => self.space.ceiling_height,
            "daylight_effective_area_sqm" => {
                sum_opening_area(self, |o| o.daylight_effective_area())
            }
            "ventilation_effective_area_sqm" => {
                sum_opening_area(self, |o| o.ventilation_effective_area())
            }
            "smoke_exhaust_effective_area_sqm" => {
                sum_opening_area(self, |o| o.smoke_exhaust_effective_area())
            }
            _ => None,
        }
    }
    fn label(&self) -> String {
        format!("Space `{}`", self.space.name)
    }
}

/// Space の壁に属する開口部の有効面積を集計
fn sum_opening_area(sf: &SpaceF<'_>, area_fn: impl Fn(&cad_core::Opening) -> f64) -> Option<f64> {
    let openings: Vec<&cad_core::Opening> = sf
        .floor
        .openings
        .iter()
        .filter(|o| sf.space.wall_ids.contains(&o.wall_id))
        .collect();
    if openings.is_empty() {
        // 開口部データなし → モデル未対応として扱う
        return None;
    }
    Some(openings.iter().map(|o| area_fn(o)).sum())
}

/// 廊下 (Space.use_type==Hallway)
struct CorridorF<'a>(&'a cad_core::Space);
impl PropFetcher for CorridorF<'_> {
    fn fetch(&self, subject: &str, property: &str) -> Option<f64> {
        if subject != "corridor" {
            return None;
        }
        match property {
            "width_mm" => min_side_of_boundary(&self.0.boundary),
            _ => None,
        }
    }
    fn label(&self) -> String {
        format!("廊下 `{}`", self.0.name)
    }
}

/// 防火区画
struct FireCompartmentF<'a>(&'a cad_core::FireCompartment);
impl PropFetcher for FireCompartmentF<'_> {
    fn fetch(&self, subject: &str, property: &str) -> Option<f64> {
        if subject != "fire_compartment" {
            return None;
        }
        match property {
            "area_sqm" => Some(self.0.area()),
            _ => None,
        }
    }
    fn label(&self) -> String {
        format!("防火区画 `{}`", self.0.symbol)
    }
}

fn min_side_of_boundary(pts: &[cad_core::Point2D]) -> Option<f64> {
    if pts.len() < 2 {
        return None;
    }
    let mut min = f64::INFINITY;
    for w in pts.windows(2) {
        let d = w[0].distance_to(&w[1]);
        if d < min {
            min = d;
        }
    }
    // 閉じる辺 (最後→最初)
    if pts.len() >= 3 {
        let d = pts[pts.len() - 1].distance_to(&pts[0]);
        if d < min {
            min = d;
        }
    }
    if min.is_finite() { Some(min) } else { None }
}

struct BuildingF<'a>(&'a cad_core::Building);
impl PropFetcher for BuildingF<'_> {
    fn fetch(&self, subject: &str, property: &str) -> Option<f64> {
        if subject != "building" {
            return None;
        }
        match normalize_property(property).as_str() {
            "floor_count" | "floors.len" => Some(self.0.floors.len() as f64),
            "total_floor_area_sqm" => Some(self.0.total_floor_area()),
            "building_area_zones.len" => Some(self.0.building_area_zones.len() as f64),
            "grid.x_axes.len" => Some(self.0.grid.x_axes.len() as f64),
            "grid.y_axes.len" => Some(self.0.grid.y_axes.len() as f64),
            _ => None,
        }
    }
    fn label(&self) -> String {
        format!("Building `{}`", self.0.name)
    }
}

struct SiteF<'a>(&'a cad_core::Site);
impl PropFetcher for SiteF<'_> {
    fn fetch(&self, subject: &str, property: &str) -> Option<f64> {
        if subject != "site" {
            return None;
        }
        match normalize_property(property).as_str() {
            "boundary_count" | "boundaries.len" => Some(self.0.boundaries.len() as f64),
            "north_direction_deg" => Some(self.0.north_direction_deg),
            _ => None,
        }
    }
    fn label(&self) -> String {
        format!("Site `{}`", self.0.name)
    }
}

/// Floor — `.len()` 構文で各コレクションサイズを取得
struct FloorF<'a>(&'a cad_core::Floor);
impl PropFetcher for FloorF<'_> {
    fn fetch(&self, subject: &str, property: &str) -> Option<f64> {
        if subject != "floor" {
            return None;
        }
        match normalize_property(property).as_str() {
            "walls.len" => Some(self.0.walls.len() as f64),
            "openings.len" => Some(self.0.openings.len() as f64),
            "spaces.len" => Some(self.0.spaces.len() as f64),
            "area_zones.len" => Some(self.0.area_zones.len() as f64),
            "fire_compartments.len" => Some(self.0.fire_compartments.len() as f64),
            "railings.len" => Some(self.0.railings.len() as f64),
            _ => None,
        }
    }
    fn label(&self) -> String {
        format!("Floor `{}`", self.0.name)
    }
}

fn evaluate_with_railings(project: &Project, chk: &ParsedCheck) -> CheckOutcome {
    let Some(site) = project.primary_site() else {
        return CheckOutcome::not_applicable("primary site なし");
    };
    let items: Vec<_> = site
        .buildings
        .iter()
        .flat_map(|b| b.floors.iter())
        .flat_map(|f| f.railings.iter())
        .collect();
    if items.is_empty() {
        return CheckOutcome::not_applicable("Railing データなし");
    }
    eval_forall(chk, items.iter().map(|r| RailingF(r)))
}

fn evaluate_with_spaces(project: &Project, chk: &ParsedCheck) -> CheckOutcome {
    let Some(site) = project.primary_site() else {
        return CheckOutcome::not_applicable("primary site なし");
    };
    let mut items: Vec<SpaceF<'_>> = Vec::new();
    for building in &site.buildings {
        for floor in &building.floors {
            for space in &floor.spaces {
                items.push(SpaceF { space, floor });
            }
        }
    }
    if items.is_empty() {
        return CheckOutcome::not_applicable("Space データなし");
    }
    eval_forall(chk, items.into_iter())
}

fn evaluate_with_buildings(project: &Project, chk: &ParsedCheck) -> CheckOutcome {
    let Some(site) = project.primary_site() else {
        return CheckOutcome::not_applicable("primary site なし");
    };
    if site.buildings.is_empty() {
        return CheckOutcome::not_applicable("建物データなし");
    }
    eval_forall(chk, site.buildings.iter().map(BuildingF))
}

fn evaluate_with_sites(project: &Project, chk: &ParsedCheck) -> CheckOutcome {
    if project.sites.is_empty() {
        return CheckOutcome::not_applicable("敷地データなし");
    }
    eval_forall(chk, project.sites.iter().map(SiteF))
}

fn evaluate_with_floors(project: &Project, chk: &ParsedCheck) -> CheckOutcome {
    let Some(site) = project.primary_site() else {
        return CheckOutcome::not_applicable("primary site なし");
    };
    let items: Vec<_> = site
        .buildings
        .iter()
        .flat_map(|b| b.floors.iter())
        .collect();
    if items.is_empty() {
        return CheckOutcome::not_applicable("Floor データなし");
    }
    eval_forall(chk, items.iter().map(|f| FloorF(f)))
}

fn evaluate_with_corridors(project: &Project, chk: &ParsedCheck) -> CheckOutcome {
    let Some(site) = project.primary_site() else {
        return CheckOutcome::not_applicable("primary site なし");
    };
    let items: Vec<_> = site
        .buildings
        .iter()
        .flat_map(|b| b.floors.iter())
        .flat_map(|f| f.spaces.iter())
        .filter(|s| matches!(s.use_type, cad_core::SpaceUseType::Hallway))
        .collect();
    if items.is_empty() {
        return CheckOutcome::not_applicable("廊下 Space なし");
    }
    // boundary が空の廊下が含まれる可能性: 現状 PDF パーサーは位置のみで boundary 未構築
    let has_boundary = items.iter().any(|s| s.boundary.len() >= 2);
    if !has_boundary {
        return CheckOutcome::not_applicable(
            "廊下 Space の boundary 未構築 (PDF パーサーが領域抽出未対応)",
        );
    }
    eval_forall(chk, items.iter().map(|s| CorridorF(s)))
}

fn evaluate_with_stairs(project: &Project, _chk: &ParsedCheck) -> CheckOutcome {
    let Some(site) = project.primary_site() else {
        return CheckOutcome::not_applicable("primary site なし");
    };
    let items: Vec<_> = site
        .buildings
        .iter()
        .flat_map(|b| b.floors.iter())
        .flat_map(|f| f.spaces.iter())
        .filter(|s| matches!(s.use_type, cad_core::SpaceUseType::Stairway))
        .collect();
    if items.is_empty() {
        return CheckOutcome::not_applicable("階段 Space なし");
    }
    // tread_mm/riser_mm はモデル未対応
    CheckOutcome::not_applicable(
        "階段の踏面/蹴上は Space モデルに未格納 (将来 Stair サブモデル追加)",
    )
}

fn evaluate_with_fire_compartments(project: &Project, chk: &ParsedCheck) -> CheckOutcome {
    let Some(site) = project.primary_site() else {
        return CheckOutcome::not_applicable("primary site なし");
    };
    let items: Vec<_> = site
        .buildings
        .iter()
        .flat_map(|b| b.floors.iter())
        .flat_map(|f| f.fire_compartments.iter())
        .collect();
    if items.is_empty() {
        return CheckOutcome::not_applicable("防火区画データなし");
    }
    eval_forall(chk, items.iter().map(|fc| FireCompartmentF(fc)))
}

fn eval_forall<F: PropFetcher>(chk: &ParsedCheck, iter: impl Iterator<Item = F>) -> CheckOutcome {
    for item in iter {
        let l = evaluate_expr(&chk.left, Some(&item));
        let r = evaluate_expr(&chk.right, Some(&item));
        match (l, r) {
            (Some(lv), Some(rv)) => {
                if !chk.op.apply(lv, rv) {
                    return CheckOutcome::fail(format!(
                        "{} の左辺={:.2} {:?} 右辺={:.2} を満たさない",
                        item.label(),
                        lv,
                        chk.op,
                        rv
                    ));
                }
            }
            _ => {
                // プロパティ取得失敗 = モデル未対応 → NotApplicable
                return CheckOutcome::not_applicable(format!(
                    "{} のプロパティがモデル未対応",
                    item.label()
                ));
            }
        }
    }
    CheckOutcome::pass()
}

/// rule の `applicable_to` と sample_category を照合
pub fn is_applicable_to_category(applicable_to: &[String], sample_category: &str) -> bool {
    if applicable_to.is_empty() {
        return true;
    }
    applicable_to
        .iter()
        .any(|a| category_matches(a, sample_category))
}

fn category_matches(rule_cat: &str, sample_cat: &str) -> bool {
    // 正規化: residential-multi/single のような細分類は residential に属する
    let sample_base = match sample_cat {
        c if c.starts_with("residential") => "residential",
        c if c.starts_with("commercial") => "commercial",
        other => other,
    };
    let rule_base = match rule_cat {
        c if c.starts_with("residential") => "residential",
        c if c.starts_with("commercial") => "commercial",
        other => other,
    };
    rule_base == sample_base || rule_cat == sample_cat
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_ge() {
        let p = parse_check("railing.height_mm >= 1100").unwrap();
        match p.left {
            Expr::SubjectProp { subject, property } => {
                assert_eq!(subject, "railing");
                assert_eq!(property, "height_mm");
            }
            _ => panic!("expected SubjectProp"),
        }
        assert_eq!(p.op, CompareOp::Ge);
        assert_eq!(p.right, Expr::Literal(1100.0));
    }

    #[test]
    fn parse_lt() {
        let p = parse_check("stair.riser_mm <= 200").unwrap();
        assert_eq!(p.op, CompareOp::Le);
        assert_eq!(p.right, Expr::Literal(200.0));
    }

    #[test]
    fn parse_no_subject() {
        assert!(parse_check("just a text").is_none());
    }

    #[test]
    fn parse_division_expression() {
        // `space.floor_area_sqm / 7` 形式をパースできる
        let p = parse_check("space.daylight_effective_area_sqm >= space.floor_area_sqm / 7")
            .expect("parse");
        // 右辺は Div(SubjectProp, Literal(7))
        match &p.right {
            Expr::Div(a, b) => {
                assert!(matches!(a.as_ref(), Expr::SubjectProp { .. }));
                assert_eq!(**b, Expr::Literal(7.0));
            }
            _ => panic!("expected Div"),
        }
    }

    #[test]
    fn parse_chained_method_call() {
        let p = parse_check("floor.openings.len() > 0").unwrap();
        match &p.left {
            Expr::SubjectProp { subject, property } => {
                assert_eq!(subject, "floor");
                assert_eq!(property, "openings.len()");
            }
            _ => panic!("expected SubjectProp"),
        }
        assert_eq!(p.op, CompareOp::Gt);
    }

    #[test]
    fn normalize_property_strips_parens() {
        assert_eq!(normalize_property("openings.len()"), "openings.len");
        assert_eq!(normalize_property("walls.len"), "walls.len");
    }

    #[test]
    fn parse_literal_only() {
        let p = parse_check("10 >= 5").unwrap();
        assert_eq!(p.left, Expr::Literal(10.0));
        assert_eq!(p.right, Expr::Literal(5.0));
    }

    #[test]
    fn compare_op_apply() {
        assert!(CompareOp::Ge.apply(10.0, 5.0));
        assert!(!CompareOp::Ge.apply(5.0, 10.0));
        assert!(CompareOp::Le.apply(5.0, 10.0));
        assert!(CompareOp::Eq.apply(1.0, 1.0));
        assert!(CompareOp::Ne.apply(1.0, 2.0));
    }

    #[test]
    fn is_applicable_various() {
        assert!(is_applicable_to_category(&[], "commercial"));
        assert!(is_applicable_to_category(
            &["commercial".into()],
            "commercial"
        ));
        assert!(!is_applicable_to_category(
            &["residential".into()],
            "commercial"
        ));
        // residential-multi は residential にマッチ
        assert!(is_applicable_to_category(
            &["residential-multi".into()],
            "residential"
        ));
        assert!(is_applicable_to_category(
            &["commercial".into(), "residential".into()],
            "residential"
        ));
    }

    #[test]
    fn evaluate_railing_empty_is_na() {
        use cad_core::*;
        let mut project = Project::new("T");
        let mut site = Site::new("S");
        site.buildings.push(Building::new("B"));
        project.sites.push(site);
        let chk = parse_check("railing.height_mm >= 1100").unwrap();
        let r = evaluate_parsed(&project, &chk);
        assert_eq!(r.status, CheckStatus::NotApplicable);
    }

    #[test]
    fn evaluate_literal_only() {
        use cad_core::Project;
        let project = Project::new("T");
        let chk = parse_check("10 >= 5").unwrap();
        let r = evaluate_parsed(&project, &chk);
        assert_eq!(r.status, CheckStatus::Pass);

        let chk2 = parse_check("5 >= 10").unwrap();
        let r2 = evaluate_parsed(&project, &chk2);
        assert_eq!(r2.status, CheckStatus::Fail);
    }

    #[test]
    fn evaluate_space_with_division() {
        use cad_core::*;
        let mut project = Project::new("T");
        let mut site = Site::new("S");
        let mut building = Building::new("B");
        let mut floor = Floor::new("1F", 0.0, 2900.0);
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(7000.0, 0.0),
            Point2D::new(7000.0, 7000.0),
            Point2D::new(0.0, 7000.0),
        ];
        // Space 49sqm
        let mut space = Space::new("居間", boundary, SpaceUseType::LivingRoom);
        space.ceiling_height = Some(2400.0);
        floor.spaces.push(space);
        building.add_floor(floor);
        site.buildings.push(building);
        project.sites.push(site);

        // floor_area / 7 = 49 / 7 = 7.0
        // 左辺も space.floor_area_sqm で 49 → 49 >= 7 で Pass
        let chk = parse_check("space.floor_area_sqm >= space.floor_area_sqm / 7").unwrap();
        let r = evaluate_parsed(&project, &chk);
        assert_eq!(r.status, CheckStatus::Pass);
    }

    #[test]
    fn void_floor_area_is_zero_while_boundary_area_is_preserved() {
        // C2: 設計記録。空隙を床量として規則へ渡さない。
        let floor = cad_core::Floor::new("1F", 0.0, 3000.0);
        let space = cad_core::Space::new(
            "void",
            vec![
                cad_core::Point2D::new(0.0, 0.0),
                cad_core::Point2D::new(6000.0, 0.0),
                cad_core::Point2D::new(6000.0, 6000.0),
                cad_core::Point2D::new(0.0, 6000.0),
            ],
            cad_core::SpaceUseType::Void,
        );
        let properties = SpaceF {
            space: &space,
            floor: &floor,
        };
        assert_eq!(properties.fetch("space", "floor_area_sqm"), Some(0.0));
        assert_eq!(properties.fetch("space", "area_sqm"), Some(36.0));
    }
}
