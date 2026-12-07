//! 解決済みの描画項目から、GPU に渡す素片を作る。純関数で、GPU を使わない。

use lyon_tessellation::path::Path;
use lyon_tessellation::path::math::point;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillRule, FillTessellator, VertexBuffers};

/// sRGB の値そのまま（0..1）と不透明度。
pub type Rgba = [f32; 4];

/// 継承を解いたあとの見た目。長さは図面 mm。
#[derive(Debug, Clone, PartialEq)]
pub struct Paint {
    pub fill: Option<Rgba>,
    pub stroke: Option<Rgba>,
    pub stroke_width: f32,
    /// 破線の「線・空き」の並び。空なら実線。
    pub dash: Vec<f32>,
    pub font_size: f32,
    pub anchor_middle: bool,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            fill: Some([0.0, 0.0, 0.0, 1.0]),
            stroke: None,
            stroke_width: 1.0,
            dash: Vec::new(),
            font_size: 16.0,
            anchor_middle: false,
        }
    }
}

/// 形。座標は描画の原点（表示範囲の左上）からの mm。
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// 表示範囲の全面。
    Background,
    Line {
        from: [f32; 2],
        to: [f32; 2],
    },
    Polyline {
        points: Vec<[f32; 2]>,
    },
    Polygon {
        points: Vec<[f32; 2]>,
    },
    Circle {
        center: [f32; 2],
        radius: f32,
    },
    /// 円弧。y 下向きの座標で、`clockwise` が回る向き。短いほうの弧を描く。
    Arc {
        from: [f32; 2],
        to: [f32; 2],
        radius: f32,
        clockwise: bool,
    },
    Text {
        at: [f32; 2],
        text: String,
        rotation_deg: f32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// まとめて描く単位。同じ番号の項目は「塗り、線、文字」の順に描く。番号の順は入力の順。
    pub group: u32,
    pub shape: Shape,
    pub paint: Paint,
}

/// 1 枚の図。
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// 表示範囲の大きさ (mm)。
    pub size: [f32; 2],
    pub items: Vec<Item>,
}

/// 塗りの頂点。GPU へそのまま送る並び（f32 だけ、すき間なし）。
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct FillVertex {
    pub position: [f32; 2],
    pub color: Rgba,
}

/// 線分 1 本。太さは図面 mm。GPU へそのまま送る並び（f32 だけ、すき間なし）。
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct LineSegment {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub width: f32,
    /// 始点と終点のそれぞれで、1 なら端を丸める（折れ線や円の継ぎ目を埋める）。0 なら端を切り落とす。
    pub round: [f32; 2],
    pub _pad: f32,
    pub color: Rgba,
}

/// 文字列 1 つ。輪郭への展開は `text` が受け持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub at: [f32; 2],
    pub text: String,
    pub size: f32,
    pub rotation_deg: f32,
    pub anchor_middle: bool,
    pub color: Rgba,
    /// まとまりの中で、文字を描く順の段。色の違う文字に重なる後の文字ほど、大きい段になる。
    pub layer: u32,
}

/// まとめて描く単位ごとの、素片の範囲。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Batch {
    pub fill_indices: std::ops::Range<u32>,
    pub lines: std::ops::Range<u32>,
    pub texts: std::ops::Range<u32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Geometry {
    pub size: [f32; 2],
    pub fill_vertices: Vec<FillVertex>,
    pub fill_indices: Vec<u32>,
    pub lines: Vec<LineSegment>,
    pub texts: Vec<TextRun>,
    /// 描く順。
    pub batches: Vec<Batch>,
}

/// 円と円弧を折れ線にするときの、辺の中点と弧のずれの上限 (mm)。
/// 1 mm を 4 CSS px に拡大して見たとき、ずれは 0.4 CSS px（画素の細かい画面では 0.8 px）に当たる。
pub const CURVE_TOLERANCE: f32 = 0.1;

/// 1 周の分割数の下限と上限。上限は、半径が約 10 m を超える円で効く（それより大きい円は、ずれが上限を超える）。
const CIRCLE_STEPS_MIN: usize = 16;
const CIRCLE_STEPS_MAX: usize = 720;

/// 半径 `radius` の円を折れ線にするときの、1 周の分割数。辺の中点と弧のずれが `CURVE_TOLERANCE` に収まる数。
pub fn circle_steps(radius: f32) -> usize {
    // n 分割のずれは r (1 − cos(π/n)) で、r π² / (2 n²) を超えない。
    let steps = std::f32::consts::PI * (radius.abs() / (2.0 * CURVE_TOLERANCE)).sqrt();
    (steps.ceil() as usize).clamp(CIRCLE_STEPS_MIN, CIRCLE_STEPS_MAX)
}

/// 1 本の道（線、折れ線、輪郭）を破線に切るときの、線の部分の本数の上限。
/// 超える道は切らずに描く。素片の数と計算の時間を、入力の長さに引きずられないようにする。
pub const MAX_DASHES_PER_PATH: usize = 20_000;

/// 扱う座標と長さの大きさの上限 (mm)。1,000 km。
/// 単精度では、この大きさで隣り合う値の間が 64 mm になる。これより大きい値は図として意味を持たない。
pub const MAX_COORDINATE: f32 = 1.0e9;

fn in_range(v: f32) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}

fn in_range_pair(p: &[f32; 2]) -> bool {
    in_range(p[0]) && in_range(p[1])
}

