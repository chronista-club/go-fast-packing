use super::{EditError, unique};
use crate::geom::Pt;
use kdl::{KdlDocument, KdlEntry, KdlEntryFormat, KdlNode, KdlValue};

pub(super) fn choose_name(
    doc: &KdlDocument,
    name: Option<&str>,
    prefix: &str,
) -> Result<String, EditError> {
    choose_name_reserved(doc, name, prefix, None)
}

pub(super) fn choose_name_reserved(
    doc: &KdlDocument,
    name: Option<&str>,
    prefix: &str,
    reserved: Option<&str>,
) -> Result<String, EditError> {
    let mut names = std::collections::HashSet::new();
    collect_names(doc, &mut names);
    names.extend(reserved);
    match name {
        Some(name) if name.trim().is_empty() || names.contains(name) => {
            Err(EditError::InvalidValue {
                field: "name".into(),
            })
        }
        Some(name) => Ok(name.to_owned()),
        None => Ok((1..)
            .map(|n| format!("{prefix}{n}"))
            .find(|n| !names.contains(n.as_str()))
            .unwrap()),
    }
}

pub(super) fn floor_nodes<'a>(
    doc: &'a KdlDocument,
    floor: &str,
) -> Result<&'a KdlDocument, EditError> {
    let building = &doc.nodes()[unique(doc, &["building"], None)?];
    let building = child_doc(building)?;
    let floor = &building.nodes()[unique(building, &["floor"], Some(floor))?];
    child_doc(floor)
}

pub(super) fn child_doc(node: &KdlNode) -> Result<&KdlDocument, EditError> {
    node.children().ok_or_else(|| EditError::NotFound {
        target: node.name().value().into(),
    })
}

pub(super) fn quoted_entry(key: Option<&str>, value: &str) -> KdlEntry {
    let mut entry = KdlEntry::new(value);
    entry.set_name(key);
    let mut repr = String::from("\"");
    // KDL v2 は Rust の escape_debug と \0 / \' の扱いが異なるため文字単位で書式化する。
    for ch in value.chars() {
        if ch == '\0' {
            repr.push_str("\\u{0}");
        } else if ch == '\'' {
            repr.push(ch);
        } else {
            repr.extend(ch.escape_debug());
        }
    }
    repr.push('"');
    entry.set_format(KdlEntryFormat {
        leading: " ".into(),
        value_repr: repr,
        ..Default::default()
    });
    entry
}

fn collect_names<'a>(doc: &'a KdlDocument, names: &mut std::collections::HashSet<&'a str>) {
    for node in doc.nodes() {
        if matches!(
            node.name().value(),
            "building"
                | "floor"
                | "x"
                | "y"
                | "point"
                | "wall"
                | "door"
                | "window"
                | "room"
                | "elevation"
                | "face"
                | "opening"
                | "column"
                | "band"
        ) && let Some(name) = node.get(0).and_then(KdlValue::as_string)
        {
            names.insert(name);
        }
        if let Some(children) = node.children() {
            collect_names(children, names);
        }
    }
}

pub(super) fn resolve_point(
    doc: &KdlDocument,
    nodes: &KdlDocument,
    name: &str,
) -> Result<Pt, EditError> {
    if let Some((x, y)) = name.split_once('/') {
        let building = &doc.nodes()[unique(doc, &["building"], None)?];
        let building = child_doc(building)?;
        let grid = &building.nodes()[unique(building, &["grid"], None)?];
        let grid = child_doc(grid)?;
        let x = &grid.nodes()[unique(grid, &["x"], Some(x))?];
        let y = &grid.nodes()[unique(grid, &["y"], Some(y))?];
        Ok(Pt::new(
            coordinate(x.get(1), name)?,
            coordinate(y.get(1), name)?,
        ))
    } else {
        let point = &nodes.nodes()[unique(nodes, &["point"], Some(name))?];
        Ok(Pt::new(
            coordinate(point.get("x"), name)?,
            coordinate(point.get("y"), name)?,
        ))
    }
}

fn coordinate(value: Option<&KdlValue>, name: &str) -> Result<f64, EditError> {
    let value = match value {
        Some(KdlValue::Integer(value)) => *value as f64,
        Some(KdlValue::Float(value)) => *value,
        _ => {
            return Err(EditError::Document(format!(
                "点 {name:?} に数値の座標が無い"
            )));
        }
    };
    if !value.is_finite() {
        return Err(EditError::InvalidValue {
            field: format!("point {name:?}"),
        });
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::quoted_entry;
    use kdl::{KdlDocument, KdlNode, KdlNodeFormat, KdlValue};

    #[test]
    fn quoted_entry_roundtrips_all_ascii_and_kdlv2_special_chars() {
        let mut cases: Vec<String> = (0u8..=127u8).map(|b| (b as char).to_string()).collect();
        cases.push("日本語'壁\"\\\0\r\n\t終端".to_owned());
        cases.push("''''\"\"\"\"\\\\\\0\\u{0}".to_owned());
        for original in cases {
            let mut node = KdlNode::new("n");
            node.set_format(KdlNodeFormat::default());
            node.push(quoted_entry(None, &original));
            let rendered = format!("{node}\n");
            let parsed = KdlDocument::parse_v2(&rendered).unwrap_or_else(|e| {
                panic!("KDL v2 parse failed for {original:?} -> {rendered:?}: {e}")
            });
            let actual = parsed.nodes()[0]
                .get(0)
                .and_then(KdlValue::as_string)
                .expect("文字列値として往復する");
            assert_eq!(actual, original.as_str(), "rendered={rendered:?}");
        }
    }
}
