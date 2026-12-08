use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::StructuralMaterial;
use crate::units::Point2D;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Column {
    pub id: Uuid,
    pub symbol: String,
    pub position: Point2D,
    pub section: ColumnSection,
    pub material: StructuralMaterial,
    pub height: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "shape")]
pub enum ColumnSection {
    Rectangular { width: f64, depth: f64 },
    Circular { diameter: f64 },
    HSection { h: f64, b: f64, tw: f64, tf: f64 },
    BoxSection { b: f64, d: f64, t: f64 },
    CircularTube { diameter: f64, t: f64 },
    Other(String),
}

impl ColumnSection {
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
        let s = ColumnSection::HSection {
            h: 400.0,
            b: 200.0,
            tw: 8.0,
            tf: 13.0,
        };
        assert!((s.cross_section_area() - 8192.0).abs() < 1e-6);
    }
}
