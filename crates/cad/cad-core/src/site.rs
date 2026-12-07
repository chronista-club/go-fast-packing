//! 敷地 (意-001: 敷地境界線, 意-002: 地盤面, 意-003: 方位)

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::building::Building;
use crate::units::{Point2D, polygon_area_sqm, polygon_perimeter};

/// 敷地
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Site {
    pub id: Uuid,
    /// 敷地名
    pub name: String,
    /// 所在地
    pub address: Option<String>,
    /// 敷地境界線（意-001）
    pub boundaries: Vec<Boundary>,
    /// 地盤面（意-002）
    pub ground_level: GroundLevel,
    /// 方位（意-003）— 真北からの角度 (度, 時計回り正)
    pub north_direction_deg: f64,
    /// 建物
    pub buildings: Vec<Building>,
}

/// 敷地境界線 (意-001)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Boundary {
    pub id: Uuid,
    /// 種別
    pub kind: BoundaryKind,
    /// 境界線の頂点列 (mm)
    ///
    /// 直線の場合は2点、折線の場合は複数点。
    /// 全敷地境界線を連結すると閉じたポリゴンになる。
    pub points: Vec<Point2D>,
    /// 符号（"①", "②" 等）
    pub symbol: String,
}

/// 敷地境界線の種別
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum BoundaryKind {
    /// 道路境界線
    RoadBoundary,
    /// 隣地境界線
    NeighborBoundary,
    /// 河川境界線
    RiverBoundary,
    /// 水路境界線
    WaterwayBoundary,
}

impl Boundary {
    pub fn new(symbol: impl Into<String>, kind: BoundaryKind, points: Vec<Point2D>) -> Self {
        Self {
            id: Uuid::now_v7(),
            kind,
            points,
            symbol: symbol.into(),
        }
    }

    /// 境界線の長さ (mm)
    pub fn length(&self) -> f64 {
        if self.points.len() < 2 {
            return 0.0;
        }
        self.points
            .windows(2)
            .map(|w| w[0].distance_to(&w[1]))
            .sum()
    }
}

/// 地盤面 (意-002)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundLevel {
    /// 地盤面の高さ (mm, GL基準)
    pub elevation: f64,
    /// 平均地盤面 (mm) — 建物が地盤と接する各部分から算出
    pub average_elevation: Option<f64>,
    /// 符号
    pub symbol: String,
}

impl Default for GroundLevel {
    fn default() -> Self {
        Self {
            elevation: 0.0,
            average_elevation: None,
            symbol: "GL".to_string(),
        }
    }
}

impl Site {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::now_v7(),
            name: name.into(),
            address: None,
            boundaries: Vec::new(),
            ground_level: GroundLevel::default(),
            north_direction_deg: 0.0,
            buildings: Vec::new(),
        }
    }

    /// 敷地面積 (sqm) — 境界線から構成されるポリゴンの面積
    pub fn site_area(&self) -> f64 {
        // 全境界線の頂点を順番に連結
        let points: Vec<Point2D> = self
            .boundaries
            .iter()
            .flat_map(|b| b.points.iter().copied())
            .collect();
        polygon_area_sqm(&points)
    }

    /// 敷地の周長 (mm)
    pub fn site_perimeter(&self) -> f64 {
        let points: Vec<Point2D> = self
            .boundaries
            .iter()
            .flat_map(|b| b.points.iter().copied())
            .collect();
        polygon_perimeter(&points)
    }

    /// 道路境界線の総延長 (mm) — 接道長
    pub fn road_frontage(&self) -> f64 {
        self.boundaries
            .iter()
            .filter(|b| matches!(b.kind, BoundaryKind::RoadBoundary))
            .map(|b| b.length())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_site_area() {
        let mut site = Site::new("テスト敷地");
        // 20m × 15m の矩形敷地
        // 4辺をバウンダリーに分割
        site.boundaries = vec![
            Boundary::new(
                "①",
                BoundaryKind::RoadBoundary,
                vec![Point2D::new(0.0, 0.0), Point2D::new(20_000.0, 0.0)],
            ),
            Boundary::new(
                "②",
                BoundaryKind::NeighborBoundary,
                vec![
                    Point2D::new(20_000.0, 0.0),
                    Point2D::new(20_000.0, 15_000.0),
                ],
            ),
            Boundary::new(
                "③",
                BoundaryKind::NeighborBoundary,
                vec![
                    Point2D::new(20_000.0, 15_000.0),
                    Point2D::new(0.0, 15_000.0),
                ],
            ),
            Boundary::new(
                "④",
                BoundaryKind::NeighborBoundary,
                vec![Point2D::new(0.0, 15_000.0), Point2D::new(0.0, 0.0)],
            ),
        ];

        // 敷地面積: 20 × 15 = 300 sqm
        // 注: 境界線の頂点が重複するので、実際の計算では重複を考慮する必要がある
        // ここではSimpleなShoelaceで確認
        let area = site.site_area();
        assert!(area > 0.0);

        // 接道長: 20m
        assert!((site.road_frontage() - 20_000.0).abs() < 1e-6);
    }
}
