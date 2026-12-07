//! 壁 (意-006: 外壁, 意-007: 間仕切壁)

use club_kdl::{KdlDeserialize, KdlSerialize};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::material::{Finish, WallMaterial};
use crate::units::Point2D;

/// 壁
///
/// KDL 表現: `wall symbol="EW-S" kind="exterior" thickness=200 { start...; end... }`
#[derive(Debug, Clone, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
#[kdl(name = "wall")]
pub struct Wall {
    #[kdl(skip)]
    pub id: Uuid,
    /// 符号（"W1", "EW1" 等）
    #[kdl(property)]
    pub symbol: String,
    /// 壁芯の始点 (mm) — KDL 出力では "point" ノードとして第1 child。Phase 2 で "start"/"end" wrapper 化予定
    #[kdl(child)]
    pub start: Point2D,
    /// 壁芯の終点 (mm)
    #[kdl(child)]
    pub end: Point2D,
    /// 壁厚 (mm)
    #[kdl(property)]
    pub thickness: f64,
    /// 壁高 (mm) — None の場合は階高に従う
    #[kdl(property)]
    pub height: Option<f64>,
    /// 壁の種別
    #[kdl(property)]
    pub kind: WallKind,
    /// 材料 (Phase 1 は KDL 側 skip、Phase 2 で直接 derive or wrapper 追加)
    #[kdl(skip)]
    pub material: WallMaterial,
    /// 仕上げ（内側）
    #[kdl(skip)]
    pub finish_interior: Option<Finish>,
    /// 仕上げ（外側）
    #[kdl(skip)]
    pub finish_exterior: Option<Finish>,
    /// 耐火時間 (分) — 防火区画を構成する壁の場合
    #[kdl(property(rename = "fire-resistance-minutes"))]
    pub fire_resistance_minutes: Option<u32>,
    /// この壁に属する開口部 ID
    #[kdl(skip)]
    pub opening_ids: Vec<Uuid>,
}

/// 壁の種別
///
/// KDL 表現: `"exterior"` / `"partition"` / `"party-wall"` / `"fire-partition"` / `"separation-wall"` / `"load-bearing"`
#[derive(Debug, Clone, Copy, Serialize, Deserialize, KdlDeserialize, KdlSerialize)]
pub enum WallKind {
    /// 外壁 (意-006)
    #[kdl(rename = "exterior")]
    Exterior,
    /// 間仕切壁 (意-007)
    #[kdl(rename = "partition")]
    Partition,
    /// 界壁 (令第114条第1項)
    #[kdl(rename = "party-wall")]
    PartyWall,
    /// 防火上主要な間仕切壁 (令第114条第2項)
    #[kdl(rename = "fire-partition")]
    FirePartition,
    /// 隔壁 (令第114条第3項)
    #[kdl(rename = "separation-wall")]
    SeparationWall,
    /// 耐力壁 (構造躯体)
    #[kdl(rename = "load-bearing")]
    LoadBearing,
}

impl WallKind {
    /// 外壁かどうか
    pub fn is_exterior(&self) -> bool {
        matches!(self, Self::Exterior)
    }

    /// 防火関連の壁かどうか
    pub fn is_fire_related(&self) -> bool {
        matches!(
            self,
            Self::PartyWall | Self::FirePartition | Self::SeparationWall
        )
    }

    /// 外部 API (glb material 名、JS UI ラベル等) 向けの安定文字列表現
    ///
    /// `Debug` ではなく **Display/as_str** を介することで、Rust 側リファクタ
    /// (enum バリアント名変更) に UI が影響されない契約。KDL の `#[kdl(rename)]`
    /// と同じ kebab-case を返す。
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Exterior => "exterior",
            Self::Partition => "partition",
            Self::PartyWall => "party-wall",
            Self::FirePartition => "fire-partition",
            Self::SeparationWall => "separation-wall",
            Self::LoadBearing => "load-bearing",
        }
    }
}

impl std::fmt::Display for WallKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Wall {
    pub fn new(
        symbol: impl Into<String>,
        start: Point2D,
        end: Point2D,
        thickness: f64,
        kind: WallKind,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            symbol: symbol.into(),
            start,
            end,
            thickness,
            height: None,
            kind,
            material: WallMaterial::LGS,
            finish_interior: None,
            finish_exterior: None,
            fire_resistance_minutes: None,
            opening_ids: Vec::new(),
        }
    }

    /// 壁芯の長さ (mm)
    pub fn length(&self) -> f64 {
        self.start.distance_to(&self.end)
    }

    /// 壁面積 (sqm) — 片面 (開口部は差し引かない)
    pub fn gross_area(&self, floor_height: f64) -> f64 {
        let h = self.height.unwrap_or(floor_height);
        self.length() * h / 1_000_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wall_length_and_area() {
        // 6m の外壁、階高 3m
        let wall = Wall::new(
            "EW1",
            Point2D::new(0.0, 0.0),
            Point2D::new(6_000.0, 0.0),
            150.0,
            WallKind::Exterior,
        );
        assert!((wall.length() - 6_000.0).abs() < 1e-6);
        // 6m × 3m = 18 sqm
        assert!((wall.gross_area(3_000.0) - 18.0).abs() < 1e-6);
        assert!(wall.kind.is_exterior());
    }
}
