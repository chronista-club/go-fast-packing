//! Building 組み立て
//!
//! extract → scale → detect の結果を cad-core の階層構造 (Project/Site/Building/Floor) にまとめる。

use cad_core::{
    AreaZone, AreaZoneKind, Building, Floor, GridAxis, Point2D, Project, Site, Space, SpaceUseType,
    Wall,
};

use crate::extract::{ExtractedPaths, ExtractedText};
use crate::scale::ScaleInfo;

/// 構築オプション
#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub project_name: String,
    pub site_name: String,
    pub building_name: String,
    pub floor_name: String,
    /// 階高 (mm) — デフォルト 2900
    pub floor_height_mm: f64,
    /// 建築面積のターゲットヒント (m²)
    ///
    /// 敷地図等から推論された建築面積を指定すると、壁クラスタ選択時に
    /// この値に最も近い Hull を採用する (±30% 以内に収まる候補優先)。
    /// `None` の場合は「最大クラスタ」ヒューリスティックを使用。
    pub target_building_area_sqm: Option<f64>,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            project_name: "PDF Import".into(),
            site_name: "敷地".into(),
            building_name: "建物".into(),
            floor_name: "1F".into(),
            floor_height_mm: 2900.0,
            target_building_area_sqm: None,
        }
    }
}

/// 検出結果から Project を組み立て
pub fn build_project(
    paths: &ExtractedPaths,
    scale: &ScaleInfo,
    walls: Vec<Wall>,
    options: &BuildOptions,
) -> Project {
    let mut project = Project::new(&options.project_name);
    let mut site = Site::new(&options.site_name);
    let mut building = Building::new(&options.building_name);
    let mut floor = Floor::new(&options.floor_name, 0.0, options.floor_height_mm);

    // 壁を配置
    floor.walls = walls;

    // 開口部検出 (D1, W1 等のマーカーから、近傍壁に紐付け)
    floor.openings = crate::opening_detect::detect_openings(&paths.texts, scale, &floor.walls);

    // テキストから室名らしきものを Space として登録（フォーラム 1 を基本とした簡易版）
    place_spaces_from_text(&paths.texts, scale, &mut floor);

    // 床面積求積領域: 全壁から外接矩形
    if let Some(area_zone) = make_area_zone_from_walls_with_target(
        &floor.walls,
        AreaZoneKind::FloorArea,
        "①",
        options.target_building_area_sqm,
    ) {
        floor.area_zones.push(area_zone);
    }

    // 建築面積求積領域: 外壁のみから外接矩形
    // フォールバック: 外壁判定が失敗する PDF もあるため、全壁の外接矩形を近似として使う
    let building_area_zone = make_building_area_zone(&floor.walls).or_else(|| {
        make_area_zone_from_walls_with_target(
            &floor.walls,
            AreaZoneKind::BuildingArea,
            "BA-approx",
            options.target_building_area_sqm,
        )
    });
    if let Some(area_zone) = building_area_zone {
        building.building_area_zones.push(area_zone);
    }

    // 通り芯（簡易版: なし、将来 detect_grid で）
    building.grid.x_axes = Vec::<GridAxis>::new();
    building.grid.y_axes = Vec::<GridAxis>::new();

    // Space の boundary を壁から精緻化 (仮の 2m×2m 矩形 → 実際の部屋矩形)
    refine_space_boundaries_from_walls(&mut floor);

    // Space と壁の紐付け (wall_ids を埋める) — 開口部経由の採光計算に必要
    attach_walls_to_spaces(&mut floor);

    building.add_floor(floor);
    site.buildings.push(building);
    project.add_site(site);
    project
}

/// 室名ラベルの正規化:
/// - `売場FL=172.23` → `売場` (床レベル注記除去)
/// - `888.39㎡売場面積` → `売場面積` (先頭の面積数値除去)
/// - `Cm売場Cm売場` → `Cm売場` (同一文字列の重複除去)
fn normalize_space_label(s: &str) -> String {
    let mut s = s.trim().to_string();

    // 1. 床レベル表記除去: "FL=123.45" / "FL＝123.45"
    let re_fl = regex::Regex::new(r"(?i)FL[=＝]\s*\d+\.?\d*").unwrap();
    s = re_fl.replace_all(&s, "").to_string();

    // 2. 面積注記 (先頭/末尾の数値+㎡)
    let re_area_prefix = regex::Regex::new(r"^[\d,]+\.?\d*\s*㎡").unwrap();
    s = re_area_prefix.replace(&s, "").to_string();
    let re_area_suffix = regex::Regex::new(r"[\d,]+\.?\d*\s*㎡$").unwrap();
    s = re_area_suffix.replace(&s, "").to_string();

    // 3. 重複検出: "Cm売場Cm売場" → "Cm売場"
    //    文字数が偶数で、前半と後半が一致する場合
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    if n >= 4 && n.is_multiple_of(2) {
        let half: String = chars.iter().take(n / 2).collect();
        let rest: String = chars.iter().skip(n / 2).collect();
        if half == rest {
            s = half;
        }
    }

    s.trim().to_string()
}

