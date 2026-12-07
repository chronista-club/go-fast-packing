//! 平面図の参照解決と描画範囲。表示リストの導出だけが使う内部計算。
use crate::{
    check::points,
    geom::Pt,
    model::{Plan, Room, Wall, WallKind},
    render_types::RenderError,
};

/// 通り芯バブルと寸法線の余白 (mm)。
pub(crate) const MARGIN: f64 = 2600.0;

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub min_x: f64,
    pub max_x: f64,
    pub min_y: f64,
    pub max_y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    pub fn p(&self, pt: Pt) -> (f64, f64) {
        (pt.x - self.min_x + MARGIN, self.max_y - pt.y + MARGIN)
    }
    // バブル・寸法用の余白内で終わる破線。描画側は丸め前の値をバブルにも使う。
    pub fn grid_x_line(&self, x: f64) -> [[f64; 2]; 2] {
        let (sx, _) = self.p(Pt::new(x, 0.0));
        [[sx, MARGIN - 1300.0], [sx, self.height - MARGIN + 700.0]]
    }
    pub fn grid_y_line(&self, y: f64) -> [[f64; 2]; 2] {
        let (_, sy) = self.p(Pt::new(0.0, y));
        [[MARGIN - 1300.0, sy], [self.width - MARGIN + 700.0, sy]]
    }
}

pub(crate) struct ResolvedWall<'a> {
    pub source: &'a Wall,
    pub name: &'a str,
    pub a: Pt,
    pub b: Pt,
    pub t: f64,
    pub exterior: bool,
}

impl ResolvedWall<'_> {
    pub fn polygon(&self) -> [Pt; 4] {
        strip(self.a, self.b, self.t / 2.0)
    }
}

pub(crate) struct ResolvedOpening<'a> {
    pub name: &'a str,
    pub door: bool,
    pub sliding: bool,
    pub wall: &'a str,
    pub at: f64,
    pub width: f64,
}

pub(crate) struct OpeningShape {
    pub center: Pt,
    pub j1: Pt,
    pub j2: Pt,
    pub normal: Pt,
    pub polygon: [Pt; 4],
}

impl ResolvedOpening<'_> {
    pub fn shape(&self, wall: &ResolvedWall<'_>) -> OpeningShape {
        let (u, normal) = dir(wall.a, wall.b);
        let center = Pt::new(wall.a.x + u.x * self.at, wall.a.y + u.y * self.at);
        let hw = self.width / 2.0;
        let j1 = Pt::new(center.x - u.x * hw, center.y - u.y * hw);
        let j2 = Pt::new(center.x + u.x * hw, center.y + u.y * hw);
        OpeningShape {
            center,
            j1,
            j2,
            normal,
            polygon: strip_with_normal(j1, j2, normal, wall.t / 2.0 + 2.0),
        }
    }
}

pub(crate) struct ResolvedRoom<'a> {
    pub source: &'a Room,
    pub poly: Vec<Pt>,
    pub counted: bool,
}