impl Item {
    /// 形と見た目の数が、すべて扱える範囲（有限で、大きさが `MAX_COORDINATE` まで）にあるか。
    /// 範囲の外の値がある項目は描かない。単精度の計算が桁あふれして、破線を切る計算が終わらなくなったり、
    /// 三角形への分割の結果が定まらなくなったりするため。
    pub fn is_drawable(&self) -> bool {
        let shape = match &self.shape {
            Shape::Background => true,
            Shape::Line { from, to } => in_range_pair(from) && in_range_pair(to),
            Shape::Polyline { points } | Shape::Polygon { points } => {
                points.iter().all(in_range_pair)
            }
            Shape::Circle { center, radius } => in_range_pair(center) && in_range(*radius),
            Shape::Arc {
                from, to, radius, ..
            } => in_range_pair(from) && in_range_pair(to) && in_range(*radius),
            Shape::Text {
                at, rotation_deg, ..
            } => in_range_pair(at) && rotation_deg.is_finite(),
        };
        let paint = &self.paint;
        shape
            && in_range(paint.stroke_width)
            && in_range(paint.font_size)
            && paint.dash.iter().all(|d| in_range(*d))
    }
}

/// 素片の数の控え（塗りの index、線分、文字列）。まとまりの範囲を切り出すのに使う。
type Mark = (u32, u32, u32);

fn mark(out: &Geometry) -> Mark {
    (
        out.fill_indices.len() as u32,
        out.lines.len() as u32,
        out.texts.len() as u32,
    )
}

/// `begin` から今までの素片を、1 まとまりとして閉じる。次のまとまりの始まりを返す。
fn close(out: &mut Geometry, begin: Mark) -> Mark {
    let end = mark(out);
    out.batches.push(Batch {
        fill_indices: begin.0..end.0,
        lines: begin.1..end.1,
        texts: begin.2..end.2,
    });
    end
}

/// 図から素片を作る。同じ `group` が続く項目をまとめ、まとまりの中を「塗り、線、文字」の順に並べる。
/// その並べ替えで絵が変わりうる所では、まとまりを分ける（`Order`）。
pub fn build(drawing: &Drawing) -> Geometry {
    let mut out = Geometry {
        size: drawing.size,
        ..Geometry::default()
    };
    let mut tess = FillTessellator::new();
    let mut order = Order::new(drawing.size);
    let mut start = 0;
    while start < drawing.items.len() {
        let group = drawing.items[start].group;
        let end = drawing.items[start..]
            .iter()
            .position(|i| i.group != group)
            .map_or(drawing.items.len(), |n| start + n);
        let mut begin = mark(&out);
        for item in &drawing.items[start..end] {
            if !item.is_drawable() {
                continue;
            }
            if order.would_reorder(item) {
                begin = close(&mut out, begin);
                order.clear();
            }
            add(&mut out, &mut tess, item);
            // 文字には、まとまりの中で描く順の段が付く。
            if let Some(layer) = order.record(item)
                && let Some(text) = out.texts.last_mut()
            {
                text.layer = layer;
            }
        }
        close(&mut out, begin);
        order.clear();
        start = end;
    }
    out
}

fn add(out: &mut Geometry, tess: &mut FillTessellator, item: &Item) {
    let paint = &item.paint;
    match &item.shape {
        Shape::Background => {
            // 背景は図の大きさで塗る。大きさが扱える範囲に無ければ塗らない。
            if let Some(color) = paint.fill
                && in_range_pair(&out.size)
            {
                let [w, h] = out.size;
                fill_polygon(out, tess, &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], color);
            }
        }
        Shape::Line { from, to } => stroke_path(out, &[*from, *to], false, paint),
        Shape::Polyline { points } => {
            // SVG と同じく、折れ線も塗りの指定があれば閉じた形として塗る。
            if let Some(color) = paint.fill {
                fill_polygon(out, tess, points, color);
            }
            stroke_path(out, points, false, paint);
        }
        Shape::Polygon { points } => {
            if let Some(color) = paint.fill {
                fill_polygon(out, tess, points, color);
            }
            stroke_path(out, points, true, paint);
        }
        Shape::Circle { center, radius } => {
            let ring = circle_points(*center, *radius);
            if let Some(color) = paint.fill {
                // 中心から扇形に割る。
                let base = out.fill_vertices.len() as u32;
                out.fill_vertices.push(FillVertex {
                    position: *center,
                    color,
                });
                out.fill_vertices.extend(ring.iter().map(|p| FillVertex {
                    position: *p,
                    color,
                }));
                let steps = ring.len() as u32;
                for k in 0..steps {
                    let next = (k + 1) % steps;
                    out.fill_indices
                        .extend([base, base + 1 + k, base + 1 + next]);
                }
            }
            stroke_path(out, &ring, true, paint);
        }
        Shape::Arc {
            from,
            to,
            radius,
            clockwise,
        } => stroke_path(
            out,
            &arc_points(*from, *to, *radius, *clockwise),
            false,
            paint,
        ),
        Shape::Text {
            at,
            text,
            rotation_deg,
        } => {
            if let Some(color) = paint.fill {
                out.texts.push(TextRun {
                    at: *at,
                    text: text.clone(),
                    size: paint.font_size,
                    rotation_deg: *rotation_deg,
                    anchor_middle: paint.anchor_middle,
                    color,
                    layer: 0,
                });
            }
        }
    }
}

/// 多角形を三角形に割る（SVG の既定と同じ、巻き数が 0 でない所を塗る）。
fn fill_polygon(out: &mut Geometry, tess: &mut FillTessellator, points: &[[f32; 2]], color: Rgba) {
    if points.len() < 3 {
        return;
    }
    let mut path = Path::builder();
    path.begin(point(points[0][0], points[0][1]));
    for p in &points[1..] {
        path.line_to(point(p[0], p[1]));
    }
    path.end(true);
    let path = path.build();
    let base = out.fill_vertices.len() as u32;
    let mut buffers: VertexBuffers<FillVertex, u32> = VertexBuffers::new();
    let ok = tess.tessellate_path(
        &path,
        &FillOptions::default().with_fill_rule(FillRule::NonZero),
        &mut BuffersBuilder::new(&mut buffers, |v: lyon_tessellation::FillVertex| {
            FillVertex {
                position: [v.position().x, v.position().y],
                color,
            }
        }),
    );
    if ok.is_err() {
        return;
    }
    out.fill_vertices.extend(buffers.vertices);
    out.fill_indices
        .extend(buffers.indices.into_iter().map(|i| base + i));
}

