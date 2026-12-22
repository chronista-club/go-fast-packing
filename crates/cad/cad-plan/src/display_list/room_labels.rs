//! 2D 図面の部屋名レイアウト（Pure Core・決定論）。
//!
//! - [`RoomLabelMode::Hybrid`]: Polylabel（最大内接円中心）＋実空き幅フィット＋自然な 2 行折返し＋
//!   収まらない狭い室だけ自動で黒点●＋引出線で建物外余白へ配置（既定）。
//! - [`RoomLabelMode::Legend`]: 図面内は丸番号タグ（1, 2, ...）のみとし、右余白に室名・面積一覧表を配置。

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use serde::Serialize;

use crate::geom::{Pt, signed_area};

/// 2D 図面における部屋名ラベルの表示方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomLabelMode {
    /// 既存の 1 行・中配置（SVG 後方互換用）
    Classic,
    /// 余裕のある部屋は Polylabel 内配置（＋2行折返し）、収まらない狭い室だけ自動で引出線配置（既定）
    #[default]
    Hybrid,
    /// 図面内は番号タグのみとし、右余白に室名・面積一覧表（求積表兼用）を配置
    Legend,
}

impl RoomLabelMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "室名: 従来",
            Self::Hybrid => "室名: 自動",
            Self::Legend => "室名: 番号表",
        }
    }

    pub fn toggle_modern(self) -> Self {
        match self {
            Self::Legend => Self::Hybrid,
            Self::Hybrid | Self::Classic => Self::Legend,
        }
    }
}

pub(crate) struct RoomLabelInput<'a> {
    pub name: &'a str,
    pub poly: &'a [Pt],
    pub area_m2: f64,
    pub source: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaderSide {
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone)]
pub(crate) enum PlacedRoomLabel {
    Inside {
        source: usize,
        center: [f64; 2],
        lines: Vec<String>,
        name_font: f64,
        area_m2: f64,
        area_font: f64,
    },
    Leader {
        source: usize,
        anchor: [f64; 2],
        knee: [f64; 2],
        text_at: [f64; 2],
        anchor_middle: bool,
        name: String,
        name_font: f64,
        area_m2: f64,
        area_font: f64,
    },
    Tag {
        source: usize,
        number: usize,
        center: [f64; 2],
        radius: f64,
    },
}

pub(crate) struct LegendRow {
    pub number: usize,
    pub name: String,
    pub area_m2: f64,
    pub source: usize,
}

pub(crate) struct RoomLabelLayout {
    pub placed: Vec<PlacedRoomLabel>,
    pub legend_rows: Vec<LegendRow>,
    pub extra_top_mm: f64,
    pub extra_right_mm: f64,
    pub extra_bottom_mm: f64,
}

pub(crate) fn text_em(s: &str) -> f64 {
    s.chars()
        .map(|ch| if ch.is_ascii() { 0.6 } else { 1.0 })
        .sum()
}

/// 部屋名を自然な区切り（`(`、`（`、`・`、空白、`/`）で最大 2 行に折り返す。
pub(crate) fn wrap_room_name(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= 4 {
        return vec![name.to_string()];
    }
    let total_em = text_em(name);
    let half_em = total_em * 0.5;
    let mut best_split: Option<(usize, f64, bool)> = None;
    let mut acc_em = 0.0;

    for (idx, &ch) in chars.iter().enumerate() {
        let ch_em = if ch.is_ascii() { 0.6 } else { 1.0 };
        // 開き括弧の前で改行（例: "階段室" / "(折返し20段)"）
        if idx > 0 && matches!(ch, '(' | '（') {
            let score = (acc_em - half_em).abs();
            if best_split.is_none_or(|(_, s, _)| score < s) {
                best_split = Some((idx, score, false));
            }
        }
        acc_em += ch_em;
        // 区切り文字の後ろで改行（例: "カフェ・" / "イベント"）
        if idx + 1 < chars.len() && matches!(ch, '・' | '/' | ' ' | '　' | '／' | '−' | '-') {
            let score = (acc_em - half_em).abs() + 0.15;
            if best_split.is_none_or(|(_, s, _)| score < s) {
                best_split = Some((idx + 1, score, matches!(ch, ' ' | '　')));
            }
        }
    }

    if let Some((split_idx, _, trim_delim)) = best_split {
        let left: String = chars[..split_idx].iter().collect();
        let left = if trim_delim {
            left.trim_end().to_string()
        } else {
            left
        };
        let right: String = chars[split_idx..].iter().collect();
        let right = right.trim_start().to_string();
        if !left.is_empty() && !right.is_empty() {
            return vec![left, right];
        }
    }

    // 区切り記号がない長文は中央付近で 2 分割
    let mut acc = 0.0;
    let mut split_idx = chars.len() / 2;
    for (idx, &ch) in chars.iter().enumerate() {
        acc += if ch.is_ascii() { 0.6 } else { 1.0 };
        if acc >= half_em && idx + 1 < chars.len() {
            split_idx = idx + 1;
            break;
        }
    }
    let left: String = chars[..split_idx].iter().collect();
    let right: String = chars[split_idx..].iter().collect();
    if left.is_empty() || right.is_empty() {
        vec![name.to_string()]
    } else {
        vec![left, right]
    }
}

