pub mod intent;
pub mod pack;
pub mod report;
pub mod score;

pub use intent::{IntentEntry, IntentReport, IntentStatus};
pub use report::Infeasibility;
pub use score::{AdjacencyKind, AdjacencyPair, AdjacencyReport};

use std::collections::{BTreeMap, HashMap};

use cad_core::Building;
use cad_core::units::Point2D;

use crate::spec::{DesignSpec, ProgramSpec};
use crate::translate::{DEFAULT_PROGRAM_AREA_SQM, DEFAULT_SITE_DIMENSIONS_M, TSUBO_TO_SQM};

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn new(x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn w(&self) -> f64 {
        self.x1 - self.x0
    }

    pub fn h(&self) -> f64 {
        self.y1 - self.y0
    }

    pub fn area_sqm(&self) -> f64 {
        self.w() * self.h() / 1_000_000.0
    }

    pub fn transpose(&self) -> Rect {
        Rect {
            x0: self.y0,
            y0: self.x0,
            x1: self.y1,
            y1: self.x1,
        }
    }

    pub fn intersects_interior(&self, o: &Rect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Placement {
    pub space: String,
    pub level_m: f64,
    pub wing: String,
    pub rect: Rect,
}

#[derive(Debug, Clone)]
pub struct PrePlaced {
    pub name: String,
    pub level_m: f64,
    pub rect: Rect,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SolverReport {
    pub placements: Vec<Placement>,
    pub infeasibilities: Vec<Infeasibility>,
    pub adjacency: Option<AdjacencyReport>,
    pub intent: Option<IntentReport>,
    pub candidates: Vec<CandidateSummary>,
}

const MAX_SWAP_PASSES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OrderStrategy {
    AreaDesc,
    AreaAsc,
    SpecOrder,
    SpecOrderRev,
}

const STRATEGIES: [OrderStrategy; 4] = [
    OrderStrategy::AreaDesc,
    OrderStrategy::AreaAsc,
    OrderStrategy::SpecOrder,
    OrderStrategy::SpecOrderRev,
];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CandidateSummary {
    pub strategy: OrderStrategy,
    pub overflow_count: usize,
    pub adjacency_score_mm: f64,
    pub intent_penalty_mm: f64,
    pub ranking_score: f64,
    pub selected: bool,
}

pub fn solve(
    spec: &DesignSpec,
    boundaries: &[cad_core::site::Boundary],
    pre_placed: &[PrePlaced],
) -> SolverReport {
    let (site_w_m, site_d_m) = spec.site.dimensions.unwrap_or(DEFAULT_SITE_DIMENSIONS_M);
    let site_w_mm = site_w_m * 1000.0;
    let site_d_mm = site_d_m * 1000.0;

    let axis_targets = axis_targets(spec, boundaries);

    let spec_infeasibilities = report::check_feasibility(spec, site_w_mm, site_d_mm, pre_placed);

    let mut base_groups: BTreeMap<(i64, String), Vec<&ProgramSpec>> = BTreeMap::new();
    for prog in &spec.programs {
        let level_key = level_key_mm(prog.level_m);
        let wing = prog.wing.clone().unwrap_or_else(|| "default".to_string());
        base_groups.entry((level_key, wing)).or_default().push(prog);
    }

    let (pairs, unresolved) = score::collect_pairs(spec);

    let mut outcomes = Vec::with_capacity(STRATEGIES.len());
    let mut summaries = Vec::with_capacity(STRATEGIES.len());
    for strategy in STRATEGIES {
        let mut groups = base_groups.clone();
        for progs in groups.values_mut() {
            order_programs(progs, strategy);
        }
        let outcome = improve_candidate(
            groups,
            site_w_mm,
            site_d_mm,
            &axis_targets,
            pre_placed,
            &pairs,
        );
        let intent = intent::check_intent(spec, &outcome.pack.placements);
        let intent_penalty_mm = intent.as_ref().map(|i| i.total_penalty_mm).unwrap_or(0.0);
        let overflow_count = outcome.pack.overflow_count();
        let ranking_score = outcome.adjacency_final + intent_penalty_mm;
        summaries.push(CandidateSummary {
            strategy,
            overflow_count,
            adjacency_score_mm: outcome.adjacency_final,
            intent_penalty_mm,
            ranking_score,
            selected: false,
        });
        outcomes.push((outcome, intent));
    }

    let best_idx = summaries
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            a.overflow_count
                .cmp(&b.overflow_count)
                .then_with(|| a.ranking_score.total_cmp(&b.ranking_score))
        })
        .map(|(i, _)| i)
        .unwrap_or(0);
    summaries[best_idx].selected = true;
    let (best, intent) = outcomes.swap_remove(best_idx);

    let adjacency = if pairs.is_empty() && unresolved.is_empty() {
        None
    } else {
        let placed = placed_map(&best.pack.placements, pre_placed);
        let final_pairs = pairs
            .iter()
            .filter_map(|(a, b, kind)| {
                let ra = placed.get(a.as_str())?;
                let rb = placed.get(b.as_str())?;
                Some(AdjacencyPair {
                    a: a.clone(),
                    b: b.clone(),
                    kind: *kind,
                    gap_mm: score::rect_gap_mm(ra, rb),
                })
            })
            .collect();
        Some(AdjacencyReport {
            pairs: final_pairs,
            unresolved,
            initial_score: best.adjacency_initial,
            final_score: best.adjacency_final,
            swaps_applied: best.swaps_applied,
        })
    };

    let mut infeasibilities = spec_infeasibilities;
    infeasibilities.extend(best.pack.pack_infeasibilities.clone());

    SolverReport {
        placements: best.pack.placements,
        infeasibilities,
        adjacency,
        intent,
        candidates: summaries,
    }
}

fn order_programs(progs: &mut [&ProgramSpec], strategy: OrderStrategy) {
    match strategy {
        OrderStrategy::AreaDesc => {
            progs.sort_by(|a, b| program_area_sqm(b).total_cmp(&program_area_sqm(a)));
        }
        OrderStrategy::AreaAsc => {
            progs.sort_by(|a, b| program_area_sqm(a).total_cmp(&program_area_sqm(b)));
        }
        OrderStrategy::SpecOrder => {}
        OrderStrategy::SpecOrderRev => progs.reverse(),
    }
}

struct CandidateOutcome {
    pack: PackResult,
    adjacency_initial: f64,
    adjacency_final: f64,
    swaps_applied: usize,
}

fn improve_candidate(
    mut groups: BTreeMap<(i64, String), Vec<&ProgramSpec>>,
    site_w_mm: f64,
    site_d_mm: f64,
    axis_targets: &HashMap<String, Point2D>,
    pre_placed: &[PrePlaced],
    pairs: &[(String, String, AdjacencyKind)],
) -> CandidateOutcome {
    let mut best = pack_all(&groups, site_w_mm, site_d_mm, axis_targets, pre_placed);
    let initial_score = layout_score(pairs, &best.placements, pre_placed);
    let mut best_score = initial_score;
    let mut swaps_applied = 0usize;

    if !pairs.is_empty() && best_score > 1e-9 {
        'outer: for _pass in 0..MAX_SWAP_PASSES {
            let mut improved = false;
            let keys: Vec<(i64, String)> = groups.keys().cloned().collect();
            for key in keys {
                let n = groups[&key].len();
                if n < 2 {
                    continue;
                }
                for i in 0..n {
                    for j in (i + 1)..n {
                        groups.get_mut(&key).unwrap().swap(i, j);
                        let cand =
                            pack_all(&groups, site_w_mm, site_d_mm, axis_targets, pre_placed);
                        let accept = cand.overflow_count() <= best.overflow_count() && {
                            let s = layout_score(pairs, &cand.placements, pre_placed);
                            s + 1e-6 < best_score && {
                                best_score = s;
                                true
                            }
                        };
                        if accept {
                            best = cand;
                            swaps_applied += 1;
                            improved = true;
                        } else {
                            groups.get_mut(&key).unwrap().swap(i, j);
                        }
                        if best_score <= 1e-9 {
                            break 'outer;
                        }
                    }
                }
            }
            if !improved {
                break;
            }
        }
    }

    CandidateOutcome {
        pack: best,
        adjacency_initial: initial_score,
        adjacency_final: best_score,
        swaps_applied,
    }
}

