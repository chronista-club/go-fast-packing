use std::path::Path;

use crate::error::Result;
use crate::extract::{ExtractedText, extract_paths};

#[derive(Debug, Clone, Default)]
pub struct SitePlanExtract {
    pub site_area_sqm: Option<f64>,
    pub building_area_sqm: Option<f64>,
    pub total_floor_area_sqm: Option<f64>,
    pub building_coverage_ratio: Option<f64>,
    pub floor_area_ratio: Option<f64>,
    pub labels: Vec<AreaLabel>,
}

impl SitePlanExtract {
    pub fn infer_building_area_sqm(&self) -> Option<f64> {
        if let Some(v) = self.building_area_sqm {
            return Some(v);
        }
        let candidates: Vec<&AreaLabel> = self
            .labels
            .iter()
            .filter(|l| !label_matches_site(&l.label))
            .filter(|l| !label_matches_total_floor(&l.label))
            .collect();

        let aggregate_max = candidates
            .iter()
            .filter(|l| is_aggregate_building_label(&l.label))
            .map(|l| l.value_sqm)
            .fold(None, |acc: Option<f64>, v| {
                Some(acc.map_or(v, |a: f64| a.max(v)))
            });
        if let Some(v) = aggregate_max {
            return Some(v);
        }

        let keyword_max = candidates
            .iter()
            .filter(|l| is_building_label(&l.label))
            .map(|l| l.value_sqm)
            .fold(None, |acc: Option<f64>, v| {
                Some(acc.map_or(v, |a| a.max(v)))
            });
        if let Some(v) = keyword_max {
            return Some(v);
        }

        candidates
            .iter()
            .map(|l| l.value_sqm)
            .filter(|v| *v >= 50.0)
            .fold(None, |acc: Option<f64>, v| {
                Some(acc.map_or(v, |a| a.max(v)))
            })
    }
}

fn is_aggregate_building_label(label: &str) -> bool {
    let l = label.trim();
    l == "1F"
        || l == "1階"
        || l.starts_with("1F ")
        || l.contains("建築面積")
        || l.contains("建物面積")
        || l.contains("建坪")
}

fn is_building_label(label: &str) -> bool {
    label.contains("店舗")
        || label.contains("建物")
        || label.contains("工場")
        || label.contains("事務所")
        || label.contains("住宅")
        || label.contains("主屋")
}

#[derive(Debug, Clone)]
pub struct AreaLabel {
    pub label: String,
    pub value_sqm: f64,
    pub position: cad_core::Point2D,
}

pub fn parse_area_text(text: &str) -> Option<f64> {
    let has_marker =
        text.contains('㎡') || text.contains("m²") || text.contains("m2") || text.contains("ｍ㎡");
    if !has_marker {
        return None;
    }

    let mut digits = String::new();
    let mut seen_digit = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            seen_digit = true;
        } else if c == '.' && seen_digit {
            digits.push(c);
        } else if c == ',' && seen_digit {
        } else if seen_digit {
            break;
        }
    }

    if digits.is_empty() {
        return None;
    }
    digits
        .parse::<f64>()
        .ok()
        .filter(|v| *v > 0.0 && *v < 1_000_000.0)
}

pub fn parse_site_plan(pdf_path: &Path, page_index: usize) -> Result<SitePlanExtract> {
    let paths = extract_paths(pdf_path, page_index)?;
    Ok(extract_area_labels(&paths.texts))
}

pub fn parse_survey(pdf_path: &Path, page_index: usize) -> Result<SitePlanExtract> {
    parse_site_plan(pdf_path, page_index)
}

pub fn extract_area_labels(texts: &[ExtractedText]) -> SitePlanExtract {
    let merged = merge_detached_m2(texts);

    let area_texts: Vec<(usize, f64)> = merged
        .iter()
        .enumerate()
        .filter_map(|(i, t)| parse_area_text(&t.content).map(|v| (i, v)))
        .collect();

    let mut labels = Vec::new();
    for (i, value_sqm) in &area_texts {
        let area_pos = merged[*i].origin;
        let label = find_nearest_label(&merged, *i, area_pos).unwrap_or_default();
        labels.push(AreaLabel {
            label,
            value_sqm: *value_sqm,
            position: area_pos,
        });
    }

    let site_area_sqm = labels
        .iter()
        .find(|l| label_matches_site(&l.label))
        .map(|l| l.value_sqm);

    let building_area_sqm = labels
        .iter()
        .find(|l| label_matches_building(&l.label))
        .map(|l| l.value_sqm);

    let total_floor_area_sqm = labels
        .iter()
        .find(|l| label_matches_total_floor(&l.label))
        .map(|l| l.value_sqm);

    SitePlanExtract {
        site_area_sqm,
        building_area_sqm,
        total_floor_area_sqm,
        building_coverage_ratio: None,
        floor_area_ratio: None,
        labels,
    }
}

