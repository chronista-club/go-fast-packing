use super::mesh::Mesh;

const HEADER_BYTES: usize = 84;
const TRIANGLE_BYTES: usize = 50;

pub fn scale_for_ratio(ratio: f32) -> f32 {
    1000.0 / ratio
}

pub fn meshes_to_stl_binary(meshes: &[Mesh], scale: f32) -> Vec<u8> {
    let tri_count: usize = meshes.iter().map(|m| m.indices.len() / 3).sum();
    let mut buf = Vec::with_capacity(HEADER_BYTES + tri_count * TRIANGLE_BYTES);

    // 先頭が "solid" だと ASCII STL と誤認されうるため別文言で始める。
    let mut header = [0u8; 80];
    let label = b"GFP binary STL (fabrication export)";
    header[..label.len()].copy_from_slice(label);
    buf.extend_from_slice(&header);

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
            buf.extend_from_slice(&0u16.to_le_bytes());
        }
    }

    buf
}

pub fn export_building_stl(bldg: &cad_core::Building, scale: f32) -> Vec<u8> {
    meshes_to_stl_binary(&super::build_meshes(bldg), scale)
}

/// 頂点 index を取り、Y-up→Z-up 入替え + scale した `[x, y, z]` を返す。
fn to_stl(mesh: &Mesh, idx: u32, scale: f32) -> [f32; 3] {
    let i = idx as usize * 3;
    let gx = mesh.positions[i];
    let gy = mesh.positions[i + 1];
    let gz = mesh.positions[i + 2];
    [gx * scale, gz * scale, gy * scale]
}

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

    fn tri_mesh() -> Mesh {
        Mesh {
            name: "t".into(),
            kind: MeshKind::Space {
                space_id: Uuid::nil(),
                use_type: "x".into(),
                is_habitable: false,
                area: 0.0,
            },
            positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.0],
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
        assert_eq!(stl.len(), 84 + 50);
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
        let off = 84 + 12 + 12 + 8;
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

        let stl = export_building_stl(&b, scale_for_ratio(200.0));
        assert_eq!(stl.len(), 84 + 50 * expected_tris);
        let count = u32::from_le_bytes([stl[80], stl[81], stl[82], stl[83]]);
        assert_eq!(count as usize, expected_tris);
    }
}