/// 偶奇規則による 2D ポリゴン内包判定（文書座標 mm）。
pub(crate) fn point_in_poly(pt: Pt, poly: &[Pt]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[j];
        let intersects = ((a.y > pt.y) != (b.y > pt.y))
            && (pt.x < (b.x - a.x) * (pt.y - a.y) / (b.y - a.y) + a.x);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_to_segment(p: Pt, a: Pt, b: Pt) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-12 {
        return p.dist(a);
    }
    let t = ((p.x - a.x) * dx + (p.y - a.y) * dy) / len2;
    let t = t.clamp(0.0, 1.0);
    let proj = Pt::new(a.x + dx * t, a.y + dy * t);
    p.dist(proj)
}

fn signed_dist_to_poly(p: Pt, poly: &[Pt]) -> f64 {
    let mut min_d = f64::INFINITY;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        min_d = min_d.min(dist_to_segment(p, a, b));
    }
    if point_in_poly(p, poly) {
        min_d
    } else {
        -min_d
    }
}

fn polygon_centroid(poly: &[Pt]) -> Pt {
    let n = poly.len();
    if n == 0 {
        return Pt::new(0.0, 0.0);
    }
    let area2 = signed_area(poly) * 2.0;
    if area2.abs() > 1e-6 {
        let mut cx = 0.0;
        let mut cy = 0.0;
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            let cross = a.x * b.y - b.x * a.y;
            cx += (a.x + b.x) * cross;
            cy += (a.y + b.y) * cross;
        }
        let denom = 3.0 * area2;
        return Pt::new(cx / denom, cy / denom);
    }
    let sx = poly.iter().map(|p| p.x).sum::<f64>() / n as f64;
    let sy = poly.iter().map(|p| p.y).sum::<f64>() / n as f64;
    Pt::new(sx, sy)
}

#[derive(Clone, Copy)]
struct PolyCell {
    x: f64,
    y: f64,
    h: f64,
    d: f64,
    max_d: f64,
}

impl PolyCell {
    fn new(x: f64, y: f64, h: f64, poly: &[Pt]) -> Self {
        let d = signed_dist_to_poly(Pt::new(x, y), poly);
        let max_d = d + h * std::f64::consts::SQRT_2;
        Self { x, y, h, d, max_d }
    }
}

impl PartialEq for PolyCell {
    fn eq(&self, other: &Self) -> bool {
        self.max_d.to_bits() == other.max_d.to_bits()
    }
}
impl Eq for PolyCell {}
impl PartialOrd for PolyCell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for PolyCell {
    fn cmp(&self, other: &Self) -> Ordering {
        self.max_d.total_cmp(&other.max_d)
    }
}

