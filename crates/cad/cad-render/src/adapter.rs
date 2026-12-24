use cad_plan::check::{counts_as_floor_area, points as floor_points};
use cad_plan::display_list::{
    DisplayList, Layer, Length, ResolveError, Shape as PlanShape, format_text_runs,
};
use cad_plan::geom::{Pt, on_segment};
use cad_plan::model::{Plan, WallKind};
use cad_plan::site::SiteContext;

use crate::scene::{Drawing, Item, MAX_COORDINATE, Paint, Rgba, Shape};
use crate::scene3d::{
    MaterialSlotUniform, Materials3dUniform, Render3dStyle, Scene3d, SolarLocation, material_id,
};

/// `cad_plan::SiteContext` の `location` を `scene3d::SolarLocation` へ変換する（adapter 境界）。
/// `location` が未指定の場合は既定値（東京）を返す。
pub fn solar_location_from_site(site: Option<&SiteContext>) -> SolarLocation {
    match site.and_then(|s| s.location.as_ref()) {
        Some(loc) => SolarLocation {
            lat_deg: loc.lat.0 as f32,
            lon_deg: loc.lon.0 as f32,
            tz_offset_hours: loc.tz.map(|v| v.0 as f32).unwrap_or(9.0),
            north_deg: loc.north.map(|v| v.0 as f32).unwrap_or(0.0),
        }
        .sanitized(),
        None => SolarLocation::default(),
    }
}

/// `cad_plan::MaterialPalette` を `gpu3d` 用の `Materials3dUniform` へ変換する（adapter 境界）。
pub fn materials3d_from_palette(palette: &cad_plan::MaterialPalette) -> Materials3dUniform {
    let pack = |p: cad_plan::MaterialParams| {
        let p = p.clamped();
        let rgb = p.to_srgb();
        MaterialSlotUniform {
            color_finish: [rgb[0], rgb[1], rgb[2], p.finish.shader_id()],
            params: [p.roughness, p.grain, p.scale, p.metallic],
        }
    };
    Materials3dUniform {
        exterior: pack(palette.exterior),
        interior: pack(palette.interior),
        floor: pack(palette.floor),
        frame: pack(palette.frame),
    }
}

/// 画面表示用の配色パレット（ダークテーマ連動等）。
/// `None` のときは `DisplayList` 既定の印刷用白紙配色をそのまま使う。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasPalette {
    pub background: Rgba,
    pub room_fill: Rgba,
    pub exterior_wall: Rgba,
    pub partition_wall: Rgba,
    pub ink_primary: Rgba,
    pub ink_secondary: Rgba,
    pub grid_line: Rgba,
    pub grid_bubble_stroke: Rgba,
    pub sketch_stroke: Rgba,
}

