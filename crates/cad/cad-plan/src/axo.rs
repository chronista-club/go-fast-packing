use std::fmt::Write as _;

use base64::Engine as _;
use resvg::tiny_skia;
use serde::Serialize;

use crate::check::{counts_as_floor_area, is_void_use, points};
use crate::geom::{Pt, on_segment, signed_area};
use crate::model::{Floor, Plan, WallKind};
use crate::svg::RenderError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewFrom {
    Se,
    Sw,
    Ne,
    Nw,
}

impl ViewFrom {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "se" | "南東" => Some(Self::Se),
            "sw" | "南西" => Some(Self::Sw),
            "ne" | "北東" => Some(Self::Ne),
            "nw" | "北西" => Some(Self::Nw),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Se => "南東",
            Self::Sw => "南西",
            Self::Ne => "北東",
            Self::Nw => "北西",
        }
    }
    pub fn code(self) -> &'static str {
        match self {
            Self::Se => "se",
            Self::Sw => "sw",
            Self::Ne => "ne",
            Self::Nw => "nw",
        }
    }
    /// カメラが向く水平の向き（度、x 軸 = 東から反時計回り）。南東に居れば北西を向く
    fn heading_deg(self) -> f64 {
        match self {
            Self::Se => 135.0,
            Self::Sw => 45.0,
            Self::Ne => 225.0,
            Self::Nw => 315.0,
        }
    }
}

const ELEVATION_DEG: f64 = 30.0;

#[derive(Debug, Clone, Copy)]
pub struct Camera {
    right: [f64; 3],
    up: [f64; 3],
    view: [f64; 3],
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Camera {
    pub fn new(from: ViewFrom) -> Self {
        let (sp, cp) = from.heading_deg().to_radians().sin_cos();
        let (sa, ca) = ELEVATION_DEG.to_radians().sin_cos();
        Self {
            view: [ca * cp, ca * sp, -sa],
            right: [sp, -cp, 0.0],
            up: [sa * cp, sa * sp, ca],
        }
    }
    pub fn project(&self, (x, y, z): (f64, f64, f64)) -> (f64, f64, f64) {
        let p = [x, y, z];
        (dot(p, self.right), dot(p, self.up), dot(p, self.view))
    }
}

#[derive(Debug, Clone)]
pub struct Box3 {
    pub name: String,
    /// 足元の四角（反時計回り）
    pub foot: [Pt; 4],
    pub z0: f64,
    pub z1: f64,
    pub exterior: bool,
}

impl Box3 {
    pub fn length(&self) -> f64 {
        self.foot[0].dist(self.foot[1])
    }
}

pub fn floors_up_to<'a>(plan: &'a Plan, top: &str) -> Result<Vec<&'a Floor>, RenderError> {
    let top_floor = plan
        .building
        .floors
        .iter()
        .find(|f| f.name == top)
        .ok_or_else(|| RenderError::NoSuchFloor(top.to_string()))?;
    let mut out: Vec<&Floor> = plan
        .building
        .floors
        .iter()
        .filter(|f| f.level.0 <= top_floor.level.0)
        .collect();
    out.sort_by(|a, b| a.level.0.total_cmp(&b.level.0));
    Ok(out)
}

pub fn wall_boxes(plan: &Plan, floor: &Floor) -> Vec<Box3> {
    wall_parts(plan, floor).walls
}

struct OpeningBox {
    name: String,
    wall: String,
    kind: &'static str,
    bounds: Box3,
}

struct WallParts {
    walls: Vec<Box3>,
    openings: Vec<OpeningBox>,
}

struct Hole<'a> {
    name: &'a str,
    kind: &'static str,
    start: f64,
    end: f64,
    bottom: f64,
    head: f64,
}

