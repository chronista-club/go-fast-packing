//! 既存点を結ぶ壁の追加と、所属する開口を含めた削除。
use kdl::{KdlDocument, KdlEntry, KdlEntryFormat, KdlNode, KdlValue};

use super::node::{choose_name, floor_nodes, quoted_entry, resolve_point};
use super::text::{insert_after, insert_into_empty, remove_node};
use super::{AppliedEdit, EditError, Update, unique};
use crate::geom::{Pt, same_pt};

pub(super) fn add_wall(
    text: &str,
    doc: &KdlDocument,
    floor: &str,
    endpoints: [&str; 2],
    name: Option<&str>,
    updates: Vec<Update>,
) -> Result<(String, String), EditError> {
    let nodes = floor_nodes(doc, floor)?;
    let [from, to] = endpoints;
    let a = resolve_point(doc, nodes, from)?;
    let b = resolve_point(doc, nodes, to)?;
    let length = (b.x - a.x).hypot(b.y - a.y);
    if from == to || same_pt(a, b) || !length.is_finite() {
        return Err(EditError::InvalidValue {
            field: "from/to".into(),
        });
    }
    if has_wall(doc, nodes, a, b) {
        return Err(EditError::InvalidValue {
            field: "from/to（既存の壁と重複）".into(),
        });
    }
    let name = choose_name(doc, name, "W")?;
    let mut node = KdlNode::new("wall");
    node.set_format(kdl::KdlNodeFormat::default());
    node.push(quoted_entry(None, &name));
    node.push(quoted_entry(Some("from"), from));
    node.push(quoted_entry(Some("to"), to));
    for (key, value, repr) in updates {
        let mut entry = KdlEntry::new_prop(key.expect("壁は名前付き属性だけ"), value);
        entry.set_format(KdlEntryFormat {
            leading: " ".into(),
            value_repr: repr,
            ..Default::default()
        });
        node.push(entry);
    }
    // 壁、点の順に最後の要素を使う。どちらも無ければ階の末尾へ。
    let anchor = ["wall", "point"]
        .iter()
        .find_map(|kind| {
            nodes
                .nodes()
                .iter()
                .rev()
                .find(|n| n.name().value() == *kind)
        })
        .or_else(|| nodes.nodes().last());
    let next = match anchor {
        Some(anchor) => insert_after(text, anchor, &node),
        None => insert_into_empty(text, nodes, &node),
    };
    Ok((next, name))
}

pub(super) fn remove_wall(
    text: &str,
    doc: &KdlDocument,
    floor: &str,
    name: &str,
) -> Result<AppliedEdit, EditError> {
    let nodes = floor_nodes(doc, floor)?;
    let wall = unique(nodes, &["wall"], Some(name))?;
    let mut indices = vec![wall];
    let mut openings = Vec::new();
    for (index, node) in nodes.nodes().iter().enumerate() {
        if matches!(node.name().value(), "door" | "window")
            && node.get("wall").and_then(KdlValue::as_string) == Some(name)
        {
            let opening = node
                .get(0)
                .and_then(KdlValue::as_string)
                .ok_or_else(|| EditError::Document("削除する開口に名前が無い".into()))?;
            indices.push(index);
            openings.push(format!("{opening:?}"));
        }
    }
    // 行内で隣接するノードの区切りは共有される。後ろから一つずつ選び直して
    // 消すことで、重なるバイト範囲をまとめて消してコメントや改行を失わない。
    indices.sort_unstable();
    let mut next = text.to_owned();
    for index in indices.into_iter().rev() {
        let current =
            KdlDocument::parse_v2(&next).map_err(|e| EditError::Document(e.to_string()))?;
        next = remove_node(&next, floor_nodes(&current, floor)?, index);
    }
    let mut summary = format!("階 {floor} の wall {name:?} を消す");
    if !openings.is_empty() {
        summary.push_str(&format!("（開口 {} も消す）", openings.join("・")));
    }
    Ok(AppliedEdit {
        text: next,
        summary,
        added: None,
    })
}

/// 同じ両端を持つ壁。別名の点と逆向きも、検証と同じ許容で一致とする。
pub(super) fn has_wall(doc: &KdlDocument, nodes: &KdlDocument, a: Pt, b: Pt) -> bool {
    nodes
        .nodes()
        .iter()
        .filter(|n| n.name().value() == "wall")
        .any(|wall| {
            let old_from = wall.get("from").and_then(KdlValue::as_string);
            let old_to = wall.get("to").and_then(KdlValue::as_string);
            if let (Some(old_from), Some(old_to)) = (old_from, old_to)
                && let (Ok(c), Ok(d)) = (
                    resolve_point(doc, nodes, old_from),
                    resolve_point(doc, nodes, old_to),
                )
            {
                (same_pt(a, c) && same_pt(b, d)) || (same_pt(a, d) && same_pt(b, c))
            } else {
                false
            }
        })
}
