use lyon_tessellation::path::Path;
use lyon_tessellation::path::math::point;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillRule, FillTessellator, VertexBuffers};

pub type Rgba = [f32; 4];

#[derive(Debug, Clone, PartialEq)]
pub struct Paint {
    pub fill: Option<Rgba>,
    pub stroke: Option<Rgba>,
    pub stroke_width: f32,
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

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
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
    pub group: u32,
    pub shape: Shape,
    pub paint: Paint,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub size: [f32; 2],
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct FillVertex {
    pub position: [f32; 2],
    pub color: Rgba,
}

#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct LineSegment {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub width: f32,
    pub round: [f32; 2],
    pub _pad: f32,
    pub color: Rgba,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub at: [f32; 2],
    pub text: String,
    pub size: f32,
    pub rotation_deg: f32,
    pub anchor_middle: bool,
    pub color: Rgba,
    pub layer: u32,
}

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
    pub batches: Vec<Batch>,
}

pub const CURVE_TOLERANCE: f32 = 0.1;

const CIRCLE_STEPS_MIN: usize = 16;
const CIRCLE_STEPS_MAX: usize = 720;

/// 半径 `radius` の円を折れ線にするときの、1 周の分割数。辺の中点と弧のずれが `CURVE_TOLERANCE` に収まる数。
pub fn circle_steps(radius: f32) -> usize {
    let steps = std::f32::consts::PI * (radius.abs() / (2.0 * CURVE_TOLERANCE)).sqrt();
    (steps.ceil() as usize).clamp(CIRCLE_STEPS_MIN, CIRCLE_STEPS_MAX)
}

pub const MAX_DASHES_PER_PATH: usize = 20_000;

pub const MAX_COORDINATE: f32 = 1.0e9;

fn in_range(v: f32) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}

fn in_range_pair(p: &[f32; 2]) -> bool {
    in_range(p[0]) && in_range(p[1])
}