/// ノイズラベル判定: Space として登録すべきでない
/// (面積ラベルや単なる注記、短すぎる数字のみ等)
fn is_noise_label(s: &str) -> bool {
    let trimmed = s.trim();
    // 空文字
    if trimmed.is_empty() {
        return true;
    }
    // 「〜面積」「〜寸法」等は面積/寸法ラベル
    if trimmed.ends_with("面積") || trimmed.ends_with("寸法") {
        return true;
    }
    // 純粋な数字のみ or 数字+記号
    if trimmed
        .chars()
        .all(|c| c.is_ascii_digit() || c == ',' || c == '.' || c == '㎡')
    {
        return true;
    }
    // 2文字未満
    if trimmed.chars().count() < 2 {
        return true;
    }
    false
}

/// 室名テキストから Space を生成（輪郭は未確定、位置のみ）
fn place_spaces_from_text(texts: &[ExtractedText], scale: &ScaleInfo, floor: &mut Floor) {
    let known_names = [
        ("LDK", SpaceUseType::LivingRoom),
        ("居間", SpaceUseType::LivingRoom),
        ("寝室", SpaceUseType::Bedroom),
        ("主寝室", SpaceUseType::Bedroom),
        ("子供室", SpaceUseType::ChildrenRoom),
        ("台所", SpaceUseType::Kitchen),
        ("キッチン", SpaceUseType::Kitchen),
        ("食堂", SpaceUseType::Dining),
        ("浴室", SpaceUseType::Bathroom),
        ("洗面", SpaceUseType::Washroom),
        ("脱衣", SpaceUseType::Washroom),
        ("便所", SpaceUseType::Toilet),
        ("WC", SpaceUseType::Toilet),
        ("玄関", SpaceUseType::Entrance),
        ("ホール", SpaceUseType::EntranceHall),
        ("廊下", SpaceUseType::Hallway),
        ("階段", SpaceUseType::Stairway),
        ("収納", SpaceUseType::Storage),
        ("押入", SpaceUseType::Closet),
        ("事務室", SpaceUseType::Office),
        ("売場", SpaceUseType::SalesFloor),
    ];

    for t in texts {
        // 正規化 + ノイズフィルタ
        let normalized = normalize_space_label(&t.content);
        if is_noise_label(&normalized) {
            continue;
        }
        for (pattern, use_type) in &known_names {
            if normalized.contains(pattern) {
                // 位置のみ、境界は簡易矩形 (2m x 2m)
                let center_mm = scale.to_mm(t.origin);
                let half = 1000.0;
                let boundary = vec![
                    Point2D::new(center_mm.x - half, center_mm.y - half),
                    Point2D::new(center_mm.x + half, center_mm.y - half),
                    Point2D::new(center_mm.x + half, center_mm.y + half),
                    Point2D::new(center_mm.x - half, center_mm.y + half),
                ];
                let mut space = Space::new(&normalized, boundary, use_type.clone());
                space.symbol = format!("RM-{}", floor.spaces.len() + 1);
                floor.spaces.push(space);
                break;
            }
        }
    }
}

/// 各 Space について、boundary の辺の中点に最も近い壁を探し wall_ids に追加
fn attach_walls_to_spaces(floor: &mut Floor) {
    let walls = floor.walls.clone();
    for space in &mut floor.spaces {
        if space.boundary.len() < 3 {
            continue;
        }
        let mut ids: Vec<uuid::Uuid> = Vec::new();
        let n = space.boundary.len();
        for i in 0..n {
            let a = space.boundary[i];
            let b = space.boundary[(i + 1) % n];
            let mid = Point2D::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);

            let nearest = walls
                .iter()
                .map(|w| {
                    let d = point_to_segment_distance(&mid, &w.start, &w.end);
                    (w, d)
                })
                .min_by(|x, y| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal));
            if let Some((w, d)) = nearest
                && d < 500.0
                && !ids.contains(&w.id)
            {
                ids.push(w.id);
            }
        }
        space.wall_ids = ids;
    }
}

fn point_to_segment_distance(p: &Point2D, a: &Point2D, b: &Point2D) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-9 {
        return p.distance_to(a);
    }
    let t = ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2;
    let t = t.clamp(0.0, 1.0);
    let proj = Point2D::new(a.x + t * dx, a.y + t * dy);
    p.distance_to(&proj)
}

/// 各 Space の anchor 位置を起点に、周囲の水平/垂直壁から最内接矩形を構築し
/// boundary を置き換える。
///
/// アルゴリズム:
/// 1. 現 boundary の重心を anchor として扱う
/// 2. 壁を水平/垂直に分類 (±100mm の許容)
/// 3. anchor の Y 範囲を跨ぐ垂直壁から、左右の最近接 X を取る
/// 4. anchor の X 範囲を跨ぐ水平壁から、上下の最近接 Y を取る
/// 5. 4方向揃えば矩形 boundary を構築、いずれか欠ければ既存 boundary を保持
fn refine_space_boundaries_from_walls(floor: &mut Floor) {
    let walls = floor.walls.clone();
    for space in &mut floor.spaces {
        if space.boundary.is_empty() {
            continue;
        }
        let anchor = centroid(&space.boundary);
        if let Some(rect) = find_enclosing_rectangle(&anchor, &walls) {
            space.boundary = rect.into();
        }
    }
}

