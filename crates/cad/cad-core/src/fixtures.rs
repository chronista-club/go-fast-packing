//! 派生層 golden テスト用の「正典モデル」fixture (`test-support` feature)。
//!
//! 全派生 (cad-gltf / cad-dxf / 将来の exporter) が **この一つの [`Building`]** を
//! 共有して golden を取る。ここを変えれば全派生の golden が同時に動く —
//! 「一つの生きたモデルから決定論的に派生する」思想の最小 SSOT。
//!
//! # 決定論について
//! 構築中 `Uuid::now_v7()` で各要素に id が振られる (run 毎に変わる) が、
//! 派生出力 (.glb / .dxf) に id は焼かれない — 開口↔壁の内部参照にのみ使われる。
//! したがって **出力バイト列は run 間で不変**。この不変条件は各派生 crate の
//! 「独立に 2 回組んだ fixture が同一バイトを出す」テストで直接検証される。

use crate::{
    Building, Floor, GridAxis, Opening, OpeningKind, Point2D, Space, SpaceUseType, Wall, WallKind,
};

/// 6m × 4m 1 スパン・平屋の正典サンプル [`Building`]。
///
/// 代表的だが最小 — 全派生の主要コードパスを 1 モデルで通す:
/// - 通り芯 (X1/X2 × Y1/Y2) → DXF の GRID レイヤ
/// - 外周 4 壁 → glTF の壁 box メッシュ / DXF の壁ポリライン
/// - 南面ドア 1 → DXF の開口 (壁参照の解決経路)
/// - 内部空間 1 (和名) → glTF の床スラブ / DXF の室名テキスト
///   (和名 "リビング" で UTF-8 / Shift-JIS 両エンコード経路を通す)
pub fn sample_building() -> Building {
    let mut b = Building::new("GoldenSample");

    // 通り芯: 東西 6m (X1/X2), 南北 4m (Y1/Y2)
    b.grid.x_axes.push(GridAxis::new("X1", 0.0));
    b.grid.x_axes.push(GridAxis::new("X2", 6000.0));
    b.grid.y_axes.push(GridAxis::new("Y1", 0.0));
    b.grid.y_axes.push(GridAxis::new("Y2", 4000.0));

    let mut f = Floor::new("1F", 0.0, 2900.0);

    // 外周 4 壁 (外壁・厚 150mm)。反時計回りに一周。
    let south = Wall::new(
        "EW-S",
        Point2D::new(0.0, 0.0),
        Point2D::new(6000.0, 0.0),
        150.0,
        WallKind::Exterior,
    );
    let south_id = south.id; // 開口が参照する壁の id を捕捉
    f.walls.push(south);
    f.walls.push(Wall::new(
        "EW-E",
        Point2D::new(6000.0, 0.0),
        Point2D::new(6000.0, 4000.0),
        150.0,
        WallKind::Exterior,
    ));
    f.walls.push(Wall::new(
        "EW-N",
        Point2D::new(6000.0, 4000.0),
        Point2D::new(0.0, 4000.0),
        150.0,
        WallKind::Exterior,
    ));
    f.walls.push(Wall::new(
        "EW-W",
        Point2D::new(0.0, 4000.0),
        Point2D::new(0.0, 0.0),
        150.0,
        WallKind::Exterior,
    ));

    // 南面中央に片開きドア (W900 × H2000, FL からの位置 3000mm)
    f.openings.push(Opening::new_door(
        "D-1",
        south_id,
        3000.0,
        900.0,
        2000.0,
        OpeningKind::SingleDoor,
    ));

    // 内部空間 (リビング)。boundary は通り芯矩形。
    f.spaces.push(Space::new(
        "リビング",
        vec![
            Point2D::new(0.0, 0.0),
            Point2D::new(6000.0, 0.0),
            Point2D::new(6000.0, 4000.0),
            Point2D::new(0.0, 4000.0),
        ],
        SpaceUseType::LivingRoom,
    ));

    b.add_floor(f);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_building_has_expected_shape() {
        let b = sample_building();
        assert_eq!(b.floors.len(), 1);
        let f = &b.floors[0];
        assert_eq!(f.walls.len(), 4);
        assert_eq!(f.openings.len(), 1);
        assert_eq!(f.spaces.len(), 1);
        // 開口は実在する壁を参照している (DXF 開口描画の前提)
        let door = &f.openings[0];
        assert!(f.walls.iter().any(|w| w.id == door.wall_id));
    }
}
