//! P6.4: adjacency / facing の soft constraint スコア。
//!
//! score = 解決済み pair の **rect 間 gap 距離 (mm) の総和**。接していれば 0。
//! centroid 距離ではなく gap を使う — adjacent/facing の意味論は「接していれば
//! 満点」であり、centroid 距離は部屋サイズに不当に依存するため。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::Rect;
use crate::spec::DesignSpec;

/// adjacency 改善の結果報告。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdjacencyReport {
    /// 解決済み pair と最終 layout での gap
    pub pairs: Vec<AdjacencyPair>,
    /// target が program / courtyard のどれにも解決できなかった宣言 ("a→target")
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
    /// 最終 layout での rect 間 gap (mm)。接触 = 0
    pub gap_mm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdjacencyKind {
    AdjacentTo,
    Facing,
}

/// spec から adjacency pair を収集する。
///
/// target は program 名 → "courtyard" (spec.courtyard がある場合) の順で解決。
/// 解決できないものは unresolved ("a→target") に積む。(a, b) は正規化して dedup。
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
        // (a, b) を辞書順に正規化して dedup (kind は最初の宣言を採用)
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

/// 2 矩形間の gap 距離 (mm)。交差・接触は 0。
pub fn rect_gap_mm(a: &Rect, b: &Rect) -> f64 {
    let dx = (a.x0 - b.x1).max(b.x0 - a.x1).max(0.0);
    let dy = (a.y0 - b.y1).max(b.y0 - a.y1).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// 解決済み pair の gap 総和。rect が見つからない側がある pair は skip。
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
                    // 逆向き宣言 (dedup される) + courtyard facing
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
        let b = Rect::new(3_000.0, 0.0, 6_000.0, 3_000.0); // 辺で接触
        assert_eq!(rect_gap_mm(&a, &b), 0.0);

        let c = Rect::new(5_000.0, 4_000.0, 8_000.0, 7_000.0); // 斜め gap
        let gap = rect_gap_mm(&a, &c);
        let expect = ((2_000.0_f64).powi(2) + (1_000.0_f64).powi(2)).sqrt();
        assert!((gap - expect).abs() < 1e-9);
    }
}