fn merge_detached_m2(texts: &[ExtractedText]) -> Vec<ExtractedText> {
    let mut removed = std::collections::HashSet::<usize>::new();
    let mut extra: Vec<ExtractedText> = Vec::new();

    for (mi, mt) in texts.iter().enumerate() {
        if mt.content.trim() != "㎡" {
            continue;
        }
        let left = texts
            .iter()
            .enumerate()
            .filter(|(j, t)| {
                *j != mi
                    && (t.origin.y - mt.origin.y).abs() <= 5.0
                    && t.origin.x < mt.origin.x
                    && mt.origin.x - t.origin.x <= 50.0
                    && contains_numeric(&t.content)
            })
            .min_by(|a, b| {
                (mt.origin.x - a.1.origin.x)
                    .partial_cmp(&(mt.origin.x - b.1.origin.x))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        if let Some((li, lt)) = left {
            let digits = extract_first_number(&lt.content);
            if let Some(d) = digits {
                extra.push(ExtractedText {
                    origin: lt.origin,
                    font_size: lt.font_size,
                    content: format!("{}㎡", d),
                });
                removed.insert(li);
                removed.insert(mi);
            }
        }
    }

    let mut out: Vec<ExtractedText> = texts
        .iter()
        .enumerate()
        .filter(|(i, _)| !removed.contains(i))
        .map(|(_, t)| t.clone())
        .collect();
    out.extend(extra);
    out
}

fn contains_numeric(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit())
}

fn extract_first_number(text: &str) -> Option<String> {
    let mut s = String::new();
    let mut started = false;
    for c in text.chars() {
        if c.is_ascii_digit() {
            s.push(c);
            started = true;
        } else if c == '.' && started {
            s.push(c);
        } else if c == ',' && started {
        } else if started {
            break;
        }
    }
    if s.is_empty() { None } else { Some(s) }
}

fn find_nearest_label(
    texts: &[ExtractedText],
    area_idx: usize,
    area_pos: cad_core::Point2D,
) -> Option<String> {
    let mut candidates: Vec<(f64, &ExtractedText)> = Vec::new();

    for (j, t) in texts.iter().enumerate() {
        if j == area_idx {
            continue;
        }
        if parse_area_text(&t.content).is_some() {
            continue;
        }

        let dx = t.origin.x - area_pos.x;
        let dy = t.origin.y - area_pos.y;
        let distance = (dx * dx + dy * dy).sqrt();

        if distance > 150.0 {
            continue;
        }

        let same_row_left = dy.abs() <= 15.0 && dx < 0.0;
        let just_above = dy > 0.0 && dy <= 30.0 && dx.abs() <= 80.0;

        if same_row_left || just_above {
            candidates.push((distance, t));
        }
    }

    candidates.sort_by(|a, b| {
        let a_has_kw = contains_area_keyword(&a.1.content);
        let b_has_kw = contains_area_keyword(&b.1.content);
        b_has_kw
            .cmp(&a_has_kw)
            .then(a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
    });

    candidates.first().map(|(_, t)| clean_label(&t.content))
}

fn contains_area_keyword(text: &str) -> bool {
    text.contains("面積")
        || text.contains("敷地")
        || text.contains("建築")
        || text.contains("床")
        || text.contains("延")
}

fn clean_label(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '◆' && *c != '▼' && *c != '▲' && *c != '■')
        .collect::<String>()
        .trim()
        .to_string()
}

fn label_matches_site(label: &str) -> bool {
    label.contains("敷地")
}

fn label_matches_building(label: &str) -> bool {
    label.contains("建築面積")
        || (label.contains("建築") && !label.contains("延"))
        || label.contains("建坪")
}

fn label_matches_total_floor(label: &str) -> bool {
    label.contains("延床")
        || label.contains("延べ床")
        || label.contains("延床面積")
        || label.contains("延べ")
        || label.contains("総床")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::Point2D;

    fn mk_text(x: f64, y: f64, content: &str) -> ExtractedText {
        ExtractedText {
            origin: Point2D::new(x, y),
            font_size: 7.0,
            content: content.to_string(),
        }
    }

    #[test]
    fn parse_area_text_simple() {
        assert_eq!(parse_area_text("391.25㎡"), Some(391.25));
        assert_eq!(parse_area_text("182.75㎡"), Some(182.75));
        assert_eq!(parse_area_text("1,779.88㎡"), Some(1779.88));
        assert_eq!(parse_area_text("123 m²"), Some(123.0));
        assert_eq!(parse_area_text("55m2"), Some(55.0));
    }

    #[test]
    fn parse_area_text_rejects_non_area() {
        assert_eq!(parse_area_text("3,640"), None);
        assert_eq!(parse_area_text("abc"), None);
        assert_eq!(parse_area_text(""), None);
    }

    #[test]
    fn parse_area_text_handles_trailing_note() {
        assert_eq!(parse_area_text("28.57㎡(5T)"), Some(28.57));
        assert_eq!(parse_area_text("16.65㎡(5T)"), Some(16.65));
    }

    #[test]
    fn extract_labels_same_row() {
        let texts = vec![
            mk_text(100.0, 500.0, "◆敷地面積◆"),
            mk_text(200.0, 500.0, "391.25㎡"),
            mk_text(100.0, 480.0, "◆建築面積◆"),
            mk_text(200.0, 480.0, "182.75㎡"),
        ];
        let r = extract_area_labels(&texts);
        assert_eq!(r.site_area_sqm, Some(391.25));
        assert_eq!(r.building_area_sqm, Some(182.75));
    }

    #[test]
    fn extract_labels_above() {
        let texts = vec![
            mk_text(100.0, 520.0, "敷地面積"),
            mk_text(100.0, 500.0, "391.25㎡"),
        ];
        let r = extract_area_labels(&texts);
        assert_eq!(r.site_area_sqm, Some(391.25));
    }

    #[test]
    fn extract_labels_picks_area_keyword() {
        let texts = vec![
            mk_text(50.0, 500.0, "備考"),
            mk_text(80.0, 500.0, "敷地面積"),
            mk_text(200.0, 500.0, "391.25㎡"),
        ];
        let r = extract_area_labels(&texts);
        assert_eq!(r.site_area_sqm, Some(391.25));
    }

    #[test]
    fn extract_labels_empty_when_no_match() {
        let texts = vec![mk_text(100.0, 500.0, "コメント")];
        let r = extract_area_labels(&texts);
        assert_eq!(r.site_area_sqm, None);
        assert_eq!(r.building_area_sqm, None);
        assert!(r.labels.is_empty());
    }

    #[test]
    fn infer_building_area_from_keyword() {
        let extract = SitePlanExtract {
            labels: vec![
                AreaLabel {
                    label: "敷地面積".into(),
                    value_sqm: 1722.0,
                    position: cad_core::Point2D::new(0.0, 0.0),
                },
                AreaLabel {
                    label: "店舗①".into(),
                    value_sqm: 391.25,
                    position: cad_core::Point2D::new(0.0, 0.0),
                },
                AreaLabel {
                    label: "自動車整備工場".into(),
                    value_sqm: 182.75,
                    position: cad_core::Point2D::new(0.0, 0.0),
                },
            ],
            ..Default::default()
        };
        assert_eq!(extract.infer_building_area_sqm(), Some(391.25));
    }

    #[test]
    fn infer_building_area_prefers_aggregate_label() {
        let extract = SitePlanExtract {
            labels: vec![
                AreaLabel {
                    label: "敷地面積".into(),
                    value_sqm: 1722.0,
                    position: cad_core::Point2D::new(0.0, 0.0),
                },
                AreaLabel {
                    label: "1F".into(),
                    value_sqm: 739.5,
                    position: cad_core::Point2D::new(0.0, 0.0),
                },
                AreaLabel {
                    label: "店舗①".into(),
                    value_sqm: 391.25,
                    position: cad_core::Point2D::new(0.0, 0.0),
                },
            ],
            ..Default::default()
        };
        assert_eq!(extract.infer_building_area_sqm(), Some(739.5));
    }

    #[test]
    fn infer_building_area_prefers_direct_match() {
        let extract = SitePlanExtract {
            building_area_sqm: Some(500.0),
            labels: vec![],
            ..Default::default()
        };
        assert_eq!(extract.infer_building_area_sqm(), Some(500.0));
    }

    #[test]
    fn infer_building_area_no_match_returns_none() {
        let extract = SitePlanExtract {
            labels: vec![AreaLabel {
                label: "敷地面積".into(),
                value_sqm: 1000.0,
                position: cad_core::Point2D::new(0.0, 0.0),
            }],
            ..Default::default()
        };
        assert_eq!(extract.infer_building_area_sqm(), None);
    }

    #[test]
    fn merge_detached_m2_text() {
        let texts = vec![mk_text(102.0, 556.0, "≒1722"), mk_text(149.0, 556.0, "㎡")];
        let merged = merge_detached_m2(&texts);
        assert!(merged.iter().any(|t| t.content == "1722㎡"));
        assert_eq!(merged.len(), 1);
    }

    #[test]
    fn extract_detached_site_area() {
        let texts = vec![
            mk_text(43.0, 556.0, "◆敷地面積◆"),
            mk_text(102.0, 556.0, "≒1722"),
            mk_text(149.0, 556.0, "㎡"),
        ];
        let r = extract_area_labels(&texts);
        assert_eq!(r.site_area_sqm, Some(1722.0));
    }

    #[test]
    fn extract_first_number_handles_prefix() {
        assert_eq!(extract_first_number("≒1722"), Some("1722".to_string()));
        assert_eq!(extract_first_number("182.75"), Some("182.75".to_string()));
        assert_eq!(
            extract_first_number("1,779.88"),
            Some("1779.88".to_string())
        );
        assert_eq!(extract_first_number("abc"), None);
    }

    #[test]
    fn label_matchers() {
        assert!(label_matches_site("敷地面積"));
        assert!(label_matches_site("敷地"));
        assert!(!label_matches_site("建築面積"));

        assert!(label_matches_building("建築面積"));
        assert!(label_matches_building("建築"));
        assert!(!label_matches_building("敷地面積"));
        assert!(!label_matches_building("延べ床面積"));

        assert!(label_matches_total_floor("延床面積"));
        assert!(label_matches_total_floor("延べ床面積"));
        assert!(!label_matches_total_floor("建築面積"));
    }
}
