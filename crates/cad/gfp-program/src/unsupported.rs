//! backlog A1-A10 のうち **未対応の残項目** を warning として列挙する。
//!
//! P3/P4 で対応済みの項目は warning から撤去済み:
//! A1 statutory (P4.3) / A3 ramp (P3.9) / A4 level range (P4.1) /
//! A8 forbidden (P4.2b)。solver は実装済み。A5/A6/A7は残る幾何・探索・保存の
//! 制約をwarningに残し、型・配置・照合の対応済み部分と区別する。
//!
//! 詳細: `docs/DESIGN-SPEC-MAPPING.md` § C / 設計記録

use crate::spec::DesignSpec;
use crate::zoning::ZoningKind;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum UnsupportedFeature {
    #[error(
        "A1 zoning regulation (bcr={bcr:?}, far={far:?}, height={height_m:?}m) — 面積予算の事前判定と生成後の近似検証に対応。違反時も診断用配置を返し、自動的に条件を満たす再設計はしない"
    )]
    SiteRegulation {
        bcr: Option<f64>,
        far: Option<f64>,
        height_m: Option<f64>,
        zoning: Option<ZoningKind>,
    },

    // A2 character / isolation — P5.2 で対応済 (solver::intent::check_intent)

    // A4 level range — P4.1 で対応済 (cad_core::Space.level_range)
    #[error(
        "A5 courtyard (topology={topology}, depth={depth}m, function={function}) — Void として保持、輪郭は中央6×6m固定。地形・深さ・植栽の詳細生成は未対応"
    )]
    CourtyardVoid {
        topology: String,
        depth: f64,
        function: String,
    },

    #[error(
        "A6 visual axis '{name}' ({from} → {to}) — 整列はsoft、参照と遮蔽は生成後に検証。軸の成立を保証する候補探索は未対応"
    )]
    VisualAxis {
        name: String,
        from: String,
        to: String,
    },

    #[error(
        "A7 wing grouping '{wing}' on '{space}' — 棟別配置と重心参照は対応済み。cad-core単体での上位グループ保存は未対応"
    )]
    WingGrouping { space: String, wing: String },

    // A8 forbidden material — P4.2b で対応済 (material_check::check_materials)
    #[error(
        "A8 material surfaces (external-skin[{n_faces}], internal={has_internal}, details={has_details}) — Wall 実体が translate で未生成のため配布先なし"
    )]
    MaterialSurfaces {
        n_faces: usize,
        has_internal: bool,
        has_details: bool,
    },

    // A9 design intent — P5.1 で対応済 (cad_core::Project.design_intent に persist)
    #[error("A10 special feature '{feature}' on '{space}' — free-form タグ未対応")]
    SpecialFeature { space: String, feature: String },

    #[error("A10 soundproofing '{spec}' on '{space}' — 遮音性能 field 未実装")]
    Soundproofing { space: String, spec: String },

    #[error("A10 roof style '{style}' material '{material}' — section.roof 未実装")]
    RoofStyle { style: String, material: String },
}

