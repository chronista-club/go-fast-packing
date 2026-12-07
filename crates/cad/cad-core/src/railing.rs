//! 手すり壁・さく・金網 (意-019)

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::units::Point2D;

/// 手すり壁・さく・金網
///
/// 令第126条第1項に規定される、屋上広場・バルコニー等の転落防止設備。
/// 床面から上端までの高さ 1.1m 以上が必須。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Railing {
    pub id: Uuid,
    /// 符号
    pub symbol: String,
    /// 位置（線分として、折れ線対応） (mm)
    pub points: Vec<Point2D>,
    /// 高さ (mm, 床面から上端まで) — 1100mm 以上が法規準拠
    pub height: f64,
    /// 種別
    pub kind: RailingKind,
}

/// 手すり等の種別
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum RailingKind {
    /// 手すり壁
    Handrail,
    /// さく
    Fence,
    /// 金網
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

    /// 手すりの総延長 (mm)
    pub fn total_length(&self) -> f64 {
        if self.points.len() < 2 {
            return 0.0;
        }
        self.points
            .windows(2)
            .map(|w| w[0].distance_to(&w[1]))
            .sum()
    }

    /// 法規準拠チェック（高さ 1.1m 以上）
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
