//! DesignSpec → cad-core::Project の thin 翻訳。
//!
//! 設計条件をモデルへ転写し、配置polygonは4戦略の構成的solverで埋める。
//! 残る探索・形状・保存上の制約は [`crate::unsupported::emit_warnings`] と
//! `docs/DESIGN-SPEC-MAPPING.md` に示す。

use crate::spec::{DesignSpec, MaterialsSpec, ProgramSpec, SiteSpec};
use cad_core::material::Finish;
use cad_core::units::Point2D;
use cad_core::{
    Boundary, BoundaryKind, Building, Connector, ConnectorEndpoint, Floor, Project, Ramp, Site,
    Space, SpaceFinishes, SpaceUseType,
};
use thiserror::Error;

/// 1 坪 = 約 3.305785 m² (建築慣例)
pub const TSUBO_TO_SQM: f64 = 3.305_785_124_0;
/// site 寸法不明時の default (m)
pub(crate) const DEFAULT_SITE_DIMENSIONS_M: (f64, f64) = (18.0, 18.0);
/// area_tsubo 不明 program の default 面積 (m²)
pub(crate) const DEFAULT_PROGRAM_AREA_SQM: f64 = 16.0;

#[derive(Debug, Error)]
pub enum TranslateError {
    #[error("site has no dimensions; cannot synthesize boundary polygon")]
    MissingDimensions,
}

/// DesignSpec を cad-core::Project に変換する thin 翻訳。
///
/// solver の詳細 (placement / infeasibility) が要る場合は
/// [`translate_with_report`] を使う。
pub fn translate(spec: &DesignSpec) -> Result<Project, TranslateError> {
    translate_with_report(spec).map(|(project, _)| project)
}

