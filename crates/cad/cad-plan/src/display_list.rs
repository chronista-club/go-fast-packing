//! 平面図の表示リスト。配置は未丸めの図面 mm、x 右・y 下。配列順に描く（spec/design 40）。
//! 色や線幅を含む型付きデータだけを持ち、SVG断片・I/O・GPU資源は持たない。

use crate::{
    Plan,
    geom::{Pt, signed_area},
    layout::{Frame, MARGIN, dir, resolve_floor, strip},
    render_types::{RenderError, UnderlayImage},
};
use serde::Serialize;

mod resolved;
pub use resolved::{ResolveError, ResolvedItem, ResolvedStyle, format_text_runs};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DisplayList {
    pub floor: String,
    pub view_box: [f64; 4],
    /// SVG座標 (0, 0) に対応する文書座標。丸めなし、y 上向き。
    pub origin: [f64; 2],
    pub mm_per_px: f64,
    pub font_family: String,
    /// このリスト内だけの要素表。commandが主形状を、Draw.sourceがこの表を参照する。
    pub elements: Vec<Element>,
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Element {
    /// 文書に名前のない寸法・候補線はNone。dataのindexは文書内の順序。
    pub name: Option<String>,
    pub data: ElementData,
    pub command: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementKind {
    Point,
    GridX,
    GridY,
    Wall,
    Door,
    Window,
    Room,
    Dimension,
    Sketch,
    Underlay,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElementData {
    Point {
        doc_x: f64,
        doc_y: f64,
    },
    GridX {
        at_mm: f64,
    },
    GridY {
        at_mm: f64,
    },
    Wall {
        wall_kind: String,
        thickness_mm: f64,
        from: String,
        to: String,
        /// 壁の芯の from → to（SVG座標、丸めなし）。
        axis: [[f64; 2]; 2],
    },
    Door {
        wall: String,
        at_mm: f64,
        width_mm: f64,
    },
    Window {
        wall: String,
        at_mm: f64,
        width_mm: f64,
    },
    Room {
        use_: Option<String>,
    },
    Dimension {
        index: usize,
    },
    Sketch {
        index: usize,
    },
    Underlay {
        pdf: String,
        page: u32,
    },
}
impl Element {
    pub fn kind(&self) -> ElementKind {
        match self.data {
            ElementData::Point { .. } => ElementKind::Point,
            ElementData::GridX { .. } => ElementKind::GridX,
            ElementData::GridY { .. } => ElementKind::GridY,
            ElementData::Wall { .. } => ElementKind::Wall,
            ElementData::Door { .. } => ElementKind::Door,
            ElementData::Window { .. } => ElementKind::Window,
            ElementData::Room { .. } => ElementKind::Room,
            ElementData::Dimension { .. } => ElementKind::Dimension,
            ElementData::Sketch { .. } => ElementKind::Sketch,
            ElementData::Underlay { .. } => ElementKind::Underlay,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Background,
    Points,
    Rooms,
    Underlay,
    Grid,
    Sketch,
    Walls,
    Openings,
    Dimensions,
    Labels,
}

/// 順序も契約。Groupのstyleは子へ継承し、Drawのstyleで同じ属性を上書きする。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    BeginGroup { layer: Layer, style: Vec<Style> },
    EndGroup,
    Draw(Draw),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Draw {
    pub layer: Layer,
    pub source: Option<usize>,
    pub shape: Shape,
    /// 属性の順序はSVGのバイト互換に使う。意味は型と値で決まる。
    pub style: Vec<Style>,
    /// 既存SVGが持っていたdata属性だけを出す。選択の参照はsourceが正本。
    pub svg_metadata: SvgMetadata,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SvgMetadata {
    pub element: bool,
    pub layer: bool,
    pub opening: Option<DoorSymbol>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DoorSymbol {
    Sliding,
    Swing,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Shape {
    /// 全描画領域の背景。SVGでは従来の100%矩形を出す。
    Background,
    /// 明示点の選択アンカー。現行の平面図には印を描かない。
    Point {
        at: [f64; 2],
    },
    Line {
        from: [f64; 2],
        to: [f64; 2],
    },
    Polyline {
        points: Vec<[f64; 2]>,
    },
    Polygon {
        points: Vec<[f64; 2]>,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
    },
    /// 円弧。from→to、SVGと同じy下向きでclockwiseが回転方向。
    Arc {
        from: [f64; 2],
        to: [f64; 2],
        radius: f64,
        clockwise: bool,
    },
    Text {
        at: [f64; 2],
        runs: Vec<TextRun>,
        rotation: Option<f64>,
    },
    Image {
        at: [f64; 2],
        size: [f64; 2],
        png: Vec<u8>,
    },
}

/// 文字にする数値も未丸めで保持し、書式は出力時に適用する。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TextRun {
    Literal {
        text: String,
    },
    Fixed {
        value: f64,
        decimals: usize,
    },
    /// 寸法の従来表記。0.5は1（f64::round）、その後整数で書く。
    Dimension {
        mm: f64,
    },
}
impl From<&str> for TextRun {
    fn from(s: &str) -> Self {
        Self::Literal { text: s.into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "unit", content = "value", rename_all = "snake_case")]
pub enum Length {
    DrawingMm(f64),
    PaperMm(f64),
    ScreenPx(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "property", content = "value", rename_all = "snake_case")]
pub enum Style {
    /// 色はsRGBのCSS hex/name。Noneは塗り/線なし。
    Fill(Option<String>),
    Stroke(Option<String>),
    StrokeWidth(Length),
    Dash(Vec<Length>),
    FillOpacity(f64),
    Opacity(f64),
    FontSize(Length),
    TextAnchorMiddle,
}
fn fill(c: &str) -> Style {
    Style::Fill(Some(c.into()))
}
fn stroke(c: &str) -> Style {
    Style::Stroke(Some(c.into()))
}
fn width(v: f64) -> Style {
    Style::StrokeWidth(Length::DrawingMm(v))
}
fn font(v: f64) -> Style {
    Style::FontSize(Length::DrawingMm(v))
}
fn line(from: [f64; 2], to: [f64; 2]) -> Shape {
    Shape::Line { from, to }
}
fn text(at: [f64; 2], s: &str) -> Shape {
    Shape::Text {
        at,
        runs: vec![s.into()],
        rotation: None,
    }
}
fn polygon(points: impl IntoIterator<Item = [f64; 2]>) -> Shape {
    Shape::Polygon {
        points: points.into_iter().collect(),
    }
}

struct Builder {
    frame: Frame,
    list: DisplayList,
}
impl Builder {
    fn p(&self, p: Pt) -> [f64; 2] {
        let (x, y) = self.frame.p(p);
        [x, y]
    }
    fn begin(&mut self, layer: Layer, style: Vec<Style>) {
        self.list
            .commands
            .push(Command::BeginGroup { layer, style });
    }
    fn end(&mut self) {
        self.list.commands.push(Command::EndGroup);
    }
    fn draw(
        &mut self,
        layer: Layer,
        source: Option<usize>,
        shape: Shape,
        style: Vec<Style>,
    ) -> usize {
        let index = self.list.commands.len();
        self.list.commands.push(Command::Draw(Draw {
            layer,
            source,
            shape,
            style,
            svg_metadata: SvgMetadata::default(),
        }));
        index
    }
    fn element(&mut self, name: Option<&str>, data: ElementData) -> usize {
        let index = self.list.elements.len();
        self.list.elements.push(Element {
            name: name.map(str::to_owned),
            data,
            command: self.list.commands.len(),
        });
        index
    }
    fn metadata(&mut self, command: usize, metadata: SvgMetadata) {
        let Command::Draw(draw) = &mut self.list.commands[command] else {
            unreachable!()
        };
        draw.svg_metadata = metadata;
    }
}

/// Planと読み込み済み画像だけから導く純関数。座標・寸法を丸めず、書式はwriterへ渡す。
pub fn floor_display_list(
    plan: &Plan,
    floor_name: &str,
    underlay: Option<&UnderlayImage>,
) -> Result<DisplayList, RenderError> {
    let floor = plan
        .building
        .floors
        .iter()
        .find(|f| f.name == floor_name)
        .ok_or_else(|| RenderError::NoSuchFloor(floor_name.into()))?;
    let page_rect = floor.underlay.as_ref().zip(underlay).and_then(|(u, img)| {
        let k = u.mm_per_pt.0;
        if !(k > 0.0 && k.is_finite()) || img.dpi <= 0.0 {
            return None;
        }
        let w_pt = img.width_px as f64 * 72.0 / img.dpi;
        let h_pt = img.height_px as f64 * 72.0 / img.dpi;
        Some((-u.origin_x.0 * k, -u.origin_y.0 * k, w_pt * k, h_pt * k))
    });
    let r = resolve_floor(plan, floor_name, page_rect)?;
    let mut b = Builder {
        frame: r.frame,
        list: DisplayList {
            floor: floor_name.into(),
            view_box: [0.0, 0.0, r.frame.width, r.frame.height],
            origin: [r.frame.min_x - MARGIN, r.frame.max_y + MARGIN],
            mm_per_px: 10.0,
            font_family: "sans-serif".into(),
            elements: Vec::new(),
            commands: Vec::new(),
        },
    };
    b.draw(
        Layer::Background,
        None,
        Shape::Background,
        vec![fill("white")],
    );
    for p in &floor.points {
        let source = b.element(
            Some(&p.name),
            ElementData::Point {
                doc_x: p.x.0,
                doc_y: p.y.0,
            },
        );
        b.draw(
            Layer::Points,
            Some(source),
            Shape::Point {
                at: b.p(Pt::new(p.x.0, p.y.0)),
            },
            vec![],
        );
    }
    b.begin(Layer::Rooms, vec![]);
    for room in &r.rooms {
        let name = room.source.name.as_str();
        let poly = &room.poly;
        let source = b.element(
            Some(name),
            ElementData::Room {
                use_: room.source.use_.clone(),
            },
        );
        let points = poly.iter().map(|p| b.p(*p)).collect::<Vec<_>>();
        let command = b.draw(
            Layer::Rooms,
            Some(source),
            polygon(points),
            vec![fill("#f6f3e8"), Style::Stroke(None)],
        );
        b.metadata(
            command,
            SvgMetadata {
                element: true,
                ..Default::default()
            },
        );
        let area = signed_area(poly).abs() / 1e6;
        let n = poly.len() as f64;
        let cx = poly.iter().map(|p| p.x).sum::<f64>() / n;
        let cy = poly.iter().map(|p| p.y).sum::<f64>() / n;
        let [sx, sy] = b.p(Pt::new(cx, cy));
        let bbox_w = poly.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max)
            - poly.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        // 表記の文字数だけが文字サイズを決める。数値自体はTextRunへ未丸めで渡す。
        let area_runs = vec![
            TextRun::Fixed {
                value: area,
                decimals: 2,
            },
            " ㎡".into(),
        ];
        let area_text = format_text_runs(&area_runs);
        let name_font = fit_font(340.0, bbox_w, name);
        let area_font = fit_font(240.0, bbox_w, &area_text);
        b.draw(
            Layer::Labels,
            Some(source),
            text([sx, sy - name_font * 0.18], name),
            vec![font(name_font), Style::TextAnchorMiddle, fill("#222")],
        );
        b.draw(
            Layer::Labels,
            Some(source),
            Shape::Text {
                at: [sx, sy + area_font * 1.17],
                runs: area_runs,
                rotation: None,
            },
            vec![font(area_font), Style::TextAnchorMiddle, fill("#555")],
        );
    }
    b.end();
    if let (Some((left, bottom, w, h)), Some(img), Some(u)) = (page_rect, underlay, &floor.underlay)
    {
        let source = b.element(
            Some(&u.pdf),
            ElementData::Underlay {
                pdf: u.pdf.clone(),
                page: u.page,
            },
        );
        let command = b.draw(
            Layer::Underlay,
            Some(source),
            Shape::Image {
                at: b.p(Pt::new(left, bottom + h)),
                size: [w, h],
                png: img.png.clone(),
            },
            vec![Style::Opacity(0.5)],
        );
        b.metadata(
            command,
            SvgMetadata {
                layer: true,
                ..Default::default()
            },
        );
    }
    b.begin(
        Layer::Grid,
        vec![
            stroke("#9aa"),
            width(10.0),
            Style::Dash(vec![
                Length::DrawingMm(300.0),
                Length::DrawingMm(150.0),
                Length::DrawingMm(60.0),
                Length::DrawingMm(150.0),
            ]),
            Style::Fill(None),
        ],
    );
    for (name, x) in &r.gx {
        let source = b.element(Some(name), ElementData::GridX { at_mm: *x });
        let [from, to] = b.frame.grid_x_line(*x);
        b.draw(Layer::Grid, Some(source), line(from, to), vec![]);
        bubble(&mut b, [from[0], from[1] - 350.0], name, source);
    }
    for (name, y) in &r.gy {
        let source = b.element(Some(name), ElementData::GridY { at_mm: *y });
        let [from, to] = b.frame.grid_y_line(*y);
        b.draw(Layer::Grid, Some(source), line(from, to), vec![]);
        bubble(&mut b, [from[0] - 350.0, from[1]], name, source);
    }
    b.end();
    b.begin(Layer::Sketch, vec![stroke("#1d6fd1"), Style::Fill(None)]);
    for (index, (a, c, t)) in r.sketch.iter().enumerate() {
        let source = b.element(None, ElementData::Sketch { index });
        // 旧 !(距離 < 1mm) と同じく、比較不能なNaNも帯を描く。
        if let Some(t) = t
            && *t > 0.0
            && a.dist(*c).partial_cmp(&1.0) != Some(std::cmp::Ordering::Less)
        {
            let points = strip(*a, *c, t / 2.0).map(|p| b.p(p));
            b.draw(
                Layer::Sketch,
                Some(source),
                polygon(points),
                vec![
                    fill("#1d6fd1"),
                    Style::FillOpacity(0.12),
                    Style::Stroke(None),
                ],
            );
        }
        let command = b.draw(
            Layer::Sketch,
            Some(source),
            line(b.p(*a), b.p(*c)),
            vec![width(14.0)],
        );
        b.metadata(
            command,
            SvgMetadata {
                element: true,
                ..Default::default()
            },
        );
    }
    b.end();
    b.begin(Layer::Walls, vec![]);
    for w in &r.walls {
        let source = b.element(
            Some(w.name),
            ElementData::Wall {
                wall_kind: if w.exterior { "exterior" } else { "partition" }.into(),
                thickness_mm: w.t,
                from: w.source.from.clone(),
                to: w.source.to.clone(),
                axis: [b.p(w.a), b.p(w.b)],
            },
        );
        let points = w.polygon().map(|p| b.p(p));
        let command = b.draw(
            Layer::Walls,
            Some(source),
            polygon(points),
            vec![fill(if w.exterior { "#3a3a3a" } else { "#8a8a8a" })],
        );
        b.metadata(
            command,
            SvgMetadata {
                element: true,
                ..Default::default()
            },
        );
    }
    b.end();
    b.begin(Layer::Openings, vec![]);
    for o in &r.openings {
        let Some(w) = r.walls.iter().find(|w| w.name == o.wall) else {
            continue;
        };
        let shape = o.shape(w);
        let (center, j1, j2, nrm) = (shape.center, shape.j1, shape.j2, shape.normal);
        let data = if o.door {
            ElementData::Door {
                wall: o.wall.into(),
                at_mm: o.at,
                width_mm: o.width,
            }
        } else {
            ElementData::Window {
                wall: o.wall.into(),
                at_mm: o.at,
                width_mm: o.width,
            }
        };
        let source = b.element(Some(o.name), data);
        let command = b.draw(
            Layer::Openings,
            Some(source),
            polygon(shape.polygon.map(|p| b.p(p))),
            vec![fill("white")],
        );
        b.metadata(
            command,
            SvgMetadata {
                element: true,
                opening: if o.door {
                    Some(if o.sliding {
                        DoorSymbol::Sliding
                    } else {
                        DoorSymbol::Swing
                    })
                } else {
                    None
                },
                ..Default::default()
            },
        );
        if o.door && o.sliding {
            let off = w.t / 6.0;
            let mid = Pt::new(center.x, center.y);
            for (p0, p1, k) in [(j1, mid, 1.0), (mid, j2, -1.0)] {
                let a = Pt::new(p0.x + nrm.x * off * k, p0.y + nrm.y * off * k);
                let c = Pt::new(p1.x + nrm.x * off * k, p1.y + nrm.y * off * k);
                b.draw(
                    Layer::Openings,
                    Some(source),
                    line(b.p(a), b.p(c)),
                    vec![stroke("#222"), width(25.0)],
                );
            }
        } else if o.door {
            let tip = Pt::new(j1.x + nrm.x * o.width, j1.y + nrm.y * o.width);
            let [hx, hy] = b.p(j1);
            let [tx, ty] = b.p(tip);
            let [jx, jy] = b.p(j2);
            let cross = (tx - hx) * (jy - hy) - (ty - hy) * (jx - hx);
            b.draw(
                Layer::Openings,
                Some(source),
                line([hx, hy], [tx, ty]),
                vec![stroke("#222"), width(25.0)],
            );
            b.draw(
                Layer::Openings,
                Some(source),
                Shape::Arc {
                    from: [tx, ty],
                    to: [jx, jy],
                    radius: o.width,
                    clockwise: cross > 0.0,
                },
                vec![Style::Fill(None), stroke("#222"), width(12.0)],
            );
        } else {
            for k in [-1.0, 1.0] {
                let off = w.t / 6.0 * k;
                let p1 = Pt::new(j1.x + nrm.x * off, j1.y + nrm.y * off);
                let p2 = Pt::new(j2.x + nrm.x * off, j2.y + nrm.y * off);
                b.draw(
                    Layer::Openings,
                    Some(source),
                    line(b.p(p1), b.p(p2)),
                    vec![stroke("#222"), width(18.0)],
                );
            }
        }
    }
    b.end();
    b.begin(
        Layer::Dimensions,
        vec![stroke("#333"), width(12.0), fill("#333"), font(260.0)],
    );
    let base_y = b.frame.min_y - MARGIN + 900.0;
    for pair in r.gx.windows(2) {
        dim_line(
            &mut b,
            Pt::new(pair[0].1, base_y),
            Pt::new(pair[1].1, base_y),
            0.0,
            None,
        );
    }
    let base_x = b.frame.max_x + MARGIN - 900.0;
    for pair in r.gy.windows(2) {
        dim_line(
            &mut b,
            Pt::new(base_x, pair[0].1),
            Pt::new(base_x, pair[1].1),
            0.0,
            None,
        );
    }
    for (index, a, c, offset) in &r.dims {
        let source = b.element(None, ElementData::Dimension { index: *index });
        dim_line(&mut b, *a, *c, *offset, Some(source));
    }
    b.end();
    let floor_area = (r
        .rooms
        .iter()
        .filter(|room| room.counted)
        .map(|room| signed_area(&room.poly).abs())
        .sum::<f64>()
        + 0.0)
        / 1e6;
    b.draw(
        Layer::Labels,
        None,
        Shape::Text {
            at: [300.0, 500.0],
            runs: vec![
                plan.building.name.as_str().into(),
                " ".into(),
                floor_name.into(),
                "  部屋合計 ".into(),
                TextRun::Fixed {
                    value: floor_area,
                    decimals: 2,
                },
                " ㎡".into(),
            ],
            rotation: None,
        },
        vec![font(360.0), fill("#222")],
    );
    Ok(b.list)
}

fn fit_font(base: f64, width_mm: f64, text: &str) -> f64 {
    let em: f64 = text
        .chars()
        .map(|ch| if ch.is_ascii() { 0.6 } else { 1.0 })
        .sum();
    if em <= 0.0 {
        return base;
    }
    (width_mm * 0.85 / em).min(base).max(120.0)
}
fn bubble(b: &mut Builder, at: [f64; 2], name: &str, source: usize) {
    b.draw(
        Layer::Grid,
        Some(source),
        Shape::Circle {
            center: at,
            radius: 320.0,
        },
        vec![
            fill("white"),
            stroke("#777"),
            width(12.0),
            Style::Dash(vec![]),
        ],
    );
    b.draw(
        Layer::Labels,
        Some(source),
        text([at[0], at[1] + 105.0], name),
        vec![
            font(300.0),
            Style::TextAnchorMiddle,
            fill("#333"),
            Style::Stroke(None),
        ],
    );
}
fn dim_line(b: &mut Builder, a: Pt, c: Pt, offset: f64, source: Option<usize>) {
    let (u, n) = dir(a, c);
    let a2 = Pt::new(a.x + n.x * offset, a.y + n.y * offset);
    let c2 = Pt::new(c.x + n.x * offset, c.y + n.y * offset);
    b.draw(Layer::Dimensions, source, line(b.p(a2), b.p(c2)), vec![]);
    if offset.abs() > 1.0 {
        for (p, q) in [(a, a2), (c, c2)] {
            b.draw(
                Layer::Dimensions,
                source,
                line(b.p(p), b.p(q)),
                vec![Style::Dash(vec![]), width(6.0)],
            );
        }
    }
    for q in [a2, c2] {
        b.draw(
            Layer::Dimensions,
            source,
            Shape::Circle {
                center: b.p(q),
                radius: 40.0,
            },
            vec![],
        );
    }
    let mid = Pt::new(
        (a2.x + c2.x) / 2.0 + n.x * 150.0,
        (a2.y + c2.y) / 2.0 + n.y * 150.0,
    );
    let angle = -(u.y.atan2(u.x)).to_degrees();
    let angle = if angle > 90.0 {
        angle - 180.0
    } else if angle < -90.0 {
        angle + 180.0
    } else {
        angle
    };
    b.draw(
        Layer::Labels,
        source,
        Shape::Text {
            at: b.p(mid),
            runs: vec![TextRun::Dimension { mm: a.dist(c) }],
            rotation: Some(angle),
        },
        vec![Style::TextAnchorMiddle, Style::Stroke(None)],
    );
}
