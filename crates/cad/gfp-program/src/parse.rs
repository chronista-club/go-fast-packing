//! KDL → DesignSpec の parse 実装。
//!
//! `kdl = "6"` (workspace dep、v2 syntax) を使用。各 child node を name で
//! 分岐して struct を組み立てる。未知 node は forward-compat のため無視。

use crate::spec::*;
use crate::zoning::ZoningKind;
use kdl::{KdlDocument, KdlNode, KdlValue};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("KDL parse error: {0}")]
    Kdl(String),
    #[error("missing top-level 'project' node")]
    MissingProject,
    #[error("missing required field: {0}")]
    MissingField(&'static str),
    #[error("invalid value for field {field}: {value}")]
    InvalidValue { field: &'static str, value: String },
}

/// design-spec.kdl の text を parse して DesignSpec を返す。
///
/// kdl 6.5.0 は KDL v2 only。design-spec.kdl が `true` (v1 keyword) を含む
/// 場合は parse 失敗するので、`#true` (v2 keyword) で書く必要がある。
pub fn parse_design_spec(kdl_text: &str) -> Result<DesignSpec, ParseError> {
    let doc: KdlDocument = kdl_text
        .parse()
        .map_err(|e: kdl::KdlError| ParseError::Kdl(format!("{e:?}")))?;

    let project = doc
        .nodes()
        .iter()
        .find(|n| n.name().value() == "project")
        .ok_or(ParseError::MissingProject)?;

    let project_name = first_string(project).ok_or(ParseError::MissingField("project name"))?;

    let mut spec = DesignSpec {
        project_name,
        ..Default::default()
    };

    if let Some(children) = project.children() {
        for node in children.nodes() {
            match node.name().value() {
                "metadata" => spec.metadata = parse_metadata(node),
                "site" => spec.site = parse_site(node),
                "principles" => spec.principles = parse_principles(node),
                "programs" => spec.programs = parse_programs(node),
                "courtyard" => spec.courtyard = Some(parse_courtyard(node)),
                "section" => spec.section = Some(parse_section(node)),
                "materials" => spec.materials = Some(parse_materials(node)),
                "visual-axes" => spec.visual_axes = parse_visual_axes(node),
                "references" => spec.references = Some(parse_references(node)),
                "budget" => spec.budget = Some(parse_budget(node)),
                "test-objectives" => spec.test_objectives = parse_test_objectives(node),
                _ => {} // unknown node — forward-compat
            }
        }
    }

    Ok(spec)
}

// ---------------------------------------------------------------
// helpers
// ---------------------------------------------------------------

/// node の最初の引数 (positional entry) を文字列として取得。
fn first_string(node: &KdlNode) -> Option<String> {
    node.entries()
        .iter()
        .find(|e| e.name().is_none())
        .and_then(|e| value_string(e.value()))
}

/// node の最初の引数を f64 として取得。
fn first_f64(node: &KdlNode) -> Option<f64> {
    node.entries()
        .iter()
        .find(|e| e.name().is_none())
        .and_then(|e| value_f64(e.value()))
}

/// node の最初の引数を bool として取得。
fn first_bool(node: &KdlNode) -> Option<bool> {
    node.entries()
        .iter()
        .find(|e| e.name().is_none())
        .and_then(|e| value_bool(e.value()))
}

/// node の name="value" 形式 property を文字列で取得。
fn property_string(node: &KdlNode, prop: &str) -> Option<String> {
    node.entries()
        .iter()
        .find(|e| e.name().map(|n| n.value()) == Some(prop))
        .and_then(|e| value_string(e.value()))
}

/// node の name="value" 形式 property を f64 で取得。
fn property_f64(node: &KdlNode, prop: &str) -> Option<f64> {
    node.entries()
        .iter()
        .find(|e| e.name().map(|n| n.value()) == Some(prop))
        .and_then(|e| value_f64(e.value()))
}

/// 全 positional 引数 (=string list)。
fn positional_strings(node: &KdlNode) -> Vec<String> {
    node.entries()
        .iter()
        .filter(|e| e.name().is_none())
        .filter_map(|e| value_string(e.value()))
        .collect()
}

fn value_string(v: &KdlValue) -> Option<String> {
    v.as_string().map(str::to_string)
}

fn value_f64(v: &KdlValue) -> Option<f64> {
    if let Some(f) = v.as_float() {
        Some(f)
    } else {
        v.as_integer().map(|i| i as f64)
    }
}

fn value_bool(v: &KdlValue) -> Option<bool> {
    v.as_bool()
}

// ---------------------------------------------------------------
// 各 section の parse
// ---------------------------------------------------------------

fn parse_metadata(node: &KdlNode) -> Metadata {
    let mut m = Metadata::default();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            let val = first_string(n);
            match n.name().value() {
                "location" => m.location = val,
                "owner-archetype" => m.owner_archetype = val,
                "design-date" => m.design_date = val,
                "target-completion" => m.target_completion = val,
                _ => {}
            }
        }
    }
    m
}

