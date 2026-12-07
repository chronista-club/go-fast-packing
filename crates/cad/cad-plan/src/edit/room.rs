//! 輪郭上の既存点で部屋を二つに分ける。壁も含め、一つの本文を返す。
use kdl::{KdlDocument, KdlNode, KdlValue};

use super::node::{child_doc, floor_nodes, quoted_entry, resolve_point};
use super::text::insert_after;
use super::{AppliedEdit, EditError, Update, children, floor_target, select, unique, wall};
use crate::geom::{Pt, is_simple_polygon, same_pt, signed_area};

pub(super) fn split_room(
    doc: &KdlDocument,
    floor: &str,
    room: &str,
    endpoints: [&str; 2],
    name: &str,
    wall_updates: Vec<Update>,
) -> Result<AppliedEdit, EditError> {
    let nodes = floor_nodes(doc, floor)?;
    let source = &nodes.nodes()[unique(nodes, &["room"], Some(room))?];
    if name.trim().is_empty()
        || nodes.nodes().iter().any(|n| {
            n.name().value() == "room" && n.get(0).and_then(KdlValue::as_string) == Some(name)
        })
    {
        return Err(invalid("name"));
    }
    let body = child_doc(source)?;
    let corners = &body.nodes()[unique(body, &["corners"], None)?];
    let original: Vec<_> = corners
        .entries()
        .iter()
        .map(|e| {
            let name = e
                .value()
                .as_string()
                .filter(|_| e.name().is_none())
                .ok_or_else(|| invalid("corners"))?;
            Ok(Vertex {
                name,
                pt: resolve_point(doc, nodes, name)?,
            })
        })
        .collect::<Result<_, EditError>>()?;
    let [from, to] = endpoints;
    let a = resolve_point(doc, nodes, from)?;
    let b = resolve_point(doc, nodes, to)?;
    let (kept, added) = split(
        &original,
        [Vertex { name: from, pt: a }, Vertex { name: to, pt: b }],
    )?;

    // ASTの書式を保ち、元のcornersの値だけ変更する。参照を減らしても注記を捨てない。
    let mut changed = doc.clone();
    let building = select(&mut changed, &["building"], None)?;
    let target = floor_target(children(building)?, floor, &["room"], room)?;
    rewrite_corners(select(children(target)?, &["corners"], None)?, &kept);
    let mut next = changed.to_string();
    let current = parse_doc(&next)?;
    let nodes = floor_nodes(&current, floor)?;
    let anchor = &nodes.nodes()[unique(nodes, &["room"], Some(room))?];
    next = insert_after(&next, anchor, &new_room(name, source, &added)?);

    let mut summary =
        format!("階 {floor} の部屋 {room:?} を {from:?} → {to:?} で分ける（新しい部屋 {name:?}");
    if !wall_updates.is_empty() {
        // 部屋を足した後に採番するので、新部屋名が W<n> でも壁名と衝突しない。
        let current = parse_doc(&next)?;
        if !wall::has_wall(&current, floor_nodes(&current, floor)?, a, b) {
            let (with_wall, wall_name) =
                wall::add_wall(&next, &current, floor, endpoints, None, wall_updates)?;
            next = with_wall;
            summary.push_str(&format!("、壁 {wall_name:?} を足す"));
        }
    }
    summary.push('）');
    Ok(AppliedEdit {
        text: next,
        summary,
        added: Some(name.to_owned()),
    })
}

#[derive(Clone, Copy)]
struct Vertex<'a> {
    name: &'a str,
    pt: Pt,
}

