//! 平面図の描画。Agent が「見る」ための SVG と、vision 用の png。
//!
//! 単位は mm のまま viewBox に載せる (1 px = 10 mm)。北が上 (文書の y は上向き、SVG は下向き)。
//! 要素には `data-kind` / `data-name` を付け、テストと将来の UI が記号で引けるようにする。
//! 下図 (`underlay`) は頁の png を data URI で埋めて半透明で敷く — SVG 1 枚で完結させる
//! (gfp-app の図面パネルは `<img>` の data URL で描くので、外部参照は解決されない)。

use std::fmt::Write as _;

use base64::Engine as _;

use crate::{
    Plan,
    display_list::{
        self, Command, DisplayList, DoorSymbol, Draw, ElementKind, Layer, Length, Shape, Style,
        format_text_runs,
    },
};

// 既存の公開パスを維持する。型の所有元は描画先に依存させない。
pub use crate::render_types::{RenderError, UnderlayImage};

/// 階の平面図をSVGに描く。下図画像の読込は呼出側の責務。
pub fn render_floor(plan: &Plan, floor_name: &str) -> Result<String, RenderError> {
    render_floor_with(plan, floor_name, None)
}
/// 既存の入口。配置を表示リストに導出してからSVGへ直列化する。
pub fn render_floor_with(
    plan: &Plan,
    floor_name: &str,
    underlay: Option<&UnderlayImage>,
) -> Result<String, RenderError> {
    Ok(write_display_list(&display_list::floor_display_list(
        plan, floor_name, underlay,
    )?))
}

/// SVG を png に描く (vision 用)。1 px = 10 mm の 2 倍で描く。
pub fn render_png(svg: &str) -> Result<Vec<u8>, RenderError> {
    crate::png::render(svg, 2.0)
}

/// 表示リストを書くだけの純関数。配置計算は行わず、数値書式・属性順・groupを保持する。
pub fn render_display_list(list: &DisplayList) -> Result<String, UnsupportedLengthUnit> {
    for command in &list.commands {
        let style = match command {
            Command::BeginGroup { style, .. } => style,
            Command::Draw(draw) => &draw.style,
            Command::EndGroup => continue,
        };
        for property in style {
            let lengths = match property {
                Style::StrokeWidth(v) | Style::FontSize(v) => std::slice::from_ref(v),
                Style::Dash(v) => v.as_slice(),
                _ => continue,
            };
            for length in lengths {
                if !matches!(length, Length::DrawingMm(_)) {
                    return Err(UnsupportedLengthUnit(*length));
                }
            }
        }
    }
    Ok(write_display_list(list))
}

/// 紙面縮尺・画面の拡大率を必要とする単位。従来SVGは図面mmだけを描く。
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[error("このSVG経路に長さの換算規約がない: {0:?}")]
pub struct UnsupportedLengthUnit(pub Length);

// floor_display_list が生成するスタイルは DrawingMm のみ。
fn write_display_list(list: &DisplayList) -> String {
    let mut out = String::new();
    let [x, y, w, h] = list.view_box;
    let (w_px, h_px) = (w / list.mm_per_px, h / list.mm_per_px);
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x:.0} {y:.0} {w:.0} {h:.0}" width="{w_px:.0}" height="{h_px:.0}" font-family="{}">"#,
        esc(&list.font_family)
    );
    for command in &list.commands {
        match command {
            Command::BeginGroup { layer, style } => {
                let _ = write!(out, r#"<g data-layer="{}""#, layer_name(*layer));
                styles(&mut out, style);
                out.push_str(">\n");
            }
            Command::EndGroup => out.push_str("</g>\n"),
            Command::Draw(draw) => write_draw(&mut out, list, draw),
        }
    }
    out.push_str("</svg>\n");
    out
}

