//! Building → Mesh 列生成 (DRY のハブ)
//!
//! この層が、glb 出力 (`glb.rs`) と Wasm 公開 (`wasm.rs`, Phase 1-2) の**共通**
//! mesh データ生成ロジック。JS 側で Mesh を再実装する代わりに Wasm 経由でこの
//! 関数を呼び、Three.js に流し込む設計。

use cad_core::{Building, SpaceUseType, WallKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MM_TO_M: f64 = 0.001;

/// 1 本のメッシュ (壁 or 空間) + セマンティック情報
///
/// 三角形メッシュのジオメトリ + どの建築要素 (Wall/Space) に由来するか
/// + 表示色。JS 側のクリック UI はこの情報で室名・用途・面積などを表示できる。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mesh {
    /// ノード名 (e.g. "Wall_EW-S", "Space_Cm売場")
    pub name: String,
    /// 由来要素
    pub kind: MeshKind,
    /// 頂点座標 (X_gltf, Y_gltf 高さ, Z_gltf) を flat に並べた配列 (長さ = 3 × 頂点数)
    pub positions: Vec<f32>,
    /// 三角形インデックス (長さ = 3 × 三角形数)
    pub indices: Vec<u32>,
    /// PBR baseColorFactor [r, g, b, a]
    pub color: [f32; 4],
}