#[derive(Debug, thiserror::Error)]
pub enum Unsupported {
    #[error("下図の画像はまだ描けない")]
    Image,
    #[error("図面 mm 以外の長さはまだ描けない: {0:?}")]
    Length(Length),
    #[error("表示リストの見た目を解決できない: {0}")]
    Resolve(#[from] ResolveError),
    #[error("{command} 番目の描画に、扱えない数（無限大、NaN、1,000 km を超える値）がある")]
    OutOfRange { command: usize },
    #[error("表示範囲に、扱えない数（無限大、NaN、1,000 km を超える大きさ）がある")]
    ViewBox,
}

fn mm(length: Length) -> Result<f32, Unsupported> {
    match length {
        Length::DrawingMm(v) => Ok(v as f32),
        other => Err(Unsupported::Length(other)),
    }
}

fn rgba(color: Option<[u8; 3]>, alpha: f64) -> Option<Rgba> {
    color.map(|[r, g, b]| {
        [
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            alpha as f32,
        ]
    })
}

fn with_alpha(mut c: Rgba, alpha: f64) -> Rgba {
    c[3] = (c[3] * alpha as f32).clamp(0.0, 1.0);
    c
}

fn remap_paint(
    layer: Layer,
    shape: &Shape,
    raw_fill: Option<[u8; 3]>,
    raw_stroke: Option<[u8; 3]>,
    fill_alpha: f64,
    stroke_alpha: f64,
    p: &CanvasPalette,
) -> (Option<Rgba>, Option<Rgba>) {
    let mut fill = rgba(raw_fill, fill_alpha);
    let mut stroke = rgba(raw_stroke, stroke_alpha);
    match layer {
        Layer::Background => {
            if fill.is_some() {
                fill = Some(with_alpha(p.background, fill_alpha));
            }
        }
        Layer::Rooms => match shape {
            Shape::Polygon { .. } => {
                if fill.is_some() {
                    fill = Some(with_alpha(p.room_fill, fill_alpha));
                }
            }
            Shape::Text { .. } => {
                let c = match raw_fill {
                    Some([0x55, 0x55, 0x55]) => p.ink_secondary,
                    _ => p.ink_primary,
                };
                if fill.is_some() {
                    fill = Some(with_alpha(c, fill_alpha));
                }
            }
            _ => {}
        },
        Layer::Grid => match shape {
            Shape::Circle { .. } => {
                if fill.is_some() {
                    fill = Some(with_alpha(p.background, fill_alpha));
                }
                if stroke.is_some() {
                    stroke = Some(with_alpha(p.grid_bubble_stroke, stroke_alpha));
                }
            }
            Shape::Text { .. } => {
                if fill.is_some() {
                    fill = Some(with_alpha(p.ink_secondary, fill_alpha));
                }
            }
            _ => {
                if stroke.is_some() {
                    stroke = Some(with_alpha(p.grid_line, stroke_alpha));
                }
            }
        },
        Layer::Sketch => {
            if stroke.is_some() {
                stroke = Some(with_alpha(p.sketch_stroke, stroke_alpha));
            }
            if fill.is_some() {
                fill = Some(with_alpha(p.sketch_stroke, fill_alpha));
            }
        }
        Layer::Walls => {
            if fill.is_some() {
                let c = match raw_fill {
                    Some([0x8a, 0x8a, 0x8a]) => p.partition_wall,
                    _ => p.exterior_wall,
                };
                fill = Some(with_alpha(c, fill_alpha));
            }
        }
        Layer::Openings => match shape {
            Shape::Polygon { .. } => {
                if fill.is_some() {
                    fill = Some(with_alpha(p.background, fill_alpha));
                }
            }
            _ => {
                if stroke.is_some() {
                    stroke = Some(with_alpha(p.ink_primary, stroke_alpha));
                }
            }
        },
        Layer::Dimensions => {
            if stroke.is_some() {
                stroke = Some(with_alpha(p.ink_secondary, stroke_alpha));
            }
            if fill.is_some() {
                fill = Some(with_alpha(p.ink_secondary, fill_alpha));
            }
        }
        Layer::Labels => {
            if fill.is_some() {
                fill = Some(with_alpha(p.ink_primary, fill_alpha));
            }
            if stroke.is_some() {
                stroke = Some(with_alpha(p.background, stroke_alpha));
            }
        }
        Layer::Points | Layer::Underlay => {}
    }
    (fill, stroke)
}

pub fn drawing(list: &DisplayList) -> Result<Drawing, Unsupported> {
    drawing_with_palette(list, None)
}

pub fn drawing_with_palette(
    list: &DisplayList,
    palette: Option<&CanvasPalette>,
) -> Result<Drawing, Unsupported> {
    let [ox, oy, w, h] = list.view_box;
    let size = [w as f32, h as f32];
    let origin_ok = ox.is_finite() && oy.is_finite();
    let size_ok = size.iter().all(|v| (0.0..=MAX_COORDINATE).contains(v));
    if !origin_ok || !size_ok {
        return Err(Unsupported::ViewBox);
    }
    let p = |[x, y]: [f64; 2]| [(x - ox) as f32, (y - oy) as f32];
    let resolved = list.resolved_items()?;
    let mut loose = u32::MAX;
    let mut items = Vec::with_capacity(resolved.len());
    for item in resolved {
        let shape = match item.shape {
            PlanShape::Point { .. } => continue,
            PlanShape::Image { .. } => return Err(Unsupported::Image),
            PlanShape::Background => Shape::Background,
            PlanShape::Line { from, to } => Shape::Line {
                from: p(*from),
                to: p(*to),
            },
            PlanShape::Polyline { points } => Shape::Polyline {
                points: points.iter().map(|q| p(*q)).collect(),
            },
            PlanShape::Polygon { points } => Shape::Polygon {
                points: points.iter().map(|q| p(*q)).collect(),
            },
            PlanShape::Circle { center, radius } => Shape::Circle {
                center: p(*center),
                radius: *radius as f32,
            },
            PlanShape::Arc {
                from,
                to,
                radius,
                clockwise,
            } => Shape::Arc {
                from: p(*from),
                to: p(*to),
                radius: *radius as f32,
                clockwise: *clockwise,
            },
            PlanShape::Text { at, runs, rotation } => Shape::Text {
                at: p(*at),
                text: format_text_runs(runs),
                rotation_deg: rotation.unwrap_or(0.0) as f32,
            },
        };
        let style = &item.style;
        let fill_alpha = style.fill_opacity * style.opacity;
        let stroke_alpha = style.opacity;
        let (fill, stroke) = match palette {
            Some(pal) => remap_paint(
                item.layer,
                &shape,
                style.fill,
                style.stroke,
                fill_alpha,
                stroke_alpha,
                pal,
            ),
            None => (
                rgba(style.fill, fill_alpha),
                rgba(style.stroke, stroke_alpha),
            ),
        };
        let paint = Paint {
            fill,
            stroke,
            stroke_width: mm(style.stroke_width)?,
            dash: style
                .dash
                .iter()
                .map(|d| mm(*d))
                .collect::<Result<_, _>>()?,
            font_size: style.font_size.map(mm).transpose()?.unwrap_or(0.0),
            anchor_middle: style.text_anchor_middle,
        };
        let group = match item.top_level_group {
            Some(n) => n as u32,
            None => {
                loose -= 1;
                loose
            }
        };
        let converted = Item {
            group,
            shape,
            paint,
        };
        if !converted.is_drawable() {
            return Err(Unsupported::OutOfRange {
                command: item.command_index,
            });
        }
        items.push(converted);
    }
    Ok(Drawing { size, items })
}

struct Style3dPalette {
    exterior_wall: [f32; 4],
    interior_wall: [f32; 4],
    exterior_wall_mat: [f32; 4],
    interior_wall_mat: [f32; 4],
    slab_rough: f32,
    slab_metal: f32,
    window_frame: [f32; 4],
    window_glass: [f32; 4],
    door_frame: [f32; 4],
    door_panel: [f32; 4],
    edge: Option<[f32; 4]>,
    ground: [f32; 4],
    grid: Option<[f32; 4]>,
    wide_horizon: bool,
}

fn style3d_palette(style: Render3dStyle, dark_bg: bool) -> Style3dPalette {
    match style {
        Render3dStyle::WhiteModel => Style3dPalette {
            exterior_wall: [0.95, 0.94, 0.92, 1.0],
            interior_wall: [0.90, 0.89, 0.87, 1.0],
            exterior_wall_mat: [0.86, 0.0, 1.0, material_id::GENERIC],
            interior_wall_mat: [0.86, 0.0, 1.0, material_id::GENERIC],
            slab_rough: 0.88,
            slab_metal: 0.0,
            window_frame: [0.74, 0.75, 0.78, 1.0],
            window_glass: [0.74, 0.86, 0.94, 0.28],
            door_frame: [0.80, 0.79, 0.77, 1.0],
            door_panel: [0.87, 0.86, 0.84, 1.0],
            edge: Some(if dark_bg {
                [0.14, 0.15, 0.18, 0.68]
            } else {
                [0.24, 0.25, 0.28, 0.56]
            }),
            ground: if dark_bg {
                [0.22, 0.23, 0.25, 1.0]
            } else {
                [0.89, 0.88, 0.85, 1.0]
            },
            grid: Some(if dark_bg {
                [0.42, 0.44, 0.48, 0.24]
            } else {
                [0.58, 0.58, 0.56, 0.28]
            }),
            wide_horizon: false,
        },
        Render3dStyle::ArchitecturalPbr => Style3dPalette {
            exterior_wall: [0.90, 0.87, 0.82, 1.0],
            interior_wall: [0.94, 0.93, 0.90, 1.0],
            exterior_wall_mat: [0.80, 0.0, 1.0, material_id::EXTERIOR_STUCCO],
            interior_wall_mat: [0.82, 0.0, 1.0, material_id::INTERIOR_WALL],
            slab_rough: 0.68,
            slab_metal: 0.04,
            window_frame: [0.18, 0.20, 0.24, 1.0],
            window_glass: [0.42, 0.66, 0.78, 0.34],
            door_frame: [0.30, 0.24, 0.19, 1.0],
            door_panel: [0.58, 0.43, 0.30, 1.0],
            edge: Some(if dark_bg {
                [0.10, 0.10, 0.12, 0.42]
            } else {
                [0.18, 0.17, 0.16, 0.32]
            }),
            ground: if dark_bg {
                [0.20, 0.21, 0.20, 1.0]
            } else {
                [0.84, 0.83, 0.79, 1.0]
            },
            grid: Some(if dark_bg {
                [0.40, 0.42, 0.44, 0.22]
            } else {
                [0.54, 0.54, 0.50, 0.26]
            }),
            wide_horizon: false,
        },
        Render3dStyle::PhotorealPersp => Style3dPalette {
            exterior_wall: [0.91, 0.88, 0.83, 1.0],
            interior_wall: [0.95, 0.94, 0.91, 1.0],
            exterior_wall_mat: [0.78, 0.0, 1.0, material_id::EXTERIOR_STUCCO],
            interior_wall_mat: [0.84, 0.0, 1.0, material_id::INTERIOR_WALL],
            slab_rough: 0.44,
            slab_metal: 0.04,
            window_frame: [0.15, 0.17, 0.20, 1.0],
            window_glass: [0.36, 0.60, 0.74, 0.32],
            door_frame: [0.26, 0.20, 0.15, 1.0],
            door_panel: [0.54, 0.38, 0.25, 1.0],
            edge: None,
            ground: [0.72, 0.71, 0.66, 1.0],
            grid: None,
            wide_horizon: true,
        },
    }
}

fn slab_style_for_room(style: Render3dStyle, use_: Option<&str>) -> ([f32; 4], f32) {
    match style {
        Render3dStyle::WhiteModel => {
            if !counts_as_floor_area(use_) {
                ([0.86, 0.86, 0.85, 1.0], material_id::GENERIC)
            } else {
                ([0.92, 0.91, 0.89, 1.0], material_id::GENERIC)
            }
        }
        Render3dStyle::ArchitecturalPbr | Render3dStyle::PhotorealPersp => {
            let u = use_.unwrap_or("").to_ascii_lowercase();
            if !counts_as_floor_area(use_) {
                ([0.72, 0.72, 0.70, 1.0], material_id::STONE) // バルコニー・ポーチ・石調
            } else if ["bath", "wash", "toilet", "lavatory", "wc", "浴", "洗", "便"]
                .iter()
                .any(|k| u.contains(k))
            {
                ([0.78, 0.84, 0.86, 1.0], material_id::TILE) // 水回りタイル
            } else if ["tatami", "和室", "畳"].iter().any(|k| u.contains(k)) {
                ([0.73, 0.77, 0.55, 1.0], material_id::TATAMI) // 畳
            } else {
                ([0.76, 0.64, 0.48, 1.0], material_id::OAK_FLOOR) // オークフローリング
            }
        }
    }
}

fn is_void_room_use(use_: Option<&str>) -> bool {
    let Some(u) = use_ else {
        return false;
    };
    let lower = u.to_ascii_lowercase();
    ["void", "atrium", "吹抜", "吹き抜"]
        .iter()
        .any(|k| lower.contains(k))
}

struct ResolvedWall {
    index: usize,
    a: Pt,
    b: Pt,
    len: f64,
    u: (f64, f64),
    half_t: f64,
    height: f64,
    exterior: bool,
}

/// 建築の壁納まりに基づく端点伸縮量（正 = 外側へ延長、負 = 相手壁の内面側へ後退）。
///
/// - 内壁が外壁に接する場合は外壁内面（中心線から `h_ext - 2mm` 内側）で止め、外壁表面への突き抜け・Z-fighting を防ぐ。
/// - T 字接続（相手壁の途中への突き当て）は相手壁の側面で止める。
/// - L 字コーナーは同種壁の片側（高さ優先・同高なら小インデックス優先）が `+h_other` で角を埋め、もう片側は相手壁の内面で止めて共面 Z-fighting を防ぐ。
/// - 共線接続（一直線に並ぶ壁同士）は延長しない。
fn wall_end_extension(w: &ResolvedWall, p: Pt, all: &[ResolvedWall]) -> f64 {
    let mut best_retreat: Option<f64> = None;
    let mut best_extend: Option<f64> = None;

    for other in all {
        if other.index == w.index || !on_segment(p, other.a, other.b) {
            continue;
        }
        // 共線（同一直線上の継ぎ目）は延長・後退不要
        let cos_angle = (w.u.0 * other.u.0 + w.u.1 * other.u.1).abs();
        if cos_angle > 0.99 {
            continue;
        }
        // 外壁は内壁に干渉されない
        if w.exterior && !other.exterior {
            continue;
        }
        // 内壁が外壁にぶつかる場合は常に外壁の内面で止める（外壁外表面へ突き出させない）
        if !w.exterior && other.exterior {
            let retreat = -(other.half_t - 2.0).max(0.0);
            best_retreat = Some(best_retreat.map_or(retreat, |cur| cur.min(retreat)));
            continue;
        }
        // 同種壁同士（外壁×外壁 または 内壁×内壁）
        let at_other_end = p.dist(other.a) <= 1.0 || p.dist(other.b) <= 1.0;
        if !at_other_end {
            // T 字接続：相手壁を突き抜けないよう側面で止める
            let retreat = -(other.half_t - 2.0).max(0.0);
            best_retreat = Some(best_retreat.map_or(retreat, |cur| cur.min(retreat)));
        } else {
            // L 字コーナー：高い壁、同高なら小インデックスの壁が角を埋める
            let other_wins = other.height > w.height + 1.0
                || ((other.height - w.height).abs() <= 1.0 && other.index < w.index);
            if other_wins {
                let retreat = -(other.half_t - 2.0).max(0.0);
                best_retreat = Some(best_retreat.map_or(retreat, |cur| cur.min(retreat)));
            } else {
                best_extend = Some(best_extend.map_or(other.half_t, |cur| cur.max(other.half_t)));
            }
        }
    }

    if let Some(r) = best_retreat {
        r
    } else {
        best_extend.unwrap_or(0.0)
    }
}

struct PlanHole {
    start: f64,
    end: f64,
    bottom: f64,
    head: f64,
    is_window: bool,
}

/// `Plan` から緻密な建築 3D シーン（スラブ・開口貫通壁・サッシ＋ガラス・ドア枠＋扉・地盤グリッド）を構築する。
/// 既存の `cad_plan::axo` には一切触れず独立に生成する。
pub fn scene3d_from_plan(
    plan: &Plan,
    max_floor: Option<&str>,
    style: Render3dStyle,
    dark_bg: bool,
) -> Result<Scene3d, Unsupported> {
    scene3d_from_plan_with_site(plan, None, max_floor, style, dark_bg)
}

/// `Plan` にオプションの周辺環境レイヤー（`GFP/site.gfp`：敷地境界・前面道路・オフホワイト隣棟ボリューム）を
/// 合成した 3D シーンを構築する。カメラの fit 境界は建物本体基準を保つ。
pub fn scene3d_from_plan_with_site(
    plan: &Plan,
    site: Option<&SiteContext>,
    max_floor: Option<&str>,
    style: Render3dStyle,
    dark_bg: bool,
) -> Result<Scene3d, Unsupported> {
    let mut all_floors: Vec<_> = plan.building.floors.iter().collect();
    all_floors.sort_by(|a, b| a.level.0.total_cmp(&b.level.0));

    let mut scene = Scene3d {
        floor_names: all_floors.iter().map(|f| f.name.clone()).collect(),
        ..Scene3d::default()
    };
    let pal = style3d_palette(style, dark_bg);

    let max_level = max_floor
        .and_then(|name| all_floors.iter().find(|f| f.name == name))
        .map(|f| f.level.0);

    for floor in all_floors
        .into_iter()
        .filter(|f| max_level.is_none_or(|ml| f.level.0 <= ml))
    {
        let pts = floor_points(plan, floor);
        let level_f64 = floor.level.0;
        let max_c = MAX_COORDINATE as f64;
        if !level_f64.is_finite() || level_f64.abs() > max_c {
            return Err(Unsupported::ViewBox);
        }
        let level = level_f64 as f32;

        // 1) 部屋ごとの床スラブ（吹抜け・ボイドは除外）
        let (slab_z0, slab_z1) = if level <= 1.0 {
            (level, level + 24.0)
        } else {
            (level - 140.0, level + 2.0)
        };
        for room in &floor.rooms {
            if is_void_room_use(room.use_.as_deref()) {
                continue;
            }
            let poly: Vec<[f32; 2]> = room
                .corners
                .iter()
                .filter_map(|p| pts.resolve(p))
                .filter(|p| {
                    p.x.is_finite() && p.y.is_finite() && p.x.abs() <= max_c && p.y.abs() <= max_c
                })
                .map(|p| [p.x as f32, p.y as f32])
                .collect();
            if poly.len() < 3 {
                continue;
            }
            let (color, mat_id) = slab_style_for_room(style, room.use_.as_deref());
            scene.push_polygon_slab(
                &poly,
                slab_z0,
                slab_z1,
                color,
                [pal.slab_rough, pal.slab_metal, 0.96, mat_id],
                pal.edge,
            );
        }

        // 2) 壁・開口（窓サッシ＋ガラス / ドア枠＋扉）
        let resolved_walls: Vec<ResolvedWall> = floor
            .walls
            .iter()
            .enumerate()
            .filter_map(|(i, w)| {
                let a = pts.resolve(&w.from)?;
                let b = pts.resolve(&w.to)?;
                if !a.x.is_finite()
                    || !a.y.is_finite()
                    || !b.x.is_finite()
                    || !b.y.is_finite()
                    || a.x.abs() > max_c
                    || a.y.abs() > max_c
                    || b.x.abs() > max_c
                    || b.y.abs() > max_c
                {
                    return None;
                }
                let len = a.dist(b);
                if len <= 1e-6 {
                    return None;
                }
                let wall_h = w.height.map(|x| x.0).unwrap_or(floor.height.0);
                if !wall_h.is_finite() || wall_h <= 1.0 || wall_h > max_c {
                    return None;
                }
                if !w.thickness.0.is_finite() || w.thickness.0 > max_c {
                    return None;
                }
                let thickness = w.thickness.0.max(20.0);
                Some(ResolvedWall {
                    index: i,
                    a,
                    b,
                    len,
                    u: ((b.x - a.x) / len, (b.y - a.y) / len),
                    half_t: thickness * 0.5,
                    height: wall_h,
                    exterior: w.kind == WallKind::Exterior,
                })
            })
            .collect();

        for rw in &resolved_walls {
            let w = &floor.walls[rw.index];
            let (a, len, u) = (rw.a, rw.len, rw.u);
            let n = (-u.1, u.0);
            let h = rw.half_t;
            let thickness = h * 2.0;
            let ext_a = wall_end_extension(rw, rw.a, &resolved_walls);
            let ext_b = wall_end_extension(rw, rw.b, &resolved_walls);
            let s0 = -ext_a;
            let s1 = len + ext_b;
            if s1 <= s0 + 1.0 {
                continue;
            }
            let top = level_f64 + rw.height;

            let mut holes: Vec<PlanHole> = floor
                .doors
                .iter()
                .filter(|d| {
                    d.wall == w.name
                        && d.at.0.is_finite()
                        && d.width.0.is_finite()
                        && d.height.0.is_finite()
                        && d.width.0 > 0.0
                        && d.height.0 > 0.0
                })
                .map(|d| PlanHole {
                    start: d.at.0 - d.width.0 * 0.5,
                    end: d.at.0 + d.width.0 * 0.5,
                    bottom: 0.0,
                    head: d.height.0,
                    is_window: false,
                })
                .chain(
                    floor
                        .windows
                        .iter()
                        .filter(|o| {
                            o.wall == w.name
                                && o.at.0.is_finite()
                                && o.width.0.is_finite()
                                && o.height.0.is_finite()
                                && o.sill.is_none_or(|s| s.0.is_finite())
                                && o.width.0 > 0.0
                                && o.height.0 > 0.0
                        })
                        .map(|o| {
                            let sill = o.sill.map(|s| s.0).unwrap_or(0.0);
                            PlanHole {
                                start: o.at.0 - o.width.0 * 0.5,
                                end: o.at.0 + o.width.0 * 0.5,
                                bottom: sill,
                                head: sill + o.height.0,
                                is_window: true,
                            }
                        }),
                )
                .map(|mut hole| {
                    hole.start = hole.start.max(s0);
                    hole.end = hole.end.min(s1);
                    hole
                })
                .filter(|hole| hole.end > hole.start + 1.0)
                .collect();
            holes.sort_by(|p, q| p.start.total_cmp(&q.start));

            let (wall_color, wall_mat) = if w.kind == WallKind::Exterior {
                (pal.exterior_wall, pal.exterior_wall_mat)
            } else {
                (pal.interior_wall, pal.interior_wall_mat)
            };
            let make_foot = |from_s: f64, to_s: f64| {
                let pt = |s: f64, k: f64| {
                    [
                        (a.x + u.0 * s + n.0 * k) as f32,
                        (a.y + u.1 * s + n.1 * k) as f32,
                    ]
                };
                [pt(from_s, -h), pt(to_s, -h), pt(to_s, h), pt(from_s, h)]
            };

            let mut cur = s0;
            for hole in holes {
                let (o0, o1) = (hole.start, hole.end);
                if o0 > cur + 1.0 {
                    scene.push_prism_box(
                        make_foot(cur, o0),
                        level,
                        top as f32,
                        wall_color,
                        wall_mat,
                        false,
                        pal.edge,
                    );
                }
                let lo = o0.max(cur);
                let hi = o1;
                if hi <= lo + 1.0 {
                    continue;
                }
                let z_bot = (level_f64 + hole.bottom).clamp(level_f64, top);
                let z_head = (level_f64 + hole.head).clamp(level_f64, top);
                // 腰壁
                if z_bot > floor.level.0 + 1.0 {
                    scene.push_prism_box(
                        make_foot(lo, hi),
                        level,
                        z_bot as f32,
                        wall_color,
                        wall_mat,
                        false,
                        pal.edge,
                    );
                }
                // 垂れ壁（まぐさ）
                if top > z_head + 1.0 {
                    scene.push_prism_box(
                        make_foot(lo, hi),
                        z_head as f32,
                        top as f32,
                        wall_color,
                        wall_mat,
                        false,
                        pal.edge,
                    );
                }
                // 建具ディテール（サッシ＋ガラス / ドア枠＋扉）
                let opening_origin = [(a.x + u.0 * lo) as f32, (a.y + u.1 * lo) as f32];
                let u_f = [u.0 as f32, u.1 as f32];
                let n_f = [n.0 as f32, n.1 as f32];
                let width_f = (hi - lo) as f32;
                if hole.is_window {
                    scene.push_window_assembly(
                        opening_origin,
                        u_f,
                        n_f,
                        width_f,
                        thickness as f32,
                        z_bot as f32,
                        z_head as f32,
                        pal.window_frame,
                        pal.window_glass,
                        pal.edge,
                    );
                } else {
                    scene.push_door_assembly(
                        opening_origin,
                        u_f,
                        n_f,
                        width_f,
                        thickness as f32,
                        z_bot as f32,
                        z_head as f32,
                        pal.door_frame,
                        pal.door_panel,
                        pal.edge,
                    );
                }
                cur = cur.max(hi);
            }
            if s1 > cur + 1.0 {
                scene.push_prism_box(
                    make_foot(cur, s1),
                    level,
                    top as f32,
                    wall_color,
                    wall_mat,
                    false,
                    pal.edge,
                );
            }
        }
    }

    if !scene.is_empty() {
        let (bmin, bmax) = scene.safe_bounds();
        let wide_horizon = pal.wide_horizon || site.is_some();
        scene.push_ground_and_grid(bmin, bmax, pal.ground, pal.grid, wide_horizon);
        if let Some(site_ctx) = site {
            push_site_context(&mut scene, site_ctx, style, dark_bg);
            // カメラ fit 境界・シャドウ密度は建物本体基準を保つ
            scene.bounds_min = bmin;
            scene.bounds_max = bmax;
        }
    }

    Ok(scene)
}

/// `SiteContext`（敷地境界・前面道路・歩道・オフホワイト隣棟ボリューム）を 3D シーンへ合成する。
fn push_site_context(scene: &mut Scene3d, site: &SiteContext, style: Render3dStyle, dark_bg: bool) {
    let max_c = MAX_COORDINATE as f64;
    let valid_xy =
        |x: f64, y: f64| x.is_finite() && y.is_finite() && x.abs() <= max_c && y.abs() <= max_c;

    let (site_fill, site_edge, road_asphalt, sidewalk_fill, road_line, mass_fill, mass_edge) =
        match style {
            Render3dStyle::WhiteModel => {
                if dark_bg {
                    (
                        [0.24, 0.25, 0.27, 1.0],
                        [0.52, 0.54, 0.58, 0.70],
                        [0.16, 0.17, 0.19, 1.0],
                        [0.29, 0.30, 0.32, 1.0],
                        [0.44, 0.46, 0.50, 0.65],
                        [0.78, 0.78, 0.77, 1.0],
                        [0.45, 0.46, 0.49, 0.55],
                    )
                } else {
                    (
                        [0.91, 0.91, 0.90, 1.0],
                        [0.55, 0.56, 0.58, 0.70],
                        [0.76, 0.77, 0.79, 1.0],
                        [0.86, 0.86, 0.85, 1.0],
                        [0.95, 0.95, 0.96, 0.85],
                        [0.93, 0.93, 0.92, 1.0],
                        [0.62, 0.63, 0.66, 0.55],
                    )
                }
            }
            Render3dStyle::ArchitecturalPbr | Render3dStyle::PhotorealPersp => (
                [0.89, 0.88, 0.85, 1.0],
                [0.64, 0.58, 0.46, 0.85],
                [0.28, 0.30, 0.33, 1.0],
                [0.74, 0.72, 0.68, 1.0],
                [0.88, 0.88, 0.86, 0.75],
                [0.91, 0.90, 0.88, 1.0],
                [0.55, 0.56, 0.59, 0.48],
            ),
        };

    // 1) 敷地ポリゴンと境界線
    if let Some(boundary) = &site.boundary {
        let poly: Vec<[f32; 2]> = boundary
            .pts
            .iter()
            .filter(|p| valid_xy(p.x.0, p.y.0))
            .map(|p| [p.x.0 as f32, p.y.0 as f32])
            .collect();
        if poly.len() >= 3 {
            scene.push_polygon_slab(
                &poly,
                -1.5,
                2.0,
                site_fill,
                [0.92, 0.0, 0.98, material_id::GROUND],
                Some(site_edge),
            );
        }
    }

    // 2) 前面道路（アスファルト＋両側歩道＋路肩・中央線）
    for (road_idx, road) in site.roads.iter().enumerate() {
        if !valid_xy(road.from.x.0, road.from.y.0)
            || !valid_xy(road.to.x.0, road.to.y.0)
            || !road.width.0.is_finite()
            || road.width.0 <= 100.0
            || road.width.0 > max_c
        {
            continue;
        }
        let dx = road.to.x.0 - road.from.x.0;
        let dy = road.to.y.0 - road.from.y.0;
        let len = dx.hypot(dy);
        if len <= 100.0 || len > 2_000_000.0 {
            continue;
        }
        // 交差する複数道路での共面 Z-fighting を防ぐ微小オフセット
        let z_off = (road_idx as f32) * 0.25;
        let ux = (dx / len) as f32;
        let uy = (dy / len) as f32;
        let nx = -uy;
        let ny = ux;
        let fx = road.from.x.0 as f32;
        let fy = road.from.y.0 as f32;
        let tx = road.to.x.0 as f32;
        let ty = road.to.y.0 as f32;
        let hw = (road.width.0 * 0.5) as f32;

        let strip = |off0: f32, off1: f32| {
            [
                [fx + nx * off0, fy + ny * off0],
                [tx + nx * off0, ty + ny * off0],
                [tx + nx * off1, ty + ny * off1],
                [fx + nx * off1, fy + ny * off1],
            ]
        };

        // 車道アスファルト
        scene.push_prism_box(
            strip(-hw, hw),
            -1.5,
            3.0 + z_off,
            road_asphalt,
            [0.94, 0.0, 0.96, material_id::GROUND],
            false,
            None,
        );

        // 路肩線
        let edge_off = (hw - 180.0).max(hw * 0.85);
        for sgn in [-1.0_f32, 1.0_f32] {
            let off = sgn * edge_off;
            scene.push_edge(
                [fx + nx * off, fy + ny * off, 6.0 + z_off],
                [tx + nx * off, ty + ny * off, 6.0 + z_off],
                road_line,
            );
        }
        // 破線センターライン（幅員 5.5m 以上）
        if road.width.0 >= 5500.0 {
            let dash = 2400.0_f32;
            let gap = 2400.0_f32;
            let mut s = 600.0_f32;
            let total = len as f32;
            while s < total - 600.0 {
                let s1 = (s + dash).min(total - 600.0);
                scene.push_edge(
                    [fx + ux * s, fy + uy * s, 6.0 + z_off],
                    [fx + ux * s1, fy + uy * s1, 6.0 + z_off],
                    road_line,
                );
                s += dash + gap;
            }
        }

        // 両側歩道（わずかな縁石段差）
        if let Some(sw) = road.sidewalk
            && sw.0.is_finite()
            && sw.0 >= 300.0
            && sw.0 <= 10_000.0
        {
            let sw_f = sw.0 as f32;
            for (o0, o1) in [(-hw - sw_f, -hw), (hw, hw + sw_f)] {
                scene.push_prism_box(
                    strip(o0, o1),
                    0.0,
                    110.0 + z_off,
                    sidewalk_fill,
                    [0.90, 0.0, 0.98, material_id::STONE],
                    false,
                    Some(site_edge),
                );
            }
        }
    }

    // 3) 隣棟ボリューム（マットなオフホワイト白模型＋薄い稜線・Shadow Map 投影）
    for nb in &site.neighbors {
        let base = nb.base.map(|m| m.0).unwrap_or(0.0);
        let h = nb.height.0;
        if !base.is_finite() || !h.is_finite() || h <= 100.0 || h > max_c || base.abs() > max_c {
            continue;
        }
        let poly: Vec<[f32; 2]> = nb
            .pts
            .iter()
            .filter(|p| valid_xy(p.x.0, p.y.0))
            .map(|p| [p.x.0 as f32, p.y.0 as f32])
            .collect();
        if poly.len() < 3 {
            continue;
        }
        scene.push_polygon_slab(
            &poly,
            base as f32,
            (base + h) as f32,
            mass_fill,
            [0.92, 0.0, 0.96, material_id::GENERIC],
            Some(mass_edge),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene3d_from_plan_builds_walls_slabs_windows_doors_and_edges() {
        let text = include_str!("../../cad-plan/tests/fixtures/sample-house.gfp");
        let plan = cad_plan::parse(text).unwrap();

        let full = scene3d_from_plan(&plan, None, Render3dStyle::ArchitecturalPbr, false).unwrap();
        assert!(!full.opaque_indices.is_empty());
        assert!(!full.glass_indices.is_empty());
        assert!(!full.edge_vertices.is_empty());
        assert!(full.floor_names.iter().any(|f| f == "1F"));

        let f1_only =
            scene3d_from_plan(&plan, Some("1F"), Render3dStyle::WhiteModel, true).unwrap();
        assert!(!f1_only.opaque_indices.is_empty());
        if full.floor_names.len() > 1 {
            assert!(f1_only.opaque_indices.len() < full.opaque_indices.len());
        }
    }

    #[test]
    fn scene3d_with_site_adds_context_geometry_while_keeping_building_bounds() {
        let plan = cad_plan::parse(include_str!(
            "../../cad-plan/tests/fixtures/sample-house.gfp"
        ))
        .unwrap();
        let site = cad_plan::parse_site(
            r#"
gfp version=1
site {
    boundary {
        pt x=-2000 y=-2000
        pt x=12000 y=-2000
        pt x=12000 y=12000
        pt x=-2000 y=12000
    }
    road "茶沢通り" width=10000 sidewalk=1800 {
        from x=-20000 y=-7000
        to x=30000 y=-7000
    }
    neighbor "西側建物" height=10500 {
        pt x=-12000 y=0
        pt x=-3000 y=0
        pt x=-3000 y=11000
        pt x=-12000 y=11000
    }
}
"#,
        )
        .unwrap();

        let without = scene3d_from_plan(&plan, None, Render3dStyle::PhotorealPersp, false).unwrap();
        let with = scene3d_from_plan_with_site(
            &plan,
            Some(&site.site),
            None,
            Render3dStyle::PhotorealPersp,
            false,
        )
        .unwrap();
        assert!(with.opaque_indices.len() > without.opaque_indices.len());
        assert!(with.edge_vertices.len() > without.edge_vertices.len());
        // カメラ fit 境界は建物本体基準のまま
        assert_eq!(with.bounds_min, without.bounds_min);
        assert_eq!(with.bounds_max, without.bounds_max);
    }

    #[test]
    fn scene3d_from_plan_ignores_contained_overlapping_openings_and_bad_heights() {
        let text = include_str!("../../cad-plan/tests/fixtures/sample-house.gfp");
        let mut plan = cad_plan::parse(text).unwrap();
        // 既存窓の内部にすっぽり収まる重複窓を追加しても不正ジオメトリ・パニックが起きないこと
        let base_opaque = scene3d_from_plan(&plan, Some("1F"), Render3dStyle::WhiteModel, false)
            .unwrap()
            .opaque_indices
            .len();
        if let Some(first_win) = plan.building.floors[0].windows.first().cloned() {
            let mut inner = first_win.clone();
            inner.name = "W-OVERLAP-INNER".into();
            inner.width.0 = (first_win.width.0 * 0.5).max(100.0);
            plan.building.floors[0].windows.push(inner);
        }
        let after_opaque = scene3d_from_plan(&plan, Some("1F"), Render3dStyle::WhiteModel, false)
            .unwrap()
            .opaque_indices
            .len();
        assert_eq!(base_opaque, after_opaque);

        // 負の壁高さや NaN が混入しても clamp パニックしないこと
        plan.building.floors[0].walls[0].height = Some(cad_plan::model::Mm(-100.0));
        let _ = scene3d_from_plan(&plan, Some("1F"), Render3dStyle::WhiteModel, false).unwrap();
    }

    #[test]
    fn interior_partition_t_junction_stops_at_exterior_inner_face() {
        // 外壁（y=0, 厚さ150mm → 外表面 y=-75, 内表面 y=+75）に内壁（x=3000, y=0..4000, 厚さ120mm）が T 字接続
        let ext = ResolvedWall {
            index: 0,
            a: Pt::new(0.0, 0.0),
            b: Pt::new(6000.0, 0.0),
            len: 6000.0,
            u: (1.0, 0.0),
            half_t: 75.0,
            height: 2700.0,
            exterior: true,
        };
        let part = ResolvedWall {
            index: 1,
            a: Pt::new(3000.0, 0.0),
            b: Pt::new(3000.0, 4000.0),
            len: 4000.0,
            u: (0.0, 1.0),
            half_t: 60.0,
            height: 2700.0,
            exterior: false,
        };
        let all = [ext, part];
        // 内壁の始点 (3000, 0) は外壁内面側へ後退（負の値）し、外壁外表面 (-75) 側へ絶対に突き出さないこと
        let ext_a = wall_end_extension(&all[1], all[1].a, &all);
        assert!(
            ext_a <= -70.0,
            "interior partition should retreat to exterior inner face, got {ext_a}"
        );
        // 外壁自体は内壁の影響で伸縮しないこと
        assert_eq!(wall_end_extension(&all[0], all[0].a, &all), 0.0);
        assert_eq!(wall_end_extension(&all[0], all[0].b, &all), 0.0);
    }

    #[test]
    fn drawing_with_palette_remaps_background_and_walls_without_mutating_paper_default() {
        let text = include_str!("../../cad-plan/tests/fixtures/sample-house.gfp");
        let plan = cad_plan::parse(text).unwrap();
        let list = cad_plan::display_list::floor_display_list(&plan, "1F", None).unwrap();

        let paper = drawing(&list).unwrap();
        let palette = CanvasPalette {
            background: [0.1, 0.1, 0.1, 1.0],
            room_fill: [0.15, 0.15, 0.14, 1.0],
            exterior_wall: [0.9, 0.9, 0.85, 1.0],
            partition_wall: [0.6, 0.6, 0.55, 1.0],
            ink_primary: [0.95, 0.95, 0.9, 1.0],
            ink_secondary: [0.7, 0.7, 0.65, 1.0],
            grid_line: [0.3, 0.3, 0.3, 1.0],
            grid_bubble_stroke: [0.45, 0.45, 0.45, 1.0],
            sketch_stroke: [0.3, 0.6, 1.0, 1.0],
        };
        let dark = drawing_with_palette(&list, Some(&palette)).unwrap();
        assert_eq!(paper.items.len(), dark.items.len());
        assert_eq!(paper.items[0].paint.fill, Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(dark.items[0].paint.fill, Some(palette.background));
        assert!(
            dark.items
                .iter()
                .any(|i| i.paint.fill == Some(palette.exterior_wall))
        );
        assert!(
            dark.items
                .iter()
                .any(|i| i.paint.fill == Some(palette.partition_wall))
        );
    }
}
