use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{Finish, InteriorFireResistance};
use crate::units::{Point2D, polygon_area_sqm};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ceiling {
    pub id: Uuid,
    pub symbol: String,
    pub boundary: Vec<Point2D>,
    pub height: f64,
    pub finish: Finish,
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

    pub fn area(&self) -> f64 {
        polygon_area_sqm(&self.boundary)
    }
}