struct PackResult {
    placements: Vec<Placement>,
    pack_infeasibilities: Vec<Infeasibility>,
}

impl PackResult {
    fn overflow_count(&self) -> usize {
        self.pack_infeasibilities
            .iter()
            .filter(|i| matches!(i, Infeasibility::RegionOverflow { .. }))
            .count()
    }
}

fn pack_all(
    groups: &BTreeMap<(i64, String), Vec<&ProgramSpec>>,
    site_w_mm: f64,
    site_d_mm: f64,
    axis_targets: &HashMap<String, Point2D>,
    pre_placed: &[PrePlaced],
) -> PackResult {
    let mut placements = Vec::new();
    let mut pack_infeasibilities = Vec::new();

    let mut current_level: Option<i64> = None;
    let mut obstacles: Vec<Rect> = Vec::new();

    for ((level_key, wing), progs) in groups {
        if current_level != Some(*level_key) {
            current_level = Some(*level_key);
            obstacles = pre_placed
                .iter()
                .filter(|p| level_key_mm(p.level_m) == *level_key)
                .map(|p| p.rect)
                .collect();
        }

        let region = pack::wing_region(wing, site_w_mm, site_d_mm);
        let mut packer = pack::ShelfPacker::new(region, &obstacles);

        for prog in progs {
            let area_sqm = program_area_sqm(prog);
            let preferred = axis_targets.get(&prog.name).copied();
            let outcome = packer.place(area_sqm, preferred);
            if outcome.overflowed || outcome.forced {
                pack_infeasibilities.push(Infeasibility::RegionOverflow {
                    space: prog.name.clone(),
                    wing: wing.clone(),
                    level_m: prog.level_m,
                });
            }
            if let Some(aspect) = outcome.aspect_exceeded {
                pack_infeasibilities.push(Infeasibility::AspectExceeded {
                    space: prog.name.clone(),
                    aspect,
                    cap: pack::ASPECT_CAP,
                });
            }
            obstacles.push(outcome.rect);
            placements.push(Placement {
                space: prog.name.clone(),
                level_m: prog.level_m,
                wing: wing.clone(),
                rect: outcome.rect,
            });
        }
    }

    PackResult {
        placements,
        pack_infeasibilities,
    }
}

