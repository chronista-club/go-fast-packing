//! Phase P4.2b (A8 素材戦略): forbidden material check
//!
//! design-spec の `materials.forbidden` (negative constraint) を、translate で
//! 配布済みの仕上げ (Space.finishes + BuildingMetadata.primary_material) と照合
//! し、結果を struct で返す。違反は tracing::warn! でも emit。
//!
//! ## マッチ規則
//!
//! kebab-case の **完全一致** のみ。部分一致は "aluminum-window-frame" vs
//! "window" のような偽陽性を生むため採用しない (design-spec 側の語彙は
//! kebab-case で統一されている前提)。

use cad_core::Project;
use serde::{Deserialize, Serialize};

use crate::spec::MaterialsSpec;

/// A8 forbidden material check の結果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MaterialCheck {
    /// spec で宣言された禁止素材 (kebab-case)
    pub forbidden: Vec<String>,
    /// 配布済み素材のうち forbidden に一致したもの
    pub violations: Vec<MaterialViolation>,
    /// violations が空なら true
    pub all_passed: bool,
}

/// forbidden 違反 1 件。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialViolation {
    /// 違反した Space 名 (Primary 違反時は Building 名)
    pub space: String,
    /// 所属 Floor 名 (Primary 違反時は None)
    pub floor: Option<String>,
    pub surface: MaterialSurface,
    /// forbidden に一致した素材名
    pub material: String,
}

/// 違反素材がどの面に配布されていたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaterialSurface {
    Floor,
    Wall,
    /// BuildingMetadata.primary_material
    Primary,
}

/// 配布済み finishes + primary_material を forbidden list と照合する。
pub fn check_materials(materials: Option<&MaterialsSpec>, project: &Project) -> MaterialCheck {
    let forbidden: Vec<String> = materials.map(|m| m.forbidden.clone()).unwrap_or_default();

    let mut violations = Vec::new();
    if !forbidden.is_empty() {
        let is_forbidden = |m: &str| forbidden.iter().any(|f| f == m);

        for site in &project.sites {
            for building in &site.buildings {
                // primary_material の照合
                if let Some(primary) = &building.metadata.primary_material
                    && is_forbidden(primary)
                {
                    violations.push(MaterialViolation {
                        space: building.name.clone(),
                        floor: None,
                        surface: MaterialSurface::Primary,
                        material: primary.clone(),
                    });
                }

                // 各 Space の床・壁 finish の照合
                for floor in &building.floors {
                    for space in &floor.spaces {
                        let surfaces = [
                            (MaterialSurface::Floor, &space.finishes.floor),
                            (MaterialSurface::Wall, &space.finishes.wall),
                        ];
                        for (surface, finish) in surfaces {
                            let Some(material) =
                                finish.as_ref().and_then(|f| f.material.as_deref())
                            else {
                                continue;
                            };
                            if is_forbidden(material) {
                                violations.push(MaterialViolation {
                                    space: space.name.clone(),
                                    floor: Some(floor.name.clone()),
                                    surface,
                                    material: material.to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    for v in &violations {
        tracing::warn!(
            space = %v.space,
            floor = ?v.floor,
            surface = ?v.surface,
            material = %v.material,
            "A8 forbidden material violation"
        );
    }

    let all_passed = violations.is_empty();
    MaterialCheck {
        forbidden,
        violations,
        all_passed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{DesignSpec, MaterialsSpec, ProgramSpec, SiteSpec};
    use crate::translate::translate;

    fn mk_spec(material_floor: Option<&str>, forbidden: Vec<&str>) -> DesignSpec {
        DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![ProgramSpec {
                name: "tea-room".into(),
                level_m: 0.0,
                area_tsubo: Some(4.0),
                material_floor: material_floor.map(Into::into),
                ..Default::default()
            }],
            materials: Some(MaterialsSpec {
                forbidden: forbidden.into_iter().map(Into::into).collect(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn forbidden_match_reports_violation() {
        let spec = mk_spec(Some("tatami"), vec!["tatami"]);
        let project = translate(&spec).unwrap();
        let check = check_materials(spec.materials.as_ref(), &project);
        assert!(!check.all_passed);
        assert_eq!(check.violations.len(), 1);
        let v = &check.violations[0];
        assert_eq!(v.space, "tea-room");
        assert_eq!(v.surface, MaterialSurface::Floor);
        assert_eq!(v.material, "tatami");
        assert_eq!(v.floor.as_deref(), Some("1F"));
    }

    #[test]
    fn forbidden_without_match_passes() {
        let spec = mk_spec(Some("tatami"), vec!["siding"]);
        let project = translate(&spec).unwrap();
        let check = check_materials(spec.materials.as_ref(), &project);
        assert!(check.all_passed);
        assert!(check.violations.is_empty());
        assert_eq!(check.forbidden, vec!["siding"]);
    }

    #[test]
    fn no_materials_spec_passes() {
        let mut spec = mk_spec(Some("tatami"), vec![]);
        spec.materials = None;
        let project = translate(&spec).unwrap();
        let check = check_materials(None, &project);
        assert!(check.all_passed);
        assert!(check.forbidden.is_empty());
    }

    #[test]
    fn primary_material_checked_against_forbidden() {
        let mut spec = mk_spec(None, vec!["siding"]);
        spec.materials.as_mut().unwrap().primary = Some("siding".into());
        let project = translate(&spec).unwrap();
        let check = check_materials(spec.materials.as_ref(), &project);
        assert!(!check.all_passed);
        assert_eq!(check.violations.len(), 1);
        assert_eq!(check.violations[0].surface, MaterialSurface::Primary);
        assert_eq!(check.violations[0].floor, None);
    }

    #[test]
    fn exact_match_only_no_partial() {
        // 部分一致しない: forbidden "window" は "aluminum-window-frame" に当たらない
        let spec = mk_spec(Some("aluminum-window-frame"), vec!["window"]);
        let project = translate(&spec).unwrap();
        let check = check_materials(spec.materials.as_ref(), &project);
        assert!(check.all_passed);
    }
}
