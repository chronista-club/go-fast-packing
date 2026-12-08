use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{PdfError, Result};

#[derive(Debug, Clone, Deserialize)]
pub struct RuleFile {
    pub layer: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub updated: Option<String>,
    #[serde(default)]
    pub rules: Vec<RuleEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RuleEntry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub law: Option<String>,
    #[serde(default)]
    pub check: Option<String>,
    #[serde(default)]
    pub severity: Option<String>,
    #[serde(default)]
    pub applicable_to: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Fail,
    NotApplicable,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComplianceCheck {
    pub layer: String,
    pub ruleset_id: String,
    pub rule_id: String,
    pub rule_title: String,
    pub status: CheckStatus,
    pub message: Option<String>,
}

pub fn load_rules(rules_root: &Path) -> Result<Vec<RuleFile>> {
    let mut out = Vec::new();
    let layers = ["national", "regional", "authority", "inspector", "company"];
    for layer in &layers {
        let dir = rules_root.join(layer);
        if !dir.exists() {
            continue;
        }
        let entries = std::fs::read_dir(&dir).map_err(PdfError::Io)?;
        for entry in entries {
            let entry = entry.map_err(PdfError::Io)?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("toml") {
                continue;
            }
            let content = std::fs::read_to_string(&path).map_err(PdfError::Io)?;
            let file: RuleFile = toml::from_str(&content)
                .map_err(|e| PdfError::Extract(format!("rule file {:?}: {}", path, e)))?;
            out.push(file);
        }
    }
    Ok(out)
}

pub fn summarize_rule_counts(
    rules: &[RuleFile],
) -> std::collections::BTreeMap<String, RuleLayerInfo> {
    let mut map: std::collections::BTreeMap<String, RuleLayerInfo> = Default::default();
    for r in rules {
        let e = map.entry(r.layer.clone()).or_default();
        e.ruleset_count += 1;
        e.rule_count += r.rules.len();
    }
    map
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RuleLayerInfo {
    pub ruleset_count: usize,
    pub rule_count: usize,
}

pub fn find_ruleset<'a>(rules: &'a [RuleFile], layer: &str, id: &str) -> Option<&'a RuleFile> {
    rules.iter().find(|r| r.layer == layer && r.id == id)
}

pub fn default_rules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("sample")
        .join("fixtures")
        .join("rules")
}

pub fn evaluate_ruleset(project: &cad_core::Project, ruleset: &RuleFile) -> Vec<ComplianceCheck> {
    evaluate_ruleset_for_category(project, ruleset, None)
}

pub fn evaluate_ruleset_for_category(
    project: &cad_core::Project,
    ruleset: &RuleFile,
    sample_category: Option<&str>,
) -> Vec<ComplianceCheck> {
    let mut results = Vec::new();
    for rule in &ruleset.rules {
        if let Some(cat) = sample_category
            && !crate::check_dsl::is_applicable_to_category(&rule.applicable_to, cat)
        {
            results.push(ComplianceCheck {
                layer: ruleset.layer.clone(),
                ruleset_id: ruleset.id.clone(),
                rule_id: rule.id.clone(),
                rule_title: rule.title.clone(),
                status: CheckStatus::NotApplicable,
                message: Some(format!(
                    "{}向けの規則で非該当",
                    rule.applicable_to.join(",")
                )),
            });
            continue;
        }

        let hardcoded = evaluate_rule(project, &ruleset.id, rule);
        let (status, message) = match hardcoded {
            CheckStatus::Unknown => {
                if let Some(check_expr) = rule.check.as_deref() {
                    let outcome = crate::check_dsl::evaluate_check(project, check_expr);
                    (outcome.status, outcome.message)
                } else {
                    (CheckStatus::Unknown, None)
                }
            }
            st => (st, None),
        };

        results.push(ComplianceCheck {
            layer: ruleset.layer.clone(),
            ruleset_id: ruleset.id.clone(),
            rule_id: rule.id.clone(),
            rule_title: rule.title.clone(),
            status,
            message,
        });
    }
    results
}