type Edge = ([f32; 2], [f32; 2]);

/// 折れ線の縁を線分にする。破線は、道のりに沿って線の部分だけを残す。
fn stroke_path(out: &mut Geometry, points: &[[f32; 2]], closed: bool, paint: &Paint) {
    let Some(color) = paint.stroke else {
        return;
    };
    if points.len() < 2 || paint.stroke_width <= 0.0 {
        return;
    }
    let mut edges: Vec<Edge> = points.windows(2).map(|w| (w[0], w[1])).collect();
    if closed && points.len() > 2 {
        edges.push((points[points.len() - 1], points[0]));
    }
    let flag = |round: bool| if round { 1.0 } else { 0.0 };
    let segment = |(from, to): Edge, round: [bool; 2]| LineSegment {
        from,
        to,
        width: paint.stroke_width,
        round: [flag(round[0]), flag(round[1])],
        _pad: 0.0,
        color,
    };
    match cut_dashes(&edges, &paint.dash, MAX_DASHES_PER_PATH) {
        Some(dashes) => out
            .lines
            .extend(dashes.into_iter().map(|dash| segment(dash, [false; 2]))),
        None => {
            // 長さの無い辺は描かない（SVG と同じ）。
            edges.retain(|(a, b)| a != b);
            // 継ぎ目は丸めて、角のすき間を埋める。開いた道の始点と終点は、SVG と同じく切り落とす。
            let closed = closed && edges.len() > 2;
            let last = edges.len().saturating_sub(1);
            out.lines.extend(
                edges
                    .into_iter()
                    .enumerate()
                    .map(|(i, edge)| segment(edge, [closed || i > 0, closed || i < last])),
            );
        }
    }
}

/// 道を破線に切り、線の部分を返す。切らない道では None（呼び出し側が、切らずに描く）。
/// 切らないのは次のとき。破線の指定が無い。負の値がある（SVG と同じ）。周期が 0。
/// 線の部分の本数が `limit` を超える。本数を数えられない。
fn cut_dashes(edges: &[Edge], pattern: &[f32], limit: usize) -> Option<Vec<Edge>> {
    if pattern.is_empty() || pattern.iter().any(|d| d.is_nan() || *d < 0.0) {
        return None;
    }
    // SVG と同じく、要素が奇数個なら 2 回並べたものとして扱う。
    let mut dash: Vec<f64> = pattern.iter().map(|d| f64::from(*d)).collect();
    if dash.len() % 2 == 1 {
        dash.extend(dash.clone());
    }
    // 長さは倍精度で測る。本数を数える長さと、切り進む長さを同じにする
    // （単精度で測ると、差や 2 乗が桁あふれして、数えた長さと食い違う）。
    let lengths: Vec<f64> = edges
        .iter()
        .map(|(a, b)| (f64::from(b[0]) - f64::from(a[0])).hypot(f64::from(b[1]) - f64::from(a[1])))
        .collect();
    let period: f64 = dash.iter().sum();
    let total: f64 = lengths.iter().sum();
    let count = total / period * (dash.len() / 2) as f64;
    if period <= 0.0 || count.is_nan() || count > limit as f64 {
        return None;
    }
    // 繰り返しは、区間を 1 つ使い切るか、辺を 1 つ終えるたびに 1 回進む。上の本数の判定から、
    // 回数は「2 × limit + 2 × 区間の数 + 辺の数」に収まる。丸めの具合に左右されないよう、その 2 倍で打ち切る。
    let budget = 4 * limit + 4 * dash.len() + 2 * edges.len();
    walk_dashes(edges, &lengths, &dash, budget)
}

/// 破線の区間を道のりに沿って進め、線の部分を集める。`budget` 回で終わらなければ None。
fn walk_dashes(
    edges: &[Edge],
    lengths: &[f64],
    dash: &[f64],
    mut budget: usize,
) -> Option<Vec<Edge>> {
    let mut dashes = Vec::new();
    // `index` 番目の区間の残りが `left`。偶数番目が線、奇数番目が空き。
    let (mut index, mut left) = (0, dash[0]);
    for ((a, b), len) in edges.iter().zip(lengths) {
        let len = *len;
        if len.is_nan() || len <= 0.0 {
            continue;
        }
        let origin = [f64::from(a[0]), f64::from(a[1])];
        let unit = [
            (f64::from(b[0]) - origin[0]) / len,
            (f64::from(b[1]) - origin[1]) / len,
        ];
        // 辺の終わりは、計算し直さずに終点そのものを使う。
        let at = |t: f64| {
            if t >= len {
                *b
            } else {
                [
                    (origin[0] + unit[0] * t) as f32,
                    (origin[1] + unit[1] * t) as f32,
                ]
            }
        };
        let mut t = 0.0;
        while t < len {
            if budget == 0 {
                return None;
            }
            budget -= 1;
            let step = left.min(len - t);
            if index % 2 == 0 && step > 0.0 {
                dashes.push((at(t), at(t + step)));
            }
            t += step;
            left -= step;
            if left <= 0.0 {
                index = (index + 1) % dash.len();
                left = dash[index];
            }
        }
    }
    Some(dashes)
}