impl Item {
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

type Mark = (u32, u32, u32);

fn mark(out: &Geometry) -> Mark {
    (
        out.fill_indices.len() as u32,
        out.lines.len() as u32,
        out.texts.len() as u32,
    )
}

fn close(out: &mut Geometry, begin: Mark) -> Mark {
    let end = mark(out);
    out.batches.push(Batch {
        fill_indices: begin.0..end.0,
        lines: begin.1..end.1,
        texts: begin.2..end.2,
    });
    end
}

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
            if let Some(color) = paint.fill
                && in_range_pair(&out.size)
            {
                let [w, h] = out.size;
                fill_polygon(out, tess, &[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], color);
            }
        }
        Shape::Line { from, to } => stroke_path(out, &[*from, *to], false, paint),
        Shape::Polyline { points } => {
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
            edges.retain(|(a, b)| a != b);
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

fn cut_dashes(edges: &[Edge], pattern: &[f32], limit: usize) -> Option<Vec<Edge>> {
    if pattern.is_empty() || pattern.iter().any(|d| d.is_nan() || *d < 0.0) {
        return None;
    }
    let mut dash: Vec<f64> = pattern.iter().map(|d| f64::from(*d)).collect();
    if dash.len() % 2 == 1 {
        dash.extend(dash.clone());
    }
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
    let budget = 4 * limit + 4 * dash.len() + 2 * edges.len();
    walk_dashes(edges, &lengths, &dash, budget)
}

fn walk_dashes(
    edges: &[Edge],
    lengths: &[f64],
    dash: &[f64],
    mut budget: usize,
) -> Option<Vec<Edge>> {
    let mut dashes = Vec::new();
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

fn circle_points(center: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    let steps = circle_steps(radius);
    (0..steps)
        .map(|k| {
            let a = k as f32 / steps as f32 * std::f32::consts::TAU;
            [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
        })
        .collect()
}

fn arc_points(from: [f32; 2], to: [f32; 2], radius: f32, clockwise: bool) -> Vec<[f32; 2]> {
    let (vx, vy) = (to[0] - from[0], to[1] - from[1]);
    let chord = (vx * vx + vy * vy).sqrt();
    if chord <= 0.0 || radius <= 0.0 {
        return vec![from, to];
    }
    let radius = radius.max(chord / 2.0);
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

const CELL_MM: f32 = 100.0;

const GRID_MIN: usize = 64;
const GRID_MAX: usize = 2048;

type CellRect = (usize, usize, usize, usize);

#[derive(Clone, Copy)]
struct Grid {
    size: [f32; 2],
    n: usize,
}

impl Grid {
    fn new(size: [f32; 2], cell: f32, min: usize, max: usize) -> Self {
        let valid = size.iter().all(|v| v.is_finite() && *v > 0.0);
        let n = if valid {
            ((size[0].max(size[1]) / cell).ceil() as usize).clamp(min, max)
        } else {
            1
        };
        Self { size, n }
    }

    fn cell(&self) -> [f32; 2] {
        [self.size[0] / self.n as f32, self.size[1] / self.n as f32]
    }

    fn rect(&self, min: [f32; 2], max: [f32; 2]) -> CellRect {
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

struct Cells {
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

fn same_color(a: Rgba, b: Rgba) -> bool {
    a[..3] == b[..3]
}

#[derive(Clone, Copy)]
enum Ink {
    None,
    One(Rgba),
    Mixed,
}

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

struct TextBox {
    min: [f32; 2],
    max: [f32; 2],
    color: Rgba,
    layer: u32,
}

struct TextIndex {
    grid: Grid,
    boxes: Vec<TextBox>,
    buckets: Vec<Vec<u32>>,
    touched: Vec<u32>,
    large: Vec<u32>,
}

const BUCKET_MM: f32 = 1000.0;

const BUCKETS_MIN: usize = 16;
const BUCKETS_MAX: usize = 512;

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

    fn add(&mut self, min: [f32; 2], max: [f32; 2], color: Rgba) -> u32 {
        let (x0, y0, x1, y1) = self.grid.rect(min, max);
        let is_large = (x1 - x0 + 1) * (y1 - y0 + 1) > LARGE_BOX_BUCKETS;
        let above = |other: &TextBox| {
            let apart = other.max[0] < min[0]
                || max[0] < other.min[0]
                || other.max[1] < min[1]
                || max[1] < other.min[1];
            (!apart && !same_color(other.color, color)).then_some(other.layer + 1)
        };
        let boxes = &self.boxes;
        let layer = if is_large {
            boxes.iter().filter_map(above).max()
        } else {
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

fn stroke_cells(item: &Item, grid: &Grid, out: &mut Vec<CellRect>) -> Option<Rgba> {
    out.clear();
    let color = item.paint.stroke?;
    if item.paint.stroke_width <= 0.0 {
        return None;
    }
    let cell = grid.cell();
    let half = item.paint.stroke_width / 2.0;
    let reach = [half + cell[0] / 2.0, half + cell[1] / 2.0];
    let around = |low: [f32; 2], high: [f32; 2]| {
        grid.rect(
            [low[0] - reach[0], low[1] - reach[1]],
            [high[0] + reach[0], high[1] + reach[1]],
        )
    };
    let wide = half > 4.0 * cell[0].min(cell[1]);
    let mut edge = |a: [f32; 2], b: [f32; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let steps = (2.0 * (dx.abs() / cell[0]).max(dy.abs() / cell[1])).ceil();
        if wide || steps.is_nan() || steps > (4 * grid.n) as f32 {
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

fn advance_bound(c: char) -> f32 {
    if c.is_ascii_digit() || " .,-:()/".contains(c) {
        0.7
    } else if c.is_ascii() {
        1.05
    } else {
        1.1
    }
}

const SIDE_BEARING_EM: f32 = 0.4;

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
        let edges = [([0.0, 0.0], [100.0, 0.0])];
        let (lengths, dash) = ([100.0], [10.0, 10.0]);
        assert_eq!(
            walk_dashes(&edges, &lengths, &dash, 10).map(|d| d.len()),
            Some(5)
        );
        assert_eq!(walk_dashes(&edges, &lengths, &dash, 9), None);
        let long = [([0.0, 0.0], [40_000.0, 0.0])];
        let cut = cut_dashes(&long, &[1.0, 1.0], 20_000).expect("上限ちょうどは切る");
        assert_eq!(cut.len(), 20_000);
    }

    #[test]
    fn dashes_are_measured_in_double_precision() {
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
        cells.mark((60, 10, 70, 12));
        assert!(cells.hits((70, 12, 70, 12)));
        assert!(cells.hits((0, 11, 60, 11)));
        assert!(!cells.hits((71, 10, 255, 12)));
        assert!(!cells.hits((0, 10, 59, 12)));
        assert!(!cells.hits((60, 13, 70, 255)));
        assert!(!cells.hits((60, 0, 70, 9)));
        cells.clear();
        assert!(!cells.hits((0, 0, n - 1, n - 1)));
        let mut cells = Cells::new(100);
        cells.mark((99, 0, 99, 0));
        assert!(!cells.hits((0, 1, 99, 99)));
        assert!(cells.hits((64, 0, 99, 0)));
    }

    #[test]
    fn the_grid_follows_the_size_of_the_drawing() {
        let grid = |w: f32, h: f32| Grid::new([w, h], CELL_MM, GRID_MIN, GRID_MAX);
        assert_eq!(grid(12_480.0, 12_480.0).n, 125);
        assert_eq!(grid(2_000.0, 1_000.0).n, 64);
        assert_eq!(grid(150_000.0, 150_000.0).n, 1500);
        assert_eq!(grid(1.0e9, 1.0e9).n, 2048);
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
        assert_eq!(
            grid.rect([-50.0, f32::NAN], [1e9, f32::INFINITY]),
            (0, 0, 255, 255)
        );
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
        let (min, max, _) = text_box(&label("和室", 0.0, false)).unwrap();
        assert!(
            close(min, [960.0, 890.0]) && close(max, [1260.0, 1035.0]),
            "{min:?} {max:?}"
        );
        let (min, max, _) = text_box(&label("和室", 0.0, true)).unwrap();
        assert!(
            close(min, [850.0, 890.0]) && close(max, [1150.0, 1035.0]),
            "{min:?} {max:?}"
        );
        let (min, max, _) = text_box(&label("16.5m", 0.0, false)).unwrap();
        assert!(
            close(min, [960.0, 890.0]) && close(max, [1425.0, 1035.0]),
            "{min:?} {max:?}"
        );
        let (min, max, _) = text_box(&label("和室", 90.0, false)).unwrap();
        assert!(
            close(min, [965.0, 960.0]) && close(max, [1110.0, 1260.0]),
            "{min:?} {max:?}"
        );
        let mut hidden = label("和室", 0.0, false);
        hidden.paint.fill = None;
        assert!(text_box(&hidden).is_none());
    }

    #[test]
    fn a_wide_stroke_is_covered_by_one_rectangle_per_edge() {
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
        assert!(stroke_cells(&polyline(10.0), &grid, &mut rects).is_some());
        assert!(rects.len() > 4000, "{}", rects.len());
        assert!(stroke_cells(&polyline(1.0e8), &grid, &mut rects).is_some());
        assert_eq!(rects.len(), 100);
        assert!(rects.iter().all(|r| *r == grid.all()));
    }

    #[test]
    fn large_text_boxes_are_kept_out_of_the_buckets() {
        const RED: Rgba = [1.0, 0.0, 0.0, 1.0];
        const WHITE: Rgba = [1.0, 1.0, 1.0, 1.0];
        let mut index = TextIndex::new([10_000.0, 8_000.0]);
        let everywhere = ([-1.0e6, -1.0e6], [1.0e6, 1.0e6]);
        assert_eq!(index.add(everywhere.0, everywhere.1, RED), 0);
        assert_eq!(index.add(everywhere.0, everywhere.1, WHITE), 1);
        assert_eq!(index.add(everywhere.0, everywhere.1, RED), 2);
        assert_eq!(index.large.len(), 3);
        assert!(index.touched.is_empty(), "大きな箱が升に入っている");
        assert_eq!(index.add([100.0, 100.0], [300.0, 200.0], WHITE), 3);
        assert_eq!(index.touched.len(), 1);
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
        assert_eq!(TextIndex::new([12_480.0, 12_480.0]).grid.n, 16);
        assert_eq!(TextIndex::new([150_000.0, 150_000.0]).grid.n, 150);
        assert_eq!(TextIndex::new([1.0e9, 1.0e9]).grid.n, 512);
        assert_eq!(TextIndex::new([0.0, 100.0]).grid.n, 1);
    }
}
