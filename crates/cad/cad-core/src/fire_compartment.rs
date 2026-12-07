//! 防火区画・防煙区画 (意-015: 防火区画等, 意-016: 防煙壁による区画)

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{FireCompartmentKind, SmokeExhaustKind};
use crate::units::{Point2D, polygon_area_sqm};

/// 防火区画 (意-015)
///
/// 令第112条・第114条に基づく防火区画の境界情報。
/// 区画を構成する壁・スラブ・開口部の ID を保持する。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FireCompartment {
    pub id: Uuid,
    /// 符号（"FA1", "FA2" 等）
    pub symbol: String,
    /// 区画の種別
    pub kind: FireCompartmentKind,
    /// 区画の輪郭（閉じたポリゴン、面積算出用） (mm)
    pub boundary: Vec<Point2D>,
    /// 区画を構成する壁 ID
    pub wall_ids: Vec<Uuid>,
    /// 区画を構成する床（水平区画） ID
    pub slab_ids: Vec<Uuid>,
    /// 区画を構成する柱 ID
    pub column_ids: Vec<Uuid>,
    /// 区画境界にある開口部 ID
    pub opening_ids: Vec<Uuid>,
}

impl FireCompartment {
    pub fn new(
        symbol: impl Into<String>,
        kind: FireCompartmentKind,
        boundary: Vec<Point2D>,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            kind,
            boundary,
            wall_ids: Vec::new(),
            slab_ids: Vec::new(),
            column_ids: Vec::new(),
            opening_ids: Vec::new(),
        }
    }

    /// 区画面積 (sqm)
    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }

    /// 面積区画の法規チェック（最大区画面積以下か）
    pub fn is_within_max_area(&self) -> bool {
        match &self.kind {
            FireCompartmentKind::Area { max_area_sqm } => self.area() <= *max_area_sqm,
            _ => true, // 面積制限のない区画
        }
    }
}

/// 防煙区画 (意-016)
///
/// 令第126条の2の規定による。
/// 防煙壁（垂れ壁含む）で区画された空間。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmokeZone {
    pub id: Uuid,
    /// 符号（"SA1", "SA2" 等）
    pub symbol: String,
    /// 区画の輪郭 (mm)
    pub boundary: Vec<Point2D>,
    /// 排煙設備の種別
    pub exhaust_kind: SmokeExhaustKind,
    /// 区画を構成する壁（防煙壁） ID
    pub wall_ids: Vec<Uuid>,
    /// 区画を構成する防煙垂れ壁の ID（任意）
    pub smoke_curtain_ids: Vec<Uuid>,
}

impl SmokeZone {
    pub fn new(
        symbol: impl Into<String>,
        exhaust_kind: SmokeExhaustKind,
        boundary: Vec<Point2D>,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            exhaust_kind,
            boundary,
            wall_ids: Vec::new(),
            smoke_curtain_ids: Vec::new(),
        }
    }

    /// 区画面積 (sqm)
    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }

    /// 防煙区画面積の法規制限（500 sqm 以下）
    ///
    /// 令第126条の2第1項により、防煙区画は 500 ㎡ 以下。
    pub fn is_within_max_area(&self) -> bool {
        self.area() <= 500.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fire_compartment_max_area() {
        // 30m × 50m = 1500 sqm (1500超は違反)
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(30_000.0, 0.0),
            Point2D::new(30_000.0, 50_000.0),
            Point2D::new(0.0, 50_000.0),
        ];
        let fc = FireCompartment::new(
            "FA1",
            FireCompartmentKind::Area {
                max_area_sqm: 1500.0,
            },
            boundary,
        );
        assert!((fc.area() - 1500.0).abs() < 1e-6);
        assert!(fc.is_within_max_area());
    }

    #[test]
    fn test_smoke_zone_exceeds_limit() {
        // 30m × 20m = 600 sqm — 500超で違反
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(30_000.0, 0.0),
            Point2D::new(30_000.0, 20_000.0),
            Point2D::new(0.0, 20_000.0),
        ];
        let sz = SmokeZone::new("SA1", SmokeExhaustKind::Natural, boundary);
        assert!((sz.area() - 600.0).abs() < 1e-6);
        assert!(!sz.is_within_max_area());
    }
}
