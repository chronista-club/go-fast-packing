//! P6.3: feasibility 事前判定。
//!
//! 配置前に spec-side の面積収支を判定する。「どう並べても入らない」spec は
//! 配置の工夫では解けないため、構造化された [`Infeasibility`] として報告する
//! (配置自体は現状互換で続行する)。
//!
//! site 面積は **dimensions 由来** (w×d) を使う — placement 座標系の真実と
//! 一致させるため。spec の `area-tsubo`/`area-sqm` (実測値) とはズレ得る。

use serde::{Deserialize, Serialize};

use super::{PrePlaced, Rect, level_key_mm, pack, program_area_sqm};
use crate::spec::DesignSpec;

/// 配置では解決できない spec-side の超過、および配置中の強制措置の構造化報告。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Infeasibility {
    /// 1F program 面積合計が建ぺい率予算を超過 (どう並べても BCR 違反)
    BcrExceeded {
        limit_sqm: f64,
        programs_sqm: f64,
        excess_sqm: f64,
    },
    /// 全 program 面積合計が容積率予算を超過
    FarExceeded {
        limit_sqm: f64,
        programs_sqm: f64,
        excess_sqm: f64,
    },
    /// (level, wing) の program 合計が wing region の使用可能面積を超過
    WingOverCapacity {
        wing: String,
        level_m: f64,
        region_sqm: f64,
        /// region − 既設 obstacle (courtyard 等) との交差面積
        usable_sqm: f64,
        programs_sqm: f64,
        excess_sqm: f64,
    },
    /// 配置中に region を overflow した (強制配置、旧 tracing::warn の構造化)
    RegionOverflow {
        space: String,
        wing: String,
        level_m: f64,
    },
    /// 矩形 aspect (long/short) が cap を超過 (面積保存を優先して clamp していない)
    AspectExceeded {
        space: String,
        aspect: f64,
        cap: f64,
    },
}

/// 配置前の spec-side feasibility 判定。
pub fn check_feasibility(
    spec: &DesignSpec,
    site_w_mm: f64,
    site_d_mm: f64,
    pre_placed: &[PrePlaced],
) -> Vec<Infeasibility> {
    let mut out = Vec::new();
    let site_area_sqm = site_w_mm * site_d_mm / 1_000_000.0;

    // BCR: 1F (level ≈ 0) の program 面積合計
    if let Some(bcr) = spec.site.bcr {
        let limit_sqm = site_area_sqm * bcr;
        let programs_sqm: f64 = spec
            .programs
            .iter()
            .filter(|p| p.level_m.abs() < 1e-6)
            .map(program_area_sqm)
            .sum();
        if programs_sqm > limit_sqm + 1e-6 {
            out.push(Infeasibility::BcrExceeded {
                limit_sqm,
                programs_sqm,
                excess_sqm: programs_sqm - limit_sqm,
            });
        }
    }

    // FAR: 全 program 面積合計
    if let Some(far) = spec.site.far {
        let limit_sqm = site_area_sqm * far;
        let programs_sqm: f64 = spec.programs.iter().map(program_area_sqm).sum();
        if programs_sqm > limit_sqm + 1e-6 {
            out.push(Infeasibility::FarExceeded {
                limit_sqm,
                programs_sqm,
                excess_sqm: programs_sqm - limit_sqm,
            });
        }
    }

    // Wing capacity: (level, wing) 毎に program 合計 vs region の使用可能面積
    let mut groups: std::collections::BTreeMap<(i64, String), f64> =
        std::collections::BTreeMap::new();
    for prog in &spec.programs {
        let key = (
            level_key_mm(prog.level_m),
            prog.wing.clone().unwrap_or_else(|| "default".to_string()),
        );
        *groups.entry(key).or_default() += program_area_sqm(prog);
    }
    for ((level_key, wing), programs_sqm) in groups {
        let region = pack::wing_region(&wing, site_w_mm, site_d_mm);
        let region_sqm = region.area_sqm();
        let obstacle_sqm: f64 = pre_placed
            .iter()
            .filter(|p| level_key_mm(p.level_m) == level_key)
            .map(|p| intersection_area_sqm(&p.rect, &region))
            .sum();
        let usable_sqm = region_sqm - obstacle_sqm;
        if programs_sqm > usable_sqm + 1e-6 {
            out.push(Infeasibility::WingOverCapacity {
                wing,
                level_m: level_key as f64 / 1000.0,
                region_sqm,
                usable_sqm,
                programs_sqm,
                excess_sqm: programs_sqm - usable_sqm,
            });
        }
    }

    for inf in &out {
        tracing::warn!(?inf, "P6.3: spec-side infeasibility");
    }
    out
}