fn wall_parts(plan: &Plan, floor: &Floor) -> WallParts {
    let pts = points(plan, floor);
    let level = floor.level.0;
    let walls: Vec<(usize, Pt, Pt)> = floor
        .walls
        .iter()
        .enumerate()
        .filter_map(|(i, w)| Some((i, pts.resolve(&w.from)?, pts.resolve(&w.to)?)))
        .filter(|(_, a, b)| a.dist(*b) > 1e-6)
        .collect();
    let mut out = Vec::new();
    let mut openings = Vec::new();
    for &(i, a, b) in &walls {
        let w = &floor.walls[i];
        let len = a.dist(b);
        let u = ((b.x - a.x) / len, (b.y - a.y) / len);
        let n = (-u.1, u.0);
        let h = w.thickness.0 / 2.0;
        let touches = |p: Pt| {
            walls
                .iter()
                .any(|&(j, oa, ob)| j != i && on_segment(p, oa, ob))
        };
        let s0 = if touches(a) { -h } else { 0.0 };
        let s1 = if touches(b) { len + h } else { len };
        let top = level + w.height.map(|x| x.0).unwrap_or(floor.height.0);
        let mut holes: Vec<Hole<'_>> = floor
            .doors
            .iter()
            .filter(|d| d.wall == w.name)
            .map(|d| Hole {
                name: &d.name,
                kind: "door",
                start: d.at.0 - d.width.0 / 2.0,
                end: d.at.0 + d.width.0 / 2.0,
                bottom: 0.0,
                head: d.height.0,
            })
            .chain(floor.windows.iter().filter(|o| o.wall == w.name).map(|o| {
                let sill = o.sill.map(|s| s.0).unwrap_or(0.0);
                Hole {
                    name: &o.name,
                    kind: "window",
                    start: o.at.0 - o.width.0 / 2.0,
                    end: o.at.0 + o.width.0 / 2.0,
                    bottom: sill,
                    head: sill + o.height.0,
                }
            }))
            .map(|mut hole| {
                hole.start = hole.start.max(s0);
                hole.end = hole.end.min(s1);
                hole
            })
            .filter(|hole| hole.end > hole.start)
            .collect();
        holes.sort_by(|p, q| p.start.total_cmp(&q.start));
        let make_box = |from: f64, to: f64, z0: f64, z1: f64| {
            if to - from < 1e-6 || z1 - z0 < 1e-6 {
                return None;
            }
            let at = |s: f64, k: f64| Pt::new(a.x + u.0 * s + n.0 * k, a.y + u.1 * s + n.1 * k);
            Some(Box3 {
                name: w.name.clone(),
                foot: [at(from, -h), at(to, -h), at(to, h), at(from, h)],
                z0,
                z1,
                exterior: w.kind == WallKind::Exterior,
            })
        };
        let mut push = |from, to, z0, z1| {
            if let Some(b) = make_box(from, to, z0, z1) {
                out.push(b);
            }
        };
        let mut cur = s0;
        for hole in holes {
            let (o0, o1, bot, head) = (hole.start, hole.end, hole.bottom, hole.head);
            if o0 > cur {
                push(cur, o0, level, top);
            }
            let (lo, hi) = (o0.max(cur), o1);
            push(lo, hi, level, (level + bot).min(top));
            push(lo, hi, (level + head).min(top), top);
            if let Some(bounds) = make_box(
                lo,
                hi,
                (level + bot).min(top).max(level),
                (level + head).min(top).max(level),
            ) {
                openings.push(OpeningBox {
                    name: hole.name.into(),
                    wall: w.name.clone(),
                    kind: hole.kind,
                    bounds,
                });
            }
            cur = cur.max(o1);
        }
        if s1 > cur {
            push(cur, s1, level, top);
        }
    }
    WallParts {
        walls: out,
        openings,
    }
}

/// 画面の三角形（x, y は px、y 下向き。z は奥行き、小さいほど手前）
#[derive(Debug, Clone)]
pub struct ScreenTri {
    pub p: [(f64, f64, f64); 3],
    pub color: [u8; 3],
    pub face: u32,
    pub normal: u16,
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    color: Vec<[u8; 3]>,
    depth: Vec<f64>,
    face: Vec<u32>,
    normal: Vec<u16>,
}

