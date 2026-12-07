//! 床・屋根・庇 (意-009)

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::StructuralMaterial;
use crate::units::{Point2D, polygon_area_sqm};

/// スラブ（床・屋根・庇・バルコニー等）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Slab {
    pub id: Uuid,
    /// 符号（"S1", "R1" 等）
    pub symbol: String,
    /// 種別
    pub kind: SlabKind,
    /// 輪郭（閉じたポリゴン、反時計回り） (mm)
    pub boundary: Vec<Point2D>,
    /// 厚さ (mm)
    pub thickness: f64,
    /// 上面の高さ (mm, FL基準)
    pub top_elevation: f64,
    /// 材料
    pub material: StructuralMaterial,
    /// 床の開口（階段吹抜け、EV昇降路等）
    pub openings: Vec<SlabOpening>,
}

/// スラブの種別
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum SlabKind {
    /// 床（意-009）
    Floor,
    /// 屋根（意-009）
    Roof,
    /// 軒（意-009）
    Eave,
    /// 庇（意-009）
    Canopy,
    /// バルコニー
    Balcony,
    /// ベランダ
    Veranda,
    /// パラペット
    Parapet,
    /// 吹きさらしの廊下
    OpenCorridor,
}

/// スラブの開口（床開口）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlabOpening {
    pub id: Uuid,
    /// 開口の用途（"階段", "EV", "DS", "吹抜け" 等）
    pub purpose: String,
    /// 開口の輪郭 (mm)
    pub boundary: Vec<Point2D>,
}

impl SlabOpening {
    pub fn new(purpose: impl Into<String>, boundary: Vec<Point2D>) -> Self {
        Self {
            id: Uuid::now_v7(),
            purpose: purpose.into(),
            boundary,
        }
    }

    /// 開口面積 (sqm)
    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }
}

impl Slab {
    pub fn new(
        symbol: impl Into<String>,
        kind: SlabKind,
        boundary: Vec<Point2D>,
        thickness: f64,
        material: StructuralMaterial,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            kind,
            boundary,
            thickness,
            top_elevation: 0.0,
            material,
            openings: Vec::new(),
        }
    }

    /// スラブの全面積 (sqm) — 開口部含む
    pub fn gross_area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }

    /// スラブの正味面積 (sqm) — 開口部を差し引いた
    pub fn net_area(&self) -> f64 {
        let total_openings: f64 = self.openings.iter().map(|o| o.area()).sum();
        (self.gross_area() - total_openings).max(0.0)
    }

    /// コンクリート体積 (m³) — 正味面積 × 厚さ
    pub fn concrete_volume_m3(&self) -> f64 {
        self.net_area() * (self.thickness / 1000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_slab_area() {
        // 10m × 10m のスラブ
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            Point2D::new(10_000.0, 10_000.0),
            Point2D::new(0.0, 10_000.0),
        ];
        let slab = Slab::new(
            "S1",
            SlabKind::Floor,
            boundary,
            150.0,
            StructuralMaterial::ReinforcedConcrete {
                concrete_grade: "Fc21N".into(),
                rebar_grade: "SD345".into(),
            },
        );
        assert!((slab.gross_area() - 100.0).abs() < 1e-6);
        // 厚さ 150mm → 体積 15m³
        assert!((slab.concrete_volume_m3() - 15.0).abs() < 1e-6);
    }

    #[test]
    fn test_slab_with_opening() {
        let boundary = vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            Point2D::new(10_000.0, 10_000.0),
            Point2D::new(0.0, 10_000.0),
        ];
        let mut slab = Slab::new(
            "S1",
            SlabKind::Floor,
            boundary,
            150.0,
            StructuralMaterial::ReinforcedConcrete {
                concrete_grade: "Fc21N".into(),
                rebar_grade: "SD345".into(),
            },
        );

        // 2m × 2m の階段開口
        let stair_opening = vec![
            Point2D::new(1_000.0, 1_000.0),
            Point2D::new(3_000.0, 1_000.0),
            Point2D::new(3_000.0, 3_000.0),
            Point2D::new(1_000.0, 3_000.0),
        ];
        slab.openings.push(SlabOpening::new("階段", stair_opening));

        // 正味面積: 100 - 4 = 96 sqm
        assert!((slab.net_area() - 96.0).abs() < 1e-6);
    }
}
