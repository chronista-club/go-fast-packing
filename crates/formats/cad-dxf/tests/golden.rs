use cad_core::fixtures::sample_building;
use cad_core::golden::assert_golden;
use cad_dxf::DxfExporter;

const DIR: &str = env!("CARGO_MANIFEST_DIR");

fn export_bytes(exporter: DxfExporter) -> Vec<u8> {
    let mut buf = Vec::new();
    exporter
        .export(&sample_building(), &mut buf)
        .expect("DXF export に失敗");
    buf
}

#[test]
fn dxf_autocad_matches_golden() {
    let bytes = export_bytes(DxfExporter::for_autocad());
    assert_golden(DIR, "tests/golden/sample_autocad.dxf", &bytes);
}

#[test]
fn dxf_jwcad_matches_golden() {
    let bytes = export_bytes(DxfExporter::for_jwcad());
    assert_golden(DIR, "tests/golden/sample_jwcad.dxf", &bytes);
}

#[test]
fn dxf_is_deterministic() {
    let a = export_bytes(DxfExporter::for_autocad());
    let b = export_bytes(DxfExporter::for_autocad());
    assert_eq!(
        a, b,
        "cad-dxf export が非決定論 (同一モデルで異なるバイト列)"
    );
}
