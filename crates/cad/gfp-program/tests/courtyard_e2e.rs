//! P6.5: 中庭スタジオ住宅サンプル (`sample/courtyard-house/design-spec.kdl`) の E2E 受け入れテスト。
//!
//! `sample/courtyard-house/design-spec.kdl` を parse → translate (P6 solver) し、
//! P6 で確立した invariant を固定する。sample か solver を変えてこれが壊れたら、
//! 期待値の更新は意図的な判断として行うこと。

use gfp_program::{Infeasibility, SolverReport};

fn load() -> (gfp_program::DesignSpec, cad_core::Project, SolverReport) {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../sample/courtyard-house/design-spec.kdl"
    );
    let kdl = std::fs::read_to_string(path).expect("sample design-spec.kdl");
    let spec = gfp_program::parse_design_spec(&kdl).expect("parse");
    let (project, report) = gfp_program::translate_with_report(&spec).expect("translate");
    (spec, project, report)
}

#[test]
fn courtyard_all_spaces_have_rect_boundaries() {
    let (_, project, _) = load();
    for floor in &project.sites[0].buildings[0].floors {
        for space in &floor.spaces {
            assert_eq!(
                space.boundary.points.len(),
                4,
                "{} ({}) は矩形 boundary を持つ",
                space.name,
                floor.name
            );
        }
    }
}

#[test]
fn courtyard_no_overlap_on_any_floor() {
    let (_, project, _) = load();
    for floor in &project.sites[0].buildings[0].floors {
        let rects: Vec<_> = floor
            .spaces
            .iter()
            .map(|s| {
                let xs: Vec<f64> = s.boundary.points.iter().map(|p| p.x).collect();
                let ys: Vec<f64> = s.boundary.points.iter().map(|p| p.y).collect();
                let aabb = (
                    xs.iter().copied().fold(f64::MAX, f64::min),
                    ys.iter().copied().fold(f64::MAX, f64::min),
                    xs.iter().copied().fold(f64::MIN, f64::max),
                    ys.iter().copied().fold(f64::MIN, f64::max),
                );
                (s.name.as_str(), aabb)
            })
            .collect();
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let (a, b) = (rects[i].1, rects[j].1);
                let overlap = a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3;
                assert!(
                    !overlap,
                    "{}: {} と {} が overlap",
                    floor.name, rects[i].0, rects[j].0
                );
            }
        }
    }
}

#[test]
fn courtyard_ldk_fits_north_strip() {
    let (_, _, report) = load();
    let ldk = report
        .placements
        .iter()
        .find(|p| p.space == "ldk")
        .expect("ldk placement");
    // region-fit 矩形: ≈11.02m × 6.0m、north strip (y 12000-18000) 内
    assert!(
        (ldk.rect.w() - 11_019.28).abs() < 1.0,
        "w = {}",
        ldk.rect.w()
    );
    assert!((ldk.rect.h() - 6_000.0).abs() < 1e-6);
    assert!(ldk.rect.y0 >= 12_000.0 - 1e-6 && ldk.rect.y1 <= 18_000.0 + 1e-6);
    assert!(ldk.rect.x0 >= -1e-6 && ldk.rect.x1 <= 18_000.0 + 1e-6);
}

#[test]
fn courtyard_bcr_infeasibility_minus_26_43() {
    // spec 自体が 1F で BCR 超過 (188.43 > 162 m²) — これがちょうど 1 件だけ出る
    let (_, _, report) = load();
    assert_eq!(
        report.infeasibilities.len(),
        1,
        "infeasibilities: {:?}",
        report.infeasibilities
    );
    let Infeasibility::BcrExceeded {
        excess_sqm,
        limit_sqm,
        ..
    } = &report.infeasibilities[0]
    else {
        panic!("BcrExceeded expected: {:?}", report.infeasibilities[0]);
    };
    assert!((limit_sqm - 162.0).abs() < 1e-6);
    assert!((excess_sqm - 26.43).abs() < 0.05, "excess = {excess_sqm}");
}

#[test]
fn courtyard_three_axes_pass() {
    // axis 整列の soft 化 (P6.1) 後も「軸が遮られない」本来の要件は維持される
    let (spec, project, _) = load();
    let va = gfp_program::check_visual_axes(&spec, &project);
    assert_eq!(va.axes.len(), 3);
    assert!(va.all_passed, "axes: {:?}", va.axes);
}

#[test]
fn courtyard_intent_no_penalty_and_aesthetics_noted() {
    // P5.2: 測定可能な intent (transitional / isolation high / quiet-zone) は全充足、
    // 美学的宣言 (alien-insertion 等 4 件) は Noted として記録される
    use gfp_program::IntentStatus;
    let (_, _, report) = load();
    let intent = report.intent.expect("courtyard には A2 宣言がある");
    assert_eq!(intent.total_penalty_mm, 0.0, "{:?}", intent.entries);
    assert_eq!(intent.entries.len(), 7);
    let noted = intent
        .entries
        .iter()
        .filter(|e| e.status == IntentStatus::Noted)
        .count();
    assert_eq!(noted, 4, "{:?}", intent.entries);
    assert!(
        !intent
            .entries
            .iter()
            .any(|e| matches!(e.status, IntentStatus::Penalty(_)))
    );
}

#[test]
fn courtyard_candidates_ranked_with_area_desc_selected() {
    // P5.3: 4 候補が評価され、courtyard では AreaDesc (rank 0) が採用される
    use gfp_program::OrderStrategy;
    let (_, _, report) = load();
    assert_eq!(report.candidates.len(), 4);
    let selected = report.candidates.iter().find(|c| c.selected).unwrap();
    assert_eq!(selected.strategy, OrderStrategy::AreaDesc);
    assert_eq!(selected.ranking_score, 0.0, "{:?}", report.candidates);
}

#[test]
fn courtyard_design_intent_persisted() {
    // P5.1: A9 principles 10 + references が Project metadata に乗る
    let (_, project, _) = load();
    let di = project.design_intent.expect("design_intent");
    assert_eq!(di.principles.len(), 10);
    let refs = di.references.expect("references");
    assert_eq!(
        refs.architect_primary.as_deref(),
        Some("Courtyard Typology Study")
    );
    assert_eq!(refs.architect_alternates.len(), 3);
    assert_eq!(refs.influences.len(), 4);
}

#[test]
fn courtyard_adjacency_pairs_satisfied() {
    let (_, _, report) = load();
    let adj = report.adjacency.expect("courtyard には pair がある");
    // genkan–ldk (adjacent-to) / ldk–courtyard (facing) とも gap 0
    assert_eq!(adj.pairs.len(), 2, "{:?}", adj.pairs);
    for pair in &adj.pairs {
        assert!(
            pair.gap_mm < 1e-6,
            "{} ↔ {} の gap = {}",
            pair.a,
            pair.b,
            pair.gap_mm
        );
    }
    assert_eq!(adj.unresolved, vec!["bathroom→tsubo-niwa"]);
    assert!(adj.final_score <= adj.initial_score);
}
