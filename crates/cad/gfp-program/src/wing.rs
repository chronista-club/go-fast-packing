use cad_core::Project;
use cad_core::Space;
use cad_core::units::Point2D;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::spec::DesignSpec;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Wing {
    pub name: String,
    pub spaces: Vec<String>,
}

pub fn collect_wings(spec: &DesignSpec) -> Vec<Wing> {
    let mut by_wing: HashMap<String, Vec<String>> = HashMap::new();
    for prog in &spec.programs {
        if let Some(w) = prog.wing.as_deref() {
            by_wing
                .entry(w.to_string())
                .or_default()
                .push(prog.name.clone());
        }
    }
    let mut wings: Vec<Wing> = by_wing
        .into_iter()
        .map(|(name, spaces)| Wing { name, spaces })
        .collect();
    wings.sort_by(|a, b| a.name.cmp(&b.name));
    wings
}

pub fn resolve_wing_centroid(
    spec: &DesignSpec,
    project: &Project,
    reference: &str,
) -> Option<Point2D> {
    let wing_name = reference.strip_suffix("-wing")?;

    let wings = collect_wings(spec);
    let wing = wings.iter().find(|w| w.name == wing_name)?;
    if wing.spaces.is_empty() {
        return None;
    }

    let mut all_points: Vec<Point2D> = Vec::new();
    for space_name in &wing.spaces {
        if let Some(sp) = find_space_by_name(project, space_name) {
            all_points.extend_from_slice(&sp.boundary.points);
        }
    }
    if all_points.is_empty() {
        return None;
    }

    let n = all_points.len() as f64;
    Some(Point2D {
        x: all_points.iter().map(|p| p.x).sum::<f64>() / n,
        y: all_points.iter().map(|p| p.y).sum::<f64>() / n,
    })
}

fn find_space_by_name<'a>(project: &'a Project, name: &str) -> Option<&'a Space> {
    project
        .sites
        .iter()
        .flat_map(|s| s.buildings.iter())
        .flat_map(|b| b.floors.iter())
        .flat_map(|f| f.spaces.iter())
        .find(|s| s.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::ProgramSpec;
    use crate::translate::translate;

    fn mk_program(name: &str, wing: Option<&str>) -> ProgramSpec {
        ProgramSpec {
            name: name.into(),
            level_m: 0.0,
            area_tsubo: Some(5.0),
            wing: wing.map(String::from),
            ..Default::default()
        }
    }

    #[test]
    fn collect_wings_groups_programs() {
        let spec = DesignSpec {
            programs: vec![
                mk_program("a", Some("north")),
                mk_program("b", Some("north")),
                mk_program("c", Some("west")),
                mk_program("d", None),
            ],
            ..Default::default()
        };
        let wings = collect_wings(&spec);
        assert_eq!(wings.len(), 2);
        let north = wings.iter().find(|w| w.name == "north").unwrap();
        assert_eq!(north.spaces.len(), 2);
    }

    #[test]
    fn resolve_wing_centroid_returns_some_for_known_wing() {
        let spec = DesignSpec {
            site: crate::spec::SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![mk_program("foo", Some("north"))],
            ..Default::default()
        };
        let project = translate(&spec).unwrap();
        let pt = resolve_wing_centroid(&spec, &project, "north-wing");
        assert!(pt.is_some());
    }

    #[test]
    fn resolve_wing_centroid_returns_none_for_unknown_wing() {
        let spec = DesignSpec {
            site: crate::spec::SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![mk_program("foo", Some("north"))],
            ..Default::default()
        };
        let project = translate(&spec).unwrap();
        assert!(resolve_wing_centroid(&spec, &project, "south-wing").is_none());
    }

    #[test]
    fn resolve_wing_centroid_returns_none_for_non_wing_ref() {
        let spec = DesignSpec::default();
        let project = cad_core::Project::new("test");
        assert!(resolve_wing_centroid(&spec, &project, "courtyard").is_none());
    }
}