fn evaluate_rule(project: &cad_core::Project, ruleset_id: &str, rule: &RuleEntry) -> CheckStatus {
    match (ruleset_id, rule.id.as_str()) {
        ("bim-review", "ext-001-site-boundary") => project
            .primary_site()
            .filter(|s| !s.boundaries.is_empty())
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        ("bim-review", "ext-003-north") => project
            .primary_site()
            .filter(|s| s.north_direction_deg.is_finite())
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        ("bim-review", "ext-004-grid") => project
            .primary_site()
            .and_then(|s| s.buildings.first())
            .filter(|b| b.grid.x_axes.len() >= 2 || b.grid.y_axes.len() >= 2)
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        ("bim-review", "ext-005-floor-level") => project
            .primary_site()
            .and_then(|s| s.buildings.first())
            .filter(|b| !b.floors.is_empty())
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        ("bim-review", "ext-006-exterior-wall") => project
            .primary_site()
            .and_then(|s| s.buildings.first())
            .and_then(|b| b.floors.first())
            .filter(|f| f.walls.iter().any(|w| w.kind.is_exterior()))
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        ("bim-review", "ext-011-opening") => project
            .primary_site()
            .and_then(|s| s.buildings.first())
            .and_then(|b| b.floors.first())
            .filter(|f| !f.openings.is_empty())
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        ("bim-review", "ext-012-space-use-type") => project
            .primary_site()
            .and_then(|s| s.buildings.first())
            .and_then(|b| b.floors.first())
            .filter(|f| !f.spaces.is_empty() && f.spaces.iter().all(|s| !s.name.is_empty()))
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        ("bim-review", "ext-013-building-area") => project
            .primary_site()
            .and_then(|s| s.buildings.first())
            .filter(|b| !b.building_area_zones.is_empty())
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        ("bim-review", "ext-014-floor-area") => project
            .primary_site()
            .and_then(|s| s.buildings.first())
            .and_then(|b| b.floors.first())
            .filter(|f| !f.area_zones.is_empty())
            .map(|_| CheckStatus::Pass)
            .unwrap_or(CheckStatus::Fail),

        (_, "placeholder") => CheckStatus::NotApplicable,

        _ => CheckStatus::Unknown,
    }
}

pub fn evaluate_multiple_rulesets(
    project: &cad_core::Project,
    rulesets: &[&RuleFile],
) -> Vec<ComplianceCheck> {
    evaluate_multiple_rulesets_for_category(project, rulesets, None)
}

