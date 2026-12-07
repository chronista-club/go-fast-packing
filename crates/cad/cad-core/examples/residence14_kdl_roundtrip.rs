//! 住宅14 (コンパクト住宅サンプル) を JSON → Rust → KDL → Rust → KDL の round-trip 検証
//!
//! 実行:
//! ```
//! cargo run -p cad-core --example residence14_kdl_roundtrip
//! ```
//!
//! 前提: `apps/viewer/models/residence14.json` (cad-core Building の serde JSON)。
//! 無ければ `cargo run -p cad-gltf --bin cad-gltf-build-sample` の第 4 引数で生成できる
//! (CONTRIBUTING.md「サンプル .gfp / .glb 再生成」参照)。

use cad_core::{Building, GdmLlmInterpretation, GdmSite, GdmSource, GdmSourcePdf, GfpProject};
use std::fs;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // --- 1. 既存 JSON から Building を読む (apps/viewer/models/residence14.json) ---
    let json_path = "apps/viewer/models/residence14.json";
    let raw = fs::read_to_string(json_path)?;
    let building: Building = serde_json::from_str(&raw)?;
    println!(
        "✅ JSON 読込: building='{}', floors={}, walls={}, spaces={}",
        building.name,
        building.floors.len(),
        building.floors.first().map(|f| f.walls.len()).unwrap_or(0),
        building.floors.first().map(|f| f.spaces.len()).unwrap_or(0)
    );

    // --- 2. GfpProject に包む (source/llm-interpretation/site を付加) ---
    // ※ 以下のメタはフィールド保存を検証するためのサンプル値
    let mut project = GfpProject::new("コンパクト住宅 (住宅14)", building);
    project.source = Some(GdmSource {
        pdf: Some(GdmSourcePdf {
            path: "sample/fixtures/residential/residence14/平面図.pdf".into(),
            page_index: 0,
        }),
        dxf: None,
    });
    project.llm_interpretation = Some(GdmLlmInterpretation {
        scale_mm_per_pt: Some(17.6),
        detected_module_mm: Some(910.0),
        confidence: Some(0.9),
        model: Some("claude-opus-4-7".into()),
        iteration: Some(1),
        note: Some("910mm モジュール + 寸法テキストから再構成".into()),
    });
    project.site = Some(GdmSite {
        area_m2: Some(165.0),
        address: None,
        usage_zone: Some("第一種低層住居専用地域".into()),
        coverage_limit_pct: Some(50.0),
        far_limit_pct: Some(100.0),
        ..Default::default()
    });
    println!("✅ GfpProject 構築完了");

    // --- 3. KDL にシリアライズ ---
    let kdl_text = club_kdl::to_string_pretty(&project)?;
    let kdl_len = kdl_text.len();
    println!("✅ KDL 書出: {} bytes", kdl_len);

    // --- 4. KDL からデシリアライズ (round-trip) ---
    let restored: GfpProject = club_kdl::from_str(&kdl_text)?;
    println!(
        "✅ KDL 読込: building='{}', floors={}, walls={}, spaces={}",
        restored.building.name,
        restored.building.floors.len(),
        restored
            .building
            .floors
            .first()
            .map(|f| f.walls.len())
            .unwrap_or(0),
        restored
            .building
            .floors
            .first()
            .map(|f| f.spaces.len())
            .unwrap_or(0)
    );

    // --- 5. 重要フィールドの保存検証 ---
    let site = restored.site.as_ref().ok_or("site missing")?;
    assert_eq!(site.usage_zone.as_deref(), Some("第一種低層住居専用地域"));
    assert_eq!(site.coverage_limit_pct, Some(50.0));
    assert_eq!(site.far_limit_pct, Some(100.0));
    println!(
        "✅ 用途地域/建蔽率/容積率 保存: {}/{}%/{}%",
        site.usage_zone.as_deref().unwrap_or("?"),
        site.coverage_limit_pct.unwrap_or(0.0),
        site.far_limit_pct.unwrap_or(0.0)
    );

    let llm = restored.llm_interpretation.as_ref().ok_or("llm missing")?;
    assert_eq!(llm.scale_mm_per_pt, Some(17.6));
    assert_eq!(llm.detected_module_mm, Some(910.0));
    println!(
        "✅ LLM 解釈メタ 保存: scale={}mm/pt, module={}mm, confidence={}",
        llm.scale_mm_per_pt.unwrap_or(0.0),
        llm.detected_module_mm.unwrap_or(0.0),
        llm.confidence.unwrap_or(0.0)
    );

    // --- 6. ファイル保存 (検証用の一時出力、tracked artifact は増やさない) ---
    let out_path = std::env::temp_dir().join("residence14.kdl");
    fs::write(&out_path, &kdl_text)?;
    println!("✅ 保存: {} ({} bytes)", out_path.display(), kdl_len);

    // --- 7. Sanity check: 再度 load して同じ ---
    let kdl2: GfpProject = club_kdl::from_str(&fs::read_to_string(&out_path)?)?;
    assert_eq!(kdl2.name, restored.name);
    assert_eq!(kdl2.building.floors.len(), restored.building.floors.len());
    println!("✅ Round-trip 同一性確認");

    println!("\n=== 結果 ===");
    println!("JSON: {} bytes", raw.len());
    println!("KDL : {} bytes", kdl_len);
    println!(
        "比率: KDL/JSON = {:.1}%",
        kdl_len as f64 / raw.len() as f64 * 100.0
    );

    Ok(())
}
