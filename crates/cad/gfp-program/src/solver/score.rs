use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::Rect;
use crate::spec::DesignSpec;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdjacencyReport {
    pub pairs: Vec<AdjacencyPair>,
    pub unresolved: Vec<String>,
    pub initial_score: f64,
    pub final_score: f64,
    pub swaps_applied: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdjacencyPair {
    pub a: String,
    pub b: String,
    pub kind: AdjacencyKind,
    pub gap_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdjacencyKind {
    AdjacentTo,
    Facing,
}

pub fn collect_pairs(spec: &DesignSpec) -> (Vec<(String, String, AdjacencyKind)>, Vec<String>) {
    let known: std::collections::HashSet<&str> =
        spec.programs.iter().map(|p| p.name.as_str()).collect();
    let has_courtyard = spec.courtyard.is_some();
    let resolves = |t: &str| known.contains(t) || (has_courtyard && t == "courtyard");

    let mut pairs = Vec::new();
    let mut unresolved = Vec::new();
    let mut seen = std::collections::HashSet::new();

    let mut push = |a: &str, b: &str, kind: AdjacencyKind, unresolved: &mut Vec<String>| {
        if !resolves(b) {
            unresolved.push(format!("{a}→{b}"));
            return;
        }
        let key = if a <= b {
            (a.to_string(), b.to_string())
        } else {
            (b.to_string(), a.to_string())
        };
        if seen.insert(key.clone()) {
            pairs.push((key.0, key.1, kind));
        }
    };

    for prog in &spec.programs {
        for target in &prog.adjacent_to {
            push(
                &prog.name,
                target,
                AdjacencyKind::AdjacentTo,
                &mut unresolved,
            );
        }
        if let Some(target) = &prog.facing {
            push(&prog.name, target, AdjacencyKind::Facing, &mut unresolved);
        }
    }

    (pairs, unresolved)
}

pub fn rect_gap_mm(a: &Rect, b: &Rect) -> f64 {
    let dx = (a.x0 - b.x1).max(b.x0 - a.x1).max(0.0);
    let dy = (a.y0 - b.y1).max(b.y0 - a.y1).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

pub fn adjacency_score(
    pairs: &[(String, String, AdjacencyKind)],
    placed: &HashMap<&str, Rect>,
) -> f64 {
    pairs
        .iter()
        .filter_map(|(a, b, _)| {
            let ra = placed.get(a.as_str())?;
            let rb = placed.get(b.as_str())?;
            Some(rect_gap_mm(ra, rb))
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{CourtyardSpec, ProgramSpec, SiteSpec};

    #[test]
    fn adjacency_pairs_collected_from_adjacent_to_and_facing() {
        let spec = DesignSpec {
            project_name: "t".into(),
            site: SiteSpec::default(),
            programs: vec![
                ProgramSpec {
                    name: "genkan".into(),
                    adjacent_to: vec!["ldk".into()],
                    ..Default::default()
                },
                ProgramSpec {
                    name: "ldk".into(),
                    adjacent_to: vec!["genkan".into()],
                    facing: Some("courtyard".into()),
                    ..Default::default()
                },
            ],
            courtyard: Some(CourtyardSpec::default()),
            ..Default::default()
        };
        let (pairs, unresolved) = collect_pairs(&spec);
        assert_eq!(pairs.len(), 2, "{pairs:?}");
        assert!(unresolved.is_empty());
        assert!(
            pairs
                .iter()
                .any(|(a, b, k)| a == "genkan" && b == "ldk" && *k == AdjacencyKind::AdjacentTo)
        );
        assert!(
            pairs
                .iter()
                .any(|(a, b, k)| a == "courtyard" && b == "ldk" && *k == AdjacencyKind::Facing)
        );
    }

    #[test]
    fn unresolved_adjacency_target_reported() {
        let spec = DesignSpec {
            project_name: "t".into(),
            programs: vec![ProgramSpec {
                name: "bathroom".into(),
                facing: Some("tsubo-niwa".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let (pairs, unresolved) = collect_pairs(&spec);
        assert!(pairs.is_empty());
        assert_eq!(unresolved, vec!["bathroom→tsubo-niwa"]);
    }

    #[test]
    fn gap_zero_when_rects_touch() {
        let a = Rect::new(0.0, 0.0, 3_000.0, 3_000.0);
        let b = Rect::new(3_000.0, 0.0, 6_000.0, 3_000.0);
        assert_eq!(rect_gap_mm(&a, &b), 0.0);

        let c = Rect::new(5_000.0, 4_000.0, 8_000.0, 7_000.0);
        let gap = rect_gap_mm(&a, &c);
        let expect = ((2_000.0_f64).powi(2) + (1_000.0_f64).powi(2)).sqrt();
        assert!((gap - expect).abs() < 1e-9);
    }
}
