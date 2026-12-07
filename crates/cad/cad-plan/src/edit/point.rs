//! 仮参照名付きの新設点候補を既存参照または新しい point に解決する。保存はしない。
use kdl::{KdlDocument, KdlEntry, KdlEntryFormat, KdlNode, KdlValue};

use super::node::{child_doc, choose_name_reserved, floor_nodes, quoted_entry, resolve_point};
use super::text::{insert_after, insert_into_empty};
use super::{EditError, NewPoint, unique};
use crate::geom::{Pt, same_pt};

pub(super) fn prepare(
    text: &str,
    doc: &KdlDocument,
    floor: &str,
    endpoints: [&str; 2],
    points: &[NewPoint],
    reserved: Option<&str>,
) -> Result<(String, [String; 2], Vec<String>), EditError> {
    let nodes = floor_nodes(doc, floor)?;
    let mut names = std::collections::HashSet::new();
    let invalid = || EditError::InvalidValue {
        field: "points".into(),
    };
    for point in points {
        if !point.x.is_finite()
            || !point.y.is_finite()
            || point.name.trim().is_empty()
            || point.name.contains('/')
            || !names.insert(point.name.as_str())
            || !endpoints.contains(&point.name.as_str())
            || nodes.nodes().iter().any(|n| {
                n.name().value() == "point"
                    && n.get(0).and_then(KdlValue::as_string) == Some(point.name.as_str())
            })
        {
            return Err(invalid());
        }
    }
    if points.len() == 2
        && same_pt(
            Pt::new(points[0].x, points[0].y),
            Pt::new(points[1].x, points[1].y),
        )
    {
        return Err(invalid());
    }
    // 新設候補以外の参照は元文書で検査し、採番で未定義の参照を満たさない。
    for name in endpoints {
        if !names.contains(name) {
            resolve_point(doc, nodes, name)?;
        }
    }
    let mut next = text.to_owned();
    let mut references = endpoints.map(str::to_owned);
    let mut added = Vec::new();
    for point in points {
        let (x, y) = (point.x, point.y);
        // 一つ目に足した点も再利用し、更新済みのspanで次を挿す。
        let current =
            KdlDocument::parse_v2(&next).map_err(|e| EditError::Document(e.to_string()))?;
        let nodes = floor_nodes(&current, floor)?;
        if let Some(name) = existing(&current, nodes, Pt::new(x, y))? {
            for (i, reference) in endpoints.iter().enumerate() {
                if *reference == point.name {
                    references[i] = name.clone();
                }
            }
            continue;
        }
        let name = choose_name_reserved(&current, None, "P", reserved)?;
        let mut node = KdlNode::new("point");
        node.set_format(kdl::KdlNodeFormat::default());
        node.push(quoted_entry(None, &name));
        for (key, value) in [("x", x), ("y", y)] {
            let mut entry = KdlEntry::new_prop(key, value);
            entry.set_format(KdlEntryFormat {
                leading: " ".into(),
                value_repr: if value.abs() >= 2_f64.powi(127) {
                    format!("{value:e}")
                } else {
                    value.to_string()
                },
                ..Default::default()
            });
            node.push(entry);
        }
        let anchor = nodes
            .nodes()
            .iter()
            .rev()
            .find(|n| n.name().value() == "point")
            .or_else(|| nodes.nodes().last());
        next = match anchor {
            Some(anchor) => insert_after(&next, anchor, &node),
            None => insert_into_empty(&next, nodes, &node),
        };
        for (i, reference) in endpoints.iter().enumerate() {
            if *reference == point.name {
                references[i] = name.clone();
            }
        }
        added.push(name);
    }
    Ok((next, references, added))
}

// 階のpointを文書順で優先し、続いてgridのx、yを文書順で探す。
// 候補は通常の参照解決に通し、曖昧・非有限の定義を黙って採用しない。
fn existing(doc: &KdlDocument, nodes: &KdlDocument, pt: Pt) -> Result<Option<String>, EditError> {
    for node in nodes.nodes().iter().filter(|n| n.name().value() == "point") {
        if let Some(name) = node.get(0).and_then(KdlValue::as_string)
            && same_pt(resolve_point(doc, nodes, name)?, pt)
        {
            return Ok(Some(name.to_owned()));
        }
    }
    let building = child_doc(&doc.nodes()[unique(doc, &["building"], None)?])?;
    if !building.nodes().iter().any(|n| n.name().value() == "grid") {
        return Ok(None);
    }
    let grid = child_doc(&building.nodes()[unique(building, &["grid"], None)?])?;
    for x in grid.nodes().iter().filter(|n| n.name().value() == "x") {
        for y in grid.nodes().iter().filter(|n| n.name().value() == "y") {
            if let (Some(x), Some(y)) = (
                x.get(0).and_then(KdlValue::as_string),
                y.get(0).and_then(KdlValue::as_string),
            ) {
                let name = format!("{x}/{y}");
                if same_pt(resolve_point(doc, nodes, &name)?, pt) {
                    return Ok(Some(name));
                }
            }
        }
    }
    Ok(None)
}
