//! `cad_plan` の表示リストを、描画の入力（`scene::Drawing`）に写す。
//! この crate で `cad_plan` を知るのはここだけ（`tests/layering.rs` が見張る）。
//!
//! 見た目の継承と文字の書式は `cad_plan` が解く（`resolved_items` と `format_text_runs`）。
//! ここは、長さの単位と色を描画の型に直すだけ。

use cad_plan::display_list::{
    DisplayList, Length, ResolveError, Shape as PlanShape, format_text_runs,
};

use crate::scene::{Drawing, Item, MAX_COORDINATE, Paint, Rgba, Shape};

/// 表示リストのうち、この描画がまだ扱えないもの。呼び出し側は SVG の表示に戻す。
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

/// 表示リストを描画の入力に写す。座標は表示範囲の左上を原点にする。
pub fn drawing(list: &DisplayList) -> Result<Drawing, Unsupported> {
    let [ox, oy, w, h] = list.view_box;
    // 原点は有限なら良い（座標は原点との差で持つ）。大きさは、0 以上で、描画が扱える範囲に収まること。
    let size = [w as f32, h as f32];
    let origin_ok = ox.is_finite() && oy.is_finite();
    let size_ok = size.iter().all(|v| (0.0..=MAX_COORDINATE).contains(v));
    if !origin_ok || !size_ok {
        return Err(Unsupported::ViewBox);
    }
    let p = |[x, y]: [f64; 2]| [(x - ox) as f32, (y - oy) as f32];
    let resolved = list.resolved_items()?;
    // 最上位の group の番号をそのまま使う。group の外の項目（背景、題）は、
    // どの group とも重ならない番号を 1 つずつ振り、別のまとまりにする。
    let mut loose = u32::MAX;
    let mut items = Vec::with_capacity(resolved.len());
    for item in resolved {
        let shape = match item.shape {
            // 選択用の印。図には描かない（解決済みの項目には出てこないが、形としては残っている）。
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
        let paint = Paint {
            fill: rgba(style.fill, style.fill_opacity * style.opacity),
            stroke: rgba(style.stroke, style.opacity),
            stroke_width: mm(style.stroke_width)?,
            dash: style
                .dash
                .iter()
                .map(|d| mm(*d))
                .collect::<Result<_, _>>()?,
            // 文字の大きさが無い文字は、解決の段階でエラーになる。文字以外では使わない。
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
        // 扱えない数を素片に渡さない。単精度に直したあとの値で確かめる（倍精度では有限でも、
        // 単精度で無限大になる大きさがある）。呼び出し側は、この図を SVG の表示に任せる。
        if !converted.is_drawable() {
            return Err(Unsupported::OutOfRange {
                command: item.command_index,
            });
        }
        items.push(converted);
    }
    Ok(Drawing { size, items })
}
