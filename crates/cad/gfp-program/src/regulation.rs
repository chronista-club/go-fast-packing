//! Phase P3.1 + P4.3 (A1 zoning regulation): bcr / far / height-limit check
//!
//! Site の建ぺい率 (bcr) / 容積率 (far) / 高さ制限 (height-limit-m) を超えていない
//! か check し、結果を struct で返す。違反は tracing::warn! でも emit。
//!
//! P4.3 で statutory check (法定選択肢照合) を追加: spec に書かれた bcr/far/height
//! が当該用途地域の法定選択肢 ([`ZoningKind::bcr_options`] 等) に含まれるかを検証。
//! 含まれない値は「法的に存在し得ない都市計画」= spec 自体の誤りとして fail 扱い。
//!
//! ## スコープ外 (P4.3 時点)
//!
//! - **斜線制限 (建基法 56 条)・日影規制 (56 条の 2)**: 鳥籠 (birdcage) の幾何領域
//!   であり gfp-core / kernel が担う。本 module は数値 regulation のみ
//! - 角地 / 防火地域内耐火建築の bcr +10% 緩和 (53 条 3 項)、前面道路幅員による
//!   容積率低減 (52 条 2 項): spec に入力 field が無いため対象外
//!
//! ## P2 stub の制約
//!
//! cad-core の `Building::building_area()` / `total_floor_area()` は `AreaZone`
//! 依存だが、P2 stub では AreaZone を生成していないため使えない (常に 0)。本
//! module は **直接 Space.boundary を集計** する近似値を使う。AreaZone を正し
//! く synthesize するのは Phase P4 以降の課題 (建築面積 = 外壁中心線の水平投影、
//! 厳密には Space 合計とは異なる)。

use cad_core::Project;
use serde::{Deserialize, Serialize};

use crate::spec::SiteSpec;
use crate::zoning::ZoningKind;

/// A1 zoning regulation check の結果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RegulationCheck {
    pub site_area_sqm: f64,
    /// 用途地域 (P3.10 で記録)
    pub zoning: Option<ZoningKind>,
    pub bcr: BcrCheck,
    pub far: FarCheck,
    pub height: HeightCheck,
    /// P4.3: spec 記述値が用途地域の法定選択肢に含まれるかの照合
    pub statutory: ZoningStatutoryCheck,
    /// すべての check が pass (= regulation 全充足) か。statutory も fold される
    pub all_passed: bool,
}

/// P4.3: 用途地域別の法定選択肢照合 (建基法 52 / 53 / 55 条)。
///
/// 各 field の `None` = zoning か対応する spec 値が未指定で判定不能 (= fail 扱いしない)。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ZoningStatutoryCheck {
    pub zoning: Option<ZoningKind>,
    /// spec.bcr が法定選択肢 (`bcr_options`) に含まれるか
    pub bcr_statutory: Option<bool>,
    /// spec.far が法定選択肢 (`far_options`) に含まれるか
    pub far_statutory: Option<bool>,
    /// 低層系のみ: height_limit_m が 10/12 のいずれかに一致するか。
    /// 非低層系 (絶対高さ制限なし) は常に None
    pub height_statutory: Option<bool>,
    /// Some(false) が 1 つでもあれば false
    pub passed: bool,
}

/// 建ぺい率 (Building Coverage Ratio) check
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BcrCheck {
    /// spec で指定された limit (e.g., 0.5 = 50%)
    pub limit_pct: f64,
    /// 1F の Space 合計 (m²、stub 近似)
    pub building_area_sqm: f64,
    /// 実際の比率 = building_area / site_area
    pub actual_pct: f64,
    /// limit_sqm - actual_sqm (正なら余裕、負なら超過)
    pub margin_sqm: f64,
    pub passed: bool,
}

/// 容積率 (Floor Area Ratio) check
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FarCheck {
    pub limit_pct: f64,
    pub total_floor_area_sqm: f64,
    pub actual_pct: f64,
    pub margin_sqm: f64,
    pub passed: bool,
}

/// 高さ制限 check
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HeightCheck {
    pub limit_m: f64,
    pub max_height_m: f64,
    pub margin_m: f64,
    pub passed: bool,
}

/// SiteSpec と translated Project から A1 zoning regulation を check する。
pub fn check_regulation(site_spec: &SiteSpec, project: &Project) -> RegulationCheck {
    let site = project.sites.first();
    let site_area_sqm = site.map(|s| s.site_area()).unwrap_or(0.0);

    let building = site.and_then(|s| s.buildings.first());

    // 1F = level == 0 の Floor、その Space.boundary 合計 = 建築面積 (stub 近似)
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

    // 全 Floor の Space 合計 = 延床面積 (stub 近似、地下も含む)
    let total_floor_area_sqm = building
        .map(|b| {
            b.floors
                .iter()
                .flat_map(|f| f.spaces.iter())
                .map(|sp| sp.floor_area())
                .sum()
        })
        .unwrap_or(0.0);

    // 建物全高 (m) = max(level + height) - min(level)、地下も含めた最大スパン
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
            (max_top - min_bottom) / 1000.0 // mm → m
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

/// P4.3: spec 記述の bcr/far/height_limit が用途地域の法定選択肢に含まれるか照合。
fn statutory_check(site_spec: &SiteSpec) -> ZoningStatutoryCheck {
    let Some(zoning) = site_spec.zoning else {
        // zoning 未指定 → 照合不能、fail 扱いにはしない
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
                area_tsubo: Some(5.0), // ≈16.5 m²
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
        // Site 18×18 = 324 m²、bcr 0.1 → limit 32.4 m²、program 50 坪 ≈ 165 m²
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
        // P3.10 (A1): SiteSpec.zoning が parse 済の場合、 RegulationCheck.zoning にそのまま記録される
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

    // ── P4.3: statutory check (法定選択肢照合) ──────────────────────────────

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
        // 中庭スタジオ相当: 一低 + bcr 50% + far 100% + 高さ 10m → 全て法定選択肢内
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
        // 一低に bcr 70% は法定選択肢 (30/40/50/60) に無い → spec の誤り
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
        // 低層系の絶対高さ制限は 10m or 12m のみ (建基法 55 条)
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
        // zoning 未指定なら照合不能 → 全 field None で passed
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
        // 商業地域に絶対高さ制限は無い → height_statutory は常に None (31m でも fail しない)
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