/// 円を折れ線にする。
fn circle_points(center: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    let steps = circle_steps(radius);
    (0..steps)
        .map(|k| {
            let a = k as f32 / steps as f32 * std::f32::consts::TAU;
            [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
        })
        .collect()
}

/// 円弧を折れ線にする。短いほうの弧を、指定の向きにたどる。
fn arc_points(from: [f32; 2], to: [f32; 2], radius: f32, clockwise: bool) -> Vec<[f32; 2]> {
    let (vx, vy) = (to[0] - from[0], to[1] - from[1]);
    let chord = (vx * vx + vy * vy).sqrt();
    if chord <= 0.0 || radius <= 0.0 {
        return vec![from, to];
    }
    // SVG と同じく、半径が弦の半分より短いときは、弦の半分まで広げる（半円になる）。
    let radius = radius.max(chord / 2.0);
    // 弦の中点から中心までの距離。
    let h = (radius * radius - chord * chord / 4.0).max(0.0).sqrt();
    let side = if clockwise { 1.0 } else { -1.0 };
    let center = [
        (from[0] + to[0]) / 2.0 + side * h * -vy / chord,
        (from[1] + to[1]) / 2.0 + side * h * vx / chord,
    ];
    let a0 = (from[1] - center[1]).atan2(from[0] - center[0]);
    let a1 = (to[1] - center[1]).atan2(to[0] - center[0]);
    // y 下向きでは、角度が増える向きが時計回り。
    let tau = std::f32::consts::TAU;
    let sweep = if clockwise {
        (a1 - a0).rem_euclid(tau)
    } else {
        -(a0 - a1).rem_euclid(tau)
    };
    let steps = ((sweep.abs() / tau * circle_steps(radius) as f32).ceil() as usize).max(2);
    let mut out = Vec::with_capacity(steps + 1);
    out.push(from);
    for k in 1..steps {
        let a = a0 + sweep * k as f32 / steps as f32;
        out.push([center[0] + radius * a.cos(), center[1] + radius * a.sin()]);
    }
    out.push(to);
    out
}

/// 重なりを粗く調べる升の、1 辺の長さの目安 (mm)。
const CELL_MM: f32 = 100.0;

/// 升目の 1 辺の数の下限と上限。図の長いほうの辺が 204.8 m を超えると、升が 100 mm より大きくなる。
const GRID_MIN: usize = 64;
const GRID_MAX: usize = 2048;

/// 升の矩形（左、上、右、下。両端を含む）。
type CellRect = (usize, usize, usize, usize);

/// 図の全体を `n` × `n` の升に分けたもの。
#[derive(Clone, Copy)]
struct Grid {
    size: [f32; 2],
    n: usize,
}

impl Grid {
    /// 長いほうの辺を、約 `cell` mm ごとに分ける。
    fn new(size: [f32; 2], cell: f32, min: usize, max: usize) -> Self {
        // 大きさが正の数でない図では、升を 1 つにする。どの形も同じ升に入り、重なりうるものとして扱う。
        let valid = size.iter().all(|v| v.is_finite() && *v > 0.0);
        let n = if valid {
            ((size[0].max(size[1]) / cell).ceil() as usize).clamp(min, max)
        } else {
            1
        };
        Self { size, n }
    }

    /// 升 1 つの大きさ (mm)。
    fn cell(&self) -> [f32; 2] {
        [self.size[0] / self.n as f32, self.size[1] / self.n as f32]
    }

    /// 図面 mm の矩形を、升の矩形に直す。図の外は、端の升に寄せる。
    fn rect(&self, min: [f32; 2], max: [f32; 2]) -> CellRect {
        // 小数を切り捨てて升の番号にする。負の値と NaN は 0、大きすぎる値は端の升になる。
        let cell = |v: f32, extent: f32| ((v / extent * self.n as f32) as usize).min(self.n - 1);
        (
            cell(min[0], self.size[0]),
            cell(min[1], self.size[1]),
            cell(max[0], self.size[0]),
            cell(max[1], self.size[1]),
        )
    }

    fn all(&self) -> CellRect {
        (0, 0, self.n - 1, self.n - 1)
    }
}

/// 升の集まり。印を付けた語を覚えておき、消すときはそこだけを消す。
struct Cells {
    /// 1 行に使う語の数。
    row: usize,
    words: Vec<u64>,
    touched: Vec<u32>,
}

impl Cells {
    fn new(n: usize) -> Self {
        let row = n.div_ceil(64);
        Self {
            row,
            words: vec![0; row * n],
            touched: Vec::new(),
        }
    }

    /// 升の矩形に重なる語と、その語の中で矩形に入る bit。
    fn spans(&self, rect: CellRect) -> impl Iterator<Item = (usize, u64)> + use<> {
        let (x0, y0, x1, y1) = rect;
        let row = self.row;
        (y0..=y1).flat_map(move |y| {
            (x0 / 64..=x1 / 64).map(move |word| {
                let low = if word == x0 / 64 { x0 % 64 } else { 0 };
                let high = if word == x1 / 64 { x1 % 64 } else { 63 };
                let mask = (u64::MAX >> (63 - high)) & (u64::MAX << low);
                (y * row + word, mask)
            })
        })
    }

    fn mark(&mut self, rect: CellRect) {
        for (word, mask) in self.spans(rect) {
            if self.words[word] == 0 {
                self.touched.push(word as u32);
            }
            self.words[word] |= mask;
        }
    }

    fn hits(&self, rect: CellRect) -> bool {
        self.spans(rect)
            .any(|(word, mask)| self.words[word] & mask != 0)
    }

    fn clear(&mut self) {
        for word in self.touched.drain(..) {
            self.words[word as usize] = 0;
        }
    }
}

/// 色（RGB）が同じか。同じ色どうしは、不透明度が違っても、どちらを先に描いても同じ絵になる
/// （重ねた結果は、色 × (a1 + a2 − a1·a2) と、下地 × (1 − a1)(1 − a2) の和で、a1 と a2 を入れ替えても変わらない）。
fn same_color(a: Rgba, b: Rgba) -> bool {
    a[..3] == b[..3]
}

/// まとまりの中に、すでに入っている線（または文字）の色。
#[derive(Clone, Copy)]
enum Ink {
    None,
    One(Rgba),
    Mixed,
}

/// まとまりの中の、線か文字の一方。通った升と、色。
struct Layer {
    cells: Cells,
    ink: Ink,
}

impl Layer {
    fn new(n: usize) -> Self {
        Self {
            cells: Cells::new(n),
            ink: Ink::None,
        }
    }

    fn mark(&mut self, rect: CellRect, color: Rgba) {
        self.cells.mark(rect);
        self.ink = match self.ink {
            Ink::None => Ink::One(color),
            Ink::One(c) if same_color(c, color) => Ink::One(c),
            _ => Ink::Mixed,
        };
    }

    /// `color` の形を先に描くと、絵が変わりうるか。
    fn covered_by(&self, rects: &[CellRect], color: Rgba) -> bool {
        let differs = match self.ink {
            Ink::None => false,
            Ink::One(c) => !same_color(c, color),
            Ink::Mixed => true,
        };
        differs && rects.iter().any(|rect| self.cells.hits(*rect))
    }

    fn clear(&mut self) {
        self.cells.clear();
        self.ink = Ink::None;
    }
}

/// 文字 1 つの範囲（図面 mm の矩形）と、色と、描く順の段。
struct TextBox {
    min: [f32; 2],
    max: [f32; 2],
    color: Rgba,
    layer: u32,
}

/// 文字の範囲を、粗い升ごとに引けるようにしたもの。文字どうしの重なりを調べるのに使う。
struct TextIndex {
    grid: Grid,
    boxes: Vec<TextBox>,
    buckets: Vec<Vec<u32>>,
    touched: Vec<u32>,
    /// 多くの升に掛かる大きな箱。升には入れず、ここに並べておく。
    large: Vec<u32>,
}

/// 文字の範囲を引く升の、1 辺の長さの目安 (mm)。文字 1 つの箱が、数個の升に収まる大きさ。
const BUCKET_MM: f32 = 1000.0;

/// 文字の範囲を引く升目の、1 辺の数の下限と上限。
const BUCKETS_MIN: usize = 16;
const BUCKETS_MAX: usize = 512;

/// これより多くの升に掛かる箱は、升に入れない（図より大きい文字が升を埋めつくすと、調べる手間と場所が増える）。
const LARGE_BOX_BUCKETS: usize = 16;

impl TextIndex {
    fn new(size: [f32; 2]) -> Self {
        let grid = Grid::new(size, BUCKET_MM, BUCKETS_MIN, BUCKETS_MAX);
        Self {
            grid,
            boxes: Vec::new(),
            buckets: vec![Vec::new(); grid.n * grid.n],
            touched: Vec::new(),
            large: Vec::new(),
        }
    }

    /// 文字を足し、その段を返す。色の違う前の文字に重なるなら、その文字より 1 つ上の段にする。
    /// 段の順に描けば、重なる所で、後の文字が前の文字の上に来る。
    fn add(&mut self, min: [f32; 2], max: [f32; 2], color: Rgba) -> u32 {
        let (x0, y0, x1, y1) = self.grid.rect(min, max);
        let is_large = (x1 - x0 + 1) * (y1 - y0 + 1) > LARGE_BOX_BUCKETS;
        // 前の箱 `other` に重なり、色が違うなら、その 1 つ上の段。
        let above = |other: &TextBox| {
            let apart = other.max[0] < min[0]
                || max[0] < other.min[0]
                || other.max[1] < min[1]
                || max[1] < other.min[1];
            (!apart && !same_color(other.color, color)).then_some(other.layer + 1)
        };
        let boxes = &self.boxes;
        let layer = if is_large {
            // 大きな箱は、これまでの箱をすべて見る。
            boxes.iter().filter_map(above).max()
        } else {
            // 小さな箱は、掛かる升の中の箱と、大きな箱を見る。
            let n = self.grid.n;
            (y0..=y1)
                .flat_map(|y| (x0..=x1).map(move |x| y * n + x))
                .flat_map(|bucket| self.buckets[bucket].iter())
                .chain(self.large.iter())
                .filter_map(|index| above(&boxes[*index as usize]))
                .max()
        }
        .unwrap_or(0);
        let index = self.boxes.len() as u32;
        self.boxes.push(TextBox {
            min,
            max,
            color,
            layer,
        });
        if is_large {
            self.large.push(index);
            return layer;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let bucket = y * self.grid.n + x;
                if self.buckets[bucket].is_empty() {
                    self.touched.push(bucket as u32);
                }
                self.buckets[bucket].push(index);
            }
        }
        layer
    }

    fn clear(&mut self) {
        self.boxes.clear();
        self.large.clear();
        for bucket in self.touched.drain(..) {
            self.buckets[bucket as usize].clear();
        }
    }
}