/// [`translate`] + P6.3: solver の [`crate::solver::SolverReport`] も返す。
pub fn translate_with_report(
    spec: &DesignSpec,
) -> Result<(Project, crate::solver::SolverReport), TranslateError> {
    let mut project = Project::new(&spec.project_name);
    project.client = None;
    project.designer = None;
    // A9 (P5.1): 設計意図 (principles / references) を Project metadata に persist
    project.design_intent = build_design_intent(spec);

    // Site (boundary は dimensions w×d から rectangular polygon を合成)
    let mut site = Site::new(&spec.project_name);
    site.address = spec.metadata.location.clone();
    site.boundaries = build_site_boundaries(&spec.site, spec.site.access_side.as_deref())?;

    // Building (levels-m から Floor instance を chain)
    let mut building = Building::new(&spec.project_name);
    // A8 (P4.2a): 素材戦略の基本素材は Building metadata に persist
    building.metadata.primary_material = spec.materials.as_ref().and_then(|m| m.primary.clone());
    let levels = collect_levels(spec);
    for &level_m in &levels {
        let level_mm = level_m * 1000.0; // cad-core の高さ単位は mm
        let height_mm = 3000.0; // 標準階高 (Phase P1 の暫定値)
        let floor_name = format_floor_name(level_m);
        building.add_floor(Floor::new(floor_name, level_mm, height_mm));
    }

    // P3.4 (A5): courtyard を 1F に void Space として追加 (boundary は固定 rect)。
    // P6: solver には PrePlaced (AABB) として渡し、obstacle として消費させる
    let mut pre_placed = Vec::new();
    if let Some(courtyard) = build_courtyard_space(spec) {
        let pts = &courtyard.boundary.points;
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in pts {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        pre_placed.push(crate::solver::PrePlaced {
            name: courtyard.name.clone(),
            level_m: 0.0,
            rect: crate::solver::Rect::new(x0, y0, x1, y1),
        });
        place_into_floor(&mut building, 0.0, courtyard);
    }

    // Programs → Spaces (各 program を該当 Floor の Space に変換、boundary は空)
    for prog in &spec.programs {
        let space = build_space(prog, spec.materials.as_ref());
        place_into_floor(&mut building, prog.level_m, space);
    }

    // P3.9 (A3): connects-to / access-via=ramp を Connector::Ramp として emit。
    // floor_name は program.level_m から format_floor_name で逆引き、双方向冗長
    // 表現は `from→to` の正規化キーで重複排除。
    building.connectors = build_ramp_connectors(&spec.programs);

    // P6: constraint 充足型 solver で各 Space.boundary を埋める
    // (region-fit 矩形 + obstacle avoid + feasibility 報告。P2 stub の置換)
    let report = crate::solver::solve(spec, &site.boundaries, &pre_placed);
    crate::solver::apply_placements(&mut building, &report);

    site.buildings.push(building);
    project.add_site(site);
    Ok((project, report))
}

/// A9 (P5.1): spec の principles / references を cad-core::DesignIntent に転写。
/// どちらも無ければ None。
fn build_design_intent(spec: &DesignSpec) -> Option<cad_core::DesignIntent> {
    if spec.principles.is_empty() && spec.references.is_none() {
        return None;
    }
    Some(cad_core::DesignIntent {
        principles: spec
            .principles
            .iter()
            .map(|p| cad_core::DesignPrinciple {
                name: p.name.clone(),
                dna: p.dna.clone(),
            })
            .collect(),
        references: spec
            .references
            .as_ref()
            .map(|r| cad_core::DesignReferences {
                architect_primary: r.architect_primary.clone(),
                architect_alternates: r.architect_alternates.clone(),
                acoustic_design: r.acoustic_design.clone(),
                influences: r.influences.clone(),
            }),
    })
}

/// dimensions w×d (m) から 4 点の閉じたポリゴンを生成。
/// access-side が "north" なら北辺を RoadBoundary、他は NeighborBoundary。
fn build_site_boundaries(
    site: &SiteSpec,
    access_side: Option<&str>,
) -> Result<Vec<Boundary>, TranslateError> {
    let (w_m, d_m) = site.dimensions.ok_or(TranslateError::MissingDimensions)?;
    // mm 単位、原点は南西角、北が +y 方向。
    let w_mm = w_m * 1000.0;
    let d_mm = d_m * 1000.0;
    let sw = Point2D { x: 0.0, y: 0.0 };
    let se = Point2D { x: w_mm, y: 0.0 };
    let ne = Point2D { x: w_mm, y: d_mm };
    let nw = Point2D { x: 0.0, y: d_mm };

    let mk = |symbol: &str, kind: BoundaryKind, points: Vec<Point2D>| -> Boundary {
        Boundary::new(symbol, kind, points)
    };

    let mut out = Vec::with_capacity(4);
    let road_side = access_side.unwrap_or("north");
    let kind_for = |side: &str| -> BoundaryKind {
        if side == road_side {
            BoundaryKind::RoadBoundary
        } else {
            BoundaryKind::NeighborBoundary
        }
    };

    out.push(mk("①", kind_for("south"), vec![sw, se]));
    out.push(mk("②", kind_for("east"), vec![se, ne]));
    out.push(mk("③", kind_for("north"), vec![ne, nw]));
    out.push(mk("④", kind_for("west"), vec![nw, sw]));
    Ok(out)
}

/// design-spec の levels と program.level_m から、ユニークな level の昇順ソート列を生成。
fn collect_levels(spec: &DesignSpec) -> Vec<f64> {
    let mut levels: Vec<f64> = spec
        .section
        .as_ref()
        .and_then(|s| s.floor.as_ref())
        .map(|f| f.levels_m.clone())
        .unwrap_or_default();

    for p in &spec.programs {
        levels.push(p.level_m);
    }
    // 中庭だけの仕様でも、その空隙を保持する階を作る。
    if spec.courtyard.is_some() {
        levels.push(0.0);
    }

    // sort + dedup (f64 比較は total_cmp)
    levels.sort_by(|a, b| a.total_cmp(b));
    levels.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    levels
}

fn format_floor_name(level_m: f64) -> String {
    if (level_m - 0.0).abs() < 1e-6 {
        "1F".to_string()
    } else if level_m < 0.0 {
        // 地下: -2.5m → "B2.5F" 風 (整数化、PoC level)
        format!("B{:.1}m", -level_m)
    } else {
        // 中 2 階: 0.6m → "0.6F" 風
        format!("{:.1}m", level_m)
    }
}

/// A8 (P4.2a): 床 finish の解決。優先順 — program 個別 material-floor >
/// materials.floor-by-room (rooms に program 名を含む entry) > None
fn resolve_floor_finish(prog: &ProgramSpec, materials: Option<&MaterialsSpec>) -> Option<Finish> {
    let material = prog.material_floor.clone().or_else(|| {
        materials?
            .floor_by_room
            .iter()
            .find(|fbr| fbr.rooms.iter().any(|r| r == &prog.name))
            .map(|fbr| fbr.material.clone())
    })?;
    Some(Finish {
        material: Some(material),
        ..Default::default()
    })
}

/// A8 (P4.2a): 壁 finish の解決。program 個別 material-walls のみ。
/// materials.internal (wall-base 等) は Wall 実体への配布概念のため、
/// Space.finishes.wall には fallback しない (unsupported warning で可視化)
fn resolve_wall_finish(prog: &ProgramSpec) -> Option<Finish> {
    prog.material_walls.as_ref().map(|m| Finish {
        material: Some(m.clone()),
        ..Default::default()
    })
}

/// program → cad-core::Space (use_type は name から enum mapping、boundary は空)
fn build_space(prog: &ProgramSpec, materials: Option<&MaterialsSpec>) -> Space {
    let use_type = map_use_type(&prog.name);
    let ceiling_mm = prog.ceiling_height_m.map(|m| m * 1000.0);
    // A4 (P4.1): level-end-m があれば段差レンジ。m → mm + min/max 正規化
    let level_range = prog.level_end_m.map(|end_m| {
        let a = prog.level_m * 1000.0;
        let b = end_m * 1000.0;
        (a.min(b), a.max(b))
    });
    Space {
        id: uuid::Uuid::now_v7(),
        name: prog.name.clone(),
        symbol: String::new(),
        boundary: cad_core::space::Boundary::default(),
        use_type,
        is_habitable: matches!(
            map_use_type(&prog.name),
            SpaceUseType::LivingRoom
                | SpaceUseType::Bedroom
                | SpaceUseType::ChildrenRoom
                | SpaceUseType::Office
                | SpaceUseType::MeetingRoom
        ),
        ceiling_height: ceiling_mm,
        level_range,
        interior_fire_restriction: cad_core::material::InteriorFireResistance::default(),
        finishes: SpaceFinishes {
            floor: resolve_floor_finish(prog, materials),
            wall: resolve_wall_finish(prog),
            ceiling: None,
        },
        smoke_exhaust: None,
        evacuation_distance: None,
        floor_substrate: None,
        wall_ids: Vec::new(),
    }
}

/// design-spec の program 名から SpaceUseType への mapping (中庭スタジオ前提)。
/// 未知の場合は SpaceUseType::Unknown (Space.name に原ラベル保持)。
pub(crate) fn map_use_type(name: &str) -> SpaceUseType {
    match name {
        "genkan" => SpaceUseType::Entrance,
        "ldk" => SpaceUseType::LivingRoom,
        "tea-room" => SpaceUseType::Unknown, // 茶室の enum なし
        "bathroom" => SpaceUseType::Bathroom,
        "bedroom-study" => SpaceUseType::Bedroom,
        "atelier" => SpaceUseType::Office,
        "annex" => SpaceUseType::Bedroom,
        "studio-basement" => SpaceUseType::Unknown, // 地下スタジオの enum なし
        _ => SpaceUseType::Unknown,
    }
}

/// Phase P3.4 (A5): courtyard を 1 つの Space として組み立てる。
///
/// Site の中央に固定 6×6m の rect として配置。SpaceUseType::Void により
/// 室床面積・床メッシュ・視線障害物から除外する。boundary は
/// 既設として保持し、solver が PrePlaced obstacle として避ける。
///
/// 残課題 (P3.x):
/// - 地形・深さ・開放率を幾何へ反映する処理は未実装
/// - elements (楓 / 水盤 / 踏み石 / 苔) は landscape 層、本 phase では未対応
fn build_courtyard_space(spec: &DesignSpec) -> Option<Space> {
    let _cs = spec.courtyard.as_ref()?;
    let (site_w_m, site_d_m) = spec.site.dimensions.unwrap_or(DEFAULT_SITE_DIMENSIONS_M);
    let cx = site_w_m * 1000.0 / 2.0;
    let cy = site_d_m * 1000.0 / 2.0;
    // 固定 6×6m の void rect (stub、Phase P3.x で design-spec の elements 等から動的に)
    let half_mm = 3000.0;
    Some(Space {
        id: uuid::Uuid::now_v7(),
        name: "courtyard".into(),
        symbol: String::new(),
        boundary: cad_core::space::Boundary::from(vec![
            Point2D {
                x: cx - half_mm,
                y: cy - half_mm,
            },
            Point2D {
                x: cx + half_mm,
                y: cy - half_mm,
            },
            Point2D {
                x: cx + half_mm,
                y: cy + half_mm,
            },
            Point2D {
                x: cx - half_mm,
                y: cy + half_mm,
            },
        ]),
        use_type: SpaceUseType::Void,
        is_habitable: false,
        ceiling_height: None, // void = 屋根なし
        level_range: None,
        interior_fire_restriction: cad_core::material::InteriorFireResistance::default(),
        finishes: SpaceFinishes::default(),
        smoke_exhaust: None,
        evacuation_distance: None,
        floor_substrate: None,
        wall_ids: Vec::new(),
    })
}

/// P3.9 (A3): design-spec の `connects-to via="ramp"` と `access-via "ramp"` の
/// 両側冗長表現から Connector::Ramp の集合を構築する。
///
/// ## 重複排除ルール
///
/// design-spec では同じスロープが
///   - 上側 program: `connects-to "studio-basement" via="ramp"` (= access_from は不在)
///   - 下側 program: `access-from "atelier"; access-via "ramp"`
///
/// と双方向に記述される慣例。本関数は `(from, to)` を **空間名アルファベット順**
/// で正規化したキーで dedup し、 1 つの Ramp に集約する。
///
/// ## 階解決
///
/// 各 endpoint の floor_name は `programs[name].level_m` を [`format_floor_name`]
/// に通して逆引き。 program 一覧に無い場合は floor_name 未指定 (Building 側で
/// 名前一意性に委ねる)。
fn build_ramp_connectors(programs: &[ProgramSpec]) -> Vec<Connector> {
    use std::collections::HashSet;

    let floor_of = |name: &str| -> Option<String> {
        programs
            .iter()
            .find(|p| p.name == name)
            .map(|p| format_floor_name(p.level_m))
    };

    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut out: Vec<Connector> = Vec::new();

    let mut emit = |from: String, to: String, out: &mut Vec<Connector>| {
        // 正規化キー (alphabetical) で dedup
        let key = if from <= to {
            (from.clone(), to.clone())
        } else {
            (to.clone(), from.clone())
        };
        if !seen.insert(key) {
            return;
        }
        let from_ep = match floor_of(&from) {
            Some(f) => ConnectorEndpoint::space_on_floor(from, f),
            None => ConnectorEndpoint::space(from),
        };
        let to_ep = match floor_of(&to) {
            Some(f) => ConnectorEndpoint::space_on_floor(to, f),
            None => ConnectorEndpoint::space(to),
        };
        out.push(Connector::Ramp(Ramp::new(from_ep, to_ep)));
    };

    for p in programs {
        // 上側 program の connects-to via=ramp
        if let Some(c) = &p.connects_to
            && c.via.as_deref() == Some("ramp")
        {
            emit(p.name.clone(), c.target.clone(), &mut out);
        }
        // 下側 program の access-from + access-via=ramp
        if p.access_via.as_deref() == Some("ramp")
            && let Some(from) = &p.access_from
        {
            emit(from.clone(), p.name.clone(), &mut out);
        }
    }

    out
}

/// 該当 level (m) の Floor を見つけて、Space を push。Floor は build 時に生成済の前提。
fn place_into_floor(building: &mut Building, level_m: f64, space: Space) {
    let level_mm = level_m * 1000.0;
    if let Some(floor) = building
        .floors
        .iter_mut()
        .find(|f| (f.level - level_mm).abs() < 1e-3)
    {
        floor.spaces.push(space);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{DesignSpec, ProgramSpec, SiteSpec};

    fn mk_program(name: &str, level_m: f64, area_tsubo: f64) -> ProgramSpec {
        ProgramSpec {
            name: name.into(),
            level_m,
            area_tsubo: Some(area_tsubo),
            ..Default::default()
        }
    }

    #[test]
    fn place_grid_assigns_polygon_to_each_space() {
        let spec = DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![mk_program("genkan", 0.0, 3.0), mk_program("ldk", 0.0, 20.0)],
            ..Default::default()
        };
        let project = translate(&spec).expect("translate ok");
        let building = &project.sites[0].buildings[0];
        let floor = &building.floors[0];
        assert_eq!(floor.spaces.len(), 2);
        for space in &floor.spaces {
            assert_eq!(space.boundary.points.len(), 4, "rect polygon");
        }
    }

    #[test]
    fn axis_anchored_program_aligns_with_external_anchor() {
        // P3.8: genkan (北 wing) が south-garden (= 18m × 18m site の南辺中点 (9000, 0)) に
        // axis 整列されると、centroid x ≈ 9000 になる
        use crate::spec::VisualAxisSpec;
        let spec = DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                access_side: Some("north".into()),
                ..Default::default()
            },
            programs: vec![ProgramSpec {
                name: "genkan".into(),
                level_m: 0.0,
                area_tsubo: Some(3.0),
                wing: Some("north".into()),
                ..Default::default()
            }],
            visual_axes: vec![VisualAxisSpec {
                name: "north-south".into(),
                from: "genkan".into(),
                to: "south-garden".into(),
                passes: vec![],
                floor: None,
            }],
            ..Default::default()
        };
        let project = translate(&spec).expect("translate ok");
        let genkan = project.sites[0].buildings[0].floors[0]
            .spaces
            .iter()
            .find(|s| s.name == "genkan")
            .expect("genkan exists");

        let centroid_x: f64 = genkan.boundary.points.iter().map(|p| p.x).sum::<f64>()
            / genkan.boundary.points.len() as f64;
        // 18m × 18m site の南辺中点 x = 9000 mm。整列誤差は 1 mm 未満で OK
        assert!(
            (centroid_x - 9000.0).abs() < 1.0,
            "axis-aligned genkan centroid_x = {centroid_x}, expected ~9000"
        );
    }

    #[test]
    fn ramp_connector_is_emitted_from_connects_to() {
        // P3.9 (A3): 上側 program の connects-to via="ramp" 記述から Ramp を生成
        use crate::spec::Connection;
        let spec = DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![
                ProgramSpec {
                    name: "atelier".into(),
                    level_m: 0.0,
                    area_tsubo: Some(12.0),
                    connects_to: Some(Connection {
                        target: "studio-basement".into(),
                        via: Some("ramp".into()),
                    }),
                    ..Default::default()
                },
                ProgramSpec {
                    name: "studio-basement".into(),
                    level_m: -4.0,
                    area_tsubo: Some(30.0),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let project = translate(&spec).expect("translate ok");
        let building = &project.sites[0].buildings[0];
        assert_eq!(building.connectors.len(), 1, "exactly 1 ramp emitted");
        let ramp = building
            .find_connector("atelier", "studio-basement")
            .expect("ramp lookup");
        assert_eq!(ramp.from().space_name, "atelier");
        assert_eq!(ramp.to().space_name, "studio-basement");
        assert_eq!(ramp.from().floor_name.as_deref(), Some("1F"));
        assert_eq!(ramp.to().floor_name.as_deref(), Some("B4.0m"));
    }

    #[test]
    fn ramp_connector_dedups_bidirectional_descriptions() {
        // P3.9 (A3): atelier の connects-to=basement と basement の access-via=ramp+access-from=atelier
        // は同じスロープの双方向冗長表現。 1 つの Connector に集約されること。
        use crate::spec::Connection;
        let spec = DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![
                ProgramSpec {
                    name: "atelier".into(),
                    level_m: 0.0,
                    area_tsubo: Some(12.0),
                    connects_to: Some(Connection {
                        target: "studio-basement".into(),
                        via: Some("ramp".into()),
                    }),
                    ..Default::default()
                },
                ProgramSpec {
                    name: "studio-basement".into(),
                    level_m: -4.0,
                    area_tsubo: Some(30.0),
                    access_from: Some("atelier".into()),
                    access_via: Some("ramp".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let project = translate(&spec).expect("translate ok");
        let connectors = &project.sites[0].buildings[0].connectors;
        assert_eq!(
            connectors.len(),
            1,
            "bidirectional descriptions deduped to 1 ramp; got {connectors:?}"
        );
    }

    #[test]
    fn place_grid_uses_tsubo_to_sqm() {
        let spec = DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![mk_program("only", 0.0, 1.0)],
            ..Default::default()
        };
        let project = translate(&spec).unwrap();
        let space = &project.sites[0].buildings[0].floors[0].spaces[0];
        // 1 坪 ≈ 3.305785 m² → 1 辺 sqrt(3305785) ≈ 1818.18 mm
        let side_mm = (TSUBO_TO_SQM * 1_000_000.0).sqrt();
        let p2 = space.boundary.points[2];
        assert!((p2.x - side_mm).abs() < 1.0);
        assert!((p2.y - side_mm).abs() < 1.0);
    }

    // ── P4.1 (A4): level range ──────────────────────────────

    #[test]
    fn level_range_set_from_level_end_m() {
        // LDK: level-m 0.0 + level-end-m 0.6 → (0.0, 600.0) mm
        let prog = ProgramSpec {
            name: "ldk".into(),
            level_m: 0.0,
            level_end_m: Some(0.6),
            ..Default::default()
        };
        let space = build_space(&prog, None);
        assert_eq!(space.level_range, Some((0.0, 600.0)));
    }

    #[test]
    fn level_range_normalized_when_descending() {
        // level-m 0.6 + level-end-m 0.0 でも (min, max) に正規化される
        let prog = ProgramSpec {
            name: "ldk".into(),
            level_m: 0.6,
            level_end_m: Some(0.0),
            ..Default::default()
        };
        let space = build_space(&prog, None);
        assert_eq!(space.level_range, Some((0.0, 600.0)));
    }

    #[test]
    fn level_range_none_without_level_end() {
        let prog = mk_program("genkan", 0.0, 3.0);
        let space = build_space(&prog, None);
        assert_eq!(space.level_range, None);
    }

    // ── P5.1 (A9): design intent persist ──────────────────────────────

    #[test]
    fn design_intent_persisted_to_project() {
        use crate::spec::{Principle, ReferencesSpec};
        let spec = DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![mk_program("ldk", 0.0, 20.0)],
            principles: vec![Principle {
                name: "void-purity".into(),
                dna: Some("OMA+Wa".into()),
            }],
            references: Some(ReferencesSpec {
                architect_primary: Some("Tsuyoshi Tane (ATTA)".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let project = translate(&spec).unwrap();
        let intent = project.design_intent.expect("design_intent persisted");
        assert_eq!(intent.principles.len(), 1);
        assert_eq!(intent.principles[0].name, "void-purity");
        assert_eq!(intent.principles[0].dna.as_deref(), Some("OMA+Wa"));
        assert_eq!(
            intent.references.unwrap().architect_primary.as_deref(),
            Some("Tsuyoshi Tane (ATTA)")
        );
    }

    #[test]
    fn design_intent_none_without_principles_or_references() {
        let spec = DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![mk_program("ldk", 0.0, 20.0)],
            ..Default::default()
        };
        let project = translate(&spec).unwrap();
        assert!(project.design_intent.is_none());
    }

    // ── P4.2a (A8): 素材配布 ──────────────────────────────

    use crate::spec::{FloorByRoom, MaterialsSpec};

    fn mk_materials(floor_by_room: Vec<FloorByRoom>) -> MaterialsSpec {
        MaterialsSpec {
            primary: Some("cedar-formwork-concrete".into()),
            floor_by_room,
            ..Default::default()
        }
    }

    #[test]
    fn floor_finish_from_program_material_floor() {
        let prog = ProgramSpec {
            name: "tea-room".into(),
            material_floor: Some("tatami".into()),
            ..Default::default()
        };
        let space = build_space(&prog, None);
        assert_eq!(space.finishes.floor.unwrap().material.unwrap(), "tatami");
    }

    #[test]
    fn floor_finish_falls_back_to_floor_by_room() {
        let prog = ProgramSpec {
            name: "atelier".into(),
            ..Default::default()
        };
        let materials = mk_materials(vec![FloorByRoom {
            material: "solid-wood".into(),
            rooms: vec!["atelier".into(), "annex".into()],
        }]);
        let space = build_space(&prog, Some(&materials));
        assert_eq!(
            space.finishes.floor.unwrap().material.unwrap(),
            "solid-wood"
        );
    }

    #[test]
    fn program_material_overrides_floor_by_room() {
        // sample 実データ再現: studio-basement は個別 "concrete-black" と
        // floor-by-room "black-concrete" で食い違う → 個別が勝つ
        let prog = ProgramSpec {
            name: "studio-basement".into(),
            material_floor: Some("concrete-black".into()),
            ..Default::default()
        };
        let materials = mk_materials(vec![FloorByRoom {
            material: "black-concrete".into(),
            rooms: vec!["studio-basement".into()],
        }]);
        let space = build_space(&prog, Some(&materials));
        assert_eq!(
            space.finishes.floor.unwrap().material.unwrap(),
            "concrete-black"
        );
    }

    #[test]
    fn wall_finish_from_material_walls() {
        let prog = ProgramSpec {
            name: "studio-basement".into(),
            material_walls: Some("concrete-black".into()),
            ..Default::default()
        };
        let space = build_space(&prog, None);
        assert_eq!(
            space.finishes.wall.unwrap().material.unwrap(),
            "concrete-black"
        );
        assert!(space.finishes.ceiling.is_none());
    }

    #[test]
    fn primary_material_stored_in_building_metadata() {
        let spec = DesignSpec {
            project_name: "test".into(),
            site: SiteSpec {
                dimensions: Some((18.0, 18.0)),
                ..Default::default()
            },
            programs: vec![mk_program("ldk", 0.0, 20.0)],
            materials: Some(mk_materials(vec![])),
            ..Default::default()
        };
        let project = translate(&spec).unwrap();
        assert_eq!(
            project.sites[0].buildings[0]
                .metadata
                .primary_material
                .as_deref(),
            Some("cedar-formwork-concrete")
        );
    }
}
