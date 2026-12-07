//! cad-core Building → バイナリ STL（3Dプリンタ/製作出力 v0）
//!
//! `mesh::build_meshes` が作る `Mesh` 列（`glb.rs` と同じ SSOT）を **バイナリ STL**
//! へ変換する。glTF 出力の兄弟 serializer で、source（Building / 将来の USD）から
//! 疎結合 — `&[Mesh]` だけに依存する。
//!
//! ## 座標・尺度
//! - `Mesh` は glTF 準拠で **Y-up・メートル**（`build_meshes` が cad-core mm を 1/1000）。
//!   STL は慣習上 **Z-up**（高さ = z）なので `(x, y, z)_gltf → (x, z, y)_stl` と y↔z を
//!   入替える。反射で反転する巻き順を戻すため、三角形の頂点順も反転する（全三角形へ
//!   同一変換なので巻き順のグローバルな一貫性は保たれ、スライサが中実を正しく判定できる）。
//! - `scale`: 全頂点に掛ける係数。縮尺 1:`ratio` の模型を **mm** で出すには
//!   [`scale_for_ratio`]（= 1000/ratio、例 1:200 → 5.0）を渡す。

use super::mesh::Mesh;

/// ヘッダ(80) + 三角形数(u32, 4)
const HEADER_BYTES: usize = 84;
/// バイナリ STL の 1 三角形あたりのバイト数（面法線12 + 頂点36 + 属性2）
const TRIANGLE_BYTES: usize = 50;

/// 縮尺 1:`ratio` の模型を **mm** で出すための座標スケール係数を返す（= 1000/ratio）。
///
/// `Mesh` はメートル。mm へ = ×1000、縮尺 = ÷ratio。例: 1:200 → 5.0。
pub fn scale_for_ratio(ratio: f32) -> f32 {
    1000.0 / ratio
}

/// `Mesh` 列をバイナリ STL のバイト列へ変換する（全メッシュを 1 ソリッド集合として結合）。
///
/// 面法線は頂点ジオメトリから算出（保存済み法線に依存しない）。退化三角形は法線
/// (0,0,0) とし、スライサが巻き順から再計算する（STL 規約）。
pub fn meshes_to_stl_binary(meshes: &[Mesh], scale: f32) -> Vec<u8> {
    let tri_count: usize = meshes.iter().map(|m| m.indices.len() / 3).sum();
    let mut buf = Vec::with_capacity(HEADER_BYTES + tri_count * TRIANGLE_BYTES);

    // 80 バイトヘッダ（ASCII ラベルを 0 埋め）。先頭が "solid" だと ASCII STL と
    // 誤認されうるので、バイナリと分かる文言で始める。
    let mut header = [0u8; 80];
    let label = b"GFP binary STL (fabrication export)";
    header[..label.len()].copy_from_slice(label);
    buf.extend_from_slice(&header);

    // 三角形数（u32 LE）
    buf.extend_from_slice(&(tri_count as u32).to_le_bytes());

    for mesh in meshes {
        for tri in mesh.indices.as_chunks::<3>().0 {
            // Y-up(gltf) → Z-up(stl) 入替え + 反射補正で v1/v2 を反転
            let a = to_stl(mesh, tri[0], scale);
            let b = to_stl(mesh, tri[2], scale);
            let c = to_stl(mesh, tri[1], scale);

            push3(&mut buf, facet_normal(a, b, c));
            push3(&mut buf, a);
            push3(&mut buf, b);
            push3(&mut buf, c);
            buf.extend_from_slice(&0u16.to_le_bytes()); // 属性バイト数 = 0
        }
    }

    buf
}

/// Building を STL バイトへ変換する（glTF の [`super::export_building`] 兄弟）。
pub fn export_building_stl(bldg: &cad_core::Building, scale: f32) -> Vec<u8> {
    meshes_to_stl_binary(&super::build_meshes(bldg), scale)
}

/// 頂点 index を取り、Y-up→Z-up 入替え + scale した `[x, y, z]` を返す。
fn to_stl(mesh: &Mesh, idx: u32, scale: f32) -> [f32; 3] {
    let i = idx as usize * 3;
    let gx = mesh.positions[i];
    let gy = mesh.positions[i + 1]; // glTF の高さ
    let gz = mesh.positions[i + 2];
    // (x, y_height, z)_gltf → (x, z, y_height)_stl
    [gx * scale, gz * scale, gy * scale]
}

/// 3 頂点から正規化した面法線を算出（退化三角形は (0,0,0)）。
fn facet_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > f32::EPSILON {
        [n[0] / len, n[1] / len, n[2] / len]
    } else {
        [0.0, 0.0, 0.0]
    }
}

