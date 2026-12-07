//! C1: 制約を満たしたことと未解決を区別する。Creo: 設計記録

use gfp_program::spec::{DesignSpec, SiteSpec, VisualAxisSpec};

fn unresolved_axis(from: &str, passes: Vec<String>) {
    let spec = DesignSpec {
        site: SiteSpec {
            dimensions: Some((18.0, 18.0)),
            ..Default::default()
        },
        visual_axes: vec![VisualAxisSpec {
            name: "view".into(),
            from: from.into(),
            to: "east-garden".into(),
            passes,
            ..Default::default()
        }],
        ..Default::default()
    };
    let project = gfp_program::translate(&spec).unwrap();
    let report = gfp_program::check_visual_axes(&spec, &project);
    assert!(
        !report.all_passed,
        "未解決の参照を合格にしない: {:?}",
        report.axes
    );
    assert!(matches!(
        report.axes[0].status,
        gfp_program::AxisStatus::Unresolved { .. }
    ));
}

#[test]
fn unresolved_axis_endpoints_are_not_successful() {
    unresolved_axis("missing-room", vec![]);
}

#[test]
fn unresolved_axis_passes_are_not_successful() {
    unresolved_axis("west-garden", vec!["missing-room".into()]);
}

#[test]
fn zero_length_visual_axis_is_unresolved() {
    let spec = DesignSpec {
        site: SiteSpec {
            dimensions: Some((18.0, 18.0)),
            ..Default::default()
        },
        visual_axes: vec![VisualAxisSpec {
            name: "zero-length".into(),
            from: "west-garden".into(),
            to: "west-garden".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let project = gfp_program::translate(&spec).unwrap();
    let report = gfp_program::check_visual_axes(&spec, &project);
    assert!(!report.all_passed);
    assert!(matches!(
        report.axes[0].status,
        gfp_program::AxisStatus::Unresolved { .. }
    ));
}

#[test]
fn placement_overflow_precedes_soft_scores_at_different_scales() {
    use gfp_program::spec::ProgramSpec;
    // 同じ配置条件を拡大しても、はみ出さない候補を優先する。
    // 旧固定重みではscale=1000のSpecOrderRev（overflow1）が他の0件候補に勝つ。
    for scale in [1.0, 1000.0] {
        let spec = DesignSpec {
            site: SiteSpec {
                dimensions: Some((18.0 * scale, 18.0 * scale)),
                access_side: Some("north".into()),
                ..Default::default()
            },
            programs: [4.0, 49.0, 64.0, 25.0, 36.0]
                .into_iter()
                .enumerate()
                .map(|(i, area)| ProgramSpec {
                    name: format!("room-{i}"),
                    area_tsubo: Some(area * scale * scale / gfp_program::translate::TSUBO_TO_SQM),
                    character: Some("transitional".into()),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let report = gfp_program::solver::solve(&spec, &[], &[]);
        let selected = report.candidates.iter().find(|c| c.selected).unwrap();
        assert!(report.candidates.iter().any(|c| c.overflow_count == 0));
        assert_eq!(
            selected.overflow_count, 0,
            "scale={scale}, {:?}",
            report.candidates
        );
        assert_eq!(report.candidates.iter().filter(|c| c.selected).count(), 1);
    }
}

#[test]
fn visual_axis_detects_obstacle_interior_and_allows_boundary_contact() {
    use cad_core::{Floor, Point2D, Space, SpaceUseType};
    let spec = DesignSpec {
        site: SiteSpec {
            dimensions: Some((18.0, 18.0)),
            ..Default::default()
        },
        visual_axes: vec![VisualAxisSpec {
            name: "west-east".into(),
            from: "west-garden".into(),
            to: "east-garden".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let cases = [
        (
            "through-opposite-vertices",
            vec![(2., 9.), (4., 7.), (6., 9.), (4., 11.)],
            false,
        ),
        (
            "fully-inside",
            vec![(-1., 8.), (19., 8.), (19., 10.), (-1., 10.)],
            false,
        ),
        (
            "along-edge",
            vec![(0., 9.), (18., 9.), (18., 12.), (0., 12.)],
            true,
        ),
        (
            "touch-one-vertex",
            vec![(9., 9.), (11., 11.), (7., 11.)],
            true,
        ),
        (
            "outside",
            vec![(2., 12.), (4., 12.), (4., 14.), (2., 14.)],
            true,
        ),
    ];
    for (label, points, expected_passed) in cases {
        let mut project = gfp_program::translate(&spec).unwrap();
        let mut floor = Floor::new("1F", 0.0, 3000.0);
        floor.spaces.push(Space::new(
            "obstacle",
            points
                .into_iter()
                .map(|(x, y)| Point2D::new(x * 1000., y * 1000.))
                .collect(),
            SpaceUseType::Unknown,
        ));
        project.sites[0].buildings[0].floors.push(floor);
        let report = gfp_program::check_visual_axes(&spec, &project);
        assert_eq!(
            report.all_passed, expected_passed,
            "{label}: {:?}",
            report.axes
        );
    }
}

#[test]
fn visual_axis_floor_uses_design_metres_and_model_millimetres() {
    use cad_core::Point2D;
    use gfp_program::spec::ProgramSpec;

    for level_m in [0.6, -2.5] {
        let mut spec = DesignSpec {
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![ProgramSpec {
                name: "obstacle".into(),
                level_m,
                area_tsubo: Some(1.0),
                ..Default::default()
            }],
            visual_axes: vec![VisualAxisSpec {
                name: "level-view".into(),
                from: "west-garden".into(),
                to: "east-garden".into(),
                floor: Some(level_m),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut project = gfp_program::translate(&spec).unwrap();
        let floor = &mut project.sites[0].buildings[0].floors[0];
        assert_eq!(floor.level, level_m * 1000.0);
        floor.spaces[0].boundary.points = [
            (8000., 8000.),
            (10000., 8000.),
            (10000., 10000.),
            (8000., 10000.),
        ]
        .into_iter()
        .map(|(x, y)| Point2D::new(x, y))
        .collect();

        let matching = gfp_program::check_visual_axes(&spec, &project);
        assert!(
            matches!(
                matching.axes[0].status,
                gfp_program::AxisStatus::Blocked { .. }
            ),
            "level_m={level_m}: {:?}",
            matching.axes
        );
        assert!(!matching.all_passed);

        spec.visual_axes[0].floor = Some(0.0);
        assert!(
            gfp_program::check_visual_axes(&spec, &project).all_passed,
            "other floor is excluded"
        );

        spec.visual_axes[0].floor = None;
        assert_eq!(
            gfp_program::check_visual_axes(&spec, &project).all_passed,
            level_m < 0.0,
            "default checks above-ground floors"
        );
    }
}
