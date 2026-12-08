use cad_core::fixtures::sample_building;
use cad_core::golden::assert_golden;
use cad_gltf::export_building;

const DIR: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn glb_matches_golden() {
    let (bytes, _stats) = export_building(&sample_building());
    assert_golden(DIR, "tests/golden/sample.glb", &bytes);
}

#[test]
fn glb_is_deterministic() {
    let (a, _) = export_building(&sample_building());
    let (b, _) = export_building(&sample_building());
    assert_eq!(
        a, b,
        "cad-gltf export が非決定論 (同一モデルで異なるバイト列)"
    );
}
