//! sample/courtyard-house/design-spec.kdl を 1 回 parse + translate + warning する example。
//!
//! 使い方 (workspace root から):
//!
//! ```sh
//! cargo run -p gfp-program --example parse_courtyard
//! ```

use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let path: PathBuf = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // workspace root からの相対 path (cargo run はワークスペースルートが cwd)
            PathBuf::from("sample/courtyard-house/design-spec.kdl")
        });

    let kdl = std::fs::read_to_string(&path)
        .map_err(|e| anyhow::anyhow!("failed to read {}: {e}", path.display()))?;

    eprintln!("=== gfp-program parse_courtyard ({}) ===", path.display());

    // Phase 1: parse
    let spec = gfp_program::parse_design_spec(&kdl)?;
    eprintln!(
        "Parsed: {} programs, {} visual-axes, {} principles, {} test-objectives",
        spec.programs.len(),
        spec.visual_axes.len(),
        spec.principles.len(),
        spec.test_objectives.len()
    );
    if let Some((w, d)) = spec.site.dimensions {
        eprintln!(
            "Site: {}m × {}m, bcr={:?}, far={:?}, height-limit={:?}m",
            w, d, spec.site.bcr, spec.site.far, spec.site.height_limit_m
        );
    }

    // Phase 2: emit warnings (残る制約)
    let warnings = gfp_program::emit_warnings(&spec);
    eprintln!(
        "\n=== Remaining limitations: {} warnings (A1-A10) ===",
        warnings.len()
    );
    for w in &warnings {
        eprintln!("  - {w}");
    }

    // Phase 3: translate (P6 solver で polygon 埋め + SolverReport)
    let (project, solver_report) = gfp_program::translate_with_report(&spec)?;
    eprintln!(
        "\n=== cad-core::Project (P6 solver placement) ===\n  name: {}\n  sites: {}\n  buildings: {}\n  total floors: {}",
        project.name,
        project.sites.len(),
        project
            .sites
            .first()
            .map(|s| s.buildings.len())
            .unwrap_or(0),
        project
            .sites
            .first()
            .and_then(|s| s.buildings.first())
            .map(|b| b.floors.len())
            .unwrap_or(0)
    );

    // Phase P6: solver report (placements / infeasibilities / adjacency)
    eprintln!("\n=== P6 Solver Report ===");
    eprintln!("  placements ({}):", solver_report.placements.len());
    for p in &solver_report.placements {
        eprintln!(
            "    {:<16} level {:>5.1}m wing {:<8} ({:>7.0},{:>7.0})-({:>7.0},{:>7.0})  {:.1}×{:.1}m",
            p.space,
            p.level_m,
            p.wing,
            p.rect.x0,
            p.rect.y0,
            p.rect.x1,
            p.rect.y1,
            p.rect.w() / 1000.0,
            p.rect.h() / 1000.0,
        );
    }
    if solver_report.infeasibilities.is_empty() {
        eprintln!("  infeasibilities: none ✓");
    } else {
        eprintln!(
            "  infeasibilities ({}):",
            solver_report.infeasibilities.len()
        );
        for inf in &solver_report.infeasibilities {
            eprintln!("    ✗ {inf:?}");
        }
    }
    if let Some(adj) = &solver_report.adjacency {
        eprintln!(
            "  adjacency: score {:.0} → {:.0} mm ({} swaps)",
            adj.initial_score, adj.final_score, adj.swaps_applied
        );
        for pair in &adj.pairs {
            eprintln!(
                "    {} ↔ {} ({:?}): gap {:.0} mm",
                pair.a, pair.b, pair.kind, pair.gap_mm
            );
        }
        for u in &adj.unresolved {
            eprintln!("    ? unresolved: {u}");
        }
    }

    // P5.2 (A2): intent 評価
    if let Some(intent) = &solver_report.intent {
        eprintln!(
            "  intent (A2): total penalty {:.0} mm",
            intent.total_penalty_mm
        );
        for e in &intent.entries {
            let label = match &e.status {
                gfp_program::IntentStatus::Satisfied => "✓ satisfied".to_string(),
                gfp_program::IntentStatus::Penalty(p) => format!("✗ penalty {p:.0} mm"),
                gfp_program::IntentStatus::Noted => "・noted (幾何外)".to_string(),
            };
            eprintln!("    {:<16} {:<24} {label}", e.space, e.declaration);
        }
    }

    // P5.3: 候補 ranking
    eprintln!("  candidates (P5.3):");
    for c in &solver_report.candidates {
        eprintln!(
            "    {}{:<13} overflow {} / adjacency {:.0} / intent {:.0} → soft score {:.0}",
            if c.selected { "▶ " } else { "  " },
            format!("{:?}", c.strategy),
            c.overflow_count,
            c.adjacency_score_mm,
            c.intent_penalty_mm,
            c.ranking_score,
        );
    }

    // P5.1 (A9): design intent metadata
    if let Some(di) = &project.design_intent {
        eprintln!("\n=== A9 Design Intent (Project metadata) ===");
        eprintln!("  principles ({}):", di.principles.len());
        for p in &di.principles {
            eprintln!(
                "    - {} (dna: {})",
                p.name,
                p.dna.as_deref().unwrap_or("-")
            );
        }
        if let Some(r) = &di.references {
            eprintln!(
                "  references: primary={:?}, alternates={}, acoustic={:?}, influences={}",
                r.architect_primary,
                r.architect_alternates.len(),
                r.acoustic_design,
                r.influences.len(),
            );
        }
    }

    // Phase P3.1: A1 zoning regulation check (bcr / far / height)
    let reg = gfp_program::check_regulation(&spec.site, &project);
    eprintln!("\n=== A1 Zoning Regulation Check ===");
    eprintln!("  Site area: {:.2} m²", reg.site_area_sqm);
    if reg.bcr.limit_pct > 0.0 {
        eprintln!(
            "  BCR (建ぺい率): limit {:.0}% / actual {:.1}% / building_area {:.2} m² / margin {:+.2} m² {}",
            reg.bcr.limit_pct * 100.0,
            reg.bcr.actual_pct * 100.0,
            reg.bcr.building_area_sqm,
            reg.bcr.margin_sqm,
            if reg.bcr.passed {
                "✓"
            } else {
                "✗ VIOLATION"
            }
        );
    }
    if reg.far.limit_pct > 0.0 {
        eprintln!(
            "  FAR (容積率): limit {:.0}% / actual {:.1}% / total_floor {:.2} m² / margin {:+.2} m² {}",
            reg.far.limit_pct * 100.0,
            reg.far.actual_pct * 100.0,
            reg.far.total_floor_area_sqm,
            reg.far.margin_sqm,
            if reg.far.passed {
                "✓"
            } else {
                "✗ VIOLATION"
            }
        );
    }
    if reg.height.limit_m > 0.0 {
        eprintln!(
            "  Height: limit {:.1}m / actual {:.1}m / margin {:+.1}m {}",
            reg.height.limit_m,
            reg.height.max_height_m,
            reg.height.margin_m,
            if reg.height.passed {
                "✓"
            } else {
                "✗ VIOLATION"
            }
        );
    }
    // Phase P4.3: statutory check (法定選択肢照合)
    if let Some(zoning) = reg.statutory.zoning {
        let fmt = |s: Option<bool>| match s {
            Some(true) => "✓",
            Some(false) => "✗ NOT STATUTORY",
            None => "— (判定対象外)",
        };
        eprintln!(
            "  Statutory ({zoning}): bcr {} / far {} / height {}",
            fmt(reg.statutory.bcr_statutory),
            fmt(reg.statutory.far_statutory),
            fmt(reg.statutory.height_statutory),
        );
    }
    eprintln!(
        "  All passed: {}",
        if reg.all_passed { "✓ YES" } else { "✗ NO" }
    );

    // Phase P4.2b: A8 forbidden material check
    let mat = gfp_program::check_materials(spec.materials.as_ref(), &project);
    eprintln!(
        "\n=== A8 Material Check (forbidden: {:?}) ===",
        mat.forbidden
    );
    if mat.violations.is_empty() {
        eprintln!("  violations: none");
    }
    for v in &mat.violations {
        eprintln!(
            "  ✗ '{}' ({:?}, floor={:?}): forbidden material '{}'",
            v.space, v.surface, v.floor, v.material
        );
    }
    eprintln!(
        "  All passed: {}",
        if mat.all_passed { "✓ YES" } else { "✗ NO" }
    );

    // Phase P3.2: A6 visual axis check
    let va = gfp_program::check_visual_axes(&spec, &project);
    eprintln!("\n=== A6 Visual Axis Check ({} axes) ===", va.axes.len());
    for ar in &va.axes {
        let label = match &ar.status {
            gfp_program::AxisStatus::Passed => "✓ PASSED".to_string(),
            gfp_program::AxisStatus::Blocked { obstacle } => {
                format!("✗ BLOCKED by '{obstacle}'")
            }
            gfp_program::AxisStatus::Unresolved { reason } => {
                format!("? UNRESOLVED ({reason})")
            }
        };
        eprintln!(
            "  '{}': {} → {} (passes: {:?}) — {label}",
            ar.name, ar.from, ar.to, ar.passes
        );
    }
    eprintln!(
        "  All axes Passed: {}",
        if va.all_passed { "✓ YES" } else { "✗ NO" }
    );

    // JSON dump (stdout)
    let json = serde_json::to_string_pretty(&project)?;
    println!("{json}");

    Ok(())
}