impl Frame {
    fn new(width: u32, height: u32) -> Self {
        let n = (width as usize) * (height as usize);
        Self {
            width,
            height,
            color: vec![[255, 255, 255]; n],
            depth: vec![f64::INFINITY; n],
            face: vec![0; n],
            normal: vec![0; n],
        }
    }
    pub fn color_at(&self, x: u32, y: u32) -> [u8; 3] {
        self.color[(y as usize) * (self.width as usize) + x as usize]
    }
    fn visible(&self, faces: &[u32]) -> std::collections::HashMap<u32, (usize, f64, f64)> {
        let mut acc: std::collections::HashMap<u32, (usize, f64, f64)> =
            faces.iter().map(|f| (*f, (0, 0.0, 0.0))).collect();
        let w = self.width as usize;
        for (i, f) in self.face.iter().enumerate() {
            if let Some(a) = acc.get_mut(f) {
                a.0 += 1;
                a.1 += (i % w) as f64 + 0.5;
                a.2 += (i / w) as f64 + 0.5;
            }
        }
        acc.into_iter()
            .map(|(f, (n, sx, sy))| {
                let c = if n > 0 {
                    (sx / n as f64, sy / n as f64)
                } else {
                    (0.0, 0.0)
                };
                (f, (n, c.0, c.1))
            })
            .collect()
    }
    fn draw(&mut self, t: &ScreenTri) {
        let [a, b, c] = t.p;
        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if area.abs() < 1e-12 {
            return;
        }
        let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as u32;
        let max_x = (a.0.max(b.0).max(c.0).ceil().max(0.0) as u32).min(self.width);
        let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as u32;
        let max_y = (a.1.max(b.1).max(c.1).ceil().max(0.0) as u32).min(self.height);
        let edge = |p: (f64, f64, f64), q: (f64, f64, f64), x: f64, y: f64| {
            (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0)
        };
        for y in min_y..max_y {
            let py = y as f64 + 0.5;
            for x in min_x..max_x {
                let px = x as f64 + 0.5;
                let w0 = edge(b, c, px, py) / area;
                let w1 = edge(c, a, px, py) / area;
                let w2 = edge(a, b, px, py) / area;
                if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                    continue;
                }
                let z = w0 * a.2 + w1 * b.2 + w2 * c.2;
                let i = (y as usize) * (self.width as usize) + x as usize;
                if z < self.depth[i] {
                    self.depth[i] = z;
                    self.color[i] = t.color;
                    self.face[i] = t.face;
                    self.normal[i] = t.normal;
                }
            }
        }
    }
    fn outline(&mut self, jump: f64, ink: [u8; 3]) {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut mark = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                for j in [(x + 1 < w).then(|| i + 1), (y + 1 < h).then(|| i + w)]
                    .into_iter()
                    .flatten()
                {
                    if self.face[i] == self.face[j] {
                        continue;
                    }
                    let crease = self.normal[i] != self.normal[j];
                    let step = (self.depth[i] - self.depth[j]).abs();
                    if crease || step > jump || step.is_nan() {
                        mark[i] = true;
                        mark[j] = true;
                    }
                }
            }
        }
        for (c, m) in self.color.iter_mut().zip(mark) {
            if m {
                *c = ink;
            }
        }
    }
}

pub fn rasterize(tris: &[ScreenTri], width: u32, height: u32) -> Frame {
    let mut f = Frame::new(width, height);
    for t in tris {
        f.draw(t);
    }
    f
}

