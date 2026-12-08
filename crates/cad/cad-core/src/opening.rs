use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{ClosureMode, FireRatingKind};

#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "opening")]
pub struct Opening {
    #[kdl(skip)]
    pub id: Uuid,
    #[kdl(property)]
    pub symbol: String,
    #[kdl(skip)]
    pub wall_id: Uuid,
    #[kdl(property(rename = "wall-ref"))]
    pub wall_ref: String,
    #[kdl(property)]
    pub position: f64,
    #[kdl(property)]
    pub width: f64,
    #[kdl(property)]
    pub height: f64,
    #[kdl(property(rename = "sill-height"))]
    pub sill_height: f64,
    #[kdl(property)]
    pub kind: OpeningKind,
    #[kdl(skip)]
    pub spec: Option<String>,
    #[kdl(skip)]
    pub fire_rating: Option<FireRating>,
    #[kdl(skip)]
    pub emergency_entrance: Option<EmergencyEntranceKind>,
    #[kdl(skip)]
    pub effective_ratio: EffectiveRatio,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
pub enum OpeningKind {
    #[kdl(rename = "single-door")]
    SingleDoor,
    #[kdl(rename = "double-door")]
    DoubleDoor,
    #[kdl(rename = "parent-child-door")]
    ParentChildDoor,
    #[kdl(rename = "sliding-door")]
    SlidingDoor,
    #[kdl(rename = "sliding-door-double")]
    SlidingDoorDouble,
    #[kdl(rename = "folding-door")]
    FoldingDoor,
    #[kdl(rename = "automatic-door")]
    AutomaticDoor,
    #[kdl(rename = "fixed-window")]
    #[default]
    FixedWindow,
    #[kdl(rename = "sliding-window")]
    SlidingWindow,
    #[kdl(rename = "hung-window")]
    HungWindow,
    #[kdl(rename = "casement-window")]
    CasementWindow,
    #[kdl(rename = "awning-window")]
    AwningWindow,
    #[kdl(rename = "jalousie")]
    Jalousie,
    #[kdl(rename = "skylight")]
    Skylight,
    #[kdl(rename = "fire-shutter")]
    FireShutter,
    #[kdl(rename = "light-shutter")]
    LightShutter,
    #[kdl(rename = "unknown")]
    Unknown,
}

impl OpeningKind {
    pub fn is_door(&self) -> bool {
        matches!(
            self,
            Self::SingleDoor
                | Self::DoubleDoor
                | Self::ParentChildDoor
                | Self::SlidingDoor
                | Self::SlidingDoorDouble
                | Self::FoldingDoor
                | Self::AutomaticDoor
        )
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SingleDoor => "single-door",
            Self::DoubleDoor => "double-door",
            Self::ParentChildDoor => "parent-child-door",
            Self::SlidingDoor => "sliding-door",
            Self::SlidingDoorDouble => "sliding-door-double",
            Self::FoldingDoor => "folding-door",
            Self::AutomaticDoor => "automatic-door",
            Self::FixedWindow => "fixed-window",
            Self::SlidingWindow => "sliding-window",
            Self::HungWindow => "hung-window",
            Self::CasementWindow => "casement-window",
            Self::AwningWindow => "awning-window",
            Self::Jalousie => "jalousie",
            Self::Skylight => "skylight",
            Self::FireShutter => "fire-shutter",
            Self::LightShutter => "light-shutter",
            Self::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for OpeningKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FireRating {
    pub kind: FireRatingKind,
    pub closure: ClosureMode,
    /// 遮煙性能（令第112条第19項第2号）
    pub smoke_seal: bool,
    pub heat_shield: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum EmergencyEntranceKind {
    /// 非常用進入口（▼赤色正三角形）— 令第126条の6本文
    Primary,
    /// 代替進入口（△白抜き）— 令第126条の6第2号
    Alternate,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EffectiveRatio {
    pub daylight: Option<f64>,
    pub ventilation: Option<f64>,
    pub smoke_exhaust: Option<f64>,
}

impl Opening {
    pub fn new_door(
        symbol: impl Into<String>,
        wall_id: Uuid,
        position: f64,
        width: f64,
        height: f64,
        kind: OpeningKind,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            wall_id,
            wall_ref: String::new(),
            position,
            width,
            height,
            sill_height: 0.0,
            kind,
            spec: None,
            fire_rating: None,
            emergency_entrance: None,
            effective_ratio: EffectiveRatio::default(),
        }
    }

    pub fn new_window(
        symbol: impl Into<String>,
        wall_id: Uuid,
        position: f64,
        width: f64,
        height: f64,
        sill_height: f64,
        kind: OpeningKind,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            wall_id,
            wall_ref: String::new(),
            position,
            width,
            height,
            sill_height,
            kind,
            spec: None,
            fire_rating: None,
            emergency_entrance: None,
            effective_ratio: EffectiveRatio::default(),
        }
    }

    pub fn area(&self) -> f64 {
        (self.width * self.height) / 1_000_000.0
    }

    pub fn daylight_effective_area(&self) -> f64 {
        self.area() * self.effective_ratio.daylight.unwrap_or(0.0)
    }

    pub fn ventilation_effective_area(&self) -> f64 {
        self.area() * self.effective_ratio.ventilation.unwrap_or(0.0)
    }

    pub fn smoke_exhaust_effective_area(&self) -> f64 {
        self.area() * self.effective_ratio.smoke_exhaust.unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_door_area() {
        let wall_id = Uuid::now_v7();
        let door = Opening::new_door(
            "D1",
            wall_id,
            1_000.0,
            900.0,
            2_000.0,
            OpeningKind::SingleDoor,
        );
        assert!((door.area() - 1.8).abs() < 1e-6);
        assert!(door.kind.is_door());
    }

    #[test]
    fn test_effective_areas() {
        let wall_id = Uuid::now_v7();
        let mut window = Opening::new_window(
            "W1",
            wall_id,
            500.0,
            1_800.0,
            1_200.0,
            800.0,
            OpeningKind::SlidingWindow,
        );
        window.effective_ratio.daylight = Some(1.0);
        window.effective_ratio.ventilation = Some(0.5);

        assert!((window.area() - 2.16).abs() < 1e-6);
        assert!((window.daylight_effective_area() - 2.16).abs() < 1e-6);
        assert!((window.ventilation_effective_area() - 1.08).abs() < 1e-6);
    }
}