fn placed_map<'a>(
    placements: &'a [Placement],
    pre_placed: &'a [PrePlaced],
) -> HashMap<&'a str, Rect> {
    let mut map: HashMap<&str, Rect> = HashMap::new();
    for p in pre_placed {
        map.insert(p.name.as_str(), p.rect);
    }
    for p in placements {
        map.insert(p.space.as_str(), p.rect);
    }
    map
}

fn layout_score(
    pairs: &[(String, String, AdjacencyKind)],
    placements: &[Placement],
    pre_placed: &[PrePlaced],
) -> f64 {
    score::adjacency_score(pairs, &placed_map(placements, pre_placed))
}

fn level_key_mm(level_m: f64) -> i64 {
    (level_m * 1000.0).round() as i64
}

pub fn apply_placements(building: &mut Building, report: &SolverReport) {
    for p in &report.placements {
        let level_mm = p.level_m * 1000.0;
        let Some(floor) = building
            .floors
            .iter_mut()
            .find(|f| (f.level - level_mm).abs() < 1e-3)
        else {
            continue;
        };
        let Some(space) = floor
            .spaces
            .iter_mut()
            .find(|s| s.name == p.space && s.boundary.points.is_empty())
        else {
            continue;
        };
        // 矩形 polygon (CCW、SW → SE → NE → NW)
        space.boundary = cad_core::space::Boundary::from(vec![
            Point2D {
                x: p.rect.x0,
                y: p.rect.y0,
            },
            Point2D {
                x: p.rect.x1,
                y: p.rect.y0,
            },
            Point2D {
                x: p.rect.x1,
                y: p.rect.y1,
            },
            Point2D {
                x: p.rect.x0,
                y: p.rect.y1,
            },
        ]);
    }
}

fn program_area_sqm(prog: &ProgramSpec) -> f64 {
    prog.area_tsubo
        .map(|t| t * TSUBO_TO_SQM)
        .unwrap_or(DEFAULT_PROGRAM_AREA_SQM)
}