/// ポリゴンの最大内接円中心（Pole of Inaccessibility / Polylabel）を求める。
/// L 字や凹多角形でも必ず部屋内部の最も広い点 `(center, radius_mm)` を返す。
pub(crate) fn polylabel(poly: &[Pt]) -> (Pt, f64) {
    if poly.len() < 3 || !poly.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
        return (Pt::new(0.0, 0.0), 0.0);
    }
    let min_x = poly.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
    let max_x = poly.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    let min_y = poly.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let max_y = poly.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
    let width = max_x - min_x;
    let height = max_y - min_y;
    if !(width.is_finite() && height.is_finite() && width > 1e-3 && height > 1e-3) {
        return (polygon_centroid(poly), 0.0);
    }
    // 極端な細長比でも初期グリッドが爆発しないよう最大 32 分割に制限
    let cell_size = width.min(height).max(width.max(height) / 32.0);
    let nx = ((width / cell_size).ceil() as usize).clamp(1, 32);
    let ny = ((height / cell_size).ceil() as usize).clamp(1, 32);

    let h = cell_size * 0.5;
    let mut heap = BinaryHeap::new();
    for ix in 0..nx {
        let x = min_x + ix as f64 * cell_size + h;
        for iy in 0..ny {
            let y = min_y + iy as f64 * cell_size + h;
            heap.push(PolyCell::new(x, y, h, poly));
        }
    }

    let c = polygon_centroid(poly);
    let mut best = PolyCell::new(c.x, c.y, 0.0, poly);
    let bbox_c = PolyCell::new(min_x + width * 0.5, min_y + height * 0.5, 0.0, poly);
    if bbox_c.d > best.d {
        best = bbox_c;
    }

    let precision = (cell_size * 0.02).clamp(20.0, 80.0);
    let mut iterations = 0usize;
    while let Some(cell) = heap.pop() {
        if cell.d > best.d {
            best = cell;
        }
        if cell.max_d - best.d <= precision || iterations >= 256 {
            continue;
        }
        iterations += 1;
        let nh = cell.h * 0.5;
        heap.push(PolyCell::new(cell.x - nh, cell.y - nh, nh, poly));
        heap.push(PolyCell::new(cell.x + nh, cell.y - nh, nh, poly));
        heap.push(PolyCell::new(cell.x - nh, cell.y + nh, nh, poly));
        heap.push(PolyCell::new(cell.x + nh, cell.y + nh, nh, poly));
    }

    (Pt::new(best.x, best.y), best.d.max(0.0))
}

/// 指定高さ `y` におけるポリゴン内部の水平空き区間 `[x_left, x_right]`（`x_ref` を含むもの）を返す。
fn horizontal_span_at(poly: &[Pt], y: f64, x_ref: f64) -> (f64, f64) {
    let mut xs = Vec::new();
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        if (a.y > y) != (b.y > y) {
            let t = (y - a.y) / (b.y - a.y);
            xs.push(a.x + t * (b.x - a.x));
        }
    }
    xs.sort_by(f64::total_cmp);
    for pair in xs.as_chunks::<2>().0 {
        if x_ref >= pair[0] - 1.0 && x_ref <= pair[1] + 1.0 {
            return (pair[0], pair[1]);
        }
    }
    (x_ref, x_ref)
}

/// 指定 X `x` におけるポリゴン内部の垂直空き区間 `[y_bot, y_top]`（`y_ref` を含むもの）を返す。
fn vertical_span_at(poly: &[Pt], x: f64, y_ref: f64) -> Option<(f64, f64)> {
    let mut ys = Vec::new();
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        if (a.x > x) != (b.x > x) {
            let t = (x - a.x) / (b.x - a.x);
            ys.push(a.y + t * (b.y - a.y));
        }
    }
    ys.sort_by(f64::total_cmp);
    for pair in ys.as_chunks::<2>().0 {
        if y_ref >= pair[0] - 1.0 && y_ref <= pair[1] + 1.0 {
            return Some((pair[0], pair[1]));
        }
    }
    None
}

fn fit_line_font(base: f64, clear_w: f64, lines: &[String]) -> f64 {
    let max_em = lines.iter().map(|l| text_em(l)).fold(0.0_f64, f64::max);
    if max_em <= 0.0 {
        return base;
    }
    (clear_w * 0.84 / max_em).min(base)
}

