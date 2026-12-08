use super::model::items_from_estimate;
use crate::{estimate, extract};
use serde_json::{Value, json};

pub(crate) fn name_from_filename(filename: &str) -> String {
    filename
        .trim_end_matches(".pdf")
        .trim_end_matches(".PDF")
        .to_string()
}

#[cfg(test)]
pub(crate) fn initial_items_from(
    project_name: &str,
    extracted: &extract::BuildingExtract,
) -> (
    Vec<super::model::SessionItem>,
    Vec<estimate::CrossCheckFlag>,
) {
    initial_items_with_attrs(
        project_name,
        extracted,
        estimate::BuildingUse::infer(project_name),
        estimate::StructureType::infer(project_name),
    )
}

pub(crate) fn initial_items_with_attrs(
    project_name: &str,
    extracted: &extract::BuildingExtract,
    use_type: estimate::BuildingUse,
    structure: estimate::StructureType,
) -> (
    Vec<super::model::SessionItem>,
    Vec<estimate::CrossCheckFlag>,
) {
    if !geometry_is_plausible(extracted) {
        return (
            Vec::new(),
            vec![estimate::CrossCheckFlag {
                check: "extraction_invalid".into(),
                severity: estimate::FlagSeverity::Critical,
                message: format!(
                    "図面から建物の外形・面積を読めませんでした (床面積 {:.3e}㎡、幅 {:.3e}mm、出典 {}) — ラスタ図面か外形線が細線のみの可能性。初期積算は作っていません。ExtractTable で面積表・求積表を読み、UpdateDocument(patch={{floor_area_m2, width_mm, depth_mm}}) で補正してから AddItem で計上してください",
                    extracted.floor_area_m2, extracted.width_mm, extracted.floor_area_source
                ),
                field: Some("geometry.floor_area_m2".into()),
                suggest_confidence: None,
            }],
        );
    }
    let profile = estimate::BuildingProfile {
        floor_area_m2: extracted.floor_area_m2,
        width_mm: extracted.width_mm,
        depth_mm: extracted.height_mm,
        stories: 1,
        use_type,
        structure,
    };
    let result = estimate::generate_estimate(project_name, &profile);
    let items = items_from_estimate(&result);
    let mut flags = result.flags;

    if extracted.floor_area_source == "bbox" {
        flags.push(estimate::CrossCheckFlag {
            check: "extraction_source".into(),
            severity: estimate::FlagSeverity::Warn,
            message: format!(
                "床面積 {:.1}㎡ は面積表・㎡表記が読めず作図範囲 (bbox) から推定した値 (信頼度低)。\
                 ExtractTable で面積表を確認し、UpdateDocument で floor_area_m2 を補正すること",
                extracted.floor_area_m2
            ),
            field: Some("geometry.floor_area_m2".into()),
            suggest_confidence: None,
        });
    }
    (items, flags)
}

pub(crate) fn geometry_is_plausible(e: &extract::BuildingExtract) -> bool {
    let area_ok = e.floor_area_m2.is_finite() && e.floor_area_m2 > 0.0 && e.floor_area_m2 < 1.0e7;
    let dim_ok = |d: f64| d.is_finite() && (0.0..1.0e6).contains(&d);
    area_ok && dim_ok(e.width_mm) && dim_ok(e.height_mm)
}

/// 抽出結果の digest — 壁線セグメント配列は落とし、数量根拠と図面テキストだけ残す。
/// (LLM コンテキストと JSON store の両方を肥大化させないため)
pub(crate) fn extract_digest(e: &extract::BuildingExtract) -> Value {
    let texts: Vec<&str> = e
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .filter(|t| !t.trim().is_empty())
        .take(300)
        .collect();
    json!({
        "width_mm": e.width_mm,
        "height_mm": e.height_mm,
        "floor_area_m2": e.floor_area_m2,
        "floor_area_source": e.floor_area_source,
        "scale": e.scale,
        "paper_scale": e.paper_scale,
        "scale_source": e.scale_source,
        "raw_line_count": e.raw_line_count,
        "wall_line_count": e.lines.len(),
        "texts": texts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extract_digest_drops_wall_lines_and_keeps_quantities() {
        let extracted = crate::extract::BuildingExtract {
            width_mm: 10_000.0,
            height_mm: 8_000.0,
            floor_area_m2: 80.0,
            scale: 17.6357,
            paper_scale: "1:50".into(),
            floor_area_source: "area_table".into(),
            scale_source: "text".into(),
            lines: vec![],
            texts: vec![],
            raw_line_count: 1234,
        };
        let digest = extract_digest(&extracted);
        assert_eq!(digest["floor_area_m2"], 80.0);
        assert_eq!(digest["wall_line_count"], 0);
        assert!(digest.get("lines").is_none());
    }
    #[test]
    fn initial_items_do_not_hang_on_absurd_extract() {
        let extracted = crate::extract::BuildingExtract {
            width_mm: -1.2004405006414766e40,
            height_mm: -1.2004405006414766e40,
            floor_area_m2: 1.441057395580359e74,
            scale: 25.4 / 72.0 * 50.0,
            paper_scale: "1:50".into(),
            floor_area_source: "bbox".into(),
            scale_source: "default".into(),
            lines: vec![],
            texts: vec![],
            raw_line_count: 0,
        };
        let t0 = std::time::Instant::now();
        let (items, flags) = initial_items_from("架空鉄工所工場新築工事", &extracted);
        assert!(t0.elapsed() < std::time::Duration::from_secs(5));
        assert!(items.is_empty(), "初期積算は作らない");
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].check, "extraction_invalid");
        assert_eq!(flags[0].severity, estimate::FlagSeverity::Critical);
        assert!(flags[0].message.contains("UpdateDocument"));
        let unknown = crate::extract::BuildingExtract {
            width_mm: 0.0,
            height_mm: 0.0,
            floor_area_m2: 0.0,
            floor_area_source: "none".into(),
            ..extracted
        };
        assert!(!geometry_is_plausible(&unknown));
        assert!(initial_items_from("x", &unknown).0.is_empty());
        let ok = crate::extract::BuildingExtract {
            width_mm: 18_000.0,
            height_mm: 29_580.0,
            floor_area_m2: 532.44,
            floor_area_source: "area_table".into(),
            ..unknown
        };
        assert!(geometry_is_plausible(&ok));
        assert!(!initial_items_from("工場", &ok).0.is_empty());
    }
}
