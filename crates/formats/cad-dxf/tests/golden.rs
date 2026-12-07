//! cad-dxf 派生の golden-file + 決定論テスト。
//!
//! 入力は常に正典 fixture ([`cad_core::fixtures::sample_building`]) のみ。
//! AutoCAD (UTF-8) / Jw_cad (Shift-JIS) 両エンコードの .dxf をそれぞれ golden 凍結し、
//! 併せて「同一モデル → 同一バイト」の決定論契約を直接検証する。
//!
//! golden の初回生成 / 更新: `UPDATE_GOLDEN=1 cargo test -p cad-dxf`

use cad_core::fixtures::sample_building;
use cad_core::golden::assert_golden;
use cad_dxf::DxfExporter;

const DIR: &str = env!("CARGO_MANIFEST_DIR");

/// 正典 Building を指定 exporter で .dxf バイト列に変換する。
fn export_bytes(exporter: DxfExporter) -> Vec<u8> {
    let mut buf = Vec::new();
    exporter
        .export(&sample_building(), &mut buf)
        .expect("DXF export に失敗");
    buf
}

/// AutoCAD 向け (UTF-8) .dxf が golden と byte-exact 一致すること。
#[test]
fn dxf_autocad_matches_golden() {
    let bytes = export_bytes(DxfExporter::for_autocad());
    assert_golden(DIR, "tests/golden/sample_autocad.dxf", &bytes);
}

/// Jw_cad 向け (Shift-JIS) .dxf が golden と byte-exact 一致すること。
/// 和名 "リビング" の Shift-JIS エンコード経路も凍結される。
#[test]
fn dxf_jwcad_matches_golden() {
    let bytes = export_bytes(DxfExporter::for_jwcad());
    assert_golden(DIR, "tests/golden/sample_jwcad.dxf", &bytes);
}

/// 決定論契約の直接証明: 独立に 2 回組んだ fixture が同一バイトを出す。
#[test]
fn dxf_is_deterministic() {
    let a = export_bytes(DxfExporter::for_autocad());
    let b = export_bytes(DxfExporter::for_autocad());
    assert_eq!(
        a, b,
        "cad-dxf export が非決定論 (同一モデルで異なるバイト列)"
    );
}