// 頂点を優先する。辺上の点は最寄りの投影点と same_pt で比べる (1 mm の
// geom::on_segment とは用途が違う)。角の別名なら元の参照を残して輪を動かさない。
#[derive(Clone, Copy)]
enum Position {
    Corner(usize),
    Edge(usize),
}
fn position(poly: &[Vertex<'_>], pt: Pt) -> Result<Position, EditError> {
    if let Some(i) = poly.iter().position(|v| same_pt(v.pt, pt)) {
        return Ok(Position::Corner(i));
    }
    for i in 0..poly.len() {
        let (a, b) = (poly[i].pt, poly[(i + 1) % poly.len()].pt);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let t = ((pt.x - a.x) * dx + (pt.y - a.y) * dy) / (dx * dx + dy * dy);
        if (0.0..=1.0).contains(&t) && same_pt(pt, Pt::new(a.x + t * dx, a.y + t * dy)) {
            return Ok(Position::Edge(i));
        }
    }
    Err(invalid("from/to（部屋の輪郭にない）"))
}

fn split<'a>(
    poly: &[Vertex<'a>],
    ends: [Vertex<'a>; 2],
) -> Result<(Vec<Vertex<'a>>, Vec<Vertex<'a>>), EditError> {
    let area = area_of(poly)?;
    if same_pt(ends[0].pt, ends[1].pt) {
        return Err(invalid("from/to（同じ点）"));
    }
    let positions = [position(poly, ends[0].pt)?, position(poly, ends[1].pt)?];
    let on_edge = |p, edge| match p {
        Position::Corner(i) => i == edge || i == (edge + 1) % poly.len(),
        Position::Edge(i) => i == edge,
    };
    if (0..poly.len()).any(|i| positions.iter().all(|p| on_edge(*p, i))) {
        return Err(invalid("from/to（同じ辺）"));
    }
    let mut ring = Vec::with_capacity(poly.len() + 2);
    let mut indices = [0; 2];
    for (i, v) in poly.iter().enumerate() {
        for (end, p) in positions.iter().enumerate() {
            if matches!(p, Position::Corner(j) if *j == i) {
                indices[end] = ring.len();
            }
        }
        ring.push(*v);
        // 同じ辺の2点は上で拒否済みなので、各辺へ挿す点は高々一つ。
        for (end, p) in positions.iter().enumerate() {
            if matches!(p, Position::Edge(j) if *j == i) {
                indices[end] = ring.len();
                ring.push(ends[end]);
            }
        }
    }
    indices.sort_unstable();
    let [i, j] = indices;
    let forward = ring[i..=j].to_vec();
    let mut wrap = ring[j..]
        .iter()
        .chain(ring[..=i].iter())
        .copied()
        .collect::<Vec<_>>();
    for part in [&forward, &wrap] {
        // 自己交差/境界への接触を拒否し、元と逆向きの面積 (部屋の外を通る線)
        // も拒否する。二つの輪は同じ切断線を逆向きに持つので、内部の面積は相殺する。
        // 元の輪は検査済み。分割後の輪の不正は、corners ではなく選んだ線の問題。
        let part_area = area_of(part)
            .map_err(|_| invalid("from/to（分割線が部屋の輪郭を横切るか、角・辺に重なる）"))?;
        if part_area.signum() != area.signum() {
            return Err(invalid("from/to（分割線が部屋の外を通る）"));
        }
    }
    if i == 0 {
        // 先頭が切断端点なら両側に含まれる。元の輪を先頭から辿る側を残す。
        Ok((forward, wrap))
    } else {
        wrap.rotate_left(ring.len() - j); // 元の先頭角を先頭のまま残す。
        Ok((wrap, forward))
    }
}

fn area_of(poly: &[Vertex<'_>]) -> Result<f64, EditError> {
    let points: Vec<_> = poly.iter().map(|v| v.pt).collect();
    let area = signed_area(&points);
    if !area.is_finite() || area.abs() < 1e-6 || !is_simple_polygon(&points) {
        return Err(invalid("corners（面積0、自己交差、または重なった点）"));
    }
    Ok(area)
}

fn rewrite_corners(node: &mut KdlNode, vertices: &[Vertex<'_>]) {
    for (i, v) in vertices.iter().enumerate() {
        if let Some(entry) = node.entries_mut().get_mut(i) {
            if entry.value().as_string() != Some(v.name) {
                entry.set_value(v.name);
                entry.format_mut().expect("原文から構文解析済み").value_repr =
                    quoted_entry(None, v.name)
                        .format()
                        .unwrap()
                        .value_repr
                        .clone();
            }
        } else {
            node.push(quoted_entry(None, v.name));
        }
    }
    let mut trailing = String::new();
    for entry in node.entries_mut().drain(vertices.len()..) {
        if let Some(format) = entry.format() {
            trailing.push_str(&format.leading);
            trailing.push_str(&format.trailing);
        }
    }
    node.format_mut()
        .expect("原文から構文解析済み")
        .before_terminator
        .insert_str(0, &trailing);
}

fn new_room(name: &str, source: &KdlNode, vertices: &[Vertex<'_>]) -> Result<KdlNode, EditError> {
    let mut node = KdlNode::new("room");
    node.set_format(kdl::KdlNodeFormat {
        before_children: " ".into(),
        ..Default::default()
    });
    node.push(quoted_entry(None, name));
    if let Some(use_) = source.get("use") {
        node.push(quoted_entry(
            Some("use"),
            use_.as_string().ok_or_else(|| invalid("use"))?,
        ));
    }
    let mut corners = KdlNode::new("corners");
    corners.set_format(kdl::KdlNodeFormat {
        leading: " ".into(),
        terminator: ";".into(),
        trailing: " ".into(),
        ..Default::default()
    });
    for v in vertices {
        corners.push(quoted_entry(None, v.name));
    }
    let mut children = KdlDocument::new();
    children.set_format(kdl::KdlDocumentFormat::default());
    children.nodes_mut().push(corners);
    node.set_children(children);
    Ok(node)
}

fn parse_doc(text: &str) -> Result<KdlDocument, EditError> {
    KdlDocument::parse_v2(text).map_err(|e| EditError::Document(e.to_string()))
}
fn invalid(field: &str) -> EditError {
    EditError::InvalidValue {
        field: field.into(),
    }
}