/// 部屋名・面積ラベルのレイアウト全体を計算する（Pure Core）。
pub(crate) fn compute_room_label_layout<F>(
    rooms: &[RoomLabelInput<'_>],
    mode: RoomLabelMode,
    frame_width: f64,
    frame_height: f64,
    margin: f64,
    to_svg: F,
) -> RoomLabelLayout
where
    F: Fn(Pt) -> [f64; 2],
{
    if mode == RoomLabelMode::Legend {
        let mut placed = Vec::with_capacity(rooms.len());
        let mut legend_rows = Vec::with_capacity(rooms.len());
        let mut max_name_em = 6.0_f64;
        for (idx, room) in rooms.iter().enumerate() {
            let number = idx + 1;
            let (center_doc, radius_mm) = polylabel(room.poly);
            let center = to_svg(center_doc);
            let tag_r = (radius_mm * 0.55).clamp(180.0, 260.0);
            placed.push(PlacedRoomLabel::Tag {
                source: room.source,
                number,
                center,
                radius: tag_r,
            });
            max_name_em = max_name_em.max(text_em(room.name));
            legend_rows.push(LegendRow {
                number,
                name: room.name.to_string(),
                area_m2: room.area_m2,
                source: room.source,
            });
        }
        // 右余白の一覧表幅（No + 室名 + 面積 1650mm）
        let table_w = (max_name_em * 270.0 + 2750.0).clamp(4300.0, 7200.0);
        return RoomLabelLayout {
            placed,
            legend_rows,
            extra_top_mm: 0.0,
            extra_right_mm: if rooms.is_empty() { 0.0 } else { table_w },
            extra_bottom_mm: 0.0,
        };
    }

    // Hybrid モード：収まる部屋は Polylabel 内配置、収まらない狭い室だけ自動で引出線配置
    const BASE_NAME_FONT: f64 = 320.0;
    const BASE_AREA_FONT: f64 = 230.0;
    const MIN_ONE_LINE_FONT: f64 = 235.0;
    const MIN_TWO_LINE_FONT: f64 = 200.0;

    let bldg_left = margin;
    let bldg_right = (frame_width - margin).max(margin);
    let bldg_top = margin;
    let bldg_bottom = (frame_height - margin).max(margin);
    let bldg_mid_x = (bldg_left + bldg_right) * 0.5;
    let bldg_mid_y = (bldg_top + bldg_bottom) * 0.5;

    let mut placed = Vec::with_capacity(rooms.len());
    struct PendingLeader {
        source: usize,
        anchor: [f64; 2],
        side: LeaderSide,
        name: String,
        area_m2: f64,
    }
    let mut leaders: Vec<PendingLeader> = Vec::new();

    for room in rooms {
        let (pole, radius_mm) = polylabel(room.poly);
        let (xl, xr) = horizontal_span_at(room.poly, pole.y, pole.x);
        let shifted = Pt::new((xl + xr) * 0.5, pole.y);
        // 凹多角形で水平シフト先がくびれ・外部に外れる場合は pole 自身を使う
        let (center_doc, clear_w, clear_h) = if point_in_poly(shifted, room.poly)
            && let Some((yb, yt)) = vertical_span_at(room.poly, shifted.x, shifted.y)
        {
            let sym_h = 2.0 * (yt - shifted.y).min(shifted.y - yb).max(0.0);
            if sym_h >= radius_mm * 1.4 {
                (shifted, (xr - xl).max(radius_mm * 2.0), sym_h)
            } else {
                (pole, radius_mm * 2.0, radius_mm * 2.0)
            }
        } else {
            (pole, radius_mm * 2.0, radius_mm * 2.0)
        };
        let center = to_svg(center_doc);

        let area_str = format!("{:.2} ㎡", room.area_m2);
        let one_line = vec![room.name.to_string()];
        let f1 = fit_line_font(BASE_NAME_FONT, clear_w, &one_line);
        let af1 =
            fit_line_font(BASE_AREA_FONT, clear_w, std::slice::from_ref(&area_str)).min(f1 * 0.85);
        let h1 = f1 * 1.2 + af1 * 1.3;

        if f1 >= MIN_ONE_LINE_FONT && h1 <= clear_h * 0.80 && radius_mm >= 360.0 {
            placed.push(PlacedRoomLabel::Inside {
                source: room.source,
                center,
                lines: one_line,
                name_font: f1,
                area_m2: room.area_m2,
                area_font: af1.max(150.0),
            });
            continue;
        }

        let two_lines = wrap_room_name(room.name);
        let f2 = fit_line_font(BASE_NAME_FONT * 0.92, clear_w, &two_lines);
        let af2 =
            fit_line_font(BASE_AREA_FONT, clear_w, std::slice::from_ref(&area_str)).min(f2 * 0.85);
        let h2 = f2 * (two_lines.len() as f64) * 1.25 + af2 * 1.3;

        if f2 >= MIN_TWO_LINE_FONT && h2 <= clear_h * 0.84 && radius_mm >= 340.0 {
            placed.push(PlacedRoomLabel::Inside {
                source: room.source,
                center,
                lines: two_lines,
                name_font: f2,
                area_m2: room.area_m2,
                area_font: af2.max(150.0),
            });
            continue;
        }

        // 狭い室・細長い室は最寄りの建物外余白へ引出線で逃がす
        let anchor = to_svg(pole);
        let side = if anchor[0] >= bldg_mid_x {
            LeaderSide::Right
        } else if anchor[1] <= bldg_mid_y {
            LeaderSide::Top
        } else {
            LeaderSide::Bottom
        };
        leaders.push(PendingLeader {
            source: room.source,
            anchor,
            side,
            name: room.name.to_string(),
            area_m2: room.area_m2,
        });
    }

    let mut extra_top_mm = 0.0_f64;
    let mut extra_right_mm = 0.0_f64;
    let mut extra_bottom_mm = 0.0_f64;
    let leader_name_font = 270.0;
    let leader_area_font = 200.0;

    // Right 側引出線（Y 寸法線から十分離し、縦方向に重ならないよう整列）
    let mut right_leaders: Vec<&PendingLeader> = leaders
        .iter()
        .filter(|l| l.side == LeaderSide::Right)
        .collect();
    right_leaders.sort_by(|a, b| a.anchor[1].total_cmp(&b.anchor[1]));
    let right_x = frame_width - margin + 2350.0;
    let mut last_y = f64::NEG_INFINITY;
    let min_gap_y = 820.0;
    for l in right_leaders {
        let ty = if last_y.is_finite() {
            l.anchor[1].max(last_y + min_gap_y)
        } else {
            l.anchor[1].max(margin + 200.0)
        };
        last_y = ty;
        let knee = [right_x - 220.0, ty];
        let text_at = [right_x, ty];
        let label_w = text_em(&l.name) * leader_name_font + 500.0;
        extra_right_mm = extra_right_mm.max((right_x + label_w - frame_width).max(0.0));
        extra_bottom_mm = extra_bottom_mm.max((ty + 500.0 - frame_height).max(0.0));
        placed.push(PlacedRoomLabel::Leader {
            source: l.source,
            anchor: l.anchor,
            knee,
            text_at,
            anchor_middle: false,
            name: l.name.clone(),
            name_font: leader_name_font,
            area_m2: l.area_m2,
            area_font: leader_area_font,
        });
    }

    // Top 側引出線（階タイトル・X 通り芯バブルより上へ view_box を拡張して干渉ゼロで配置）
    let mut top_leaders: Vec<&PendingLeader> = leaders
        .iter()
        .filter(|l| l.side == LeaderSide::Top)
        .collect();
    top_leaders.sort_by(|a, b| a.anchor[0].total_cmp(&b.anchor[0]));
    let top_y = -420.0;
    let mut last_x = f64::NEG_INFINITY;
    for l in top_leaders {
        let w = (text_em(&l.name) * leader_name_font).max(1500.0);
        let min_left = (w * 0.5 + 200.0).max(margin * 0.5);
        let tx = if last_x.is_finite() {
            l.anchor[0].max(last_x + w * 0.55 + 360.0).max(min_left)
        } else {
            l.anchor[0].max(min_left)
        };
        last_x = tx + w * 0.5;
        extra_top_mm = extra_top_mm.max(960.0);
        extra_right_mm = extra_right_mm.max((tx + w * 0.5 + 240.0 - frame_width).max(0.0));
        let knee = [tx, top_y + 340.0];
        placed.push(PlacedRoomLabel::Leader {
            source: l.source,
            anchor: l.anchor,
            knee,
            text_at: [tx, top_y],
            anchor_middle: true,
            name: l.name.clone(),
            name_font: leader_name_font,
            area_m2: l.area_m2,
            area_font: leader_area_font,
        });
    }

    // Bottom 側引出線（下側寸法線のさらに下余白に水平整列）
    let mut bot_leaders: Vec<&PendingLeader> = leaders
        .iter()
        .filter(|l| l.side == LeaderSide::Bottom)
        .collect();
    bot_leaders.sort_by(|a, b| a.anchor[0].total_cmp(&b.anchor[0]));
    let bot_y = frame_height + 240.0;
    let mut last_bx = f64::NEG_INFINITY;
    for l in bot_leaders {
        let w = (text_em(&l.name) * leader_name_font).max(1500.0);
        let min_left = (w * 0.5 + 200.0).max(margin * 0.5);
        let tx = if last_bx.is_finite() {
            l.anchor[0].max(last_bx + w * 0.55 + 360.0).max(min_left)
        } else {
            l.anchor[0].max(min_left)
        };
        last_bx = tx + w * 0.5;
        let knee = [tx, bot_y - 260.0];
        extra_bottom_mm = extra_bottom_mm.max(920.0);
        extra_right_mm = extra_right_mm.max((tx + w * 0.5 + 240.0 - frame_width).max(0.0));
        placed.push(PlacedRoomLabel::Leader {
            source: l.source,
            anchor: l.anchor,
            knee,
            text_at: [tx, bot_y],
            anchor_middle: true,
            name: l.name.clone(),
            name_font: leader_name_font,
            area_m2: l.area_m2,
            area_font: leader_area_font,
        });
    }

    RoomLabelLayout {
        placed,
        legend_rows: Vec::new(),
        extra_top_mm,
        extra_right_mm,
        extra_bottom_mm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polylabel_places_center_strictly_inside_concave_l_shaped_room() {
        // L 字型ポリゴン（頂点平均は凹んだ外側に落ちやすい）
        let l_shape = vec![
            Pt::new(0.0, 0.0),
            Pt::new(6000.0, 0.0),
            Pt::new(6000.0, 1500.0),
            Pt::new(1500.0, 1500.0),
            Pt::new(1500.0, 6000.0),
            Pt::new(0.0, 6000.0),
        ];
        let (p, radius) = polylabel(&l_shape);
        assert!(
            point_in_poly(p, &l_shape),
            "polylabel must lie inside L-shape: {p:?}"
        );
        assert!(radius >= 650.0, "expected clearance >= 650mm, got {radius}");
    }

    #[test]
    fn narrow_room_automatically_gets_leader_while_wide_room_stays_inside() {
        let wide = vec![
            Pt::new(0.0, 0.0),
            Pt::new(5000.0, 0.0),
            Pt::new(5000.0, 4000.0),
            Pt::new(0.0, 4000.0),
        ];
        let narrow = vec![
            Pt::new(5000.0, 0.0),
            Pt::new(5900.0, 0.0),
            Pt::new(5900.0, 2600.0),
            Pt::new(5000.0, 2600.0),
        ];
        let inputs = [
            RoomLabelInput {
                name: "カフェ・イベント",
                poly: &wide,
                area_m2: 20.0,
                source: 0,
            },
            RoomLabelInput {
                name: "階段室(折返し20段)",
                poly: &narrow,
                area_m2: 2.34,
                source: 1,
            },
        ];
        let layout = compute_room_label_layout(
            &inputs,
            RoomLabelMode::Hybrid,
            11_100.0,
            9_200.0,
            2600.0,
            |p| [p.x + 2600.0, 6600.0 - p.y],
        );
        assert!(matches!(layout.placed[0], PlacedRoomLabel::Inside { .. }));
        assert!(matches!(layout.placed[1], PlacedRoomLabel::Leader { .. }));
    }

    #[test]
    fn legend_mode_emits_number_tags_and_schedule_rows() {
        let room = vec![
            Pt::new(0.0, 0.0),
            Pt::new(4000.0, 0.0),
            Pt::new(4000.0, 3000.0),
            Pt::new(0.0, 3000.0),
        ];
        let inputs = [RoomLabelInput {
            name: "LDK",
            poly: &room,
            area_m2: 12.0,
            source: 0,
        }];
        let layout = compute_room_label_layout(
            &inputs,
            RoomLabelMode::Legend,
            9200.0,
            8200.0,
            2600.0,
            |p| [p.x + 2600.0, 5600.0 - p.y],
        );
        assert!(matches!(
            layout.placed[0],
            PlacedRoomLabel::Tag { number: 1, .. }
        ));
        assert_eq!(layout.legend_rows.len(), 1);
        assert!(layout.extra_right_mm > 3000.0);
    }

    #[test]
    fn wrap_room_name_splits_at_parenthesis_or_bullet() {
        assert_eq!(
            wrap_room_name("階段室(折返し20段)"),
            vec!["階段室".to_string(), "(折返し20段)".to_string()]
        );
        assert_eq!(
            wrap_room_name("玄関・エントランス"),
            vec!["玄関・".to_string(), "エントランス".to_string()]
        );
    }

    #[test]
    fn polylabel_handles_non_finite_and_extreme_aspect_ratio_without_hanging() {
        let bad = vec![
            Pt::new(0.0, 0.0),
            Pt::new(f64::INFINITY, 0.0),
            Pt::new(1000.0, 1000.0),
        ];
        let (p, r) = polylabel(&bad);
        assert_eq!(r, 0.0);
        assert!(p.x.is_finite() && p.y.is_finite());

        let sliver = vec![
            Pt::new(0.0, 0.0),
            Pt::new(1e7, 0.0),
            Pt::new(1e7, 10.0),
            Pt::new(0.0, 10.0),
        ];
        let (sp, sr) = polylabel(&sliver);
        assert!(sp.x.is_finite() && sp.y.is_finite() && sr.is_finite());
    }
}
