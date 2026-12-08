use crate::spec::{DesignSpec, MaterialsSpec, ProgramSpec, SiteSpec};
use cad_core::material::Finish;
use cad_core::units::Point2D;
use cad_core::{
    Boundary, BoundaryKind, Building, Connector, ConnectorEndpoint, Floor, Project, Ramp, Site,
    Space, SpaceFinishes, SpaceUseType,
};
use thiserror::Error;

pub const TSUBO_TO_SQM: f64 = 3.305_785_124_0;
pub(crate) const DEFAULT_SITE_DIMENSIONS_M: (f64, f64) = (18.0, 18.0);
pub(crate) const DEFAULT_PROGRAM_AREA_SQM: f64 = 16.0;

#[derive(Debug, Error)]
pub enum TranslateError {
    #[error("site has no dimensions; cannot synthesize boundary polygon")]
    MissingDimensions,
}

pub fn translate(spec: &DesignSpec) -> Result<Project, TranslateError> {
    translate_with_report(spec).map(|(project, _)| project)
}

pub fn translate_with_report(
    spec: &DesignSpec,
) -> Result<(Project, crate::solver::SolverReport), TranslateError> {
    let mut project = Project::new(&spec.project_name);
    project.client = None;
    project.designer = None;
    project.design_intent = build_design_intent(spec);

    let mut site = Site::new(&spec.project_name);
    site.address = spec.metadata.location.clone();
    site.boundaries = build_site_boundaries(&spec.site, spec.site.access_side.as_deref())?;

    let mut building = Building::new(&spec.project_name);
    building.metadata.primary_material = spec.materials.as_ref().and_then(|m| m.primary.clone());
    let levels = collect_levels(spec);
    for &level_m in &levels {
        let level_mm = level_m * 1000.0;
        let height_mm = 3000.0;
        let floor_name = format_floor_name(level_m);
        building.add_floor(Floor::new(floor_name, level_mm, height_mm));
    }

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

    for prog in &spec.programs {
        let space = build_space(prog, spec.materials.as_ref());
        place_into_floor(&mut building, prog.level_m, space);
    }

    building.connectors = build_ramp_connectors(&spec.programs);

    let report = crate::solver::solve(spec, &site.boundaries, &pre_placed);
    crate::solver::apply_placements(&mut building, &report);

    site.buildings.push(building);
    project.add_site(site);
    Ok((project, report))
}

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

fn build_site_boundaries(
    site: &SiteSpec,
    access_side: Option<&str>,
) -> Result<Vec<Boundary>, TranslateError> {
    let (w_m, d_m) = site.dimensions.ok_or(TranslateError::MissingDimensions)?;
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
    if spec.courtyard.is_some() {
        levels.push(0.0);
    }

    levels.sort_by(|a, b| a.total_cmp(b));
    levels.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    levels
}

fn format_floor_name(level_m: f64) -> String {
    if (level_m - 0.0).abs() < 1e-6 {
        "1F".to_string()
    } else if level_m < 0.0 {
        format!("B{:.1}m", -level_m)
    } else {
        format!("{:.1}m", level_m)
    }
}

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

fn resolve_wall_finish(prog: &ProgramSpec) -> Option<Finish> {
    prog.material_walls.as_ref().map(|m| Finish {
        material: Some(m.clone()),
        ..Default::default()
    })
}

fn build_space(prog: &ProgramSpec, materials: Option<&MaterialsSpec>) -> Space {
    let use_type = map_use_type(&prog.name);
    let ceiling_mm = prog.ceiling_height_m.map(|m| m * 1000.0);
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

pub(crate) fn map_use_type(name: &str) -> SpaceUseType {
    match name {
        "genkan" => SpaceUseType::Entrance,
        "ldk" => SpaceUseType::LivingRoom,
        "tea-room" => SpaceUseType::Unknown,
        "bathroom" => SpaceUseType::Bathroom,
        "bedroom-study" => SpaceUseType::Bedroom,
        "atelier" => SpaceUseType::Office,
        "annex" => SpaceUseType::Bedroom,
        "studio-basement" => SpaceUseType::Unknown,
        _ => SpaceUseType::Unknown,
    }
}

fn build_courtyard_space(spec: &DesignSpec) -> Option<Space> {
    let _cs = spec.courtyard.as_ref()?;
    let (site_w_m, site_d_m) = spec.site.dimensions.unwrap_or(DEFAULT_SITE_DIMENSIONS_M);
    let cx = site_w_m * 1000.0 / 2.0;
    let cy = site_d_m * 1000.0 / 2.0;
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
        ceiling_height: None,
        level_range: None,
        interior_fire_restriction: cad_core::material::InteriorFireResistance::default(),
        finishes: SpaceFinishes::default(),
        smoke_exhaust: None,
        evacuation_distance: None,
        floor_substrate: None,
        wall_ids: Vec::new(),
    })
}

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
        if let Some(c) = &p.connects_to
            && c.via.as_deref() == Some("ramp")
        {
            emit(p.name.clone(), c.target.clone(), &mut out);
        }
        if p.access_via.as_deref() == Some("ramp")
            && let Some(from) = &p.access_from
        {
            emit(from.clone(), p.name.clone(), &mut out);
        }
    }

    out
}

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
        assert!(
            (centroid_x - 9000.0).abs() < 1.0,
            "axis-aligned genkan centroid_x = {centroid_x}, expected ~9000"
        );
    }

    #[test]
    fn ramp_connector_is_emitted_from_connects_to() {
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
        let side_mm = (TSUBO_TO_SQM * 1_000_000.0).sqrt();
        let p2 = space.boundary.points[2];
        assert!((p2.x - side_mm).abs() < 1.0);
        assert!((p2.y - side_mm).abs() < 1.0);
    }

    #[test]
    fn level_range_set_from_level_end_m() {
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