fn intersection_area_sqm(a: &Rect, b: &Rect) -> f64 {
    let w = (a.x1.min(b.x1) - a.x0.max(b.x0)).max(0.0);
    let h = (a.y1.min(b.y1) - a.y0.max(b.y0)).max(0.0);
    w * h / 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{ProgramSpec, SiteSpec};
    use crate::translate::TSUBO_TO_SQM;

    fn mk_program(name: &str, level_m: f64, area_tsubo: f64, wing: Option<&str>) -> ProgramSpec {
        ProgramSpec {
            name: name.into(),
            level_m,
            area_tsubo: Some(area_tsubo),
            wing: wing.map(Into::into),
            ..Default::default()
        }
    }

    /// courtyard 同値の program 群 (1F 57 坪 = 188.43 m²、全体 91.5 坪 = 302.48 m²)
    fn courtyard_like_spec() -> DesignSpec {
        DesignSpec {
            project_name: "courtyard-like".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                bcr: Some(0.5),
                far: Some(1.0),
                ..Default::default()
            },
            programs: vec![
                mk_program("genkan", 0.0, 3.0, Some("north")),
                mk_program("ldk", 0.0, 20.0, Some("north")),
                mk_program("tea-room", 0.6, 4.5, Some("north")),
                mk_program("bathroom", 0.0, 4.0, Some("west")),
                mk_program("bedroom-study", 0.0, 12.0, Some("west")),
                mk_program("atelier", 0.0, 12.0, Some("east")),
                mk_program("annex", 0.0, 6.0, Some("east")),
                mk_program("studio-basement", -4.0, 30.0, None),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn bcr_infeasibility_reported_for_courtyard_numbers() {
        let spec = courtyard_like_spec();
        let inf = check_feasibility(&spec, 18_000.0, 18_000.0, &[]);
        let bcr: Vec<_> = inf
            .iter()
            .filter(|i| matches!(i, Infeasibility::BcrExceeded { .. }))
            .collect();
        assert_eq!(bcr.len(), 1);
        let Infeasibility::BcrExceeded {
            limit_sqm,
            programs_sqm,
            excess_sqm,
        } = bcr[0]
        else {
            unreachable!()
        };
        assert!((limit_sqm - 162.0).abs() < 1e-6);
        assert!((programs_sqm - 57.0 * TSUBO_TO_SQM).abs() < 1e-6);
        assert!((excess_sqm - 26.43).abs() < 0.05, "excess = {excess_sqm}");
    }

    #[test]
    fn far_within_budget_yields_no_far_infeasibility() {
        // courtyard 全体 302.48 m² < 324 m² → FAR 報告なし
        let spec = courtyard_like_spec();
        let inf = check_feasibility(&spec, 18_000.0, 18_000.0, &[]);
        assert!(
            !inf.iter()
                .any(|i| matches!(i, Infeasibility::FarExceeded { .. }))
        );
    }

    #[test]
    fn wing_over_capacity_reported() {
        // north strip = 18×6 = 108 m² に 40 坪 (132.2 m²) を詰め込む
        let spec = DesignSpec {
            project_name: "t".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![mk_program("big", 0.0, 40.0, Some("north"))],
            ..Default::default()
        };
        let inf = check_feasibility(&spec, 18_000.0, 18_000.0, &[]);
        assert!(matches!(
            inf.as_slice(),
            [Infeasibility::WingOverCapacity { wing, .. }] if wing == "north"
        ));
    }

    #[test]
    fn usable_area_subtracts_obstacle_overlap() {
        // 12×12 site の west strip (4×12 = 48 m²) と courtyard が x 3000-4000,
        // y 3000-9000 で交差 → usable = 48 − 6 = 42 m²。43 m² 相当を要求して超過
        let spec = DesignSpec {
            project_name: "t".into(),
            site: SiteSpec {
                dimensions: Some((12.0, 12.0)),
                ..Default::default()
            },
            programs: vec![mk_program("w", 0.0, 43.0 / TSUBO_TO_SQM, Some("west"))],
            ..Default::default()
        };
        let courtyard = PrePlaced {
            name: "courtyard".into(),
            level_m: 0.0,
            rect: Rect::new(3_000.0, 3_000.0, 9_000.0, 9_000.0),
        };
        let inf = check_feasibility(&spec, 12_000.0, 12_000.0, &[courtyard]);
        let Some(Infeasibility::WingOverCapacity { usable_sqm, .. }) = inf.first() else {
            panic!("WingOverCapacity expected: {inf:?}");
        };
        assert!((usable_sqm - 42.0).abs() < 1e-6, "usable = {usable_sqm}");
    }

    #[test]
    fn feasible_spec_yields_empty_infeasibilities() {
        let spec = DesignSpec {
            project_name: "t".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                bcr: Some(0.5),
                far: Some(1.0),
                ..Default::default()
            },
            programs: vec![mk_program("small", 0.0, 5.0, Some("north"))],
            ..Default::default()
        };
        assert!(check_feasibility(&spec, 18_000.0, 18_000.0, &[]).is_empty());
    }
}