/// DesignSpec を walk して未対応項目を列挙する。
pub fn emit_warnings(spec: &DesignSpec) -> Vec<UnsupportedFeature> {
    let mut out = Vec::new();

    // A1: zoning + bcr/far/height-limit
    if spec.site.bcr.is_some()
        || spec.site.far.is_some()
        || spec.site.height_limit_m.is_some()
        || spec.site.zoning.is_some()
    {
        out.push(UnsupportedFeature::SiteRegulation {
            bcr: spec.site.bcr,
            far: spec.site.far,
            height_m: spec.site.height_limit_m,
            zoning: spec.site.zoning,
        });
    }

    // A9 design intent — P5.1 で対応済 (translate::build_design_intent)

    // programs walk
    for p in &spec.programs {
        // A2 character / isolation — P5.2 で対応済 (測定可能分は intent penalty、
        // 美学的宣言は IntentStatus::Noted として SolverReport.intent に記録)

        // A3 ramp connector — P3.9 で対応済 (translate::build_ramp_connectors)

        // A4 level range — P4.1 で対応済 (translate::build_space が Space.level_range に変換)

        // A7 wing grouping
        if let Some(w) = &p.wing {
            out.push(UnsupportedFeature::WingGrouping {
                space: p.name.clone(),
                wing: w.clone(),
            });
        }

        // A10 soundproofing
        if let Some(s) = &p.soundproofing {
            out.push(UnsupportedFeature::Soundproofing {
                space: p.name.clone(),
                spec: s.clone(),
            });
        }

        // A10 features (each as separate warning)
        for f in &p.features {
            out.push(UnsupportedFeature::SpecialFeature {
                space: p.name.clone(),
                feature: f.clone(),
            });
        }
    }

    // A5 courtyard
    if let Some(c) = &spec.courtyard {
        out.push(UnsupportedFeature::CourtyardVoid {
            topology: c.topology.clone(),
            depth: c.center_depth_m,
            function: c.function.clone(),
        });
    }

    // A6 visual axes
    for axis in &spec.visual_axes {
        out.push(UnsupportedFeature::VisualAxis {
            name: axis.name.clone(),
            from: axis.from.clone(),
            to: axis.to.clone(),
        });
    }

    // A8 — forbidden は P4.2b で対応済 (material_check)。external-skin / internal /
    // details は Wall 実体が translate で未生成のため、配布先が無いことを可視化する
    if let Some(m) = &spec.materials {
        let has_internal = m.internal.wall_base.is_some()
            || m.internal.wall_accent.is_some()
            || m.internal.ceiling.is_some();
        let has_details = !m.details.metal.is_empty()
            || !m.details.wood.is_empty()
            || !m.details.paper.is_empty();
        if !m.external_skin.is_empty() || has_internal || has_details {
            out.push(UnsupportedFeature::MaterialSurfaces {
                n_faces: m.external_skin.len(),
                has_internal,
                has_details,
            });
        }
    }

    // A10 roof
    if let Some(s) = &spec.section
        && let Some(r) = &s.roof
        && (r.style.is_some() || r.material.is_some())
    {
        out.push(UnsupportedFeature::RoofStyle {
            style: r.style.clone().unwrap_or_default(),
            material: r.material.clone().unwrap_or_default(),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::ProgramSpec;

    #[test]
    fn level_end_no_longer_emits_warning() {
        // P4.1: A4 は対応済みなので level_end_m があっても warning は出ない
        let spec = DesignSpec {
            project_name: "test".into(),
            programs: vec![ProgramSpec {
                name: "ldk".into(),
                level_m: 0.0,
                level_end_m: Some(0.6),
                ..Default::default()
            }],
            ..Default::default()
        };
        let warnings = emit_warnings(&spec);
        assert!(
            warnings
                .iter()
                .all(|w| !w.to_string().contains("A4 level range")),
            "A4 warning should be gone: {warnings:?}"
        );
    }

    #[test]
    fn forbidden_no_longer_warned_but_surfaces_are() {
        // P4.2b: forbidden は check_materials に昇格 → warning から消える。
        // 代わりに external-skin / internal / details は MaterialSurfaces 1 件に集約
        use crate::spec::{FaceMaterial, MaterialsSpec};
        let spec = DesignSpec {
            project_name: "test".into(),
            materials: Some(MaterialsSpec {
                forbidden: vec!["siding".into(), "vinyl-cloth".into()],
                external_skin: vec![FaceMaterial {
                    face: "north".into(),
                    finish: Some("cedar-formwork".into()),
                    opening: None,
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        let warnings = emit_warnings(&spec);
        let a8: Vec<String> = warnings
            .iter()
            .map(|w| w.to_string())
            .filter(|s| s.contains("A8"))
            .collect();
        assert_eq!(
            a8.len(),
            1,
            "A8 warning should be MaterialSurfaces only: {a8:?}"
        );
        assert!(a8[0].contains("external-skin[1]"));
        assert!(!a8[0].contains("forbidden"));
    }
}
