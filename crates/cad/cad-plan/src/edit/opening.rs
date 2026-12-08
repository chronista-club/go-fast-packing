use kdl::{KdlDocument, KdlEntry, KdlEntryFormat, KdlNode};

use super::node::{choose_name, floor_nodes, quoted_entry};
use super::text::{insert_after, remove_node};
use super::{AppliedEdit, EditError, OpeningKind, Update, unique};

pub(super) fn add_opening(
    text: &str,
    doc: &KdlDocument,
    floor: &str,
    kind: OpeningKind,
    wall: &str,
    name: Option<&str>,
    updates: Vec<Update>,
) -> Result<(String, String), EditError> {
    let nodes = floor_nodes(doc, floor)?;
    unique(nodes, &["wall"], Some(wall))?;
    let name = choose_name(doc, name, kind.prefix())?;
    let mut node = KdlNode::new(kind.code());
    node.set_format(kdl::KdlNodeFormat::default());
    node.push(quoted_entry(None, &name));
    node.push(quoted_entry(Some("wall"), wall));
    for (key, value, repr) in updates {
        let mut entry = KdlEntry::new_prop(key.unwrap(), value);
        entry.set_format(KdlEntryFormat {
            leading: " ".into(),
            value_repr: repr,
            ..Default::default()
        });
        node.push(entry);
    }
    let anchor = nodes
        .nodes()
        .iter()
        .rev()
        .find(|n| matches!(n.name().value(), "door" | "window"))
        .or_else(|| {
            nodes
                .nodes()
                .iter()
                .rev()
                .find(|n| n.name().value() == "wall")
        })
        .expect("対象の壁を選択済み");
    let next = insert_after(text, anchor, &node);
    Ok((next, name))
}

pub(super) fn remove_opening(
    text: &str,
    doc: &KdlDocument,
    floor: &str,
    name: &str,
) -> Result<AppliedEdit, EditError> {
    let nodes = floor_nodes(doc, floor)?;
    let index = unique(nodes, &["door", "window"], Some(name))?;
    let target = &nodes.nodes()[index];
    let next = remove_node(text, nodes, index);
    Ok(AppliedEdit {
        text: next,
        summary: format!("階 {floor} の {} {name:?} を消す", target.name().value()),
        added: None,
    })
}
