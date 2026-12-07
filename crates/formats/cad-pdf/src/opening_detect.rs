//! 開口部検出 (ドア・窓)
//!
//! PDF平面図のテキスト "D1", "W1" 等のマーカーを検出し、近傍壁に紐付けた
//! Opening を生成する MVP 実装。
//!
//! ## 検出戦略 (MVP)
//! 1. テキスト中から "D" or "W" で始まり、数字が続く短いラベル (D1, W12 等)
//! 2. ラベルの位置 (pt 座標) を mm 座標に変換
//! 3. 最近接の壁に紐付け
//! 4. 既定値で Opening モデルを構築:
//!    - ドア: 幅 900mm × 高さ 2100mm
//!    - 窓: 幅 1800mm × 高さ 1200mm, 窓台高 800mm
//!    - 有効率: 採光 0.7、換気 0.5、排煙 0.5 (実務の目安値)

use cad_core::{EffectiveRatio, Opening, OpeningKind, Wall};
use uuid::Uuid;

use crate::extract::ExtractedText;
use crate::scale::ScaleInfo;

/// 開口部ラベル候補
#[derive(Debug, Clone)]
struct OpeningMarker {
    /// ラベル文字列 (例: "W1", "D2")
    label: String,
    /// 種別
    kind: MarkerKind,
    /// 中心位置 (mm)
    position_mm: cad_core::Point2D,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MarkerKind {
    Door,
    Window,
}

/// PDF テキスト群から開口部マーカーを抽出し、Opening を生成する
///
/// 最近接壁との紐付けは、壁中点との距離で決定。2000mm 以内に壁がない場合はスキップ。
pub fn detect_openings(texts: &[ExtractedText], scale: &ScaleInfo, walls: &[Wall]) -> Vec<Opening> {
    let markers = extract_markers(texts, scale);
    let mut openings = Vec::new();

    for m in &markers {
        let Some((wall, distance_to_wall)) = nearest_wall(&m.position_mm, walls) else {
            continue;
        };
        if distance_to_wall > 2000.0 {
            continue;
        }
        // 壁上の位置 (始点からの距離)
        let t = project_on_wall(&m.position_mm, wall);
        let opening = build_opening(&m.label, m.kind, wall.id, t);
        openings.push(opening);
    }

    openings
}

fn extract_markers(texts: &[ExtractedText], scale: &ScaleInfo) -> Vec<OpeningMarker> {
    let mut out = Vec::new();
    for t in texts {
        let content = t.content.trim();
        // "D" or "W" で始まり、後ろに 1-3 桁の数字
        if content.len() < 2 || content.len() > 6 {
            continue;
        }
        let first = content.chars().next().unwrap();
        let kind = match first {
            'D' | 'd' => MarkerKind::Door,
            'W' | 'w' => MarkerKind::Window,
            _ => continue,
        };
        // 先頭1文字を除いて、残りが 1-3 桁の数字
        let rest: String = content.chars().skip(1).collect();
        if rest.is_empty() || rest.len() > 3 {
            continue;
        }
        if !rest.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        out.push(OpeningMarker {
            label: content.to_string(),
            kind,
            position_mm: scale.to_mm(t.origin),
        });
    }
    out
}

/// 点から最近接の壁とその距離 (mm) を返す
fn nearest_wall<'a>(p: &cad_core::Point2D, walls: &'a [Wall]) -> Option<(&'a Wall, f64)> {
    walls
        .iter()
        .map(|w| {
            let d = distance_point_to_segment(p, &w.start, &w.end);
            (w, d)
        })
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
}

/// 点から線分への最短距離
fn distance_point_to_segment(
    p: &cad_core::Point2D,
    a: &cad_core::Point2D,
    b: &cad_core::Point2D,
) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-9 {
        return p.distance_to(a);
    }
    let t = ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2;
    let t = t.clamp(0.0, 1.0);
    let proj = cad_core::Point2D::new(a.x + t * dx, a.y + t * dy);
    p.distance_to(&proj)
}

