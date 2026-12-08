pub mod accuracy;
pub mod builder;
pub mod check_dsl;
pub mod compliance;
pub mod elevation;
pub mod error;
pub mod estimate;
pub mod extract;
pub mod index_sheets;
pub mod manifest;
pub mod normalize;
pub mod opening_detect;
mod process;
pub mod render;
pub mod scale;
pub mod site_plan;
pub mod table;
#[cfg(test)]
mod test_fixture;
pub mod wall_detect;

pub use compliance::{
    CheckStatus, ComplianceCheck, RuleEntry, RuleFile, RuleLayerInfo, default_rules_dir,
    evaluate_multiple_rulesets, evaluate_multiple_rulesets_for_category, evaluate_ruleset,
    evaluate_ruleset_for_category, find_ruleset, load_rules, summarize_rule_counts,
};

pub use accuracy::{
    AccuracyReport, AccuracyStats, AccuracySummary, Expected, LayerCoverage, Metric,
    infer_expected_from_texts, markdown_header, measure_accuracy, measure_accuracy_for_sample,
    measure_accuracy_for_sample_with_rules,
};
pub use builder::{BuildOptions, build_project};
pub use elevation::{ElevationExtract, extract_heights, parse_elevation};
pub use error::{PdfError, Result};
pub use estimate::{EstimateResult, default_unit_cost_jpy_per_tsubo, estimate_cost, format_yen};
pub use extract::{
    ExtractedLine, ExtractedPaths, ExtractedRect, ExtractedText, PdfExtractor, PdfOxideExtractor,
    extract_paths,
};
pub use index_sheets::{SheetEntry, SheetIndex, index_sheets, page_count};
pub use manifest::{ComplianceLayers, Manifest, ManifestExpected, Sample, SecondaryPdf};
pub use normalize::{
    NormalizeConfig, detect_module, normalize_wall, normalize_walls, snap_to_grid,
};
pub use render::{PageGeometry, Region, page_geometry, render_region};
pub use scale::{ScaleInfo, detect_scale};
pub use site_plan::{
    AreaLabel, SitePlanExtract, extract_area_labels, parse_area_text, parse_site_plan, parse_survey,
};
pub use table::{
    TableCell, TableExtract, TableRow, TextWord, WordLayer, extract_table, extract_words,
};
pub use wall_detect::{WallDetectConfig, detect_walls, detect_walls_with_config};

use std::cell::RefCell;
use std::path::Path;

use cad_core::Project;

thread_local! {
    pub static LAST_NORMALIZATION_STATS: RefCell<Option<normalize::NormalizationStats>> =
        const { RefCell::new(None) };
}

pub fn parse_pdf(pdf_path: &Path) -> Result<Project> {
    parse_pdf_with_options(pdf_path, 0, &BuildOptions::default())
}

pub fn parse_pdf_with_options(
    pdf_path: &Path,
    page_index: usize,
    options: &BuildOptions,
) -> Result<Project> {
    tracing::info!("PDF解析開始: {:?}", pdf_path);

    let paths = extract_paths(pdf_path, page_index)?;
    tracing::info!(
        "抽出: lines={}, rectangles={}, texts={}",
        paths.lines.len(),
        paths.rectangles.len(),
        paths.texts.len()
    );

    let scale = detect_scale(&paths)?;
    tracing::info!("スケール: {:.4} mm/pt", scale.mm_per_pt);

    let walls = detect_walls(&paths, &scale);
    tracing::info!("壁検出: {} walls", walls.len());

    let (walls, norm_stats) =
        normalize::normalize_walls_with_stats(&walls, &normalize::NormalizeConfig::default());
    tracing::info!(
        "正規化: module={:?} max_gap={:.1}mm avg_gap={:.1}mm",
        norm_stats.detected_module_mm,
        norm_stats.max_gap_mm,
        norm_stats.avg_gap_mm
    );
    LAST_NORMALIZATION_STATS.with(|c| *c.borrow_mut() = Some(norm_stats));

    let project = build_project(&paths, &scale, walls, options);
    tracing::info!("Project 構築完了: {}", project.name);

    Ok(project)
}
