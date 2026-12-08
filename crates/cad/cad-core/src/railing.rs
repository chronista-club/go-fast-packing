use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::units::Point2D;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Railing {
    pub id: Uuid,
    pub symbol: String,
    pub points: Vec<Point2D>,
    pub height: f64,
    pub kind: RailingKind,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum RailingKind {
    Handrail,
    Fence,
    WireNet,
}

impl Railing {
    pub fn new(
        symbol: impl Into<String>,
        points: Vec<Point2D>,
        height: f64,
        kind: RailingKind,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            points,
            height,
            kind,
        }
    }

    pub fn total_length(&self) -> f64 {
        if self.points.len() < 2 {
            return 0.0;
        }
        self.points
            .windows(2)
            .map(|w| w[0].distance_to(&w[1]))
            .sum()
    }

    pub fn is_code_compliant(&self) -> bool {
        self.height >= 1100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_railing_compliance() {
        let pts = vec![Point2D::new(0.0, 0.0), Point2D::new(5_000.0, 0.0)];
        let railing = Railing::new("R1", pts, 1100.0, RailingKind::Handrail);
        assert!(railing.is_code_compliant());
        assert!((railing.total_length() - 5_000.0).abs() < 1e-6);

        let low = Railing::new(
            "R2",
            vec![Point2D::new(0.0, 0.0), Point2D::new(1_000.0, 0.0)],
            900.0,
            RailingKind::Handrail,
        );
        assert!(!low.is_code_compliant());
    }
}
