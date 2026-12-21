//! 壁の平面包絡（L 字マイター / T 字トリム）。
//!
//! 元データ（芯線 `a -> b`、厚さ `t`、`exterior`）は変更せず、
//! 2D 描画・`FloorGeometry` 出力の直前に各壁の 4 頂点ポリゴンを接続・整形する。

use crate::{
    geom::Pt,
    layout::{ResolvedWall, dir},
};

const ENDPOINT_EPS: f64 = 1.0;
const PARALLEL_EPS: f64 = 1e-3;
const MITER_LIMIT_FACTOR: f64 = 4.0;

#[inline]
fn cross(a: Pt, b: Pt) -> f64 {
    a.x * b.y - a.y * b.x
}

#[inline]
fn dot(a: Pt, b: Pt) -> f64 {
    a.x * b.x + a.y * b.y
}

#[inline]
fn sub(a: Pt, b: Pt) -> Pt {
    Pt::new(a.x - b.x, a.y - b.y)
}

#[inline]
fn add(a: Pt, b: Pt) -> Pt {
    Pt::new(a.x + b.x, a.y + b.y)
}

#[inline]
fn scale(a: Pt, s: f64) -> Pt {
    Pt::new(a.x * s, a.y * s)
}

fn line_intersect(p1: Pt, d1: Pt, p2: Pt, d2: Pt) -> Option<Pt> {
    let denom = cross(d1, d2);
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = cross(sub(p2, p1), d2) / denom;
    Some(add(p1, scale(d1, t)))
}

fn join_endpoint(idx: usize, is_end: bool, walls: &[ResolvedWall<'_>]) -> (Pt, Pt) {
    let w = &walls[idx];
    let (u, n) = dir(w.a, w.b);
    let h = w.t / 2.0;
    let p = if is_end { w.b } else { w.a };
    let default_left = add(p, scale(n, h));
    let default_right = add(p, scale(n, -h));

    // 角へ「入っていく」向き d_in と、その左法線 n_in
    let d_in = if is_end { u } else { scale(u, -1.0) };
    let n_in = Pt::new(-d_in.y, d_in.x);

    // 1. T 字トリム（優先）:
    //    - partition の端点が exterior にぶつかる (端点付近も許容)
    //    - 同種同士で、端点が相手の芯線区間の内部に突き当たる
    let mut best_trim: Option<(f64, Pt, Pt)> = None;
    for (j, other) in walls.iter().enumerate() {
        if j == idx {
            continue;
        }
        let len_j = other.a.dist(other.b);
        if len_j < 1e-6 {
            continue;
        }
        let (u_j, n_j) = dir(other.a, other.b);
        if cross(d_in, u_j).abs() < PARALLEL_EPS {
            continue;
        }
        let h_j = other.t / 2.0;
        let s = dot(sub(p, other.a), u_j);
        let perp = dot(sub(p, other.a), n_j).abs();
        let is_ext_over_part = !w.exterior && other.exterior;
        let is_same_t =
            w.exterior == other.exterior && s > ENDPOINT_EPS && s < len_j - ENDPOINT_EPS;
        let hit_ext =
            is_ext_over_part && s >= -h_j - ENDPOINT_EPS && s <= len_j + h_j + ENDPOINT_EPS;

        if !(is_same_t || hit_ext) || perp > h_j + ENDPOINT_EPS {
            continue;
        }

        // p から見た other の「手前の面」の法線（d_in と反対向き）
        let face_sign = if dot(d_in, n_j) > 0.0 { -1.0 } else { 1.0 };
        let face_pt = add(other.a, scale(n_j, face_sign * h_j));

        let Some(c_left) = line_intersect(default_left, d_in, face_pt, u_j) else {
            continue;
        };
        let Some(c_right) = line_intersect(default_right, d_in, face_pt, u_j) else {
            continue;
        };
        // 壁の長さを大きく超えるような鋭角交点は無視
        let max_shift = h_j.max(h) * MITER_LIMIT_FACTOR;
        if c_left.dist(default_left) > max_shift || c_right.dist(default_right) > max_shift {
            continue;
        }
        // d_in 方向に見て最も手前で止まる面を採用
        let proj = dot(sub(c_left, p), d_in).min(dot(sub(c_right, p), d_in));
        let candidate = (proj, c_left, c_right);
        if best_trim.is_none_or(|(bp, _, _)| proj < bp) {
            best_trim = Some(candidate);
        }
    }
    if let Some((_, l, r)) = best_trim {
        return (l, r);
    }

    // 2. L 字マイター: 同種同士が端点でちょうど 2 本だけ出会うとき
    let mut partner: Option<(usize, bool)> = None;
    let mut same_count = 0usize;
    for (j, other) in walls.iter().enumerate() {
        if j == idx || other.exterior != w.exterior {
            continue;
        }
        let near_a = p.dist(other.a) < ENDPOINT_EPS;
        let near_b = p.dist(other.b) < ENDPOINT_EPS;
        if !near_a && !near_b {
            continue;
        }
        let (u_j, _) = dir(other.a, other.b);
        if cross(d_in, u_j).abs() < PARALLEL_EPS {
            continue;
        }
        same_count += 1;
        partner = Some((j, near_a));
    }

    if same_count == 1
        && let Some((j, other_starts_here)) = partner
    {
        let other = &walls[j];
        let (u_j, _) = dir(other.a, other.b);
        let h_j = other.t / 2.0;
        // 相手壁は角 p から「出ていく」向き d_out に揃える
        let d_out = if other_starts_here {
            u_j
        } else {
            scale(u_j, -1.0)
        };
        let n_out = Pt::new(-d_out.y, d_out.x);

        let w_left_pt = add(p, scale(n_in, h));
        let w_right_pt = add(p, scale(n_in, -h));
        let o_left_pt = add(p, scale(n_out, h_j));
        let o_right_pt = add(p, scale(n_out, -h_j));

        if let (Some(c_left), Some(c_right)) = (
            line_intersect(w_left_pt, d_in, o_left_pt, d_out),
            line_intersect(w_right_pt, d_in, o_right_pt, d_out),
        ) {
            let max_shift = h.max(h_j) * MITER_LIMIT_FACTOR;
            if c_left.dist(w_left_pt) <= max_shift && c_right.dist(w_right_pt) <= max_shift {
                return if is_end {
                    (c_left, c_right)
                } else {
                    (c_right, c_left)
                };
            }
        }
    }

    (default_left, default_right)
}

/// 各壁の 4 頂点ポリゴン `[left_start, left_end, right_end, right_start]` を返す。
pub(crate) fn join_walls(walls: &[ResolvedWall<'_>]) -> Vec<[Pt; 4]> {
    (0..walls.len())
        .map(|i| {
            let (left_start, right_start) = join_endpoint(i, false, walls);
            let (left_end, right_end) = join_endpoint(i, true, walls);
            [left_start, left_end, right_end, right_start]
        })
        .collect()
}
