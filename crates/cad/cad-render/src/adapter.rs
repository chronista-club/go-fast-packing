use cad_plan::display_list::{
    DisplayList, Layer, Length, ResolveError, Shape as PlanShape, format_text_runs,
};

use crate::scene::{Drawing, Item, MAX_COORDINATE, Paint, Rgba, Shape};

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

#[cfg(test)]
mod tests {
    use super::*;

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
