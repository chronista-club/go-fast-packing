//! 単位系定義
//!
//! gfp-cad の全ての寸法は **mm (ミリメートル)** で統一。
//! 角度は **度 (degrees)** で統一。
//! 面積は **sqm (平方メートル)** で統一（算出時に変換）。

use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};

/// 2D 座標 (mm)
///
/// KDL 表現: `point x=... y=...`
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "point")]
pub struct Point2D {
    #[kdl(property)]
    pub x: f64,
    #[kdl(property)]
    pub y: f64,
}

impl Point2D {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// 2点間距離 (mm)
    pub fn distance_to(&self, other: &Self) -> f64 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    /// ベクトル差分
    pub fn sub(&self, other: &Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }

    /// ベクトルの長さ (mm)
    pub fn magnitude(&self) -> f64 {
        (self.x.powi(2) + self.y.powi(2)).sqrt()
    }
}

/// 3D 座標 (mm)
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point3D {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Point3D {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn to_2d(&self) -> Point2D {
        Point2D::new(self.x, self.y)
    }
}

/// 閉じたポリゴンの面積を Shoelace formula で算出 (sqm)
///
/// 頂点は反時計回りが正、時計回りなら絶対値を取る。
pub fn polygon_area_sqm(points: &[Point2D]) -> f64 {
    let n = points.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        sum += points[i].x * points[j].y;
        sum -= points[j].x * points[i].y;
    }
    (sum.abs() / 2.0) / 1_000_000.0 // mm² → sqm
}

/// 閉じたポリゴンの周長 (mm)
pub fn polygon_perimeter(points: &[Point2D]) -> f64 {
    let n = points.len();
    if n < 2 {
        return 0.0;
    }
    (0..n)
        .map(|i| points[i].distance_to(&points[(i + 1) % n]))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_polygon_area_square() {
        // 10m × 10m = 100 sqm の正方形
        let pts = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            Point2D::new(10_000.0, 10_000.0),
            Point2D::new(0.0, 10_000.0),
        ];
        assert!((polygon_area_sqm(&pts) - 100.0).abs() < 1e-6);
    }

    #[test]
    fn test_polygon_perimeter_square() {
        // 10m × 10m → 周長 40,000mm
        let pts = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            Point2D::new(10_000.0, 10_000.0),
            Point2D::new(0.0, 10_000.0),
        ];
        assert!((polygon_perimeter(&pts) - 40_000.0).abs() < 1e-6);
    }

    #[test]
    fn test_distance_to() {
        let a = Point2D::new(0.0, 0.0);
        let b = Point2D::new(3_000.0, 4_000.0);
        assert!((a.distance_to(&b) - 5_000.0).abs() < 1e-6);
    }
}
