//! C2: 中庭は床を持たない空隙。Creo: 設計記録

use cad_core::{GfpProject, Project};
use gfp_program::{DesignSpec, Infeasibility};

fn sample() -> (DesignSpec, Project, gfp_program::SolverReport) {
    let spec = gfp_program::parse_design_spec(include_str!(
        "../../../../sample/courtyard-house/design-spec.kdl"
    ))
    .unwrap();
    let (project, report) = gfp_program::translate_with_report(&spec).unwrap();
    (spec, project, report)
}

#[test]
fn courtyard_keeps_void_semantics_through_json_and_kdl() {
    let (_, project, _) = sample();
    let restored: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
    let building = &restored.sites[0].buildings[0];
    let kdl = club_kdl::to_string(&GfpProject::new("round-trip", building.clone())).unwrap();
    let restored: GfpProject = club_kdl::from_str(&kdl).unwrap();
    let courtyard = restored
        .building
        .floors
        .iter()
        .flat_map(|f| &f.spaces)
        .find(|s| s.name == "courtyard")
        .unwrap();
    assert_eq!(courtyard.use_type.as_str(), "void");
    assert!(!courtyard.is_habitable);
    assert_eq!(courtyard.area(), 36.0, "空隙の輪郭面積は失わない");
}

#[test]
fn courtyard_is_excluded_from_floor_totals_and_regulation_estimates() {
    let (spec, project, report) = sample();
    let regulation = gfp_program::check_regulation(&spec.site, &project);
    let bcr_programs = report
        .infeasibilities
        .iter()
        .find_map(|i| match i {
            Infeasibility::BcrExceeded { programs_sqm, .. } => Some(*programs_sqm),
            _ => None,
        })
        .unwrap();
    assert!((regulation.bcr.building_area_sqm - bcr_programs).abs() < 1e-6);
    let expected = 91.5 * gfp_program::translate::TSUBO_TO_SQM;
    assert!((regulation.far.total_floor_area_sqm - expected).abs() < 1e-6);
    let floors = &project.sites[0].buildings[0].floors;
    assert!((floors.iter().map(|f| f.total_space_area()).sum::<f64>() - expected).abs() < 1e-6);
    assert!(
        (floors
            .iter()
            .flat_map(|f| f.floor_area_by_use().into_values())
            .sum::<f64>()
            - expected)
            .abs()
            < 1e-6
    );
}

#[test]
fn courtyard_does_not_fill_glb_or_stl_with_a_floor() {
    let (_, project, _) = sample();
    let building = &project.sites[0].buildings[0];
    let mut rooms_only = building.clone();
    for floor in &mut rooms_only.floors {
        floor.spaces.retain(|s| s.name != "courtyard");
    }
    assert!(
        cad_gltf::export_building(building).0 == cad_gltf::export_building(&rooms_only).0,
        "GLBに中庭の床を生成しない"
    );
    assert!(
        cad_gltf::export_building_stl(building, 10.0)
            == cad_gltf::export_building_stl(&rooms_only, 10.0),
        "STLに中庭の床を生成しない"
    );
}

#[test]
fn dxf_identifies_void_without_a_room_floor_quantity() {
    let (_, project, _) = sample();
    for exporter in [
        cad_dxf::DxfExporter::for_autocad(),
        cad_dxf::DxfExporter::for_jwcad(),
    ] {
        let mut out = Vec::new();
        exporter
            .export(&project.sites[0].buildings[0], &mut out)
            .unwrap();
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("VOID"));
        assert!(!text.contains("36.0sqm"), "中庭を室床面積として表示しない");
    }
}

#[test]
fn courtyard_does_not_block_a_visual_axis_even_without_passes() {
    use gfp_program::spec::{
        CourtyardSpec, SectionFloorSpec, SectionSpec, SiteSpec, VisualAxisSpec,
    };
    let spec = DesignSpec {
        site: SiteSpec {
            dimensions: Some((18.0, 18.0)),
            ..Default::default()
        },
        courtyard: Some(CourtyardSpec::default()),
        section: Some(SectionSpec {
            floor: Some(SectionFloorSpec {
                levels_m: vec![0.0],
                ..Default::default()
            }),
            ..Default::default()
        }),
        visual_axes: vec![VisualAxisSpec {
            name: "across-courtyard".into(),
            from: "west-garden".into(),
            to: "east-garden".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let project = gfp_program::translate(&spec).unwrap();
    let axes = gfp_program::check_visual_axes(&spec, &project);
    assert!(
        matches!(axes.axes[0].status, gfp_program::AxisStatus::Passed),
        "{:?}",
        axes.axes
    );
}

#[test]
fn courtyard_without_a_ground_floor_program_is_not_dropped() {
    let spec = DesignSpec {
        site: gfp_program::spec::SiteSpec {
            dimensions: Some((18.0, 18.0)),
            ..Default::default()
        },
        courtyard: Some(Default::default()),
        ..Default::default()
    };
    let project = gfp_program::translate(&spec).unwrap();
    let floors = &project.sites[0].buildings[0].floors;
    assert!(
        floors
            .iter()
            .any(|f| f.level == 0.0 && f.spaces.iter().any(|s| s.name == "courtyard"))
    );
}
