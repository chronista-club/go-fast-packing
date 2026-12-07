//! cad-gltf 派生の golden-file + 決定論テスト。
//!
//! 入力は常に正典 fixture ([`cad_core::fixtures::sample_building`]) のみ。
//! 派生 (`export_building`) がバイト単位で凍結された golden と一致することを保証し、
//! 併せて「同一モデル → 同一バイト」の決定論契約を直接検証する。
//!
//! golden の初回生成 / 更新: `UPDATE_GOLDEN=1 cargo test -p cad-gltf`

use cad_core::fixtures::sample_building;
use cad_core::golden::assert_golden;
use cad_gltf::export_building;

const DIR: &str = env!("CARGO_MANIFEST_DIR");

/// 正典 Building → .glb が golden と byte-exact 一致すること (回帰保険)。
#[test]
fn glb_matches_golden() {
    let (bytes, _stats) = export_building(&sample_building());
    assert_golden(DIR, "tests/golden/sample.glb", &bytes);
}

/// 決定論契約の直接証明: 独立に 2 回組んだ fixture が同一バイトを出す。
/// = 派生が純関数であり、fixture の非決定論的詳細 (要素 UUID 等) が出力に漏れない。
#[test]
fn glb_is_deterministic() {
    let (a, _) = export_building(&sample_building());
    let (b, _) = export_building(&sample_building());
    assert_eq!(
        a, b,
        "cad-gltf export が非決定論 (同一モデルで異なるバイト列)"
    );
}