fn parse_site(node: &KdlNode) -> SiteSpec {
    let mut s = SiteSpec::default();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            match n.name().value() {
                "area-tsubo" => s.area_tsubo = first_f64(n),
                "area-sqm" => s.area_sqm = first_f64(n),
                "dimensions" => {
                    let w = property_f64(n, "w");
                    let d = property_f64(n, "d");
                    if let (Some(w), Some(d)) = (w, d) {
                        s.dimensions = Some((w, d));
                    }
                }
                "zoning" => {
                    if let Some(raw) = first_string(n) {
                        match ZoningKind::from_kebab_case(&raw) {
                            Some(k) => s.zoning = Some(k),
                            None => tracing::warn!(
                                raw_value = %raw,
                                "A1 zoning: 未知の用途地域文字列、 ZoningKind に解決できず drop (forward-compat)"
                            ),
                        }
                    }
                }
                "bcr" => s.bcr = first_f64(n),
                "far" => s.far = first_f64(n),
                "height-limit-m" => s.height_limit_m = first_f64(n),
                "access-side" => s.access_side = first_string(n),
                "estimated-land-price-jpy-per-tsubo" => {
                    s.estimated_land_price_jpy_per_tsubo = first_f64(n);
                }
                _ => {}
            }
        }
    }
    s
}

fn parse_principles(node: &KdlNode) -> Vec<Principle> {
    let mut out = Vec::new();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            if n.name().value() != "principle" {
                continue;
            }
            if let Some(name) = first_string(n) {
                out.push(Principle {
                    name,
                    dna: property_string(n, "dna"),
                });
            }
        }
    }
    out
}

fn parse_programs(node: &KdlNode) -> Vec<ProgramSpec> {
    let mut out = Vec::new();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            if n.name().value() != "program" {
                continue;
            }
            let Some(name) = first_string(n) else {
                continue;
            };
            let mut p = ProgramSpec {
                name,
                ..Default::default()
            };
            if let Some(prog_children) = n.children() {
                for c in prog_children.nodes() {
                    parse_program_field(&mut p, c);
                }
            }
            out.push(p);
        }
    }
    out
}

fn parse_program_field(p: &mut ProgramSpec, n: &KdlNode) {
    match n.name().value() {
        "level-m" => {
            if let Some(v) = first_f64(n) {
                p.level_m = v;
            }
        }
        "level-end-m" => p.level_end_m = first_f64(n),
        "area-tsubo" => p.area_tsubo = first_f64(n),
        "wing" => p.wing = first_string(n),
        "character" => p.character = first_string(n),
        "isolation" => p.isolation = first_string(n),
        "style" => p.style = first_string(n),
        "entrance" => p.entrance = first_string(n),
        "material-floor" => p.material_floor = first_string(n),
        "material-walls" => p.material_walls = first_string(n),
        "ceiling-height-m" => p.ceiling_height_m = first_f64(n),
        "adjacent-to" => {
            if let Some(s) = first_string(n) {
                p.adjacent_to.push(s);
            }
        }
        "facing" => p.facing = first_string(n),
        "access-from" => p.access_from = first_string(n),
        "access-via" => p.access_via = first_string(n),
        "connects-to" => {
            if let Some(target) = first_string(n) {
                p.connects_to = Some(Connection {
                    target,
                    via: property_string(n, "via"),
                });
            }
        }
        "soundproofing" => p.soundproofing = first_string(n),
        "features" => p.features = positional_strings(n),
        "feature" => {
            if let Some(s) = first_string(n) {
                p.features.push(s);
            }
        }
        "opening" => {
            if let Some(target) = first_string(n) {
                p.opening = Some(OpeningSpec {
                    target,
                    kind: property_string(n, "type"),
                });
            }
        }
        "type" => p.kind = first_string(n),
        "access" => p.access = first_string(n),
        _ => {}
    }
}