fn axis_targets(
    spec: &DesignSpec,
    boundaries: &[cad_core::site::Boundary],
) -> HashMap<String, Point2D> {
    let mut out = HashMap::new();
    for prog in &spec.programs {
        let Some(partner_name) = spec.visual_axes.iter().find_map(|axis| {
            if axis.from == prog.name {
                Some(axis.to.as_str())
            } else if axis.to == prog.name {
                Some(axis.from.as_str())
            } else {
                None
            }
        }) else {
            continue;
        };
        let Some(pt) = crate::anchor::resolve_garden_anchor(boundaries, partner_name) else {
            continue;
        };
        out.insert(prog.name.clone(), pt);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{ProgramSpec, SiteSpec};

    fn mk_program(name: &str, level_m: f64, area_tsubo: f64, wing: Option<&str>) -> ProgramSpec {
        ProgramSpec {
            name: name.into(),
            level_m,
            area_tsubo: Some(area_tsubo),
            wing: wing.map(Into::into),
            ..Default::default()
        }
    }

    fn mk_spec(dimensions: (f64, f64), programs: Vec<ProgramSpec>) -> DesignSpec {
        DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some(dimensions),
                ..Default::default()
            },
            programs,
            ..Default::default()
        }
    }

    #[test]
    fn default_wing_program_avoids_courtyard() {
        let spec = mk_spec(
            (24.0, 12.0),
            vec![
                mk_program("a", 0.0, 36.0 / crate::translate::TSUBO_TO_SQM, None),
                mk_program("b", 0.0, 36.0 / crate::translate::TSUBO_TO_SQM, None),
            ],
        );
        let courtyard = PrePlaced {
            name: "courtyard".into(),
            level_m: 0.0,
            rect: Rect::new(9_000.0, 3_000.0, 15_000.0, 9_000.0),
        };
        let report = solve(&spec, &[], std::slice::from_ref(&courtyard));
        for p in &report.placements {
            assert!(
                !p.rect.intersects_interior(&courtyard.rect),
                "{} overlaps courtyard: {:?}",
                p.space,
                p.rect
            );
        }
    }

    #[test]
    fn placement_continues_despite_infeasibility() {
        let spec = DesignSpec {
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                bcr: Some(0.1),
                ..Default::default()
            },
            programs: vec![
                mk_program("a", 0.0, 20.0, Some("north")),
                mk_program("b", 0.0, 20.0, Some("south")),
            ],
            project_name: "t".into(),
            ..Default::default()
        };
        let report = solve(&spec, &[], &[]);
        assert_eq!(report.placements.len(), 2);
        assert!(
            report
                .infeasibilities
                .iter()
                .any(|i| matches!(i, Infeasibility::BcrExceeded { .. }))
        );
    }

    #[test]
    fn report_serializes_to_json() {
        let spec = mk_spec((18.0, 18.0), vec![mk_program("a", 0.0, 5.0, Some("north"))]);
        let report = solve(&spec, &[], &[]);
        let json = serde_json::to_string(&report).unwrap();
        let restored: SolverReport = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.placements.len(), 1);
        assert!(restored.infeasibilities.is_empty());
        assert!(restored.adjacency.is_none(), "pair の無い spec では None");
    }

    #[test]
    fn candidate_ranking_picks_strategy_with_best_intent() {
        let mut bedroom = mk_program("bedroom-study", 0.0, 4.0, Some("north"));
        bedroom.character = Some("quiet-zone".into());
        let bath = mk_program("bathroom", 0.0, 3.0, Some("north"));
        let ldk = mk_program("ldk", 0.0, 18.0, Some("north"));
        let mut spec = mk_spec((18.0, 18.0), vec![bedroom, bath, ldk]);
        spec.site.access_side = Some("north".into());

        let report = solve(&spec, &[], &[]);
        assert_eq!(report.candidates.len(), 4);
        let selected: Vec<_> = report.candidates.iter().filter(|c| c.selected).collect();
        assert_eq!(selected.len(), 1);
        assert_eq!(
            selected[0].strategy,
            OrderStrategy::SpecOrder,
            "{:?}",
            report.candidates
        );
        assert_eq!(selected[0].intent_penalty_mm, 0.0);
        assert_eq!(
            report.intent.as_ref().unwrap().total_penalty_mm,
            0.0,
            "採用 layout の intent は selected candidate と一致"
        );
        let area_desc = report
            .candidates
            .iter()
            .find(|c| c.strategy == OrderStrategy::AreaDesc)
            .unwrap();
        assert!(area_desc.intent_penalty_mm > 0.0);
    }

    #[test]
    fn tie_prefers_first_strategy_area_desc() {
        let spec = mk_spec(
            (18.0, 18.0),
            vec![
                mk_program("a", 0.0, 5.0, Some("north")),
                mk_program("b", 0.0, 3.0, Some("north")),
            ],
        );
        let report = solve(&spec, &[], &[]);
        let selected = report.candidates.iter().find(|c| c.selected).unwrap();
        assert_eq!(selected.strategy, OrderStrategy::AreaDesc);
        assert_eq!(selected.ranking_score, 0.0);
    }

    #[test]
    fn swap_improves_adjacency_score() {
        let mut programs = vec![
            mk_program("big", 0.0, 18.0, Some("north")),
            mk_program("mid", 0.0, 4.0, Some("north")),
            mk_program("small", 0.0, 2.0, Some("north")),
        ];
        programs[2].adjacent_to = vec!["big".into()];
        let spec = mk_spec((18.0, 18.0), programs);

        let report = solve(&spec, &[], &[]);
        let adj = report.adjacency.expect("pair があるので Some");
        assert!(
            adj.initial_score > 1_000.0,
            "初期は mid が間に挟まり gap > 0: {adj:?}"
        );
        assert!(
            adj.final_score < 1e-6,
            "swap 後は接触 (gap 0): final = {}",
            adj.final_score
        );
        assert!(adj.swaps_applied >= 1);
        assert!(adj.final_score <= adj.initial_score, "score は単調非増加");
        assert_eq!(adj.pairs.len(), 1);
        assert!(adj.pairs[0].gap_mm < 1e-6);

        for i in 0..report.placements.len() {
            for j in (i + 1)..report.placements.len() {
                assert!(
                    !report.placements[i]
                        .rect
                        .intersects_interior(&report.placements[j].rect),
                    "{} / {} overlap",
                    report.placements[i].space,
                    report.placements[j].space
                );
            }
        }
    }

    #[test]
    fn improvement_does_not_increase_overflow() {
        let mk = |with_pair: bool| {
            let mut programs = vec![
                mk_program("big", 0.0, 20.0, Some("north")),
                mk_program("mid", 0.0, 10.0, Some("north")),
                mk_program("small", 0.0, 9.0, Some("north")),
            ];
            if with_pair {
                programs[2].adjacent_to = vec!["big".into()];
            }
            mk_spec((18.0, 18.0), programs)
        };
        let count = |spec: &DesignSpec| {
            solve(spec, &[], &[])
                .infeasibilities
                .iter()
                .filter(|i| matches!(i, Infeasibility::RegionOverflow { .. }))
                .count()
        };
        let baseline = count(&mk(false));
        let improved = count(&mk(true));
        assert!(
            improved <= baseline,
            "improvement で overflow が増えてはならない: {improved} > {baseline}"
        );
    }

    #[test]
    fn axes_still_pass_after_improvement() {
        use crate::spec::VisualAxisSpec;
        let mut programs = vec![
            mk_program("big", 0.0, 18.0, Some("north")),
            mk_program("mid", 0.0, 4.0, Some("north")),
            mk_program("small", 0.0, 2.0, Some("north")),
        ];
        programs[2].adjacent_to = vec!["big".into()];
        let mut spec = mk_spec((18.0, 18.0), programs);
        spec.site.access_side = Some("north".into());
        spec.visual_axes = vec![VisualAxisSpec {
            name: "to-garden".into(),
            from: "small".into(),
            to: "south-garden".into(),
            passes: vec!["big".into(), "mid".into()],
            ..Default::default()
        }];

        let project = crate::translate::translate(&spec).unwrap();
        let va = crate::visual_axis::check_visual_axes(&spec, &project);
        assert!(va.all_passed, "improvement 後も axis PASSED: {:?}", va.axes);
    }

    #[test]
    fn no_pairwise_overlap_invariant() {
        let spec = mk_spec(
            (12.0, 12.0),
            vec![
                mk_program("w1", 0.0, 2.0, Some("west")),
                mk_program("w2", 0.0, 2.0, Some("west")),
                mk_program("e1", 0.0, 3.0, Some("east")),
                mk_program("n1", 0.0, 3.0, Some("north")),
                mk_program("d1", 0.0, 4.0, None),
                mk_program("d2", 0.0, 2.0, None),
            ],
        );
        let courtyard = PrePlaced {
            name: "courtyard".into(),
            level_m: 0.0,
            rect: Rect::new(3_000.0, 3_000.0, 9_000.0, 9_000.0),
        };
        let report = solve(&spec, &[], std::slice::from_ref(&courtyard));
        assert_eq!(report.placements.len(), 6);

        let mut rects: Vec<(String, Rect)> = vec![("courtyard".into(), courtyard.rect)];
        rects.extend(report.placements.iter().map(|p| (p.space.clone(), p.rect)));
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                assert!(
                    !rects[i].1.intersects_interior(&rects[j].1),
                    "{} と {} が overlap: {:?} / {:?}",
                    rects[i].0,
                    rects[j].0,
                    rects[i].1,
                    rects[j].1
                );
            }
        }
    }
}