/// メッシュの由来 — JS 側の詳細パネルで使う
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum MeshKind {
    Wall {
        wall_id: Uuid,
        symbol: String,
        wall_kind: String,
        /// 壁長 (m)
        length: f64,
        /// 壁厚 (m)
        thickness: f64,
        is_exterior: bool,
    },
    Space {
        space_id: Uuid,
        use_type: String,
        is_habitable: bool,
        /// 面積 (m²)
        area: f64,
    },
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct MeshStats {
    pub wall_meshes: usize,
    pub space_meshes: usize,
    pub vertices: usize,
    pub indices: usize,
}

impl MeshStats {
    pub fn from_meshes(meshes: &[Mesh]) -> Self {
        let mut s = Self::default();
        for m in meshes {
            s.vertices += m.positions.len() / 3;
            s.indices += m.indices.len();
            match &m.kind {
                MeshKind::Wall { .. } => s.wall_meshes += 1,
                MeshKind::Space { .. } => s.space_meshes += 1,
            }
        }
        s
    }
}

/// Building から描画用 Mesh 列を生成する (DRY の核)
///
/// glb 出力・Wasm・Three.js いずれの経路でもこの関数 1 本が真実源。
/// ここに仕様変更を入れれば全派生物に伝播する。
pub fn build_meshes(bldg: &Building) -> Vec<Mesh> {
    let mut out = Vec::new();

    for floor in &bldg.floors {
        let floor_base_m = floor.level * MM_TO_M;

        for wall in &floor.walls {
            let wall_h = wall.height.unwrap_or(floor.height) * MM_TO_M;
            let (positions, indices) = wall_box(
                wall.start.x * MM_TO_M,
                wall.start.y * MM_TO_M,
                wall.end.x * MM_TO_M,
                wall.end.y * MM_TO_M,
                wall.thickness * MM_TO_M,
                floor_base_m,
                wall_h,
            );
            if positions.is_empty() {
                continue;
            }
            let length =
                ((wall.end.x - wall.start.x).powi(2) + (wall.end.y - wall.start.y).powi(2)).sqrt()
                    * MM_TO_M;
            out.push(Mesh {
                name: format!("Wall_{}", wall.symbol),
                kind: MeshKind::Wall {
                    wall_id: wall.id,
                    symbol: wall.symbol.clone(),
                    // M-4: 安定文字列契約 (`Debug` ではなく `Display`/`as_str` 経由)
                    // → enum バリアント名変更や #[kdl(rename)] 変更が JS 側に波及しない
                    wall_kind: wall.kind.to_string(),
                    length,
                    thickness: wall.thickness * MM_TO_M,
                    is_exterior: wall.kind.is_exterior(),
                },
                positions,
                indices,
                color: wall_color(&wall.kind),
            });
        }

        for space in &floor.spaces {
            if matches!(space.use_type, SpaceUseType::Void) {
                continue;
            }
            let boundary: Vec<(f64, f64)> = space
                .boundary
                .iter()
                .map(|p| (p.x * MM_TO_M, p.y * MM_TO_M))
                .collect();
            let slab_h = 0.2;
            let (positions, indices) = slab_from_polygon(&boundary, floor_base_m - slab_h, slab_h);
            if positions.is_empty() {
                continue;
            }
            out.push(Mesh {
                name: format!("Space_{}", space.name),
                kind: MeshKind::Space {
                    space_id: space.id,
                    use_type: space_use_label(&space.use_type),
                    is_habitable: space.is_habitable,
                    area: space.area(),
                },
                positions,
                indices,
                color: space_color(&space.use_type),
            });
        }
    }
    out
}

// -------- 色 --------

fn wall_color(kind: &WallKind) -> [f32; 4] {
    match kind {
        WallKind::Exterior => [0.55, 0.55, 0.60, 1.0],
        WallKind::Partition | WallKind::PartyWall => [0.80, 0.80, 0.82, 1.0],
        WallKind::FirePartition | WallKind::SeparationWall => [0.90, 0.55, 0.45, 1.0],
        WallKind::LoadBearing => [0.70, 0.45, 0.40, 1.0],
    }
}

fn space_color(use_type: &SpaceUseType) -> [f32; 4] {
    match use_type {
        SpaceUseType::SalesFloor => [0.45, 0.70, 0.90, 0.85],
        SpaceUseType::Backyard | SpaceUseType::Warehouse => [0.70, 0.85, 0.45, 0.85],
        SpaceUseType::LivingRoom | SpaceUseType::Dining | SpaceUseType::Kitchen => {
            [0.95, 0.80, 0.55, 0.85]
        }
        SpaceUseType::Bedroom | SpaceUseType::ChildrenRoom => [0.75, 0.85, 0.95, 0.85],
        SpaceUseType::Bathroom | SpaceUseType::Washroom | SpaceUseType::Toilet => {
            [0.75, 0.90, 0.95, 0.85]
        }
        SpaceUseType::Office | SpaceUseType::MeetingRoom => [0.85, 0.80, 0.90, 0.85],
        SpaceUseType::Hallway | SpaceUseType::EntranceHall | SpaceUseType::Entrance => {
            [0.90, 0.90, 0.82, 0.70]
        }
        _ => [0.85, 0.85, 0.85, 0.70],
    }
}

fn space_use_label(use_type: &SpaceUseType) -> String {
    // M-4: 安定文字列契約 (`Debug` ではなく `Display`/`as_str` 経由)
    use_type.to_string()
}

// -------- ジオメトリ --------

/// 壁芯 (x1,y1) → (x2,y2) に厚み thickness、高さ height の直方体を生成
/// glTF は Y-up。cad-core の XY を glTF の XZ に、床高さを Y に割当
pub(crate) fn wall_box(
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    thickness: f64,
    base_y: f64,
    height: f64,
) -> (Vec<f32>, Vec<u32>) {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return (vec![], vec![]);
    }
    let nx = -dy / len;
    let ny = dx / len;
    let hx = nx * thickness * 0.5;
    let hy = ny * thickness * 0.5;

    let pts = [
        (x1 + hx, base_y, y1 + hy),
        (x1 - hx, base_y, y1 - hy),
        (x2 - hx, base_y, y2 - hy),
        (x2 + hx, base_y, y2 + hy),
        (x1 + hx, base_y + height, y1 + hy),
        (x1 - hx, base_y + height, y1 - hy),
        (x2 - hx, base_y + height, y2 - hy),
        (x2 + hx, base_y + height, y2 + hy),
    ];
    let mut verts = Vec::with_capacity(24);
    for (x, y, z) in &pts {
        verts.push(*x as f32);
        verts.push(*y as f32);
        verts.push(*z as f32);
    }

    let idx: Vec<u32> = vec![
        0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 3, 7, 0, 7, 4, 1, 5, 6, 1, 6, 2, 0, 4, 5, 0, 5, 1,
        2, 6, 7, 2, 7, 3,
    ];
    (verts, idx)
}

