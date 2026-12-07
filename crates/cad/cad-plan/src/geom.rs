//! 平面の幾何 (mm)。検証と面積計算に要る分だけ。

/// 点 (mm)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

impl Pt {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn dist(self, o: Pt) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }
}

/// 2 点が同じ位置か (1/1000 mm の許容)
pub fn same_pt(a: Pt, b: Pt) -> bool {
    a.dist(b) < 1e-3
}

/// 符号付き面積 (mm²)。反時計回りが正。
pub fn signed_area(poly: &[Pt]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        s += a.x * b.y - b.x * a.y;
    }
    s / 2.0
}

fn cross(o: Pt, a: Pt, b: Pt) -> f64 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

/// 点 p が線分 ab の上にあるか (1 mm の許容)
pub fn on_segment(p: Pt, a: Pt, b: Pt) -> bool {
    let len = a.dist(b);
    if len < 1e-9 {
        return same_pt(p, a);
    }
    let dist_line = cross(a, b, p).abs() / len;
    if dist_line > 1.0 {
        return false;
    }
    let t = ((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / (len * len);
    (-1e-6..=1.0 + 1e-6).contains(&t)
}

/// 線分 ab と cd が交わるか (端点で触れるのも交差とみなす)
pub fn segments_intersect(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let d1 = cross(c, d, a);
    let d2 = cross(c, d, b);
    let d3 = cross(a, b, c);
    let d4 = cross(a, b, d);
    let eps = 1e-6;
    if ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps))
        && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
    {
        return true;
    }
    on_segment(a, c, d) || on_segment(b, c, d) || on_segment(c, a, b) || on_segment(d, a, b)
}

/// 閉じた輪が単純か (隣り合わない辺が交わらず、連続する点が重ならない)
pub fn is_simple_polygon(poly: &[Pt]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        if same_pt(poly[i], poly[(i + 1) % n]) {
            return false;
        }
    }
    for i in 0..n {
        for j in (i + 1)..n {
            // 隣り合う辺 (共有点で触れるのは正常)
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            let (c, d) = (poly[j], poly[(j + 1) % n]);
            if segments_intersect(a, b, c, d) {
                return false;
            }
        }
    }
    true
}

/// 線分 pq が線分 ab と同一直線上にある時、ab 上での pq の区間 [t0, t1] (ab の長さ基準、mm)。
/// 同一直線上でなければ None。
pub fn collinear_interval(p: Pt, q: Pt, a: Pt, b: Pt) -> Option<(f64, f64)> {
    let len = a.dist(b);
    if len < 1e-9 {
        return None;
    }
    if cross(a, b, p).abs() / len > 1.0 || cross(a, b, q).abs() / len > 1.0 {
        return None;
    }
    let t = |pt: Pt| ((pt.x - a.x) * (b.x - a.x) + (pt.y - a.y) * (b.y - a.y)) / len;
    let (t0, t1) = (t(p), t(q));
    Some(if t0 <= t1 { (t0, t1) } else { (t1, t0) })
}

/// 区間の集合の和集合の長さ (重なりは数えない)
pub fn union_length(mut spans: Vec<(f64, f64)>) -> f64 {
    spans.retain(|(a, b)| b > a);
    spans.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut total = 0.0;
    let mut cur: Option<(f64, f64)> = None;
    for (a, b) in spans {
        match cur {
            Some((ca, cb)) if a <= cb => cur = Some((ca, cb.max(b))),
            Some((ca, cb)) => {
                total += cb - ca;
                cur = Some((a, b));
            }
            None => cur = Some((a, b)),
        }
    }
    if let Some((ca, cb)) = cur {
        total += cb - ca;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_area_is_positive_ccw() {
        let sq = [
            Pt::new(0.0, 0.0),
            Pt::new(10.0, 0.0),
            Pt::new(10.0, 10.0),
            Pt::new(0.0, 10.0),
        ];
        assert!((signed_area(&sq) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn bow_tie_is_not_simple() {
        let bow = [
            Pt::new(0.0, 0.0),
            Pt::new(10.0, 10.0),
            Pt::new(10.0, 0.0),
            Pt::new(0.0, 10.0),
        ];
        assert!(!is_simple_polygon(&bow));
        let sq = [
            Pt::new(0.0, 0.0),
            Pt::new(10.0, 0.0),
            Pt::new(10.0, 10.0),
            Pt::new(0.0, 10.0),
        ];
        assert!(is_simple_polygon(&sq));
    }

    #[test]
    fn union_merges_overlaps() {
        assert!((union_length(vec![(0.0, 5.0), (3.0, 8.0), (10.0, 12.0)]) - 10.0).abs() < 1e-9);
    }
}
