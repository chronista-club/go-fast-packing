//! 全サンプルPDFでの精度レポート (manifest.toml 駆動)
//!
//! 実行:
//! ```sh
//! cargo test -p cad-pdf --test accuracy_report -- --nocapture
//! ```
//!
//! 生成される成果物:
//! - `target/accuracy-report.md` — Markdown (Slack/Notion/PR貼付け)
//! - `target/accuracy-report.json` — JSON (ダッシュボード/CI)

use cad_pdf::{
    AccuracySummary, Manifest, default_rules_dir, load_rules,
    measure_accuracy_for_sample_with_rules,
};
use std::path::PathBuf;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("sample")
        .join("fixtures")
}

fn workspace_target() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("target")
}

#[test]
fn generate_accuracy_report() {
    let fixtures = fixtures_dir();
    let manifest_path = fixtures.join("manifest.toml");
    let target = workspace_target();

    let manifest = Manifest::load(&manifest_path).expect("load manifest");
    let rules = load_rules(&default_rules_dir()).unwrap_or_default();
    println!("ルールセット読み込み: {} 件", rules.len());

    // PDF 解析対象のみ抽出（residential / commercial のサンプル）
    let targeted: Vec<&cad_pdf::Sample> = manifest
        .samples
        .iter()
        .filter(|s| {
            matches!(s.category.as_str(), "residential" | "commercial")
                && (s.expected.floor_area_sqm.is_some()
                    || s.expected.building_area_sqm.is_some()
                    || s.expected.wall_count_min.is_some())
        })
        .collect();

    println!("\n対象サンプル: {} 件", targeted.len());

    let mut reports = Vec::new();
    for sample in targeted {
        let pdf = sample.pdf_path(&fixtures);
        if !pdf.exists() {
            eprintln!("skip [{}]: {:?}", sample.id, pdf);
            continue;
        }
        match measure_accuracy_for_sample_with_rules(&fixtures, sample, &rules) {
            Ok(r) => reports.push(r),
            Err(e) => eprintln!("error on {}: {}", sample.id, e),
        }
    }

    let summary = AccuracySummary::new(reports);
    let md = summary.to_markdown();

    println!("\n{}", md);

    std::fs::create_dir_all(&target).ok();
    let md_path = target.join("accuracy-report.md");
    let json_path = target.join("accuracy-report.json");

    std::fs::write(&md_path, &md).expect("write md");
    std::fs::write(&json_path, summary.to_json().expect("json")).expect("write json");

    println!("📄 Markdown: {}", md_path.display());
    println!("📊 JSON:     {}", json_path.display());
}