/// まとまりの中を「塗り、線、文字」の順に描いても、入力の順に描いた絵と同じになるかを見張る。
///
/// まとめて描くと、後の項目の塗りは前の線と文字より先に、後の線は前の文字より先に描かれる。
/// その 2 つが重なる所では、絵が変わる（SVG は項目を 1 つずつ順に描く）。重なりは升目で粗く調べ、重なりうるなら
/// まとまりを分ける。図面 mm の上で広めに取るので、重なっていないのに分けることはあるが、重なっているのに
/// 分けないことは無い（文字の幅は、下の `text_box` の見積もりの範囲で）。
///
/// 文字どうしの重なりでは、まとまりを分けない。文字に段を付け、段の順に描く（`TextIndex`）。
struct Order {
    grid: Grid,
    lines: Layer,
    texts: Layer,
    labels: TextIndex,
    scratch: Vec<CellRect>,
}

impl Order {
    fn new(size: [f32; 2]) -> Self {
        let grid = Grid::new(size, CELL_MM, GRID_MIN, GRID_MAX);
        Self {
            grid,
            lines: Layer::new(grid.n),
            texts: Layer::new(grid.n),
            labels: TextIndex::new(size),
            scratch: Vec::new(),
        }
    }

    /// この項目を今のまとまりに足すと、描く順が入れ替わって絵が変わりうるか。
    fn would_reorder(&mut self, item: &Item) -> bool {
        if let Some((rect, color)) = fill_cells(item, &self.grid)
            && (self.lines.covered_by(&[rect], color) || self.texts.covered_by(&[rect], color))
        {
            return true;
        }
        match stroke_cells(item, &self.grid, &mut self.scratch) {
            Some(color) => self.texts.covered_by(&self.scratch, color),
            None => false,
        }
    }

