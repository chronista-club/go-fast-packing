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

    #[error(
        "A8 material surfaces (external-skin[{n_faces}], internal={has_internal}, details={has_details}) — Wall 実体が translate で未生成のため配布先なし"
    )]
    MaterialSurfaces {
        n_faces: usize,
        has_internal: bool,
        has_details: bool,
    },

    #[error("A10 special feature '{feature}' on '{space}' — free-form タグ未対応")]
    SpecialFeature { space: String, feature: String },

    #[error("A10 soundproofing '{spec}' on '{space}' — 遮音性能 field 未実装")]
    Soundproofing { space: String, spec: String },

    #[error("A10 roof style '{style}' material '{material}' — section.roof 未実装")]
    RoofStyle { style: String, material: String },
}

pub fn emit_warnings(spec: &DesignSpec) -> Vec<UnsupportedFeature> {
    let mut out = Vec::new();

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

    for p in &spec.programs {
        if let Some(w) = &p.wing {
            out.push(UnsupportedFeature::WingGrouping {
                space: p.name.clone(),
                wing: w.clone(),
            });
        }

        if let Some(s) = &p.soundproofing {
            out.push(UnsupportedFeature::Soundproofing {
                space: p.name.clone(),
                spec: s.clone(),
            });
        }

        for f in &p.features {
            out.push(UnsupportedFeature::SpecialFeature {
                space: p.name.clone(),
                feature: f.clone(),
            });
        }
    }

    if let Some(c) = &spec.courtyard {
        out.push(UnsupportedFeature::CourtyardVoid {
            topology: c.topology.clone(),
            depth: c.center_depth_m,
            function: c.function.clone(),
        });
    }

    for axis in &spec.visual_axes {
        out.push(UnsupportedFeature::VisualAxis {
            name: axis.name.clone(),
            from: axis.from.clone(),
            to: axis.to.clone(),
        });
    }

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