/// 単純多角形を三角形に分ける（耳を切る。反時計回りに揃え、一直線に並ぶ頂点は先に外す）
fn triangulate(poly: &[Pt]) -> Vec<[Pt; 3]> {
    let mut v: Vec<Pt> = poly.to_vec();
    if signed_area(&v) < 0.0 {
        v.reverse();
    }
    let cross = |a: Pt, b: Pt, c: Pt| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let mut changed = true;
    while changed && v.len() > 3 {
        changed = false;
        for i in 0..v.len() {
            let m = v.len();
            let (a, b, c) = (v[(i + m - 1) % m], v[i], v[(i + 1) % m]);
            if cross(a, b, c).abs() < 1e-6 * (a.dist(b) + b.dist(c)).max(1.0) {
                v.remove(i);
                changed = true;
                break;
            }
        }
    }
    let inside = |p: Pt, a: Pt, b: Pt, c: Pt| {
        cross(a, b, p) >= -1e-9 && cross(b, c, p) >= -1e-9 && cross(c, a, p) >= -1e-9
    };
    let mut out = Vec::new();
    while v.len() > 3 {
        let m = v.len();
        let ear = (0..m).find(|&i| {
            let (a, b, c) = (v[(i + m - 1) % m], v[i], v[(i + 1) % m]);
            cross(a, b, c) > 1e-9
                && !v
                    .iter()
                    .any(|&p| p != a && p != b && p != c && inside(p, a, b, c))
        });
        let Some(i) = ear else { break };
        out.push([v[(i + m - 1) % m], v[i], v[(i + 1) % m]]);
        v.remove(i);
    }
    if v.len() == 3 {
        out.push([v[0], v[1], v[2]]);
    }
    out
}

fn floor_color(use_: Option<&str>) -> [u8; 3] {
    let u = use_.unwrap_or("").to_ascii_lowercase();
    if !counts_as_floor_area(use_) {
        [214, 214, 209] // バルコニー・ポーチ等
    } else if ["bath", "wash", "toilet", "lavatory", "wc", "浴", "洗", "便"]
        .iter()
        .any(|k| u.contains(k))
    {
        [218, 228, 232]
    } else if ["tatami", "和室", "畳"].iter().any(|k| u.contains(k)) {
        [214, 218, 172]
    } else {
        [226, 212, 182]
    }
}

fn shade(base: [u8; 3], normal: (f64, f64, f64), cam: &Camera) -> [u8; 3] {
    let k = if normal.2 > 0.5 {
        1.0
    } else {
        let s = -(normal.0 * cam.right[0] + normal.1 * cam.right[1]);
        0.74 + 0.16 * s
    };
    base.map(|c| (c as f64 * k).round().clamp(0.0, 255.0) as u8)
}

fn normal_key(keys: &mut Vec<(i32, i32, i32)>, n: (f64, f64, f64)) -> u16 {
    let q = (
        (n.0 * 1000.0).round() as i32,
        (n.1 * 1000.0).round() as i32,
        (n.2 * 1000.0).round() as i32,
    );
    if let Some(i) = keys.iter().position(|k| *k == q) {
        return (i + 1) as u16;
    }
    keys.push(q);
    keys.len() as u16
}

struct WorldTri {
    v: [(f64, f64, f64); 3],
    color: [u8; 3],
    face: u32,
    normal: (f64, f64, f64),
}

