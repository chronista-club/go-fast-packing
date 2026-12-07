//! 開口部 (意-011: 開口部, 意-017: 防火設備, 意-018: 非常用進入口)

use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{ClosureMode, FireRatingKind};

/// 開口部
///
/// KDL 表現: `opening wall-ref="W1" position=1000 width=900 height=2000 kind="single-door"`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "opening")]
pub struct Opening {
    #[kdl(skip)]
    pub id: Uuid,
    /// 符号（"D1", "W1" 等）
    #[kdl(property)]
    pub symbol: String,
    /// 所属する壁の ID — Rust 内部表現
    #[kdl(skip)]
    pub wall_id: Uuid,
    /// 所属壁の symbol — KDL 側参照キー (wall-ref="W1")
    #[kdl(property(rename = "wall-ref"))]
    pub wall_ref: String,
    /// 壁上の位置 — 壁の始点からの距離 (mm)
    #[kdl(property)]
    pub position: f64,
    /// 開口幅 (mm)
    #[kdl(property)]
    pub width: f64,
    /// 開口高 (mm)
    #[kdl(property)]
    pub height: f64,
    /// 窓台高 / 床からの高さ (mm)
    #[kdl(property(rename = "sill-height"))]
    pub sill_height: f64,
    /// 種別（開閉方法）
    #[kdl(property)]
    pub kind: OpeningKind,
    /// 仕様・型番
    #[kdl(skip)]
    pub spec: Option<String>,
    /// 防火設備の属性 (意-017) — Phase 2
    #[kdl(skip)]
    pub fire_rating: Option<FireRating>,
    /// 非常用進入口 (意-018) — Phase 2
    #[kdl(skip)]
    pub emergency_entrance: Option<EmergencyEntranceKind>,
    /// 採光・換気・排煙の有効面積率 — Phase 2
    #[kdl(skip)]
    pub effective_ratio: EffectiveRatio,
}

/// 開口部の種別（開閉方法）
///
/// KDL 表現: `"single-door"` / `"double-door"` / `"sliding-window"` 等
#[derive(Debug, Clone, Default, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
pub enum OpeningKind {
    // ドア系
    /// 片開きドア
    #[kdl(rename = "single-door")]
    SingleDoor,
    /// 両開きドア
    #[kdl(rename = "double-door")]
    DoubleDoor,
    /// 親子ドア
    #[kdl(rename = "parent-child-door")]
    ParentChildDoor,
    /// 引戸（片引き）
    #[kdl(rename = "sliding-door")]
    SlidingDoor,
    /// 引違いドア
    #[kdl(rename = "sliding-door-double")]
    SlidingDoorDouble,
    /// 折れ戸
    #[kdl(rename = "folding-door")]
    FoldingDoor,
    /// 自動ドア
    #[kdl(rename = "automatic-door")]
    AutomaticDoor,
    // 窓系
    /// FIX 窓
    #[kdl(rename = "fixed-window")]
    #[default]
    FixedWindow,
    /// 引違い窓
    #[kdl(rename = "sliding-window")]
    SlidingWindow,
    /// 上げ下げ窓
    #[kdl(rename = "hung-window")]
    HungWindow,
    /// 開き窓（内/外開き）
    #[kdl(rename = "casement-window")]
    CasementWindow,
    /// 突き出し窓
    #[kdl(rename = "awning-window")]
    AwningWindow,
    /// ジャロジー
    #[kdl(rename = "jalousie")]
    Jalousie,
    /// 天窓
    #[kdl(rename = "skylight")]
    Skylight,
    // シャッター等
    /// 防火シャッター
    #[kdl(rename = "fire-shutter")]
    FireShutter,
    /// 軽量シャッター
    #[kdl(rename = "light-shutter")]
    LightShutter,
    /// 不明
    #[kdl(rename = "unknown")]
    Unknown,
}

impl OpeningKind {
    /// ドア系かどうか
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

    /// 窓系かどうか
    pub fn is_window(&self) -> bool {
        matches!(
            self,
            Self::FixedWindow
                | Self::SlidingWindow
                | Self::HungWindow
                | Self::CasementWindow
                | Self::AwningWindow
                | Self::Jalousie
                | Self::Skylight
        )
    }

    /// 外部 API 向けの安定文字列表現 (KDL rename と一致)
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

/// 防火設備の属性 (意-017)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FireRating {
    /// 種別
    pub kind: FireRatingKind,
    /// 閉鎖方式
    pub closure: ClosureMode,
    /// 遮煙性能（令第112条第19項第2号）
    pub smoke_seal: bool,
    /// 遮熱性能
    pub heat_shield: bool,
}

/// 非常用進入口の種別 (意-018)
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum EmergencyEntranceKind {
    /// 非常用進入口（▼赤色正三角形）— 令第126条の6本文
    Primary,
    /// 代替進入口（△白抜き）— 令第126条の6第2号
    Alternate,
}

/// 採光・換気・排煙の有効面積率
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EffectiveRatio {
    /// 採光有効面積率 (0.0〜1.0)
    pub daylight: Option<f64>,
    /// 換気有効面積率
    pub ventilation: Option<f64>,
    /// 排煙有効面積率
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

    /// 開口部の面積 (sqm)
    pub fn area(&self) -> f64 {
        (self.width * self.height) / 1_000_000.0
    }

    /// 採光有効面積 (sqm)
    pub fn daylight_effective_area(&self) -> f64 {
        self.area() * self.effective_ratio.daylight.unwrap_or(0.0)
    }

    /// 換気有効面積 (sqm)
    pub fn ventilation_effective_area(&self) -> f64 {
        self.area() * self.effective_ratio.ventilation.unwrap_or(0.0)
    }

    /// 排煙有効面積 (sqm)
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
        // 0.9m × 2.0m = 1.8 sqm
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
        window.effective_ratio.daylight = Some(1.0); // 100%有効
        window.effective_ratio.ventilation = Some(0.5); // 50%有効

        // 1.8 × 1.2 = 2.16 sqm
        assert!((window.area() - 2.16).abs() < 1e-6);
        assert!((window.daylight_effective_area() - 2.16).abs() < 1e-6);
        assert!((window.ventilation_effective_area() - 1.08).abs() < 1e-6);
    }
}
