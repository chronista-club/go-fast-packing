//! 天井 (意-010)

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{Finish, InteriorFireResistance};
use crate::units::{Point2D, polygon_area_sqm};

/// 天井
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ceiling {
    pub id: Uuid,
    /// 符号（"CL1" 等）
    pub symbol: String,
    /// 輪郭（閉じたポリゴン） (mm)
    pub boundary: Vec<Point2D>,
    /// 天井高 (mm, FL基準)
    pub height: f64,
    /// 仕上げ
    pub finish: Finish,
    /// 内装制限区分
    pub fire_resistance: InteriorFireResistance,
}

impl Ceiling {
    pub fn new(symbol: impl Into<String>, boundary: Vec<Point2D>, height: f64) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            boundary,
            height,
            finish: Finish::default(),
            fire_resistance: InteriorFireResistance::None,
        }
    }

    /// 天井面積 (sqm)
    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }
}
