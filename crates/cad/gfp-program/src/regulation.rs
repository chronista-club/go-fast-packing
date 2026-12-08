use cad_core::Project;
use serde::{Deserialize, Serialize};

use crate::spec::SiteSpec;
use crate::zoning::ZoningKind;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RegulationCheck {
    pub site_area_sqm: f64,
    pub zoning: Option<ZoningKind>,
    pub bcr: BcrCheck,
    pub far: FarCheck,
    pub height: HeightCheck,
    pub statutory: ZoningStatutoryCheck,
    pub all_passed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ZoningStatutoryCheck {
    pub zoning: Option<ZoningKind>,
    pub bcr_statutory: Option<bool>,
    pub far_statutory: Option<bool>,
    pub height_statutory: Option<bool>,
    pub passed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BcrCheck {
    pub limit_pct: f64,
    pub building_area_sqm: f64,
    pub actual_pct: f64,
    pub margin_sqm: f64,
    pub passed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FarCheck {
    pub limit_pct: f64,
    pub total_floor_area_sqm: f64,
    pub actual_pct: f64,
    pub margin_sqm: f64,
    pub passed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HeightCheck {
    pub limit_m: f64,
    pub max_height_m: f64,
    pub margin_m: f64,
    pub passed: bool,
}

pub fn check_regulation(site_spec: &SiteSpec, project: &Project) -> RegulationCheck {
    let site = project.sites.first();
    let site_area_sqm = site.map(|s| s.site_area()).unwrap_or(0.0);

    let building = site.and_then(|s| s.buildings.first());

    let building_area_sqm = building
        .map(|b| {
            b.floors
                .iter()
                .filter(|f| f.level.abs() < 1e-3)
                .flat_map(|f| f.spaces.iter())
                .map(|sp| sp.floor_area())
                .sum()
        })
        .unwrap_or(0.0);

    let total_floor_area_sqm = building
        .map(|b| {
            b.floors
                .iter()
                .flat_map(|f| f.spaces.iter())
                .map(|sp| sp.floor_area())
                .sum()
        })
        .unwrap_or(0.0);

    let max_height_m = building
        .map(|b| {
            if b.floors.is_empty() {
                return 0.0;
            }
            let max_top = b
                .floors
                .iter()
                .map(|f| f.level + f.height)
                .fold(f64::NEG_INFINITY, f64::max);
            let min_bottom = b
                .floors
                .iter()
                .map(|f| f.level)
                .fold(f64::INFINITY, f64::min);
            (max_top - min_bottom) / 1000.0
        })
        .unwrap_or(0.0);

    let bcr = bcr_check(site_spec.bcr, site_area_sqm, building_area_sqm);
    let far = far_check(site_spec.far, site_area_sqm, total_floor_area_sqm);
    let height = height_check(site_spec.height_limit_m, max_height_m);
    let statutory = statutory_check(site_spec);

    let bcr_passed = site_spec.bcr.is_none() || bcr.passed;
    let far_passed = site_spec.far.is_none() || far.passed;
    let height_passed = site_spec.height_limit_m.is_none() || height.passed;
    let all_passed = bcr_passed && far_passed && height_passed && statutory.passed;

    emit_violations(&bcr, &far, &height, bcr_passed, far_passed, height_passed);

    RegulationCheck {
        site_area_sqm,
        zoning: site_spec.zoning,
        bcr,
        far,
        height,
        statutory,
        all_passed,
    }
}

fn statutory_check(site_spec: &SiteSpec) -> ZoningStatutoryCheck {
    let Some(zoning) = site_spec.zoning else {
        return ZoningStatutoryCheck {
            passed: true,
            ..Default::default()
        };
    };

    let contains = |options: &[f64], x: f64| options.iter().any(|o| (o - x).abs() < 1e-6);

    let bcr_statutory = site_spec.bcr.map(|x| contains(zoning.bcr_options(), x));
    let far_statutory = site_spec.far.map(|x| contains(zoning.far_options(), x));
    let height_statutory = zoning
        .absolute_height_options_m()
        .and_then(|options| site_spec.height_limit_m.map(|x| contains(options, x)));

    let passed = [bcr_statutory, far_statutory, height_statutory]
        .iter()
        .all(|s| *s != Some(false));

    if bcr_statutory == Some(false) {
        tracing::warn!(
            zoning = %zoning,
            bcr = ?site_spec.bcr,
            options = ?zoning.bcr_options(),
            "A1 statutory violation (bcr が当該用途地域の法定選択肢に無い)"
        );
    }
    if far_statutory == Some(false) {
        tracing::warn!(
            zoning = %zoning,
            far = ?site_spec.far,
            options = ?zoning.far_options(),
            "A1 statutory violation (far が当該用途地域の法定選択肢に無い)"
        );
    }
    if height_statutory == Some(false) {
        tracing::warn!(
            zoning = %zoning,
            height_limit_m = ?site_spec.height_limit_m,
            "A1 statutory violation (低層系の絶対高さ制限は 10m/12m のみ)"
        );
    }

    ZoningStatutoryCheck {
        zoning: Some(zoning),
        bcr_statutory,
        far_statutory,
        height_statutory,
        passed,
    }
}

fn bcr_check(limit: Option<f64>, site_area_sqm: f64, building_area_sqm: f64) -> BcrCheck {
    let Some(limit) = limit else {
        return BcrCheck::default();
    };
    let limit_sqm = site_area_sqm * limit;
    let margin = limit_sqm - building_area_sqm;
    BcrCheck {
        limit_pct: limit,
        building_area_sqm,
        actual_pct: if site_area_sqm > 0.0 {
            building_area_sqm / site_area_sqm
        } else {
            0.0
        },
        margin_sqm: margin,
        passed: margin >= 0.0,
    }
}

fn far_check(limit: Option<f64>, site_area_sqm: f64, total_floor_area_sqm: f64) -> FarCheck {
    let Some(limit) = limit else {
        return FarCheck::default();
    };
    let limit_sqm = site_area_sqm * limit;
    let margin = limit_sqm - total_floor_area_sqm;
    FarCheck {
        limit_pct: limit,
        total_floor_area_sqm,
        actual_pct: if site_area_sqm > 0.0 {
            total_floor_area_sqm / site_area_sqm
        } else {
            0.0
        },
        margin_sqm: margin,
        passed: margin >= 0.0,
    }
}

fn height_check(limit: Option<f64>, max_height_m: f64) -> HeightCheck {
    let Some(limit) = limit else {
        return HeightCheck::default();
    };
    let margin = limit - max_height_m;
    HeightCheck {
        limit_m: limit,
        max_height_m,
        margin_m: margin,
        passed: margin >= 0.0,
    }
}

fn emit_violations(
    bcr: &BcrCheck,
    far: &FarCheck,
    height: &HeightCheck,
    bcr_passed: bool,
    far_passed: bool,
    height_passed: bool,
) {
    if !bcr_passed {
        tracing::warn!(
            limit_pct = bcr.limit_pct,
            actual_pct = bcr.actual_pct,
            margin_sqm = bcr.margin_sqm,
            "A1 BCR violation (建築面積が建ぺい率を超過)"
        );
    }
    if !far_passed {
        tracing::warn!(
            limit_pct = far.limit_pct,
            actual_pct = far.actual_pct,
            margin_sqm = far.margin_sqm,
            "A1 FAR violation (延床面積が容積率を超過)"
        );
    }
    if !height_passed {
        tracing::warn!(
            limit_m = height.limit_m,
            actual_m = height.max_height_m,
            margin_m = height.margin_m,
            "A1 Height violation (建物高さが制限を超過)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{DesignSpec, ProgramSpec, SiteSpec};
    use crate::translate::translate;

    fn mk_site_spec(bcr: Option<f64>, far: Option<f64>, height: Option<f64>) -> SiteSpec {
        SiteSpec {
            dimensions: Some((18.0, 18.0)),
            bcr,
            far,
            height_limit_m: height,
            ..Default::default()
        }
    }

    fn mk_spec(programs: Vec<ProgramSpec>, site: SiteSpec) -> DesignSpec {
        DesignSpec {
            project_name: "test".into(),
            site,
            programs,
            ..Default::default()
        }
    }

    #[test]
    fn all_passed_when_under_limits() {
        let spec = mk_spec(
            vec![ProgramSpec {
                name: "small".into(),
                level_m: 0.0,
                area_tsubo: Some(5.0),
                ..Default::default()
            }],
            mk_site_spec(Some(0.5), Some(1.0), Some(10.0)),
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert!(reg.all_passed);
        assert!(reg.bcr.passed);
        assert!(reg.far.passed);
        assert!(reg.height.passed);
    }

    #[test]
    fn bcr_violation_when_oversized() {
        let spec = mk_spec(
            vec![ProgramSpec {
                name: "huge".into(),
                level_m: 0.0,
                area_tsubo: Some(50.0),
                ..Default::default()
            }],
            mk_site_spec(Some(0.1), Some(2.0), Some(10.0)),
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert!(!reg.all_passed);
        assert!(!reg.bcr.passed);
        assert!(reg.bcr.margin_sqm < 0.0);
    }

    #[test]
    fn zoning_is_recorded_in_check_result() {
        let spec = mk_spec(
            vec![ProgramSpec {
                name: "small".into(),
                level_m: 0.0,
                area_tsubo: Some(5.0),
                ..Default::default()
            }],
            SiteSpec {
                dimensions: Some((18.0, 18.0)),
                zoning: Some(ZoningKind::Type1LowResidential),
                bcr: Some(0.5),
                far: Some(1.0),
                height_limit_m: Some(10.0),
                ..Default::default()
            },
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert_eq!(reg.zoning, Some(ZoningKind::Type1LowResidential));
        assert!(reg.all_passed);
    }

    #[test]
    fn no_regulation_means_passed() {
        let spec = mk_spec(
            vec![ProgramSpec {
                name: "any".into(),
                level_m: 0.0,
                area_tsubo: Some(100.0),
                ..Default::default()
            }],
            SiteSpec {
                dimensions: Some((18.0, 18.0)),
                bcr: None,
                far: None,
                height_limit_m: None,
                ..Default::default()
            },
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert!(reg.all_passed);
    }

    fn mk_zoned_site(
        zoning: Option<ZoningKind>,
        bcr: Option<f64>,
        far: Option<f64>,
        height: Option<f64>,
    ) -> SiteSpec {
        SiteSpec {
            dimensions: Some((18.0, 18.0)),
            zoning,
            bcr,
            far,
            height_limit_m: height,
            ..Default::default()
        }
    }

    fn small_program() -> Vec<ProgramSpec> {
        vec![ProgramSpec {
            name: "small".into(),
            level_m: 0.0,
            area_tsubo: Some(5.0),
            ..Default::default()
        }]
    }

    #[test]
    fn courtyard_statutory_passes() {
        let spec = mk_spec(
            small_program(),
            mk_zoned_site(
                Some(ZoningKind::Type1LowResidential),
                Some(0.5),
                Some(1.0),
                Some(10.0),
            ),
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert_eq!(reg.statutory.bcr_statutory, Some(true));
        assert_eq!(reg.statutory.far_statutory, Some(true));
        assert_eq!(reg.statutory.height_statutory, Some(true));
        assert!(reg.statutory.passed);
        assert!(reg.all_passed);
    }

    #[test]
    fn bcr_outside_statutory_options_fails() {
        let spec = mk_spec(
            small_program(),
            mk_zoned_site(Some(ZoningKind::Type1LowResidential), Some(0.7), None, None),
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert_eq!(reg.statutory.bcr_statutory, Some(false));
        assert!(!reg.statutory.passed);
        assert!(
            !reg.all_passed,
            "statutory 違反は all_passed に fold される"
        );
    }

    #[test]
    fn height_13m_in_low_rise_fails() {
        let spec = mk_spec(
            small_program(),
            mk_zoned_site(
                Some(ZoningKind::CountrysideResidential),
                None,
                None,
                Some(13.0),
            ),
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert_eq!(reg.statutory.height_statutory, Some(false));
        assert!(!reg.all_passed);
    }

    #[test]
    fn no_zoning_skips_statutory() {
        let spec = mk_spec(
            small_program(),
            mk_zoned_site(None, Some(0.7), Some(9.9), Some(13.0)),
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert_eq!(reg.statutory.bcr_statutory, None);
        assert_eq!(reg.statutory.far_statutory, None);
        assert_eq!(reg.statutory.height_statutory, None);
        assert!(reg.statutory.passed);
    }

    #[test]
    fn height_statutory_none_for_non_low_rise() {
        let spec = mk_spec(
            small_program(),
            mk_zoned_site(
                Some(ZoningKind::Commercial),
                Some(0.8),
                Some(4.0),
                Some(31.0),
            ),
        );
        let project = translate(&spec).unwrap();
        let reg = check_regulation(&spec.site, &project);
        assert_eq!(reg.statutory.height_statutory, None);
        assert!(reg.statutory.passed);
    }
}