/// ポリゴン boundary から薄いスラブ (厚み slab_h) を Fan triangulate で生成
pub(crate) fn slab_from_polygon(
    boundary: &[(f64, f64)],
    base_y: f64,
    slab_h: f64,
) -> (Vec<f32>, Vec<u32>) {
    let n = boundary.len();
    if n < 3 {
        return (vec![], vec![]);
    }
    let mut verts = Vec::with_capacity(n * 6);
    for (x, z) in boundary {
        verts.push(*x as f32);
        verts.push(base_y as f32);
        verts.push(*z as f32);
    }
    for (x, z) in boundary {
        verts.push(*x as f32);
        verts.push((base_y + slab_h) as f32);
        verts.push(*z as f32);
    }

    let mut idx: Vec<u32> = Vec::new();
    for i in 1..(n - 1) {
        idx.push(n as u32);
        idx.push((n + i) as u32);
        idx.push((n + i + 1) as u32);
    }
    for i in 1..(n - 1) {
        idx.push(0);
        idx.push((i + 1) as u32);
        idx.push(i as u32);
    }
    for i in 0..n {
        let ni = (i + 1) % n;
        let a = i as u32;
        let b = ni as u32;
        let c = (ni + n) as u32;
        let d = (i + n) as u32;
        idx.push(a);
        idx.push(c);
        idx.push(d);
        idx.push(a);
        idx.push(b);
        idx.push(c);
    }
    (verts, idx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::Building;

    #[test]
    fn wall_box_generates_24_floats_and_36_indices() {
        let (v, i) = wall_box(0.0, 0.0, 10.0, 0.0, 0.2, 0.0, 3.0);
        assert_eq!(v.len(), 24);
        assert_eq!(i.len(), 36);
    }

    #[test]
    fn slab_rectangle_has_2n_vertices() {
        let poly = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (0.0, 5.0)];
        let (v, i) = slab_from_polygon(&poly, 0.0, 0.2);
        assert_eq!(v.len(), 24);
        assert!(!i.is_empty());
    }

    #[test]
    fn build_meshes_empty_building_yields_empty_vec() {
        let b = Building::new("test");
        let meshes = build_meshes(&b);
        assert!(meshes.is_empty());
    }

    #[test]
    fn mesh_stats_accumulates_correctly() {
        let meshes = vec![
            Mesh {
                name: "w1".into(),
                kind: MeshKind::Wall {
                    wall_id: Uuid::nil(),
                    symbol: "W1".into(),
                    wall_kind: "Exterior".into(),
                    length: 5.0,
                    thickness: 0.2,
                    is_exterior: true,
                },
                positions: vec![0.0; 24],
                indices: vec![0; 36],
                color: [1.0; 4],
            },
            Mesh {
                name: "s1".into(),
                kind: MeshKind::Space {
                    space_id: Uuid::nil(),
                    use_type: "SalesFloor".into(),
                    is_habitable: true,
                    area: 100.0,
                },
                positions: vec![0.0; 24],
                indices: vec![0; 18],
                color: [1.0; 4],
            },
        ];
        let s = MeshStats::from_meshes(&meshes);
        assert_eq!(s.wall_meshes, 1);
        assert_eq!(s.space_meshes, 1);
        assert_eq!(s.vertices, 16); // 24+24 / 3 = 16
        assert_eq!(s.indices, 54);
    }
}
