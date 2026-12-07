//! 柱 (意-008)

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::StructuralMaterial;
use crate::units::Point2D;

/// 柱
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Column {
    pub id: Uuid,
    /// 符号（"C1", "C2" 等）
    pub symbol: String,
    /// 柱芯の位置（通り芯交点が理想） (mm)
    pub position: Point2D,
    /// 断面形状
    pub section: ColumnSection,
    /// 材料種別
    pub material: StructuralMaterial,
    /// 柱高 (mm) — None の場合は階高に従う
    pub height: Option<f64>,
}

/// 柱の断面形状
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "shape")]
pub enum ColumnSection {
    /// 矩形断面（RC等）
    Rectangular { width: f64, depth: f64 },
    /// 円形断面（円柱）
    Circular { diameter: f64 },
    /// H形鋼
    HSection {
        /// せい (mm)
        h: f64,
        /// 幅 (mm)
        b: f64,
        /// ウェブ厚 (mm)
        tw: f64,
        /// フランジ厚 (mm)
        tf: f64,
    },
    /// 角形鋼管（BOX）
    BoxSection {
        /// 幅 (mm)
        b: f64,
        /// せい (mm)
        d: f64,
        /// 板厚 (mm)
        t: f64,
    },
    /// 円形鋼管
    CircularTube {
        /// 外径 (mm)
        diameter: f64,
        /// 肉厚 (mm)
        t: f64,
    },
    /// その他
    Other(String),
}

impl ColumnSection {
    /// 断面積 (mm²) — 概算（中空は内側を差し引き）
    pub fn cross_section_area(&self) -> f64 {
        match self {
            Self::Rectangular { width, depth } => width * depth,
            Self::Circular { diameter } => std::f64::consts::PI * (diameter / 2.0).powi(2),
            Self::HSection { h, b, tw, tf } => 2.0 * b * tf + (h - 2.0 * tf) * tw,
            Self::BoxSection { b, d, t } => b * d - (b - 2.0 * t) * (d - 2.0 * t),
            Self::CircularTube { diameter, t } => {
                let r_outer = diameter / 2.0;
                let r_inner = r_outer - t;
                std::f64::consts::PI * (r_outer.powi(2) - r_inner.powi(2))
            }
            Self::Other(_) => 0.0,
        }
    }
}

impl Column {
    pub fn new(
        symbol: impl Into<String>,
        position: Point2D,
        section: ColumnSection,
        material: StructuralMaterial,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            position,
            section,
            material,
            height: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rectangular_area() {
        let s = ColumnSection::Rectangular {
            width: 500.0,
            depth: 500.0,
        };
        assert!((s.cross_section_area() - 250_000.0).abs() < 1e-6);
    }

    #[test]
    fn test_h_section_area() {
        // H-400×200×8×13
        let s = ColumnSection::HSection {
            h: 400.0,
            b: 200.0,
            tw: 8.0,
            tf: 13.0,
        };
        // フランジ: 2 × 200 × 13 = 5200
        // ウェブ: (400 - 26) × 8 = 2992
        // 合計: 8192
        assert!((s.cross_section_area() - 8192.0).abs() < 1e-6);
    }
}
