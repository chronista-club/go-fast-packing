//! cad-core Building → glTF 2.0 Binary (.glb) エクスポータ
//!
//! 設計方針:
//! - Wall: 壁芯線を両側に thickness/2 押し出し + floor.height の直方体
//! - Space: boundary を Fan triangulate して床スラブ (厚み 200mm)
//! - 座標系: Y-up, 単位 meter (cad-core は mm なので 1/1000 スケール)
//!
//! 構造 (DRY):
//! ```text
//!  cad-core Building
//!        │
//!        ▼
//!  mesh::build_meshes(&Building) -> Vec<Mesh>   ← 共通ジオメトリ生成 (SSOT)
//!        │
//!        ├──▶ glb::meshes_to_glb(&Mesh[]) -> Vec<u8>     (ファイル出力)
//!        └──▶ wasm::build_meshes_wasm(...) -> JsValue    (Phase 1-2, Web 描画)
//! ```

pub mod glb;
pub mod mesh;
pub mod stl;

#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use mesh::{Mesh, MeshKind, MeshStats, build_meshes};
pub use stl::{export_building_stl, meshes_to_stl_binary, scale_for_ratio};

/// 後方互換: Building を .glb バイトに変換する従来の 1-shot API
pub fn export_building(bldg: &cad_core::Building) -> (Vec<u8>, MeshStats) {
    let meshes = build_meshes(bldg);
    glb::meshes_to_glb(&bldg.name, &meshes)
}

/// 後方互換エイリアス (既存コードからの呼び出し維持)
pub type ExportStats = MeshStats;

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
        // build_meshes と export_building が同じ mesh 数を返すこと
        let b = Building::new("test");
        let meshes = build_meshes(&b);
        let (_, stats) = export_building(&b);
        assert_eq!(stats.wall_meshes + stats.space_meshes, meshes.len());
    }
}