fn parse_courtyard(node: &KdlNode) -> CourtyardSpec {
    let mut c = CourtyardSpec::default();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            match n.name().value() {
                "topology" => {
                    if let Some(s) = first_string(n) {
                        c.topology = s;
                    }
                }
                "center-depth-m" => {
                    if let Some(v) = first_f64(n) {
                        c.center_depth_m = v;
                    }
                }
                "function" => {
                    if let Some(s) = first_string(n) {
                        c.function = s;
                    }
                }
                "viewable-from" => c.viewable_from = first_string(n),
                "opening-sky-percent" => c.opening_sky_percent = first_f64(n),
                "elements" => {
                    if let Some(elem_children) = n.children() {
                        for e in elem_children.nodes() {
                            if e.name().value() == "element"
                                && let Some(name) = first_string(e)
                            {
                                let mut elem = CourtyardElement {
                                    name,
                                    ..Default::default()
                                };
                                if let Some(ec) = e.children() {
                                    for f in ec.nodes() {
                                        parse_courtyard_element_field(&mut elem, f);
                                    }
                                }
                                c.elements.push(elem);
                            }
                        }
                    }
                }
                "sky-light-to-basement" => {
                    c.sky_light_to_basement = first_bool(n).unwrap_or(false);
                }
                _ => {}
            }
        }
    }
    c
}

fn parse_courtyard_element_field(e: &mut CourtyardElement, n: &KdlNode) {
    match n.name().value() {
        "position" => e.position = first_string(n),
        "age-years" => e.age_years = first_f64(n).map(|v| v as u32),
        "strategy" => e.strategy = first_string(n),
        "size-m" => {
            let w = property_f64(n, "w");
            let d = property_f64(n, "d");
            if let (Some(w), Some(d)) = (w, d) {
                e.size_m = Some((w, d));
            }
        }
        "feature" => e.feature = first_string(n),
        "pattern" => e.pattern = first_string(n),
        "count" => e.count = first_f64(n).map(|v| v as u32),
        "coverage" => e.coverage = first_string(n),
        "moss-species" => e.moss_species = first_string(n),
        _ => {}
    }
}

fn parse_section(node: &KdlNode) -> SectionSpec {
    let mut s = SectionSpec::default();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            match n.name().value() {
                "topography" => s.topography = first_string(n),
                "roof" => {
                    let mut r = RoofSpec::default();
                    if let Some(rc) = n.children() {
                        for f in rc.nodes() {
                            match f.name().value() {
                                "style" => r.style = first_string(f),
                                "material" => r.material = first_string(f),
                                "peak-height-m" => r.peak_height_m = first_f64(f),
                                "base-height-m" => r.base_height_m = first_f64(f),
                                _ => {}
                            }
                        }
                    }
                    s.roof = Some(r);
                }
                "floor" => {
                    let mut f_spec = SectionFloorSpec::default();
                    if let Some(fc) = n.children() {
                        for f in fc.nodes() {
                            match f.name().value() {
                                "strategy" => f_spec.strategy = first_string(f),
                                "no-stairs" => {
                                    f_spec.no_stairs = first_bool(f).unwrap_or(false);
                                }
                                "gradient-only" => {
                                    f_spec.gradient_only = first_bool(f).unwrap_or(false);
                                }
                                "levels-m" => {
                                    f_spec.levels_m = f
                                        .entries()
                                        .iter()
                                        .filter(|e| e.name().is_none())
                                        .filter_map(|e| value_f64(e.value()))
                                        .collect();
                                }
                                _ => {}
                            }
                        }
                    }
                    s.floor = Some(f_spec);
                }
                _ => {}
            }
        }
    }
    s
}