    /// 足した項目の線と文字を覚える。文字なら、まとまりの中で描く順の段を返す。
    fn record(&mut self, item: &Item) -> Option<u32> {
        if let Some(color) = stroke_cells(item, &self.grid, &mut self.scratch) {
            for rect in &self.scratch {
                self.lines.mark(*rect, color);
            }
        }
        let (min, max, color) = text_box(item)?;
        self.texts.mark(self.grid.rect(min, max), color);
        Some(self.labels.add(min, max, color))
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.texts.clear();
        self.labels.clear();
    }
}

/// 項目の塗りが占める升と、その色。塗りが無ければ None。
fn fill_cells(item: &Item, grid: &Grid) -> Option<(CellRect, Rgba)> {
    let color = item.paint.fill?;
    let rect = match &item.shape {
        Shape::Background => grid.all(),
        Shape::Polyline { points } | Shape::Polygon { points } if points.len() >= 3 => {
            let low = |k: usize| points.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
            let high = |k: usize| {
                points
                    .iter()
                    .map(|p| p[k])
                    .fold(f32::NEG_INFINITY, f32::max)
            };
            grid.rect([low(0), low(1)], [high(0), high(1)])
        }
        Shape::Circle { center, radius } => {
            let r = radius.abs();
            grid.rect(
                [center[0] - r, center[1] - r],
                [center[0] + r, center[1] + r],
            )
        }
        _ => return None,
    };
    Some((rect, color))
}

/// 項目の線が通る升を `out` に入れ、線の色を返す。線が無ければ None（`out` は空）。
fn stroke_cells(item: &Item, grid: &Grid, out: &mut Vec<CellRect>) -> Option<Rgba> {
    out.clear();
    let color = item.paint.stroke?;
    if item.paint.stroke_width <= 0.0 {
        return None;
    }
    let cell = grid.cell();
    let half = item.paint.stroke_width / 2.0;
    // 辺に沿って、升の半分ごとに点を取る。点のまわりを、線の太さの半分と升の半分だけ広げた矩形で覆う。
    // 辺のどの点も、どれかの点から升の 4 分の 1 以内にあるので、太さを含めた線の全体が矩形の中に入る。
    let reach = [half + cell[0] / 2.0, half + cell[1] / 2.0];
    let around = |low: [f32; 2], high: [f32; 2]| {
        grid.rect(
            [low[0] - reach[0], low[1] - reach[1]],
            [high[0] + reach[0], high[1] + reach[1]],
        )
    };
    // 太さが升よりずっと大きい線では、点ごとの矩形がどれも広い範囲を覆う。辺を囲む矩形 1 つで足りる。
    let wide = half > 4.0 * cell[0].min(cell[1]);
    let mut edge = |a: [f32; 2], b: [f32; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let steps = (2.0 * (dx.abs() / cell[0]).max(dy.abs() / cell[1])).ceil();
        if wide || steps.is_nan() || steps > (4 * grid.n) as f32 {
            // 太い線と、図の外まで長く伸びる辺。両端を囲む矩形で覆う。
            out.push(around(
                [a[0].min(b[0]), a[1].min(b[1])],
                [a[0].max(b[0]), a[1].max(b[1])],
            ));
            return;
        }
        let steps = (steps as usize).max(1);
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let p = [a[0] + dx * t, a[1] + dy * t];
            out.push(around(p, p));
        }
    };
    match &item.shape {
        Shape::Line { from, to } => edge(*from, *to),
        Shape::Polyline { points } => points.windows(2).for_each(|w| edge(w[0], w[1])),
        Shape::Polygon { points } => {
            points.windows(2).for_each(|w| edge(w[0], w[1]));
            if let (Some(first), Some(last)) = (points.first(), points.last()) {
                edge(*last, *first);
            }
        }
        Shape::Circle { center, radius } => {
            let r = radius.abs();
            out.push(around(
                [center[0] - r, center[1] - r],
                [center[0] + r, center[1] + r],
            ));
        }
        Shape::Arc {
            from,
            to,
            radius,
            clockwise,
        } => arc_points(*from, *to, *radius, *clockwise)
            .windows(2)
            .for_each(|w| edge(w[0], w[1])),
        Shape::Background | Shape::Text { .. } => return None,
    }
    Some(color)
}

/// 文字 1 つの送り幅の見積もり（em）。数字と、数字に添える記号は 0.7、ほかの ASCII は 1.05、それ以外は 1.1。
///
/// 文字の幅はフォントが決めるので、ここでは分からない。よく使う和文のゴシック体で、これを超えないように選んだ値
/// （Hiragino Sans で最も広いのは、ASCII では W の 1.021、それ以外では Æ の 1.084。数字は 0.6 前後）。
/// これより幅の広いフォントでは、文字の範囲を狭く見積もることになる。
fn advance_bound(c: char) -> f32 {
    if c.is_ascii_digit() || " .,-:()/".contains(c) {
        0.7
    } else if c.is_ascii() {
        1.05
    } else {
        1.1
    }
}

/// 字の墨が、送り幅の外（左右）へはみ出す分の見積もり（em）。
/// Hiragino Sans で、基準点より左へ最も出るのは「‿」と結合記号の 0.39 em（「j」は 0.13 em）。
const SIDE_BEARING_EM: f32 = 0.4;