struct Label {
    name: String,
    face: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrbitMesh {
    pub kind: &'static str,
    pub floor: String,
    pub name: String,
    pub color: [u8; 3],
    pub vertices: Vec<[f64; 3]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrbitScene {
    pub version: u32,
    pub units: &'static str,
    pub building: String,
    pub top: String,
    pub from: &'static str,
    pub floors: Vec<OrbitFloor>,
    pub meshes: Vec<OrbitMesh>,
    pub openings: Vec<OrbitOpening>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrbitFloor {
    pub name: String,
    pub level: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrbitOpening {
    pub floor: String,
    pub name: String,
    pub wall: String,
    pub kind: &'static str,
    pub vertices: Vec<[f64; 3]>,
}

pub fn orbit_scene(
    plan: &Plan,
    top: Option<&str>,
    from: ViewFrom,
) -> Result<OrbitScene, RenderError> {
    if plan.building.floors.iter().any(|f| !f.level.0.is_finite()) {
        return Err(RenderError::NonFiniteGeometry("階のlevel".into()));
    }
    let top = top
        .or_else(|| {
            plan.building
                .floors
                .iter()
                .max_by(|a, b| a.level.0.total_cmp(&b.level.0))
                .map(|f| f.name.as_str())
        })
        .ok_or_else(|| RenderError::NoSuchFloor("(階なし)".into()))?;
    let floors = floors_up_to(plan, top)?;
    if floors.iter().any(|f| !f.height.0.is_finite()) {
        return Err(RenderError::NonFiniteGeometry("階のheight".into()));
    }
    let (meshes, openings) = orbit_geometry(plan, &floors);
    if meshes
        .iter()
        .any(|m| !m.vertices.iter().flatten().all(|v| v.is_finite()))
        || openings
            .iter()
            .any(|o| !o.vertices.iter().flatten().all(|v| v.is_finite()))
    {
        return Err(RenderError::NonFiniteGeometry("立体の頂点".into()));
    }
    Ok(OrbitScene {
        version: 1,
        units: "mm",
        building: plan.building.name.clone(),
        top: top.into(),
        from: from.code(),
        floors: floors
            .iter()
            .map(|f| OrbitFloor {
                name: f.name.clone(),
                level: f.level.0,
                height: f.height.0,
            })
            .collect(),
        meshes,
        openings,
    })
}

fn orbit_geometry(plan: &Plan, floors: &[&Floor]) -> (Vec<OrbitMesh>, Vec<OrbitOpening>) {
    let mut meshes = Vec::new();
    let mut openings = Vec::new();
    for floor in floors {
        let pts = points(plan, floor);
        for room in &floor.rooms {
            if is_void_use(room.use_.as_deref()) {
                continue;
            }
            let Some(poly) = room
                .corners
                .iter()
                .map(|p| pts.resolve(p))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            if poly.len() < 3 || signed_area(&poly).abs() < 1.0 {
                continue;
            }
            let vertices = triangulate(&poly)
                .into_iter()
                .flatten()
                .map(|p| [p.x, p.y, floor.level.0 + 2.0])
                .collect();
            meshes.push(OrbitMesh {
                kind: "floor",
                floor: floor.name.clone(),
                name: room.name.clone(),
                color: floor_color(room.use_.as_deref()),
                vertices,
            });
        }
        let parts = wall_parts(plan, floor);
        for o in parts.openings {
            openings.push(OrbitOpening {
                floor: floor.name.clone(),
                name: o.name,
                wall: o.wall,
                kind: o.kind,
                vertices: box_vertices(&o.bounds),
            });
        }
        for b in parts.walls {
            let vertices = box_vertices(&b);
            meshes.push(OrbitMesh {
                kind: "wall",
                floor: floor.name.clone(),
                name: b.name,
                color: if b.exterior {
                    [244, 241, 234]
                } else {
                    [236, 232, 223]
                },
                vertices,
            });
        }
    }
    (meshes, openings)
}

fn box_vertices(b: &Box3) -> Vec<[f64; 3]> {
    let f = b.foot;
    let mut vertices = Vec::with_capacity(36);
    for (z, faces) in [
        (b.z1, [[0, 1, 2], [0, 2, 3]]),
        (b.z0, [[2, 1, 0], [3, 2, 0]]),
    ] {
        for triangle in faces {
            vertices.extend(triangle.map(|i| [f[i].x, f[i].y, z]));
        }
    }
    for e in 0..4 {
        let (p, q) = (f[e], f[(e + 1) % 4]);
        vertices.extend([
            [p.x, p.y, b.z0],
            [q.x, q.y, b.z0],
            [q.x, q.y, b.z1],
            [p.x, p.y, b.z0],
            [q.x, q.y, b.z1],
            [p.x, p.y, b.z1],
        ]);
    }
    vertices
}

fn scene(plan: &Plan, floors: &[&Floor], cam: &Camera) -> (Vec<WorldTri>, Vec<Label>) {
    let mut tris = Vec::new();
    let mut labels = Vec::new();
    let mut face = 0u32;
    let top_name = floors.last().map(|f| f.name.clone());
    for floor in floors {
        let pts = points(plan, floor);
        let z = floor.level.0 + 2.0;
        for r in &floor.rooms {
            if is_void_use(r.use_.as_deref()) {
                continue;
            }
            let Some(poly) = r
                .corners
                .iter()
                .map(|c| pts.resolve(c))
                .collect::<Option<Vec<Pt>>>()
            else {
                continue;
            };
            if poly.len() < 3 || signed_area(&poly).abs() < 1.0 {
                continue;
            }
            face += 1;
            let color = shade(floor_color(r.use_.as_deref()), (0.0, 0.0, 1.0), cam);
            for [a, b, c] in triangulate(&poly) {
                tris.push(WorldTri {
                    v: [(a.x, a.y, z), (b.x, b.y, z), (c.x, c.y, z)],
                    color,
                    face,
                    normal: (0.0, 0.0, 1.0),
                });
            }
            if top_name.as_deref() == Some(floor.name.as_str()) {
                labels.push(Label {
                    name: r.name.clone(),
                    face,
                });
            }
        }
        for b in wall_boxes(plan, floor) {
            let base = if b.exterior {
                [244, 241, 234]
            } else {
                [236, 232, 223]
            };
            let f = &b.foot;
            face += 1;
            let top = shade(base, (0.0, 0.0, 1.0), cam);
            for [i, j, k] in [[0, 1, 2], [0, 2, 3]] {
                tris.push(WorldTri {
                    v: [
                        (f[i].x, f[i].y, b.z1),
                        (f[j].x, f[j].y, b.z1),
                        (f[k].x, f[k].y, b.z1),
                    ],
                    color: top,
                    face,
                    normal: (0.0, 0.0, 1.0),
                });
            }
            for e in 0..4 {
                let (p, q) = (f[e], f[(e + 1) % 4]);
                let len = p.dist(q);
                if len < 1e-9 {
                    continue;
                }
                // 反時計回りの辺の外向き法線 = 右手側
                let n = ((q.y - p.y) / len, -(q.x - p.x) / len, 0.0);
                if n.0 * cam.view[0] + n.1 * cam.view[1] >= 0.0 {
                    continue;
                }
                face += 1;
                let color = shade(base, n, cam);
                for v in [
                    [(p.x, p.y, b.z0), (q.x, q.y, b.z0), (q.x, q.y, b.z1)],
                    [(p.x, p.y, b.z0), (q.x, q.y, b.z1), (p.x, p.y, b.z1)],
                ] {
                    tris.push(WorldTri {
                        v,
                        color,
                        face,
                        normal: n,
                    });
                }
            }
        }
    }
    (tris, labels)
}

const MAX_W: f64 = 1400.0;
const MAX_H: f64 = 1000.0;
const SUPERSAMPLE: u32 = 2;
const PAD: f64 = 40.0;
const TITLE_H: f64 = 34.0;
const LABEL_MIN_PX: f64 = 700.0;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn render_axo(plan: &Plan, top: &str, from: ViewFrom) -> Result<String, RenderError> {
    let orbit = orbit_scene(plan, Some(top), from)?;
    let floors = floors_up_to(plan, top)?;
    let cam = Camera::new(from);
    let (world, labels) = scene(plan, &floors, &cam);
    let title = format!(
        "{} 3D — {top} まで・{}から",
        plan.building.name,
        from.label()
    );

    let projected: Vec<[(f64, f64, f64); 3]> =
        world.iter().map(|t| t.v.map(|p| cam.project(p))).collect();
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for t in &projected {
        for p in t {
            x0 = x0.min(p.0);
            x1 = x1.max(p.0);
            y0 = y0.min(p.1);
            y1 = y1.max(p.1);
        }
    }
    if projected.is_empty() {
        (x0, x1, y0, y1) = (0.0, 1.0, 0.0, 1.0);
    }
    let k = ((MAX_W - 2.0 * PAD) / (x1 - x0).max(1.0))
        .min((MAX_H - 2.0 * PAD) / (y1 - y0).max(1.0))
        .min(0.2);
    let out_w = ((x1 - x0) * k + 2.0 * PAD).ceil().max(200.0) as u32;
    let out_h = ((y1 - y0) * k + 2.0 * PAD).ceil().max(150.0) as u32;
    let ss = SUPERSAMPLE as f64;
    let to_px = |p: (f64, f64, f64)| {
        (
            ((p.0 - x0) * k + PAD) * ss,
            ((y1 - p.1) * k + PAD) * ss,
            p.2,
        )
    };
    let mut keys = Vec::new();
    let tris: Vec<ScreenTri> = world
        .iter()
        .zip(&projected)
        .map(|(t, p)| ScreenTri {
            p: p.map(to_px),
            color: t.color,
            face: t.face,
            normal: normal_key(&mut keys, t.normal),
        })
        .collect();
    let mut frame = rasterize(&tris, out_w * SUPERSAMPLE, out_h * SUPERSAMPLE);
    frame.outline(12.0 / (k * ss), [58, 58, 58]);
    let png = encode(&frame, SUPERSAMPLE)?;

    let unit = 0.5;
    let (w, h) = (out_w as f64 * unit, out_h as f64 * unit + TITLE_H);
    let mut s = String::new();
    let _ = writeln!(
        s,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.1}" height="{h:.1}" viewBox="0 0 {w:.1} {h:.1}" font-family="sans-serif">"##
    );
    let _ = writeln!(
        s,
        r#"<metadata id="gfp-orbit-scene" data-encoding="base64">{}</metadata>"#,
        base64::engine::general_purpose::STANDARD
            .encode(serde_json::to_string(&orbit).expect("finite orbit scene"))
    );
    let _ = writeln!(s, r##"<rect width="100%" height="100%" fill="white"/>"##);
    let _ = writeln!(
        s,
        r##"<image data-kind="axo" data-floor="{}" data-from="{}" x="0" y="{TITLE_H:.1}" width="{:.1}" height="{:.1}" preserveAspectRatio="none" href="data:image/png;base64,{}"/>"##,
        esc(top),
        from.code(),
        out_w as f64 * unit,
        out_h as f64 * unit,
        base64::engine::general_purpose::STANDARD.encode(&png)
    );
    let _ = writeln!(
        s,
        r##"<text x="12" y="{:.1}" font-size="18" fill="#222">{}</text>"##,
        TITLE_H - 10.0,
        esc(&title)
    );
    let _ = writeln!(
        s,
        r##"<g data-layer="labels" font-size="11" text-anchor="middle" fill="#333" stroke="white" stroke-width="3" paint-order="stroke">"##
    );
    let seen = frame.visible(&labels.iter().map(|l| l.face).collect::<Vec<_>>());
    let min_px = (LABEL_MIN_PX * ss * ss) as usize;
    for l in &labels {
        let Some(&(n, px, py)) = seen.get(&l.face) else {
            continue;
        };
        if n < min_px {
            continue;
        }
        let _ = writeln!(
            s,
            r##"<text data-kind="room-label" x="{:.1}" y="{:.1}">{}</text>"##,
            px / ss * unit,
            py / ss * unit + TITLE_H + 4.0,
            esc(&l.name)
        );
    }
    let _ = writeln!(s, "</g>");
    if world.is_empty() {
        let _ = writeln!(
            s,
            r##"<text x="{:.1}" y="{:.1}" font-size="14" text-anchor="middle" fill="#666">描くもの（壁・部屋）が無い</text>"##,
            w / 2.0,
            h / 2.0
        );
    }
    s.push_str("</svg>\n");
    Ok(s)
}

fn encode(frame: &Frame, ss: u32) -> Result<Vec<u8>, RenderError> {
    let (w, h) = (frame.width / ss, frame.height / ss);
    let mut pixmap = tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| RenderError::Png(format!("{w}×{h} の画像を確保できない")))?;
    let data = pixmap.data_mut();
    let n = ss * ss;
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 3];
            for dy in 0..ss {
                for dx in 0..ss {
                    let c = frame.color_at(x * ss + dx, y * ss + dy);
                    for k in 0..3 {
                        acc[k] += c[k] as u32;
                    }
                }
            }
            let i = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                data[i + k] = (acc[k] / n) as u8;
            }
            data[i + 3] = 255;
        }
    }
    pixmap
        .encode_png()
        .map_err(|e| RenderError::Png(e.to_string()))
}