fn push3(buf: &mut Vec<u8>, v: [f32; 3]) {
    buf.extend_from_slice(&v[0].to_le_bytes());
    buf.extend_from_slice(&v[1].to_le_bytes());
    buf.extend_from_slice(&v[2].to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{Mesh, MeshKind};
    use uuid::Uuid;

    /// glTF Y-up の単一三角形。v2 の高さ(y)=2.0 を軸入替の確認に使う。
    fn tri_mesh() -> Mesh {
        Mesh {
            name: "t".into(),
            kind: MeshKind::Space {
                space_id: Uuid::nil(),
                use_type: "x".into(),
                is_habitable: false,
                area: 0.0,
            },
            positions: vec![
                0.0, 0.0, 0.0, // v0
                1.0, 0.0, 0.0, // v1
                0.0, 2.0, 0.0, // v2 (y = 高さ 2.0)
            ],
            indices: vec![0, 1, 2],
            color: [1.0; 4],
        }
    }

    fn read_f32(b: &[u8], off: usize) -> f32 {
        f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
    }

    #[test]
    fn scale_for_ratio_maps_meters_to_millimeters() {
        assert_eq!(scale_for_ratio(200.0), 5.0);
        assert_eq!(scale_for_ratio(100.0), 10.0);
    }

    #[test]
    fn binary_stl_has_correct_length_and_triangle_count() {
        let stl = meshes_to_stl_binary(&[tri_mesh()], 1.0);
        assert_eq!(stl.len(), 84 + 50); // 1 三角形
        let count = u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]);
        assert_eq!(count, 1);
    }

    #[test]
    fn multiple_meshes_are_concatenated() {
        let stl = meshes_to_stl_binary(&[tri_mesh(), tri_mesh()], 1.0);
        assert_eq!(stl.len(), 84 + 50 * 2);
        let count = u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]);
        assert_eq!(count, 2);
    }

    #[test]
    fn header_is_not_mistaken_for_ascii_stl() {
        let stl = meshes_to_stl_binary(&[tri_mesh()], 1.0);
        assert!(!stl.starts_with(b"solid"));
    }

    #[test]
    fn gltf_height_y_maps_to_stl_z() {
        // v2 の高さ y=2.0 が STL では z=2.0 に来ること（Y-up→Z-up 入替の検証）。
        // 出力順は反転で b = to_stl(v2)。record: 法線12 + 頂点a12 + 頂点b12。
        // b の z は offset 84 + 12 + 12 + 8。
        let stl = meshes_to_stl_binary(&[tri_mesh()], 1.0);
        let bz = read_f32(&stl, 84 + 12 + 12 + 8);
        assert!(
            (bz - 2.0).abs() < 1e-4,
            "height(gltf y) が STL z=2.0 に写ること: {bz}"
        );
    }

    #[test]
    fn scale_multiplies_coordinates() {
        let s1 = meshes_to_stl_binary(&[tri_mesh()], 1.0);
        let s5 = meshes_to_stl_binary(&[tri_mesh()], 5.0);
        let off = 84 + 12 + 12 + 8; // b の z
        let z1 = read_f32(&s1, off);
        let z5 = read_f32(&s5, off);
        assert!(z1.abs() > 1e-3);
        assert!((z5 - z1 * 5.0).abs() < 1e-3);
    }

    #[test]
    fn empty_meshes_yield_header_only() {
        let stl = meshes_to_stl_binary(&[], 1.0);
        assert_eq!(stl.len(), 84);
        let count = u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]);
        assert_eq!(count, 0);
    }

    /// 実 Building → build_meshes → STL の実フロー検証（手組み Mesh ではなく本物の
    /// ジオメトリ）。バイト長・三角形数が build_meshes の出力と一致すること。
    #[test]
    fn real_building_exports_wellformed_stl() {
        use cad_core::{Building, Floor, Point2D, Space, SpaceUseType, Wall, WallKind};

        let mut b = Building::new("verify");
        let mut floor = Floor::new("1F", 0.0, 2900.0);
        floor.walls.push(Wall::new(
            "EW-S",
            Point2D::new(0.0, 0.0),
            Point2D::new(5000.0, 0.0),
            150.0,
            WallKind::Exterior,
        ));
        floor.spaces.push(Space::new(
            "LDK",
            vec![
                Point2D::new(0.0, 0.0),
                Point2D::new(5000.0, 0.0),
                Point2D::new(5000.0, 4000.0),
                Point2D::new(0.0, 4000.0),
            ],
            SpaceUseType::LivingRoom,
        ));
        b.add_floor(floor);

        let meshes = crate::build_meshes(&b);
        let expected_tris: usize = meshes.iter().map(|m| m.indices.len() / 3).sum();
        assert!(expected_tris > 0, "実 Building から三角形が出ること");

        // 1:200 の mm 出力
        let stl = export_building_stl(&b, scale_for_ratio(200.0));
        assert_eq!(stl.len(), 84 + 50 * expected_tris);
        let count = u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]);
        assert_eq!(count as usize, expected_tris);
    }
}
