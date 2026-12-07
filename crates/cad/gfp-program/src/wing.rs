//! Phase P3.3 (A7 wing grouping): 北/西/東棟等のクラスタを表現
//!
//! design-spec の `program.wing` field を集約し、Wing struct として表現する。
//! 主用途:
//!
//! - **visual axis の "<wing>-wing" ref を resolve**: 例えば "west-wing" を
//!   西棟所属 Space の合計 centroid として座標化
//! - **placement の wing-aware 化** (solver): 北棟は site 北側、西棟は西側 …
//!   というクラスタ配置。cad-coreの上位型へは転写せず、設計条件側で保持する

use cad_core::Project;
use cad_core::Space;
use cad_core::units::Point2D;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::spec::DesignSpec;

/// 1 つの wing (例: 北棟、西棟)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Wing {
    /// wing 名 (例: "north" / "west" / "east" / "south")
    pub name: String,
    /// 所属 program (= Space) 名一覧
    pub spaces: Vec<String>,
}

/// design-spec から wing 集約を取得 (program.wing で grouping)。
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

/// "west-wing" / "east-wing" 等の wing ref を resolve して centroid を返す。
///
/// アルゴリズム:
/// 1. ref が `<wing>-wing` 形式か判定 (例: "west-wing" → wing="west")
/// 2. wing 所属 Space の boundary を全部集めて、点群の centroid を取る
/// 3. 該当 wing が無いか所属 Space に boundary が無ければ None
pub fn resolve_wing_centroid(
    spec: &DesignSpec,
    project: &Project,
    reference: &str,
) -> Option<Point2D> {
    // "<dir>-wing" pattern を抽出
    let wing_name = reference.strip_suffix("-wing")?;

    // wing 所属 program 名を集める
    let wings = collect_wings(spec);
    let wing = wings.iter().find(|w| w.name == wing_name)?;
    if wing.spaces.is_empty() {
        return None;
    }

    // project から該当 Space を find、boundary を集める
    let mut all_points: Vec<Point2D> = Vec::new();
    for space_name in &wing.spaces {
        if let Some(sp) = find_space_by_name(project, space_name) {
            all_points.extend_from_slice(&sp.boundary.points);
        }
    }
    if all_points.is_empty() {
        return None;
    }

    // 合計 centroid (単純平均)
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
                mk_program("d", None), // wing なしは無視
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
        // "-wing" suffix を含まない ref は最初に弾かれる、Project は空で OK
        let spec = DesignSpec::default();
        let project = cad_core::Project::new("test");
        assert!(resolve_wing_centroid(&spec, &project, "courtyard").is_none());
    }
}