pub fn evaluate_multiple_rulesets_for_category(
    project: &cad_core::Project,
    rulesets: &[&RuleFile],
    sample_category: Option<&str>,
) -> Vec<ComplianceCheck> {
    rulesets
        .iter()
        .flat_map(|rs| evaluate_ruleset_for_category(project, rs, sample_category))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_rule_file() {
        let toml = r#"
layer = "national"
id = "building-code"
title = "建築基準法"
source = "e-Gov"
updated = "2026-04-17"

[[rules]]
id = "corridor-width"
title = "廊下幅"
law = "令第119条"
check = "corridor.width_mm >= 1200"
severity = "error"

[[rules]]
id = "stair-tread"
title = "階段踏面"
check = "stair.tread_mm >= 240"
severity = "error"
applicable_to = ["commercial"]
"#;
        let f: RuleFile = toml::from_str(toml).unwrap();
        assert_eq!(f.id, "building-code");
        assert_eq!(f.rules.len(), 2);
        assert_eq!(f.rules[0].id, "corridor-width");
        assert_eq!(f.rules[1].applicable_to, vec!["commercial"]);
    }

    #[test]
    fn test_load_actual_rules_dir() {
        let path = default_rules_dir();
        assert!(path.is_dir(), "rules dir not found: {path:?}");
        let rules = load_rules(&path).expect("load rules");
        assert!(!rules.is_empty(), "少なくとも1つのルールファイルがあるべき");

        let summary = summarize_rule_counts(&rules);
        println!("rule layer summary: {:?}", summary);

        assert!(summary.contains_key("national"));
    }

    #[test]
    fn test_evaluate_bim_review_all_pass() {
        use cad_core::*;
        let mut project = Project::new("テスト");
        let mut site = Site::new("敷地");
        site.boundaries.push(Boundary::new(
            "①",
            BoundaryKind::RoadBoundary,
            vec![Point2D::new(0.0, 0.0), Point2D::new(10_000.0, 0.0)],
        ));
        site.north_direction_deg = 0.0;

        let mut bldg = Building::new("建物");
        bldg.grid.x_axes = vec![GridAxis::new("X1", 0.0), GridAxis::new("X2", 1_820.0)];
        bldg.building_area_zones.push(AreaZone::new(
            "BA-1",
            AreaZoneKind::BuildingArea,
            vec![
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 10_000.0),
                Point2D::new(0.0, 10_000.0),
            ],
        ));

        let mut floor = Floor::new("1F", 0.0, 3_000.0);
        floor.walls.push(Wall::new(
            "EW",
            Point2D::new(0.0, 0.0),
            Point2D::new(10_000.0, 0.0),
            150.0,
            WallKind::Exterior,
        ));
        floor.spaces.push(Space::new(
            "LDK",
            vec![
                Point2D::new(0.0, 0.0),
                Point2D::new(5_000.0, 0.0),
                Point2D::new(5_000.0, 5_000.0),
                Point2D::new(0.0, 5_000.0),
            ],
            SpaceUseType::LivingRoom,
        ));
        floor.area_zones.push(AreaZone::new(
            "①",
            AreaZoneKind::FloorArea,
            vec![
                Point2D::new(0.0, 0.0),
                Point2D::new(10_000.0, 0.0),
                Point2D::new(10_000.0, 10_000.0),
                Point2D::new(0.0, 10_000.0),
            ],
        ));
        bldg.add_floor(floor);
        site.buildings.push(bldg);
        project.add_site(site);

        let ruleset = RuleFile {
            layer: "national".into(),
            id: "bim-review".into(),
            title: "BIM図面審査".into(),
            source: None,
            updated: None,
            rules: vec![
                RuleEntry {
                    id: "ext-001-site-boundary".into(),
                    title: "敷地境界線".into(),
                    law: None,
                    check: None,
                    severity: None,
                    applicable_to: vec![],
                },
                RuleEntry {
                    id: "ext-006-exterior-wall".into(),
                    title: "外壁".into(),
                    law: None,
                    check: None,
                    severity: None,
                    applicable_to: vec![],
                },
                RuleEntry {
                    id: "ext-013-building-area".into(),
                    title: "建築面積".into(),
                    law: None,
                    check: None,
                    severity: None,
                    applicable_to: vec![],
                },
            ],
        };
        let results = evaluate_ruleset(&project, &ruleset);
        assert_eq!(results.len(), 3);
        for r in &results {
            assert_eq!(
                r.status,
                CheckStatus::Pass,
                "{} should pass, got {:?}",
                r.rule_id,
                r.status
            );
        }
    }

    #[test]
    fn test_evaluate_bim_review_missing_features() {
        let project = cad_core::Project::new("空");
        let ruleset = RuleFile {
            layer: "national".into(),
            id: "bim-review".into(),
            title: "BIM図面審査".into(),
            source: None,
            updated: None,
            rules: vec![RuleEntry {
                id: "ext-013-building-area".into(),
                title: "建築面積".into(),
                law: None,
                check: None,
                severity: None,
                applicable_to: vec![],
            }],
        };
        let results = evaluate_ruleset(&project, &ruleset);
        assert_eq!(results[0].status, CheckStatus::Fail);
    }

    #[test]
    fn test_placeholder_is_not_applicable() {
        let project = cad_core::Project::new("test");
        let ruleset = RuleFile {
            layer: "regional".into(),
            id: "gunma".into(),
            title: "群馬県".into(),
            source: None,
            updated: None,
            rules: vec![RuleEntry {
                id: "placeholder".into(),
                title: "未実装".into(),
                law: None,
                check: None,
                severity: None,
                applicable_to: vec![],
            }],
        };
        let results = evaluate_ruleset(&project, &ruleset);
        assert_eq!(results[0].status, CheckStatus::NotApplicable);
    }

    #[test]
    fn test_find_ruleset() {
        let rules = vec![
            RuleFile {
                layer: "national".into(),
                id: "building-code".into(),
                title: "test".into(),
                source: None,
                updated: None,
                rules: vec![],
            },
            RuleFile {
                layer: "regional".into(),
                id: "tokyo".into(),
                title: "test".into(),
                source: None,
                updated: None,
                rules: vec![],
            },
        ];
        assert!(find_ruleset(&rules, "national", "building-code").is_some());
        assert!(find_ruleset(&rules, "national", "nonexistent").is_none());
    }
}