fn write_draw(out: &mut String, list: &DisplayList, draw: &Draw) {
    if matches!(draw.shape, Shape::Point { .. }) {
        return;
    }
    let tag = match draw.shape {
        Shape::Background => "rect",
        Shape::Line { .. } => "line",
        Shape::Polyline { .. } => "polyline",
        Shape::Polygon { .. } => "polygon",
        Shape::Circle { .. } => "circle",
        Shape::Arc { .. } => "path",
        Shape::Text { .. } => "text",
        Shape::Image { .. } => "image",
        Shape::Point { .. } => unreachable!(),
    };
    let _ = write!(out, "<{tag}");
    if draw.svg_metadata.layer {
        let _ = write!(out, r#" data-layer="{}""#, layer_name(draw.layer));
    }
    if draw.svg_metadata.element
        && let Some(e) = draw.source.and_then(|s| list.elements.get(s))
    {
        let _ = write!(out, r#" data-kind="{}""#, kind_name(e.kind()));
        if let Some(name) = &e.name {
            let _ = write!(out, r#" data-name="{}""#, esc(name));
        }
    }
    if let Some(opening) = draw.svg_metadata.opening {
        let _ = write!(
            out,
            r#" data-opening="{}""#,
            match opening {
                DoorSymbol::Sliding => "sliding",
                DoorSymbol::Swing => "swing",
            }
        );
    }
    match &draw.shape {
        Shape::Background => out.push_str(r#" width="100%" height="100%""#),
        Shape::Line {
            from: [x1, y1],
            to: [x2, y2],
        } => {
            let _ = write!(
                out,
                r#" x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}""#
            );
        }
        Shape::Polyline { points } | Shape::Polygon { points } => {
            out.push_str(" points=\"");
            for (i, [x, y]) in points.iter().enumerate() {
                if i > 0 {
                    out.push(' ')
                }
                let _ = write!(out, "{x:.1},{y:.1}");
            }
            out.push('"');
        }
        Shape::Circle {
            center: [x, y],
            radius,
        } => {
            let _ = write!(out, r#" cx="{x:.1}" cy="{y:.1}" r="{radius:.0}""#);
        }
        Shape::Arc {
            from: [x1, y1],
            to: [x2, y2],
            radius,
            clockwise,
        } => {
            let sweep = u8::from(*clockwise);
            let _ = write!(
                out,
                r#" d="M {x1:.1} {y1:.1} A {radius:.1} {radius:.1} 0 0 {sweep} {x2:.1} {y2:.1}""#
            );
        }
        Shape::Text { at: [x, y], .. } => {
            let _ = write!(out, r#" x="{x:.1}" y="{y:.1}""#);
        }
        Shape::Image {
            at: [x, y],
            size: [w, h],
            ..
        } => {
            let _ = write!(
                out,
                r#" x="{x:.1}" y="{y:.1}" width="{w:.1}" height="{h:.1}""#
            );
        }
        Shape::Point { .. } => unreachable!(),
    }
    styles(out, &draw.style);
    match &draw.shape {
        Shape::Text {
            at: [x, y],
            runs,
            rotation,
        } => {
            if let Some(angle) = rotation {
                let _ = write!(out, r#" transform="rotate({angle:.1} {x:.1} {y:.1})""#);
            }
            out.push('>');
            out.push_str(&esc(&format_text_runs(runs)));
            out.push_str("</text>\n");
        }
        Shape::Image { png, .. } => {
            let _ = writeln!(
                out,
                r#" preserveAspectRatio="none" href="data:image/png;base64,{}"/>"#,
                base64::engine::general_purpose::STANDARD.encode(png)
            );
        }
        _ => out.push_str("/>\n"),
    }
}
fn styles(out: &mut String, styles: &[Style]) {
    for style in styles {
        match style {
            Style::Fill(c) => {
                let _ = write!(out, r#" fill="{}""#, esc(c.as_deref().unwrap_or("none")));
            }
            Style::Stroke(c) => {
                let _ = write!(out, r#" stroke="{}""#, esc(c.as_deref().unwrap_or("none")));
            }
            Style::StrokeWidth(v) => {
                out.push_str(" stroke-width=\"");
                length(out, *v, false);
                out.push('"');
            }
            Style::Dash(v) => {
                out.push_str(" stroke-dasharray=\"");
                if v.is_empty() {
                    out.push_str("none")
                } else {
                    for (i, d) in v.iter().enumerate() {
                        if i > 0 {
                            out.push(' ')
                        }
                        length(out, *d, false);
                    }
                }
                out.push('"');
            }
            Style::FillOpacity(v) => {
                let _ = write!(out, r#" fill-opacity="{v}""#);
            }
            Style::Opacity(v) => {
                let _ = write!(out, r#" opacity="{v}""#);
            }
            Style::FontSize(v) => {
                out.push_str(" font-size=\"");
                length(out, *v, true);
                out.push('"');
            }
            Style::TextAnchorMiddle => out.push_str(r#" text-anchor="middle""#),
        }
    }
}
fn length(out: &mut String, v: Length, integer: bool) {
    let Length::DrawingMm(n) = v else {
        unreachable!("length unit checked before writing")
    };
    if integer {
        let _ = write!(out, "{n:.0}");
    } else {
        let _ = write!(out, "{n}");
    }
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn layer_name(layer: Layer) -> &'static str {
    match layer {
        Layer::Background => "background",
        Layer::Points => "points",
        Layer::Rooms => "rooms",
        Layer::Underlay => "underlay",
        Layer::Grid => "grid",
        Layer::Sketch => "sketch",
        Layer::Walls => "walls",
        Layer::Openings => "openings",
        Layer::Dimensions => "dims",
        Layer::Labels => "labels",
    }
}
fn kind_name(kind: ElementKind) -> &'static str {
    match kind {
        ElementKind::Point => "point",
        ElementKind::GridX => "grid_x",
        ElementKind::GridY => "grid_y",
        ElementKind::Wall => "wall",
        ElementKind::Door => "door",
        ElementKind::Window => "window",
        ElementKind::Room => "room",
        ElementKind::Dimension => "dimension",
        ElementKind::Sketch => "sketch",
        ElementKind::Underlay => "underlay",
    }
}
