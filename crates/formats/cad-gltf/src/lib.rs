pub mod glb;
pub mod mesh;
pub mod stl;

pub use mesh::{Mesh, MeshKind, MeshStats, build_meshes};
pub use stl::{export_building_stl, meshes_to_stl_binary, scale_for_ratio};

pub fn export_building(bldg: &cad_core::Building) -> (Vec<u8>, MeshStats) {
    let meshes = build_meshes(bldg);
    glb::meshes_to_glb(&bldg.name, &meshes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::Building;

    #[test]
    fn export_empty_building_yields_valid_glb_header() {
        let b = Building::new("test");
        let (bytes, _) = export_building(&b);
        assert_eq!(&bytes[0..4], b"glTF");
    }

    #[test]
    fn build_meshes_is_called_by_export_building() {
        let b = Building::new("test");
        let meshes = build_meshes(&b);
        let (_, stats) = export_building(&b);
        assert_eq!(stats.wall_meshes + stats.space_meshes, meshes.len());
    }
}
