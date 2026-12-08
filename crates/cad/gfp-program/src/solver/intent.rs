use serde::{Deserialize, Serialize};

use super::score::rect_gap_mm;
use super::{Placement, Rect, level_key_mm};
use crate::spec::DesignSpec;
use crate::translate::map_use_type;
use cad_core::SpaceUseType;

pub const ISOLATION_MIN_GAP_MM: f64 = 2_000.0;
pub const QUIET_MIN_GAP_MM: f64 = 3_000.0;
pub const TRANSITIONAL_MAX_DIST_MM: f64 = 3_000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum IntentStatus {
    Satisfied,
    Penalty(f64),
    Noted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentEntry {
    pub space: String,
    pub declaration: String,
    pub status: IntentStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentReport {
    pub entries: Vec<IntentEntry>,
    pub total_penalty_mm: f64,
}

pub fn check_intent(spec: &DesignSpec, placements: &[Placement]) -> Option<IntentReport> {
    let declared: Vec<&crate::spec::ProgramSpec> = spec
        .programs
        .iter()
        .filter(|p| p.character.is_some() || p.isolation.is_some())
        .collect();
    if declared.is_empty() {
        return None;
    }

    let placed: std::collections::HashMap<&str, (i64, Rect)> = placements
        .iter()
        .map(|p| (p.space.as_str(), (level_key_mm(p.level_m), p.rect)))
        .collect();

    let noisy: Vec<&str> = spec
        .programs
        .iter()
        .filter(|p| {
            matches!(map_use_type(&p.name), SpaceUseType::LivingRoom) || p.soundproofing.is_some()
        })
        .map(|p| p.name.as_str())
        .collect();

    let (site_w_m, site_d_m) = spec
        .site
        .dimensions
        .unwrap_or(crate::translate::DEFAULT_SITE_DIMENSIONS_M);
    let road_side = spec.site.access_side.as_deref().unwrap_or("north");

    let mut entries = Vec::new();
    for prog in declared {
        let Some(&(level, rect)) = placed.get(prog.name.as_str()) else {
            continue;
        };

        if let Some(iso) = &prog.isolation {
            let status = match iso.as_str() {
                "high" => {
                    let min_gap = placements
                        .iter()
                        .filter(|p| p.space != prog.name && level_key_mm(p.level_m) == level)
                        .map(|p| rect_gap_mm(&rect, &p.rect))
                        .fold(f64::INFINITY, f64::min);
                    threshold_min(min_gap, ISOLATION_MIN_GAP_MM)
                }
                _ => IntentStatus::Noted,
            };
            entries.push(IntentEntry {
                space: prog.name.clone(),
                declaration: format!("isolation={iso}"),
                status,
            });
        }

        if let Some(ch) = &prog.character {
            let status = match ch.as_str() {
                "quiet-zone" => {
                    let min_gap = placements
                        .iter()
                        .filter(|p| {
                            p.space != prog.name
                                && level_key_mm(p.level_m) == level
                                && noisy.contains(&p.space.as_str())
                        })
                        .map(|p| rect_gap_mm(&rect, &p.rect))
                        .fold(f64::INFINITY, f64::min);
                    threshold_min(min_gap, QUIET_MIN_GAP_MM)
                }
                "transitional" => {
                    let (site_w_mm, site_d_mm) = (site_w_m * 1000.0, site_d_m * 1000.0);
                    let dist = match road_side {
                        "north" => (site_d_mm - rect.y1).max(0.0),
                        "south" => rect.y0.max(0.0),
                        "east" => (site_w_mm - rect.x1).max(0.0),
                        "west" => rect.x0.max(0.0),
                        _ => 0.0,
                    };
                    if dist <= TRANSITIONAL_MAX_DIST_MM {
                        IntentStatus::Satisfied
                    } else {
                        IntentStatus::Penalty(dist - TRANSITIONAL_MAX_DIST_MM)
                    }
                }
                _ => IntentStatus::Noted,
            };
            entries.push(IntentEntry {
                space: prog.name.clone(),
                declaration: format!("character={ch}"),
                status,
            });
        }
    }

    let total_penalty_mm = entries
        .iter()
        .filter_map(|e| match e.status {
            IntentStatus::Penalty(p) => Some(p),
            _ => None,
        })
        .sum::<f64>()
        .max(0.0);

    Some(IntentReport {
        entries,
        total_penalty_mm,
    })
}

fn threshold_min(min_gap: f64, threshold: f64) -> IntentStatus {
    if min_gap >= threshold {
        IntentStatus::Satisfied
    } else {
        IntentStatus::Penalty(threshold - min_gap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{ProgramSpec, SiteSpec};

    fn mk_placement(space: &str, level_m: f64, rect: Rect) -> Placement {
        Placement {
            space: space.into(),
            level_m,
            wing: "default".into(),
            rect,
        }
    }

    fn mk_spec(programs: Vec<ProgramSpec>) -> DesignSpec {
        DesignSpec {
            project_name: "t".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                access_side: Some("north".into()),
                ..Default::default()
            },
            programs,
            ..Default::default()
        }
    }

    #[test]
    fn isolation_high_satisfied_when_alone_on_level() {
        let spec = mk_spec(vec![ProgramSpec {
            name: "tea-room".into(),
            level_m: 0.6,
            isolation: Some("high".into()),
            ..Default::default()
        }]);
        let placements = [mk_placement(
            "tea-room",
            0.6,
            Rect::new(0.0, 0.0, 4_000.0, 4_000.0),
        )];
        let report = check_intent(&spec, &placements).unwrap();
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].status, IntentStatus::Satisfied);
        assert_eq!(report.total_penalty_mm, 0.0);
    }

    #[test]
    fn isolation_high_penalty_when_too_close() {
        let spec = mk_spec(vec![
            ProgramSpec {
                name: "tea-room".into(),
                level_m: 0.0,
                isolation: Some("high".into()),
                ..Default::default()
            },
            ProgramSpec {
                name: "ldk".into(),
                level_m: 0.0,
                ..Default::default()
            },
        ]);
        let placements = [
            mk_placement("tea-room", 0.0, Rect::new(0.0, 0.0, 4_000.0, 4_000.0)),
            mk_placement("ldk", 0.0, Rect::new(4_000.0, 0.0, 10_000.0, 4_000.0)),
        ];
        let report = check_intent(&spec, &placements).unwrap();
        assert_eq!(
            report.entries[0].status,
            IntentStatus::Penalty(ISOLATION_MIN_GAP_MM)
        );
        assert_eq!(report.total_penalty_mm, ISOLATION_MIN_GAP_MM);
    }

    #[test]
    fn quiet_zone_measured_against_noisy_sources_only() {
        let spec = mk_spec(vec![
            ProgramSpec {
                name: "bedroom-study".into(),
                level_m: 0.0,
                character: Some("quiet-zone".into()),
                ..Default::default()
            },
            ProgramSpec {
                name: "ldk".into(),
                level_m: 0.0,
                ..Default::default()
            },
            ProgramSpec {
                name: "bathroom".into(),
                level_m: 0.0,
                ..Default::default()
            },
        ]);
        let placements = [
            mk_placement("bedroom-study", 0.0, Rect::new(0.0, 0.0, 4_000.0, 4_000.0)),
            mk_placement("ldk", 0.0, Rect::new(9_000.0, 0.0, 15_000.0, 4_000.0)),
            mk_placement("bathroom", 0.0, Rect::new(4_000.0, 0.0, 6_000.0, 2_000.0)),
        ];
        let report = check_intent(&spec, &placements).unwrap();
        let entry = report
            .entries
            .iter()
            .find(|e| e.declaration == "character=quiet-zone")
            .unwrap();
        assert_eq!(entry.status, IntentStatus::Satisfied);
    }

    #[test]
    fn quiet_zone_penalty_when_adjacent_to_noisy() {
        let spec = mk_spec(vec![
            ProgramSpec {
                name: "bedroom-study".into(),
                level_m: 0.0,
                character: Some("quiet-zone".into()),
                ..Default::default()
            },
            ProgramSpec {
                name: "studio".into(),
                level_m: 0.0,
                soundproofing: Some("D-65".into()),
                ..Default::default()
            },
        ]);
        let placements = [
            mk_placement("bedroom-study", 0.0, Rect::new(0.0, 0.0, 4_000.0, 4_000.0)),
            mk_placement("studio", 0.0, Rect::new(5_000.0, 0.0, 9_000.0, 4_000.0)),
        ];
        let report = check_intent(&spec, &placements).unwrap();
        let entry = report
            .entries
            .iter()
            .find(|e| e.declaration == "character=quiet-zone")
            .unwrap();
        assert_eq!(
            entry.status,
            IntentStatus::Penalty(QUIET_MIN_GAP_MM - 1_000.0)
        );
    }

    #[test]
    fn transitional_measured_against_road_side() {
        let mk = |y0: f64, y1: f64| {
            let spec = mk_spec(vec![ProgramSpec {
                name: "genkan".into(),
                level_m: 0.0,
                character: Some("transitional".into()),
                ..Default::default()
            }]);
            let placements = [mk_placement("genkan", 0.0, Rect::new(0.0, y0, 3_000.0, y1))];
            check_intent(&spec, &placements).unwrap().entries[0]
                .status
                .clone()
        };
        assert_eq!(mk(12_000.0, 15_149.0), IntentStatus::Satisfied);
        assert_eq!(mk(0.0, 3_000.0), IntentStatus::Penalty(12_000.0));
    }

    #[test]
    fn non_geometric_declarations_are_noted() {
        let spec = mk_spec(vec![ProgramSpec {
            name: "studio-basement".into(),
            level_m: -4.0,
            character: Some("monolith-os".into()),
            isolation: Some("floating-slab".into()),
            ..Default::default()
        }]);
        let placements = [mk_placement(
            "studio-basement",
            -4.0,
            Rect::new(0.0, 0.0, 10_000.0, 10_000.0),
        )];
        let report = check_intent(&spec, &placements).unwrap();
        assert_eq!(report.entries.len(), 2);
        assert!(
            report
                .entries
                .iter()
                .all(|e| e.status == IntentStatus::Noted)
        );
        assert_eq!(report.total_penalty_mm, 0.0);
    }
}
