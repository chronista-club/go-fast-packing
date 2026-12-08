use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{FireCompartmentKind, SmokeExhaustKind};
use crate::units::{Point2D, polygon_area_sqm};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FireCompartment {
    pub id: Uuid,
    pub symbol: String,
    pub kind: FireCompartmentKind,
    pub boundary: Vec<Point2D>,
    pub wall_ids: Vec<Uuid>,
    pub slab_ids: Vec<Uuid>,
    pub column_ids: Vec<Uuid>,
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

    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }

    pub fn is_within_max_area(&self) -> bool {
        match &self.kind {
            FireCompartmentKind::Area { max_area_sqm } => self.area() <= *max_area_sqm,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmokeZone {
    pub id: Uuid,
    pub symbol: String,
    pub boundary: Vec<Point2D>,
    pub exhaust_kind: SmokeExhaustKind,
    pub wall_ids: Vec<Uuid>,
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