/// 項目の文字が占める範囲（図面 mm の矩形）と、その色。文字が無ければ None。
/// 文字の箱は、幅が送り幅の見積もりの合計に、左右へ 0.4 em ずつ足したもの。高さはベースラインの上に 1.1 em、下に 0.35 em。
/// 回転した箱を囲む矩形を返す。
fn text_box(item: &Item) -> Option<([f32; 2], [f32; 2], Rgba)> {
    let Shape::Text {
        at,
        text,
        rotation_deg,
    } = &item.shape
    else {
        return None;
    };
    let color = item.paint.fill?;
    let em = item.paint.font_size.abs();
    let width = text.chars().map(advance_bound).sum::<f32>() * em;
    let (left, right) = if item.paint.anchor_middle {
        (-width / 2.0, width / 2.0)
    } else {
        (0.0, width)
    };
    let (left, right) = (left - SIDE_BEARING_EM * em, right + SIDE_BEARING_EM * em);
    let (top, bottom) = (-1.1 * em, 0.35 * em);
    // 画面で時計回りが正（y は下向き）。
    let (sin, cos) = rotation_deg.to_radians().sin_cos();
    let corners = [[left, top], [right, top], [right, bottom], [left, bottom]]
        .map(|[x, y]| [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos]);
    let low = |k: usize| corners.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
    let high = |k: usize| {
        corners
            .iter()
            .map(|p| p[k])
            .fold(f32::NEG_INFINITY, f32::max)
    };
    Some(([low(0), low(1)], [high(0), high(1)], color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_dashes_gives_up_when_the_budget_runs_out() {
        // 長さ 100 を、10 の線と 10 の空きで切る。区間を 10 個使うので、10 回で終わる。
        let edges = [([0.0, 0.0], [100.0, 0.0])];
        let (lengths, dash) = ([100.0], [10.0, 10.0]);
        assert_eq!(
            walk_dashes(&edges, &lengths, &dash, 10).map(|d| d.len()),
            Some(5)
        );
        assert_eq!(walk_dashes(&edges, &lengths, &dash, 9), None);
        // 回数の上限は、本数の上限いっぱいの道でも足りる。
        let long = [([0.0, 0.0], [40_000.0, 0.0])];
        let cut = cut_dashes(&long, &[1.0, 1.0], 20_000).expect("上限ちょうどは切る");
        assert_eq!(cut.len(), 20_000);
    }

    #[test]
    fn dashes_are_measured_in_double_precision() {
        // 長さ 2^65 を、2^50 の線と 2^50 の空きで切る（どれも単精度で正確に表せる値）。
        // 単精度では長さの 2 乗（2^130）が桁あふれする。数えた長さと同じ長さで切り進むので、止まる。
        let (length, dash) = (2.0_f32.powi(65), 2.0_f32.powi(50));
        let edges = [([0.0, 0.0], [length, 0.0])];
        let cut = cut_dashes(&edges, &[dash, dash], 20_000).expect("16,384 本は上限の内側");
        assert_eq!(cut.len(), 16_384);
        assert_eq!(
            cut.last().unwrap(),
            &([length - 2.0 * dash, 0.0], [length - dash, 0.0])
        );
    }

    #[test]
    fn cells_are_marked_hit_and_cleared_by_rectangle() {
        let n = 256;
        let mut cells = Cells::new(n);
        assert!(!cells.hits((0, 0, n - 1, n - 1)));
        // 語の境目（63 と 64）をまたぐ矩形。
        cells.mark((60, 10, 70, 12));
        assert!(cells.hits((70, 12, 70, 12)));
        assert!(cells.hits((0, 11, 60, 11)));
        assert!(!cells.hits((71, 10, 255, 12)));
        assert!(!cells.hits((0, 10, 59, 12)));
        assert!(!cells.hits((60, 13, 70, 255)));
        assert!(!cells.hits((60, 0, 70, 9)));
        cells.clear();
        assert!(!cells.hits((0, 0, n - 1, n - 1)));
        // 1 辺が 64 の倍数でない升目。行の終わりの語が、次の行にはみ出さない。
        let mut cells = Cells::new(100);
        cells.mark((99, 0, 99, 0));
        assert!(!cells.hits((0, 1, 99, 99)));
        assert!(cells.hits((64, 0, 99, 0)));
    }

    #[test]
    fn the_grid_follows_the_size_of_the_drawing() {
        // 長いほうの辺を約 100 mm ごとに分ける。少なくとも 64、多くても 2048。
        let grid = |w: f32, h: f32| Grid::new([w, h], CELL_MM, GRID_MIN, GRID_MAX);
        assert_eq!(grid(12_480.0, 12_480.0).n, 125);
        assert_eq!(grid(2_000.0, 1_000.0).n, 64);
        assert_eq!(grid(150_000.0, 150_000.0).n, 1500);
        assert_eq!(grid(1.0e9, 1.0e9).n, 2048);
        // 大きさが正の数でない図では、升は 1 つ。
        assert_eq!(grid(0.0, 100.0).n, 1);
        assert_eq!(grid(-100.0, 100.0).n, 1);
        assert_eq!(grid(f32::NAN, 100.0).n, 1);
    }

    #[test]
    fn positions_map_to_cells_and_stay_inside_the_grid() {
        let grid = Grid {
            size: [2560.0, 2560.0],
            n: 256,
        };
        assert_eq!(grid.rect([0.0, 10.0], [25.0, 2559.0]), (0, 1, 2, 255));
        // 図の外と、数でない値。
        assert_eq!(
            grid.rect([-50.0, f32::NAN], [1e9, f32::INFINITY]),
            (0, 0, 255, 255)
        );
        // 升が 1 つの升目では、どこも同じ升。
        let one = Grid {
            size: [-10.0, 0.0],
            n: 1,
        };
        assert_eq!(one.rect([-5.0, 3.0], [8.0, 9.0]), (0, 0, 0, 0));
    }

    #[test]
    fn a_text_box_follows_anchor_size_and_rotation() {
        let label = |text: &str, rotation_deg: f32, anchor_middle: bool| Item {
            group: 0,
            shape: Shape::Text {
                at: [1000.0, 1000.0],
                text: text.into(),
                rotation_deg,
            },
            paint: Paint {
                font_size: 100.0,
                anchor_middle,
                ..Paint::default()
            },
        };
        let close =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
        // 「和室」は 2 × 1.1 em。左ぞろえなら基準点から右へ。左右に 0.4 em ずつ足し、上に 1.1 em、下に 0.35 em。
        let (min, max, _) = text_box(&label("和室", 0.0, false)).unwrap();
        assert!(
            close(min, [960.0, 890.0]) && close(max, [1260.0, 1035.0]),
            "{min:?} {max:?}"
        );
        // 中央ぞろえなら、左右に半分ずつ。
        let (min, max, _) = text_box(&label("和室", 0.0, true)).unwrap();
        assert!(
            close(min, [850.0, 890.0]) && close(max, [1150.0, 1035.0]),
            "{min:?} {max:?}"
        );
        // 数字と小数点は 0.7 em、ほかの ASCII は 1.05 em。
        let (min, max, _) = text_box(&label("16.5m", 0.0, false)).unwrap();
        assert!(
            close(min, [960.0, 890.0]) && close(max, [1425.0, 1035.0]),
            "{min:?} {max:?}"
        );
        // 時計回りに 90 度回すと、箱は基準点から下へ伸び、文字の上側は左へ向く。
        let (min, max, _) = text_box(&label("和室", 90.0, false)).unwrap();
        assert!(
            close(min, [965.0, 960.0]) && close(max, [1110.0, 1260.0]),
            "{min:?} {max:?}"
        );
        // 塗りの無い文字は描かないので、範囲も無い。
        let mut hidden = label("和室", 0.0, false);
        hidden.paint.fill = None;
        assert!(text_box(&hidden).is_none());
    }

    #[test]
    fn a_wide_stroke_is_covered_by_one_rectangle_per_edge() {
        // 200 m 四方の図（升は 2048 × 2048）に、2 m ずつ 100 本の辺を持つ折れ線。
        let grid = Grid::new([200_000.0, 200_000.0], CELL_MM, GRID_MIN, GRID_MAX);
        let polyline = |width: f32| Item {
            group: 0,
            shape: Shape::Polyline {
                points: (0..=100)
                    .map(|k| [k as f32 * 2000.0, (k % 2) as f32 * 100.0])
                    .collect(),
            },
            paint: Paint {
                fill: None,
                stroke: Some([0.0, 0.0, 0.0, 1.0]),
                stroke_width: width,
                ..Paint::default()
            },
        };
        let mut rects = Vec::new();
        // 細い線は、辺に沿って升の半分ごとに点を取る（2 m の辺に、約 42 個）。
        assert!(stroke_cells(&polyline(10.0), &grid, &mut rects).is_some());
        assert!(rects.len() > 4000, "{}", rects.len());
        // 太さが升よりずっと大きい線は、点ごとの矩形がどれも広い。辺ごとに 1 つで覆う。
        assert!(stroke_cells(&polyline(1.0e8), &grid, &mut rects).is_some());
        assert_eq!(rects.len(), 100);
        assert!(rects.iter().all(|r| *r == grid.all()));
    }

    #[test]
    fn large_text_boxes_are_kept_out_of_the_buckets() {
        const RED: Rgba = [1.0, 0.0, 0.0, 1.0];
        const WHITE: Rgba = [1.0, 1.0, 1.0, 1.0];
        let mut index = TextIndex::new([10_000.0, 8_000.0]);
        // 図の全体に掛かる箱を、色を変えながら 3 つ。升には入れず、段は 1 つずつ上がる。
        let everywhere = ([-1.0e6, -1.0e6], [1.0e6, 1.0e6]);
        assert_eq!(index.add(everywhere.0, everywhere.1, RED), 0);
        assert_eq!(index.add(everywhere.0, everywhere.1, WHITE), 1);
        assert_eq!(index.add(everywhere.0, everywhere.1, RED), 2);
        assert_eq!(index.large.len(), 3);
        assert!(index.touched.is_empty(), "大きな箱が升に入っている");
        // 小さな箱は升に入り、大きな箱との重なりも見る。
        assert_eq!(index.add([100.0, 100.0], [300.0, 200.0], WHITE), 3);
        assert_eq!(index.touched.len(), 1);
        // 小さな箱どうしは、同じ升の中で比べる。離れた箱は比べない。
        assert_eq!(index.add([150.0, 150.0], [350.0, 250.0], RED), 4);
        assert_eq!(
            index.add([9000.0, 7000.0], [9200.0, 7100.0], [0.0, 0.0, 0.0, 1.0]),
            3
        );
        index.clear();
        assert!(index.large.is_empty() && index.touched.is_empty() && index.boxes.is_empty());
        assert_eq!(index.add([100.0, 100.0], [300.0, 200.0], WHITE), 0);
    }

    #[test]
    fn the_text_index_follows_the_size_of_the_drawing() {
        // 文字を引く升は、約 1 m ごと。少なくとも 16、多くても 512。
        assert_eq!(TextIndex::new([12_480.0, 12_480.0]).grid.n, 16);
        assert_eq!(TextIndex::new([150_000.0, 150_000.0]).grid.n, 150);
        assert_eq!(TextIndex::new([1.0e9, 1.0e9]).grid.n, 512);
        assert_eq!(TextIndex::new([0.0, 100.0]).grid.n, 1);
    }
}