/// 点を壁線上に投影し、壁始点からの距離 (mm) を返す
fn project_on_wall(p: &cad_core::Point2D, w: &Wall) -> f64 {
    let dx = w.end.x - w.start.x;
    let dy = w.end.y - w.start.y;
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-9 {
        return 0.0;
    }
    let t = ((p.x - w.start.x) * dx + (p.y - w.start.y) * dy) / len2;
    let t = t.clamp(0.0, 1.0);
    t * len2.sqrt()
}

fn build_opening(label: &str, kind: MarkerKind, wall_id: Uuid, position: f64) -> Opening {
    match kind {
        MarkerKind::Door => {
            let mut o = Opening::new_door(
                label,
                wall_id,
                position,
                900.0,
                2100.0,
                OpeningKind::SingleDoor,
            );
            // ドアも採光・換気に寄与することがあるが、標準では 0
            o.effective_ratio = EffectiveRatio {
                daylight: Some(0.0),
                ventilation: Some(0.0),
                smoke_exhaust: Some(0.0),
            };
            o
        }
        MarkerKind::Window => {
            let mut o = Opening::new_window(
                label,
                wall_id,
                position,
                1800.0,
                1200.0,
                800.0,
                OpeningKind::SlidingWindow,
            );
            // 標準的な窓の有効率 (実務の目安)
            o.effective_ratio = EffectiveRatio {
                daylight: Some(0.7),
                ventilation: Some(0.5),
                smoke_exhaust: Some(0.5),
            };
            o
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{Point2D, WallKind};

    fn mk_text(x: f64, y: f64, content: &str) -> ExtractedText {
        ExtractedText {
            origin: Point2D::new(x, y),
            font_size: 7.0,
            content: content.to_string(),
        }
    }

    fn scale_identity() -> ScaleInfo {
        ScaleInfo {
            mm_per_pt: 1.0,
            origin_pt: Point2D::new(0.0, 0.0),
        }
    }

    fn wall_at(a: Point2D, b: Point2D) -> Wall {
        Wall::new("W", a, b, 120.0, WallKind::Partition)
    }

    #[test]
    fn extract_markers_door_window() {
        let texts = vec![
            mk_text(100.0, 100.0, "D1"),
            mk_text(200.0, 200.0, "W12"),
            mk_text(300.0, 300.0, "TITLE"), // 無視される
            mk_text(400.0, 400.0, "D"),     // 番号なしは無視
        ];
        let markers = extract_markers(&texts, &scale_identity());
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].label, "D1");
        assert_eq!(markers[0].kind, MarkerKind::Door);
        assert_eq!(markers[1].label, "W12");
        assert_eq!(markers[1].kind, MarkerKind::Window);
    }

    #[test]
    fn detect_openings_with_nearby_wall() {
        let texts = vec![mk_text(500.0, 10.0, "D1")];
        let walls = vec![wall_at(Point2D::new(0.0, 0.0), Point2D::new(1000.0, 0.0))];
        let openings = detect_openings(&texts, &scale_identity(), &walls);
        assert_eq!(openings.len(), 1);
        assert_eq!(openings[0].width, 900.0);
        assert_eq!(openings[0].height, 2100.0);
    }

    #[test]
    fn detect_openings_far_from_wall_skipped() {
        let texts = vec![mk_text(500.0, 50000.0, "D1")];
        let walls = vec![wall_at(Point2D::new(0.0, 0.0), Point2D::new(1000.0, 0.0))];
        let openings = detect_openings(&texts, &scale_identity(), &walls);
        assert_eq!(openings.len(), 0);
    }

    #[test]
    fn window_has_effective_ratios() {
        let texts = vec![mk_text(500.0, 10.0, "W1")];
        let walls = vec![wall_at(Point2D::new(0.0, 0.0), Point2D::new(1000.0, 0.0))];
        let openings = detect_openings(&texts, &scale_identity(), &walls);
        assert_eq!(openings[0].effective_ratio.daylight, Some(0.7));
        assert_eq!(openings[0].effective_ratio.ventilation, Some(0.5));
    }
}