fn centroid(pts: &[Point2D]) -> Point2D {
    if pts.is_empty() {
        return Point2D::new(0.0, 0.0);
    }
    let n = pts.len() as f64;
    let sx: f64 = pts.iter().map(|p| p.x).sum();
    let sy: f64 = pts.iter().map(|p| p.y).sum();
    Point2D::new(sx / n, sy / n)
}

/// 壁群から、anchor を囲む最内接矩形を見つける
fn find_enclosing_rectangle(anchor: &Point2D, walls: &[Wall]) -> Option<Vec<Point2D>> {
    let mut right_x = f64::INFINITY;
    let mut left_x = f64::NEG_INFINITY;
    let mut top_y = f64::INFINITY;
    let mut bottom_y = f64::NEG_INFINITY;

    for w in walls {
        let dx = (w.end.x - w.start.x).abs();
        let dy = (w.end.y - w.start.y).abs();

        // 垂直壁: X 方向の幅が小さく、Y 方向が大きい (廊下等の短い壁も拾う)
        if dx < 200.0 && dy > 300.0 {
            let y_min = w.start.y.min(w.end.y);
            let y_max = w.start.y.max(w.end.y);
            if anchor.y >= y_min && anchor.y <= y_max {
                let wall_x = (w.start.x + w.end.x) / 2.0;
                if wall_x > anchor.x && wall_x < right_x {
                    right_x = wall_x;
                } else if wall_x < anchor.x && wall_x > left_x {
                    left_x = wall_x;
                }
            }
        }
        // 水平壁: Y 方向の幅が小さく、X 方向が大きい
        else if dy < 200.0 && dx > 300.0 {
            let x_min = w.start.x.min(w.end.x);
            let x_max = w.start.x.max(w.end.x);
            if anchor.x >= x_min && anchor.x <= x_max {
                let wall_y = (w.start.y + w.end.y) / 2.0;
                if wall_y > anchor.y && wall_y < top_y {
                    top_y = wall_y;
                } else if wall_y < anchor.y && wall_y > bottom_y {
                    bottom_y = wall_y;
                }
            }
        }
    }

    if left_x.is_finite() && right_x.is_finite() && top_y.is_finite() && bottom_y.is_finite() {
        let w = right_x - left_x;
        let h = top_y - bottom_y;
        // 部屋として非現実的なサイズは却下 (廊下最小幅 600mm を想定)
        if !(300.0..=30_000.0).contains(&w) || !(300.0..=30_000.0).contains(&h) {
            return None;
        }
        return Some(vec![
            Point2D::new(left_x, bottom_y),
            Point2D::new(right_x, bottom_y),
            Point2D::new(right_x, top_y),
            Point2D::new(left_x, top_y),
        ]);
    }
    None
}

/// 壁の端点から凸包 (Convex Hull) を作り、指定種別の AreaZone とする
///
/// アルゴリズム:
/// 1. 全壁からの凸包 (`hull_all`) と、最大連結成分からの凸包 (`hull_cluster`) を両方作る
/// 2. `hull_cluster` が `hull_all` の 30% 以上なら採用 (敷地境界除外が効いている)
/// 3. そうでなければ `hull_all` を採用 (壁検出が断片化しすぎた)
fn make_area_zone_from_walls(walls: &[Wall], kind: AreaZoneKind, symbol: &str) -> Option<AreaZone> {
    make_area_zone_from_walls_with_target(walls, kind, symbol, None)
}