fn parse_materials(node: &KdlNode) -> MaterialsSpec {
    let mut m = MaterialsSpec::default();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            match n.name().value() {
                "primary" => m.primary = first_string(n),
                "external-skin" => {
                    if let Some(esc) = n.children() {
                        for f in esc.nodes() {
                            if f.name().value() == "face"
                                && let Some(face) = first_string(f)
                            {
                                m.external_skin.push(FaceMaterial {
                                    face,
                                    finish: property_string(f, "finish"),
                                    opening: property_string(f, "opening"),
                                });
                            }
                        }
                    }
                }
                "internal" => {
                    if let Some(ic) = n.children() {
                        for f in ic.nodes() {
                            match f.name().value() {
                                "wall-base" => m.internal.wall_base = first_string(f),
                                "wall-accent" => m.internal.wall_accent = first_string(f),
                                "ceiling" => m.internal.ceiling = first_string(f),
                                _ => {}
                            }
                        }
                    }
                }
                "details" => {
                    if let Some(dc) = n.children() {
                        for f in dc.nodes() {
                            let strs = positional_strings(f);
                            match f.name().value() {
                                "metal" => m.details.metal = strs,
                                "wood" => m.details.wood = strs,
                                "paper" => m.details.paper = strs,
                                _ => {}
                            }
                        }
                    }
                }
                "floor-by-room" => {
                    if let Some(fc) = n.children() {
                        for f in fc.nodes() {
                            let material = f.name().value().to_string();
                            let rooms = property_string(f, "rooms")
                                .map(|s| vec![s])
                                .unwrap_or_default();
                            // KDL の rooms="ldk" "atelier" は positional 文字列の連続として
                            // 出てくる場合があるので両方試す
                            let mut all_rooms: Vec<String> = positional_strings(f);
                            if !rooms.is_empty() && all_rooms.is_empty() {
                                all_rooms = rooms;
                            }
                            if !all_rooms.is_empty() {
                                m.floor_by_room.push(FloorByRoom {
                                    material,
                                    rooms: all_rooms,
                                });
                            }
                        }
                    }
                }
                "forbidden" => {
                    if let Some(fc) = n.children() {
                        for f in fc.nodes() {
                            if f.name().value() == "material"
                                && let Some(s) = first_string(f)
                            {
                                m.forbidden.push(s);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    m
}

fn parse_visual_axes(node: &KdlNode) -> Vec<VisualAxisSpec> {
    let mut out = Vec::new();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            if n.name().value() != "axis" {
                continue;
            }
            let name = first_string(n).unwrap_or_default();
            let from = property_string(n, "from").unwrap_or_default();
            let to = property_string(n, "to").unwrap_or_default();
            let passes_one = property_string(n, "passes")
                .map(|s| vec![s])
                .unwrap_or_default();
            let mut passes = passes_one;
            // passes は複数の場合 entry positional になる可能性、後段で全 positional を拾う
            for e in n.entries() {
                if e.name().is_some() {
                    continue;
                }
                if let Some(s) = value_string(e.value())
                    && s != name
                {
                    passes.push(s);
                }
            }
            // P3.6: principal view plane Floor (cross-Floor axis support)
            let floor = property_f64(n, "floor");
            out.push(VisualAxisSpec {
                name,
                from,
                to,
                passes,
                floor,
            });
        }
    }
    out
}

fn parse_references(node: &KdlNode) -> ReferencesSpec {
    let mut r = ReferencesSpec::default();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            match n.name().value() {
                "architect-primary" => r.architect_primary = first_string(n),
                "architect-alternates" => r.architect_alternates = positional_strings(n),
                "acoustic-design" => r.acoustic_design = first_string(n),
                "influences" => r.influences = positional_strings(n),
                _ => {}
            }
        }
    }
    r
}

fn parse_budget(node: &KdlNode) -> BudgetSpec {
    let mut b = BudgetSpec {
        currency: property_string(node, "currency"),
        ..Default::default()
    };
    if let Some(children) = node.children() {
        for n in children.nodes() {
            let v = first_f64(n).map(|x| x as u64);
            match n.name().value() {
                "land" => b.land = v,
                "building" => b.building = v,
                "design-fee" => b.design_fee = v,
                "landscape" => b.landscape = v,
                "misc" => b.misc = v,
                "total" => b.total = v,
                _ => {}
            }
        }
    }
    b
}

fn parse_test_objectives(node: &KdlNode) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(children) = node.children() {
        for n in children.nodes() {
            if n.name().value() == "objective"
                && let Some(s) = first_string(n)
            {
                out.push(s);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_minimal() {
        let kdl = r#"
            project "test" {
                site {
                    area-tsubo 100
                }
            }
        "#;
        let spec = parse_design_spec(kdl).expect("parse should succeed");
        assert_eq!(spec.project_name, "test");
        assert_eq!(spec.site.area_tsubo, Some(100.0));
    }

    #[test]
    fn parse_missing_project() {
        let kdl = r#"site { }"#;
        let err = parse_design_spec(kdl).unwrap_err();
        assert!(matches!(err, ParseError::MissingProject));
    }

    #[test]
    fn parse_zoning_known_string_to_enum() {
        // P3.10: kebab-case 文字列が ZoningKind に解決される
        let kdl = r#"
            project "test" {
                site {
                    zoning "type-1-low-residential"
                }
            }
        "#;
        let spec = parse_design_spec(kdl).unwrap();
        assert_eq!(spec.site.zoning, Some(ZoningKind::Type1LowResidential));
    }

    #[test]
    fn parse_zoning_unknown_string_drops_to_none() {
        // P3.10: 未知の zoning 文字列は forward-compat 方針で drop され None
        let kdl = r#"
            project "test" {
                site {
                    zoning "type-99-fictional"
                }
            }
        "#;
        let spec = parse_design_spec(kdl).unwrap();
        assert_eq!(spec.site.zoning, None);
    }

    #[test]
    fn parse_zoning_absent_is_none() {
        let kdl = r#"
            project "test" {
                site { }
            }
        "#;
        let spec = parse_design_spec(kdl).unwrap();
        assert_eq!(spec.site.zoning, None);
    }
}