pub(crate) struct ResolvedFloor<'a> {
    pub walls: Vec<ResolvedWall<'a>>,
    pub openings: Vec<ResolvedOpening<'a>>,
    pub rooms: Vec<ResolvedRoom<'a>>,
    pub dims: Vec<(usize, Pt, Pt, f64)>,
    pub gx: Vec<(&'a str, f64)>,
    pub gy: Vec<(&'a str, f64)>,
    pub sketch: Vec<(Pt, Pt, Option<f64>)>,
    pub frame: Frame,
}

pub(crate) fn resolve_floor<'a>(
    plan: &'a Plan,
    floor_name: &str,
    page_rect: Option<(f64, f64, f64, f64)>,
) -> Result<ResolvedFloor<'a>, RenderError> {
    let floor = plan
        .building
        .floors
        .iter()
        .find(|f| f.name == floor_name)
        .ok_or_else(|| RenderError::NoSuchFloor(floor_name.to_string()))?;
    let pts = points(plan, floor);

    // --- 解決 (未解決の要素は描かない。違反は check が返す) ---
    let walls: Vec<ResolvedWall<'_>> = floor
        .walls
        .iter()
        .filter_map(|w| {
            Some(ResolvedWall {
                source: w,
                name: &w.name,
                a: pts.resolve(&w.from)?,
                b: pts.resolve(&w.to)?,
                t: w.thickness.0,
                exterior: w.kind == WallKind::Exterior,
            })
        })
        .collect();
    let mut openings: Vec<ResolvedOpening<'_>> = Vec::new();
    for d in &floor.doors {
        openings.push(ResolvedOpening {
            name: &d.name,
            door: true,
            sliding: is_sliding(d.kind.as_deref()),
            wall: &d.wall,
            at: d.at.0,
            width: d.width.0,
        });
    }
    for w in &floor.windows {
        openings.push(ResolvedOpening {
            name: &w.name,
            door: false,
            sliding: false,
            wall: &w.wall,
            at: w.at.0,
            width: w.width.0,
        });
    }
    // (名前, 輪, 床面積の内訳に入るか)
    let rooms: Vec<ResolvedRoom<'_>> = floor
        .rooms
        .iter()
        .filter_map(|r| {
            let poly: Option<Vec<Pt>> = r.corners.iter().map(|c| pts.resolve(c)).collect();
            Some(ResolvedRoom {
                source: r,
                poly: poly?,
                counted: crate::check::counts_as_floor_area(r.use_.as_deref()),
            })
        })
        .collect();
    let dims: Vec<(usize, Pt, Pt, f64)> = floor
        .dims
        .iter()
        .enumerate()
        .filter_map(|(index, d)| {
            Some((
                index,
                pts.resolve(&d.from)?,
                pts.resolve(&d.to)?,
                d.offset.map(|o| o.0).unwrap_or(-1000.0),
            ))
        })
        .collect();
    let grid = plan.building.grid.as_ref();
    let mut gx: Vec<(&str, f64)> = grid
        .map(|g| {
            g.x.iter()
                .map(|a| (a.name.as_str(), a.position.0))
                .collect()
        })
        .unwrap_or_default();
    let mut gy: Vec<(&str, f64)> = grid
        .map(|g| {
            g.y.iter()
                .map(|a| (a.name.as_str(), a.position.0))
                .collect()
        })
        .unwrap_or_default();
    gx.sort_by(|a, b| a.1.total_cmp(&b.1));
    gy.sort_by(|a, b| a.1.total_cmp(&b.1));

    // --- 下図と候補線 ---
    let sketch: Vec<(Pt, Pt, Option<f64>)> = floor
        .sketches
        .iter()
        .flat_map(|s| s.lines.iter())
        .map(|l| {
            (
                Pt::new(l.x1.0, l.y1.0),
                Pt::new(l.x2.0, l.y2.0),
                l.thickness.map(|t| t.0),
            )
        })
        .collect();
    // --- 範囲 ---
    let mut xs: Vec<f64> = gx.iter().map(|g| g.1).collect();
    let mut ys: Vec<f64> = gy.iter().map(|g| g.1).collect();
    for w in &walls {
        xs.extend([w.a.x, w.b.x]);
        ys.extend([w.a.y, w.b.y]);
    }
    for room in &rooms {
        let poly = &room.poly;
        xs.extend(poly.iter().map(|p| p.x));
        ys.extend(poly.iter().map(|p| p.y));
    }
    for (a, b, _) in &sketch {
        xs.extend([a.x, b.x]);
        ys.extend([a.y, b.y]);
    }
    // 下図しか無ければ頁の全体を範囲にする (Agent が頁を見て region を決められるように)
    if xs.is_empty()
        && let Some((left, bottom, w, h)) = page_rect
    {
        xs.extend([left, left + w]);
        ys.extend([bottom, bottom + h]);
    }
    let (min_x, max_x) = (
        xs.iter().copied().fold(f64::INFINITY, f64::min),
        xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    let (min_y, max_y) = (
        ys.iter().copied().fold(f64::INFINITY, f64::min),
        ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    // 通り芯は片軸だけでも定義できる。空の軸だけ既定範囲で補う。
    let (min_x, max_x) = if xs.is_empty() {
        (0.0, 1000.0)
    } else {
        (min_x, max_x)
    };
    let (min_y, max_y) = if ys.is_empty() {
        (0.0, 1000.0)
    } else {
        (min_y, max_y)
    };
    let frame = Frame {
        min_x,
        max_x,
        min_y,
        max_y,
        width: (max_x - min_x) + 2.0 * MARGIN,
        height: (max_y - min_y) + 2.0 * MARGIN,
    };
    Ok(ResolvedFloor {
        walls,
        openings,
        rooms,
        dims,
        gx,
        gy,
        sketch,
        frame,
    })
}

/// 単位ベクトル (進行方向 u と、その左法線 n)。文書座標 (y 上向き)
pub(crate) fn dir(a: Pt, b: Pt) -> (Pt, Pt) {
    let len = a.dist(b).max(1e-9);
    let u = Pt::new((b.x - a.x) / len, (b.y - a.y) / len);
    (u, Pt::new(-u.y, u.x))
}

/// 芯の両側を half_width だけ広げた帯。壁と sketch で共有。
pub(crate) fn strip(a: Pt, b: Pt, half_width: f64) -> [Pt; 4] {
    strip_with_normal(a, b, dir(a, b).1, half_width)
}

fn strip_with_normal(a: Pt, b: Pt, normal: Pt, h: f64) -> [Pt; 4] {
    [
        Pt::new(a.x + normal.x * h, a.y + normal.y * h),
        Pt::new(b.x + normal.x * h, b.y + normal.y * h),
        Pt::new(b.x - normal.x * h, b.y - normal.y * h),
        Pt::new(a.x - normal.x * h, a.y - normal.y * h),
    ]
}

/// 扉の `kind` が引き戸か ("sliding" / "pocket" / "引き戸" / "引違い" 等)。None や開き戸は false
fn is_sliding(kind: Option<&str>) -> bool {
    kind.map(|k| {
        let k = k.trim().to_ascii_lowercase();
        k.contains("slid") || k.contains("pocket") || k.contains('引')
    })
    .unwrap_or(false)
}