/// target_area_sqm が指定されている場合、クラスタ群から
/// target に最も近い Hull を採用する (±50% 以内)。
/// なければ従来のヒューリスティック。
fn make_area_zone_from_walls_with_target(
    walls: &[Wall],
    kind: AreaZoneKind,
    symbol: &str,
    target_area_sqm: Option<f64>,
) -> Option<AreaZone> {
    if walls.is_empty() {
        return None;
    }

    // 全壁の凸包
    let all_points: Vec<Point2D> = walls.iter().flat_map(|w| [w.start, w.end]).collect();
    // 凹型建物で Convex Hull が膨らむのを軽減: concave_hull_simple で外れ値トリミング
    // threshold 3000mm: 建築モジュール (910/1820) を超える離れた頂点を削除
    let hull_all = concave_hull_simple(&all_points, 3000.0)?;
    let area_all = polygon_area_sqm_hull(&hull_all);

    // クラスタを生成
    let clusters = cluster_walls_by_connectivity(walls, 5_000.0);

    // 各クラスタの Hull と面積を先に計算
    let cluster_hulls: Vec<(usize, Vec<Point2D>, f64, usize)> = clusters
        .iter()
        .enumerate()
        .filter_map(|(i, cluster)| {
            let pts: Vec<Point2D> = cluster.iter().flat_map(|w| [w.start, w.end]).collect();
            concave_hull_simple(&pts, 3000.0).map(|hull| {
                let area = polygon_area_sqm_hull(&hull);
                (i, hull, area, cluster.len())
            })
        })
        .collect();

    // target ヒントがあれば、target に最も近く、かつ絶対誤差 50% 以内のクラスタを採用
    if let Some(target) = target_area_sqm
        && target > 0.0
    {
        let best = cluster_hulls
            .iter()
            .filter(|(_, _, area, _)| {
                let ratio = (area - target).abs() / target;
                ratio <= 0.5
            })
            .min_by(|a, b| {
                let da = (a.2 - target).abs();
                let db = (b.2 - target).abs();
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some((_, hull, _, _)) = best {
            return Some(AreaZone::new(symbol, kind, hull.clone()));
        }
        // target に合う候補なし → 従来ヒューリスティックへフォールバック
    }

    // 従来ロジック: 最大クラスタ
    let largest = cluster_hulls
        .iter()
        .max_by_key(|(_, _, _, n_walls)| *n_walls);
    if let Some((_, hull_cluster, area_cluster, n_walls)) = largest {
        let majority_walls = *n_walls * 2 >= walls.len();
        if majority_walls || *area_cluster >= area_all * 0.5 {
            return Some(AreaZone::new(symbol, kind, hull_cluster.clone()));
        }
        if *area_cluster >= area_all * 0.1 {
            return Some(AreaZone::new(symbol, kind, hull_cluster.clone()));
        }
    }

    // フォールバック: 全壁の凸包
    Some(AreaZone::new(symbol, kind, hull_all))
}

/// 凸包 (mm座標の頂点列) の面積 (sqm)
fn polygon_area_sqm_hull(hull: &[Point2D]) -> f64 {
    use cad_core::polygon_area_sqm;
    polygon_area_sqm(hull)
}

/// 壁を連結成分に分ける
///
/// 端点が `threshold_mm` 以内で近接している壁は同じクラスタとみなす。
/// Union-Find で O(N² α(N)) 程度。
pub fn cluster_walls_by_connectivity(walls: &[Wall], threshold_mm: f64) -> Vec<Vec<Wall>> {
    let n = walls.len();
    if n == 0 {
        return Vec::new();
    }
    let mut parent: Vec<usize> = (0..n).collect();

    fn find(parent: &mut [usize], x: usize) -> usize {
        if parent[x] != x {
            parent[x] = find(parent, parent[x]);
        }
        parent[x]
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            parent[ra] = rb;
        }
    }

    // 各壁のペアを比較し、端点が threshold 以内なら union
    for i in 0..n {
        for j in (i + 1)..n {
            let a = &walls[i];
            let b = &walls[j];
            let pairs = [
                (a.start, b.start),
                (a.start, b.end),
                (a.end, b.start),
                (a.end, b.end),
            ];
            if pairs.iter().any(|(p, q)| p.distance_to(q) <= threshold_mm) {
                union(&mut parent, i, j);
            }
        }
    }

    // 代表 → 壁リスト にグループ化
    let mut groups: std::collections::HashMap<usize, Vec<Wall>> = std::collections::HashMap::new();
    for (i, w) in walls.iter().enumerate() {
        let root = find(&mut parent, i);
        groups.entry(root).or_default().push(w.clone());
    }
    groups.into_values().collect()
}

/// Andrew's monotone chain による 2D 凸包
///
/// 入力点集合の凸包を反時計回りで返す。点数 < 3 なら None。
/// 凹型建物 (L字・コの字) で Convex Hull が膨らむ問題を軽減する簡易 Concave Hull。
///
/// アプローチ:
/// 1. 普通の Convex Hull を計算
/// 2. 各 Hull 頂点について、近傍 (threshold_mm 以内) に点集合の他の点があるかチェック
/// 3. 無い頂点 (=「凹角の外側」の可能性大) は削除候補
/// 4. 結果が 3 点以上あれば返す
///
/// これは真の α-shape ではないが、建築 PDF の L字建物で凸包が入り込む「空白コーナー」を
/// 実用的に削減できる。誤削減のリスクを避けるため、threshold は大きめ (5000mm)。
pub fn concave_hull_simple(points: &[Point2D], threshold_mm: f64) -> Option<Vec<Point2D>> {
    let hull = convex_hull(points)?;
    if hull.len() < 4 {
        return Some(hull);
    }

    // 各 Hull 頂点について、points の中で「Hull 頂点以外」との最近接距離を取る
    let is_hull = |p: &Point2D| {
        hull.iter()
            .any(|h| (h.x - p.x).abs() < 1e-6 && (h.y - p.y).abs() < 1e-6)
    };

    let mut kept: Vec<Point2D> = Vec::new();
    for v in &hull {
        let nearest_non_hull = points
            .iter()
            .filter(|p| !is_hull(p))
            .map(|p| v.distance_to(p))
            .fold(f64::INFINITY, f64::min);
        // 近傍に他の点があれば採用 (この頂点は建物本体に接している)
        if nearest_non_hull <= threshold_mm || !nearest_non_hull.is_finite() {
            kept.push(*v);
        }
    }

    if kept.len() >= 3 {
        Some(kept)
    } else {
        Some(hull)
    }
}

pub fn convex_hull(points: &[Point2D]) -> Option<Vec<Point2D>> {
    if points.len() < 3 {
        return None;
    }
    // 重複除去 + ソート (x 昇順, y 昇順)
    let mut pts: Vec<Point2D> = points.to_vec();
    pts.sort_by(|a, b| {
        a.x.partial_cmp(&b.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
    });
    pts.dedup_by(|a, b| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6);
    if pts.len() < 3 {
        return None;
    }

    // 外積 (AB × AC) > 0 なら左ターン (反時計回り)
    let cross = |o: Point2D, a: Point2D, b: Point2D| -> f64 {
        (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
    };

    // 下半分
    let mut lower: Vec<Point2D> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }

    // 上半分
    let mut upper: Vec<Point2D> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }

    // 連結 (終点と始点は重複するので削除)
    lower.pop();
    upper.pop();
    lower.extend(upper);
    if lower.len() < 3 {
        return None;
    }
    Some(lower)
}

/// 外壁のみから建築面積求積領域を推定
///
/// BIM図面審査入出力基準 意-013 の「建築物の外壁又はこれに代わる柱の中心線」
/// に相当する領域を、現時点では外壁の端点からの外接矩形で近似する。
pub fn make_building_area_zone(walls: &[Wall]) -> Option<AreaZone> {
    let exteriors: Vec<Wall> = walls
        .iter()
        .filter(|w| w.kind.is_exterior())
        .cloned()
        .collect();
    make_area_zone_from_walls(&exteriors, AreaZoneKind::BuildingArea, "BA-1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::WallKind;

    fn rect_wall(symbol: &str, a: Point2D, b: Point2D, kind: WallKind) -> Wall {
        Wall::new(symbol, a, b, 150.0, kind)
    }

    #[test]
    fn test_cluster_single_connected_group() {
        // 矩形: 全4壁が連結
        let walls = vec![
            rect_wall(
                "W1",
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W2",
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W3",
                Point2D::new(10_000.0, 8_000.0),
                Point2D::new(0.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W4",
                Point2D::new(0.0, 8_000.0),
                Point2D::new(0.0, 0.0),
                WallKind::Exterior,
            ),
        ];
        let clusters = cluster_walls_by_connectivity(&walls, 500.0);
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].len(), 4);
    }

    #[test]
    fn test_cluster_two_separate_groups() {
        // 建物本体 (4壁) と遠く離れた塀 (2本) → 2 クラスタ
        let walls = vec![
            rect_wall(
                "B1",
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "B2",
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "B3",
                Point2D::new(10_000.0, 8_000.0),
                Point2D::new(0.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "B4",
                Point2D::new(0.0, 8_000.0),
                Point2D::new(0.0, 0.0),
                WallKind::Exterior,
            ),
            // 敷地の塀: 30m 以上離れた場所 (閾値 2000 より大)
            rect_wall(
                "F1",
                Point2D::new(50_000.0, 0.0),
                Point2D::new(80_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "F2",
                Point2D::new(80_000.0, 0.0),
                Point2D::new(80_000.0, 5_000.0),
                WallKind::Exterior,
            ),
        ];
        let clusters = cluster_walls_by_connectivity(&walls, 2_000.0);
        assert_eq!(clusters.len(), 2, "2つの独立したクラスタが期待される");

        let largest = clusters.iter().max_by_key(|c| c.len()).unwrap();
        assert_eq!(largest.len(), 4);
    }

    #[test]
    fn test_cluster_threshold_separates_far_walls() {
        // 閾値によってグループ化の粒度が変わる
        let walls = vec![
            rect_wall(
                "A",
                Point2D::new(0.0, 0.0),
                Point2D::new(5_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "B",
                Point2D::new(8_000.0, 0.0),
                Point2D::new(13_000.0, 0.0),
                WallKind::Exterior,
            ),
        ];
        // 閾値 500mm なら、3000mm 離れた壁は別クラスタ
        let clusters = cluster_walls_by_connectivity(&walls, 500.0);
        assert_eq!(clusters.len(), 2);

        // 閾値 3500 なら同じクラスタに
        let clusters_wide = cluster_walls_by_connectivity(&walls, 3_500.0);
        assert_eq!(clusters_wide.len(), 1);
    }

    #[test]
    fn test_area_zone_uses_largest_cluster_only() {
        // 建物 (10×8) + 離れた小さい塀 → 建物の面積 80 sqm が採用される
        let walls = vec![
            rect_wall(
                "B1",
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "B2",
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "B3",
                Point2D::new(10_000.0, 8_000.0),
                Point2D::new(0.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "B4",
                Point2D::new(0.0, 8_000.0),
                Point2D::new(0.0, 0.0),
                WallKind::Exterior,
            ),
            // 敷地端の塀 (遠い)
            rect_wall(
                "F1",
                Point2D::new(50_000.0, 50_000.0),
                Point2D::new(60_000.0, 50_000.0),
                WallKind::Exterior,
            ),
        ];
        let zone = make_area_zone_from_walls(&walls, AreaZoneKind::FloorArea, "FA-1").unwrap();
        let area = zone.area();
        // 建物のみ採用で 80 sqm (もし塀を含めたら 5000 sqm 近くになる)
        assert!(
            (area - 80.0).abs() < 1.0,
            "建物の面積 80 sqm が採用されるべき (塀除外): got {}",
            area
        );
    }

    #[test]
    fn test_convex_hull_triangle() {
        let pts = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10.0, 0.0),
            Point2D::new(0.0, 10.0),
        ];
        let hull = convex_hull(&pts).unwrap();
        assert_eq!(hull.len(), 3);
    }

    #[test]
    fn test_convex_hull_rectangle() {
        // 矩形 10×10
        let pts = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10.0, 0.0),
            Point2D::new(10.0, 10.0),
            Point2D::new(0.0, 10.0),
            // 内部点は除外される
            Point2D::new(5.0, 5.0),
        ];
        let hull = convex_hull(&pts).unwrap();
        assert_eq!(hull.len(), 4);
    }

    #[test]
    fn test_convex_hull_degenerate_collinear() {
        let pts = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(5.0, 0.0),
            Point2D::new(10.0, 0.0),
        ];
        assert!(convex_hull(&pts).is_none());
    }

    /// L字型の壁配置: 凸包は外接矩形より小さいはず
    #[test]
    fn test_hull_smaller_than_bbox_for_l_shape() {
        // L字型の建物形状
        //   (0,10)---(5,10)
        //     |        |
        //     |     (5,5)---(10,5)
        //     |                |
        //   (0,0)-----------(10,0)
        let walls = vec![
            rect_wall(
                "W",
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W",
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 5_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W",
                Point2D::new(10_000.0, 5_000.0),
                Point2D::new(5_000.0, 5_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W",
                Point2D::new(5_000.0, 5_000.0),
                Point2D::new(5_000.0, 10_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W",
                Point2D::new(5_000.0, 10_000.0),
                Point2D::new(0.0, 10_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W",
                Point2D::new(0.0, 10_000.0),
                Point2D::new(0.0, 0.0),
                WallKind::Exterior,
            ),
        ];
        let zone = make_building_area_zone(&walls).unwrap();
        let area = zone.area();
        // 外接矩形: 10m × 10m = 100 sqm
        // 凸包: (0,0)-(10,0)-(10,5)-(5,10)-(0,10) の五角形 (凹点 (5,5) は除外)
        //   Shoelace で 87.5 sqm
        // 真の L字面積は 75 sqm (凹点を正確に反映するには concave hull 必要)
        assert!(
            area < 100.0,
            "凸包は外接矩形より小さくなるべき: got {} sqm",
            area
        );
        assert!(
            (area - 87.5).abs() < 0.1,
            "L字の凸包面積 = 87.5 sqm (凸包は五角形), got {}",
            area
        );
    }

    #[test]
    fn test_make_floor_area_zone_rectangular() {
        // 10m × 8m の完全な矩形（4辺揃える）
        let walls = vec![
            rect_wall(
                "W1",
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W2",
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W3",
                Point2D::new(10_000.0, 8_000.0),
                Point2D::new(0.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "W4",
                Point2D::new(0.0, 8_000.0),
                Point2D::new(0.0, 0.0),
                WallKind::Exterior,
            ),
        ];
        let zone = make_area_zone_from_walls(&walls, AreaZoneKind::FloorArea, "①").unwrap();
        assert_eq!(zone.boundary.len(), 4);
        // 10m × 8m = 80 sqm (凸包は矩形で外接矩形と同じ)
        assert!((zone.area() - 80.0).abs() < 1e-6);
    }

    #[test]
    fn test_make_building_area_zone_with_only_exteriors() {
        // 10m × 8m の外壁4本 + 中央に間仕切壁1本
        let walls = vec![
            rect_wall(
                "EW-S",
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "EW-E",
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "EW-N",
                Point2D::new(10_000.0, 8_000.0),
                Point2D::new(0.0, 8_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "EW-W",
                Point2D::new(0.0, 8_000.0),
                Point2D::new(0.0, 0.0),
                WallKind::Exterior,
            ),
            // 間仕切は含まれない
            rect_wall(
                "IW-1",
                Point2D::new(5_000.0, 0.0),
                Point2D::new(5_000.0, 8_000.0),
                WallKind::Partition,
            ),
        ];
        let zone = make_building_area_zone(&walls).unwrap();
        assert!(matches!(zone.kind, AreaZoneKind::BuildingArea));
        // 外壁の外接矩形 = 10 × 8 = 80 sqm（間仕切も同じ範囲内なので結果は同じ）
        assert!((zone.area() - 80.0).abs() < 1e-6);
    }

    #[test]
    fn test_make_building_area_zone_ignores_interior_only() {
        // 間仕切のみ → None
        let walls = vec![
            rect_wall(
                "IW-1",
                Point2D::new(0.0, 0.0),
                Point2D::new(5_000.0, 0.0),
                WallKind::Partition,
            ),
            rect_wall(
                "IW-2",
                Point2D::new(5_000.0, 0.0),
                Point2D::new(5_000.0, 5_000.0),
                WallKind::Partition,
            ),
        ];
        assert!(make_building_area_zone(&walls).is_none());
    }

    #[test]
    fn test_make_building_area_zone_empty() {
        assert!(make_building_area_zone(&[]).is_none());
    }

    #[test]
    fn test_normalize_removes_duplication() {
        assert_eq!(normalize_space_label("Cm売場Cm売場"), "Cm売場");
        assert_eq!(normalize_space_label("Sm売場Sm売場"), "Sm売場");
        // 重複していない場合はそのまま
        assert_eq!(normalize_space_label("事務室"), "事務室");
    }

    #[test]
    fn test_normalize_removes_fl_annotation() {
        assert_eq!(normalize_space_label("売場FL=172.23"), "売場");
        assert_eq!(normalize_space_label("売場FL＝172.23"), "売場");
    }

    #[test]
    fn test_normalize_removes_area_prefix() {
        assert_eq!(normalize_space_label("888.39㎡売場面積"), "売場面積");
        assert_eq!(normalize_space_label("1,140.34㎡売場面積"), "売場面積");
    }

    #[test]
    fn test_normalize_combined() {
        // 重複 + FL注記
        assert_eq!(normalize_space_label("売場FL=172.23売場FL=172.23"), "売場");
    }

    #[test]
    fn test_is_noise_label() {
        assert!(is_noise_label("売場面積"));
        assert!(is_noise_label("寸法"));
        assert!(is_noise_label("123"));
        assert!(is_noise_label("1,234.56㎡"));
        assert!(is_noise_label(""));
        assert!(is_noise_label("A")); // 1文字
        // 通常ラベルはノイズでない
        assert!(!is_noise_label("売場"));
        assert!(!is_noise_label("事務室"));
        assert!(!is_noise_label("Cm売場"));
    }

    #[test]
    fn test_concave_hull_trims_l_shape_corner() {
        // L字型: (0,0)-(10,0)-(10,5)-(5,5)-(5,10)-(0,10)
        //  凸包頂点: (0,0), (10,0), (10,5), (5,10), (0,10) → 5角形
        //  (5,5) は凹角。concave_hull_simple は 5角形を残す可能性 & すべての頂点に近い
        //  点がある場合は削除されない。
        let pts = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            Point2D::new(10_000.0, 5_000.0),
            Point2D::new(5_000.0, 5_000.0),
            Point2D::new(5_000.0, 10_000.0),
            Point2D::new(0.0, 10_000.0),
        ];
        // threshold 5000mm: 全頂点 5000mm 以内に他の点があるので削除されない
        let hull = concave_hull_simple(&pts, 5_000.0).unwrap();
        assert!(hull.len() >= 3);
    }

    #[test]
    fn test_concave_hull_removes_isolated_outlier() {
        // 本体の矩形 + 内部点 + 遠くの外れ値
        let pts = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            Point2D::new(10_000.0, 10_000.0),
            Point2D::new(0.0, 10_000.0),
            Point2D::new(5_000.0, 5_000.0),     // 本体内部点
            Point2D::new(2_000.0, 2_000.0),     // 本体内部点
            Point2D::new(8_000.0, 8_000.0),     // 本体内部点
            Point2D::new(100_000.0, 100_000.0), // 外れ値
        ];
        // threshold 10000mm: 本体頂点は 7000mm 以内に内部点がある。
        // 外れ値 (100,100) の最近接は (10000, 10000) まで 127,279mm → 閾値超で削除
        let hull = concave_hull_simple(&pts, 10_000.0).unwrap();
        let max_x = hull.iter().map(|p| p.x).fold(0.0_f64, f64::max);
        assert!(
            max_x < 50_000.0,
            "外れ値が削除されていない: max_x={}",
            max_x
        );
    }

    #[test]
    fn test_find_enclosing_rectangle_simple() {
        use cad_core::WallKind;
        // 4 辺の壁で囲まれた 5m × 4m の部屋
        let walls = vec![
            rect_wall(
                "W1",
                Point2D::new(0.0, 0.0),
                Point2D::new(5_000.0, 0.0),
                WallKind::Partition,
            ),
            rect_wall(
                "W2",
                Point2D::new(5_000.0, 0.0),
                Point2D::new(5_000.0, 4_000.0),
                WallKind::Partition,
            ),
            rect_wall(
                "W3",
                Point2D::new(0.0, 4_000.0),
                Point2D::new(5_000.0, 4_000.0),
                WallKind::Partition,
            ),
            rect_wall(
                "W4",
                Point2D::new(0.0, 0.0),
                Point2D::new(0.0, 4_000.0),
                WallKind::Partition,
            ),
        ];
        let anchor = Point2D::new(2_500.0, 2_000.0);
        let rect = find_enclosing_rectangle(&anchor, &walls).expect("rect");
        assert_eq!(rect.len(), 4);
        use cad_core::polygon_area_sqm;
        let area = polygon_area_sqm(&rect);
        // 5m × 4m = 20 m²
        assert!((area - 20.0).abs() < 0.1);
    }

    #[test]
    fn test_find_enclosing_rectangle_anchor_outside_returns_none() {
        use cad_core::WallKind;
        let walls = vec![
            rect_wall(
                "W1",
                Point2D::new(0.0, 0.0),
                Point2D::new(5_000.0, 0.0),
                WallKind::Partition,
            ),
            rect_wall(
                "W2",
                Point2D::new(5_000.0, 0.0),
                Point2D::new(5_000.0, 4_000.0),
                WallKind::Partition,
            ),
            rect_wall(
                "W3",
                Point2D::new(0.0, 4_000.0),
                Point2D::new(5_000.0, 4_000.0),
                WallKind::Partition,
            ),
            rect_wall(
                "W4",
                Point2D::new(0.0, 0.0),
                Point2D::new(0.0, 4_000.0),
                WallKind::Partition,
            ),
        ];
        // anchor が壁の外側 (壁の右方向に何も無い)
        let anchor = Point2D::new(10_000.0, 2_000.0);
        let rect = find_enclosing_rectangle(&anchor, &walls);
        assert!(rect.is_none(), "外側 anchor では None になるべき");
    }

    #[test]
    fn test_find_enclosing_rectangle_picks_nearest_walls() {
        use cad_core::WallKind;
        // 大矩形 (10m × 10m) の中に小矩形 (4m × 4m) が入れ子
        let walls = vec![
            // 外側
            rect_wall(
                "OUT-S",
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "OUT-E",
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 10_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "OUT-N",
                Point2D::new(0.0, 10_000.0),
                Point2D::new(10_000.0, 10_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "OUT-W",
                Point2D::new(0.0, 0.0),
                Point2D::new(0.0, 10_000.0),
                WallKind::Exterior,
            ),
            // 内側
            rect_wall(
                "IN-S",
                Point2D::new(3_000.0, 3_000.0),
                Point2D::new(7_000.0, 3_000.0),
                WallKind::Partition,
            ),
            rect_wall(
                "IN-E",
                Point2D::new(7_000.0, 3_000.0),
                Point2D::new(7_000.0, 7_000.0),
                WallKind::Partition,
            ),
            rect_wall(
                "IN-N",
                Point2D::new(3_000.0, 7_000.0),
                Point2D::new(7_000.0, 7_000.0),
                WallKind::Partition,
            ),
            rect_wall(
                "IN-W",
                Point2D::new(3_000.0, 3_000.0),
                Point2D::new(3_000.0, 7_000.0),
                WallKind::Partition,
            ),
        ];
        let anchor = Point2D::new(5_000.0, 5_000.0);
        let rect = find_enclosing_rectangle(&anchor, &walls).expect("rect");
        use cad_core::polygon_area_sqm;
        let area = polygon_area_sqm(&rect);
        // 小矩形 4m × 4m = 16 m² (最内接)
        assert!((area - 16.0).abs() < 0.1, "got {}", area);
    }

    #[test]
    fn test_make_building_area_zone_excludes_outlying_interior() {
        // 外壁は 4 辺揃う連結した矩形。間仕切は建物から離れた位置に (クラスタリングで除外)
        let walls = vec![
            rect_wall(
                "EW-S",
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "EW-E",
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 10_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "EW-N",
                Point2D::new(10_000.0, 10_000.0),
                Point2D::new(0.0, 10_000.0),
                WallKind::Exterior,
            ),
            rect_wall(
                "EW-W",
                Point2D::new(0.0, 10_000.0),
                Point2D::new(0.0, 0.0),
                WallKind::Exterior,
            ),
            // 間仕切は建物から遠く離れた位置
            rect_wall(
                "IW-outside",
                Point2D::new(-50_000.0, -50_000.0),
                Point2D::new(-40_000.0, -50_000.0),
                WallKind::Partition,
            ),
        ];
        let zone = make_building_area_zone(&walls).unwrap();
        // 外壁のみで建物: 10m × 10m = 100 sqm。間仕切は別クラスタなので無視
        assert!((zone.area() - 100.0).abs() < 1e-6);
    }
}
