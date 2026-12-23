mod node;
mod opening;
mod point;
mod room;
mod text;
mod wall;
use kdl::{KdlDocument, KdlEntry, KdlEntryFormat, KdlNode, KdlValue};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    X,
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpeningKind {
    Door,
    Window,
}

impl OpeningKind {
    fn code(self) -> &'static str {
        match self {
            Self::Door => "door",
            Self::Window => "window",
        }
    }
    fn prefix(self) -> &'static str {
        match self {
            Self::Door => "D",
            Self::Window => "AW",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewPoint {
    pub name: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitWall {
    pub kind: String,
    pub thickness: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    MovePoint {
        floor: String,
        name: String,
        x: f64,
        y: f64,
    },
    MoveGrid {
        axis: Axis,
        name: String,
        at: f64,
    },
    SetOpening {
        floor: String,
        name: String,
        at: Option<f64>,
        width: Option<f64>,
    },
    SetWall {
        floor: String,
        name: String,
        thickness: Option<f64>,
        kind: Option<String>,
    },
    AddOpening {
        floor: String,
        kind: OpeningKind,
        wall: String,
        at: f64,
        width: f64,
        height: f64,
        sill: Option<f64>,
        name: Option<String>,
    },
    RemoveOpening {
        floor: String,
        name: String,
    },
    AddWall {
        floor: String,
        from: String,
        to: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        points: Vec<NewPoint>,
        kind: String,
        thickness: f64,
        height: Option<f64>,
        name: Option<String>,
    },
    RemoveWall {
        floor: String,
        name: String,
    },
    SplitRoom {
        floor: String,
        room: String,
        from: String,
        to: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        points: Vec<NewPoint>,
        name: String,
        wall: Option<SplitWall>,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error("対象が無い: {target}")]
    NotFound { target: String },
    #[error("対象が複数ある: {target}")]
    Ambiguous { target: String },
    #[error("値が不正: {field}")]
    InvalidValue { field: String },
    #[error("変更する値が指定されていない")]
    EmptyCommand,
    #[error("今の値と同じ")]
    NoChange,
    #[error("文書を編集できない: {0}")]
    Document(String),
}

impl Axis {
    fn code(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
        }
    }
}

impl Command {
    pub fn summary(&self) -> String {
        let mut summary = match self {
            Self::MovePoint { floor, name, x, y } => {
                format!("階 {floor} の point {name:?} を x={x} y={y} へ")
            }
            Self::MoveGrid { axis, name, at } => {
                format!("grid の {} {name:?} を {at} へ", axis.code())
            }
            Self::SetOpening {
                floor,
                name,
                at,
                width,
            } => {
                let values = [
                    at.map(|v| format!("at={v}")),
                    width.map(|v| format!("width={v}")),
                ];
                format!(
                    "階 {floor} の door/window {name:?} を {} へ",
                    values.into_iter().flatten().collect::<Vec<_>>().join(" ")
                )
            }
            Self::SetWall {
                floor,
                name,
                thickness,
                kind,
            } => {
                let values = [
                    thickness.map(|v| format!("thickness={v}")),
                    kind.as_ref().map(|v| format!("kind={v:?}")),
                ];
                format!(
                    "階 {floor} の wall {name:?} を {} へ",
                    values.into_iter().flatten().collect::<Vec<_>>().join(" ")
                )
            }
            Self::AddOpening {
                floor,
                kind,
                wall,
                at,
                width,
                name,
                ..
            } => {
                let name = name.as_deref().unwrap_or("（自動採番）");
                format!(
                    "階 {floor} に {} {name:?} を壁 {wall:?} の at={at} width={width} で足す",
                    kind.code()
                )
            }
            Self::RemoveOpening { floor, name } => {
                format!("階 {floor} の door/window {name:?} を消す")
            }
            Self::AddWall {
                floor,
                from,
                to,
                kind,
                thickness,
                name,
                ..
            } => {
                let name = name.as_deref().unwrap_or("（自動採番）");
                format!(
                    "階 {floor} に wall {name:?} を {from:?} → {to:?}、kind={kind:?} thickness={thickness} で足す"
                )
            }
            Self::SplitRoom {
                floor,
                room,
                from,
                to,
                name,
                ..
            } => {
                format!(
                    "階 {floor} の部屋 {room:?} を {from:?} → {to:?} で分ける（新しい部屋 {name:?}）"
                )
            }
            Self::RemoveWall { floor, name } => {
                format!("階 {floor} の wall {name:?} を消す")
            }
        };
        if let Self::AddWall { points, .. } | Self::SplitRoom { points, .. } = self
            && !points.is_empty()
        {
            let names = points
                .iter()
                .map(|p| format!("{:?}", p.name))
                .collect::<Vec<_>>()
                .join("・");
            summary.push_str(&format!("（新設候補の点 {names}）"));
        }
        summary
    }
}

pub fn apply(text: &str, command: &Command) -> Result<String, EditError> {
    apply_with_summary(text, command).map(|result| result.text)
}

#[derive(Debug, Clone)]
pub struct AppliedEdit {
    pub text: String,
    summary: String,
    added: Option<String>,
}

impl AppliedEdit {
    pub fn summary(&self) -> &str {
        &self.summary
    }

    pub fn added(&self) -> Option<&str> {
        self.added.as_deref()
    }
}

/// `kdl 6.6+`（#151）の `base_node` は子ブロック直後に `node_space0` を消費して破棄し、
/// `node.span()` はその破棄された水平空白の直後で終わる（`terminator` は `peek` のみ）。
/// そのため子ブロックを持つノードの `node.span()` 末尾の水平空白を `before_terminator` へ復元する。
fn restore_before_terminator(doc: &mut KdlDocument, text: &str) {
    for node in doc.nodes_mut() {
        let has_children = if let Some(children) = node.children_mut() {
            restore_before_terminator(children, text);
            true
        } else {
            false
        };
        if !has_children {
            continue;
        }
        let node_end = node.span().offset() + node.span().len();
        if node_end == 0 || node_end > text.len() {
            continue;
        }
        let prefix = &text[..node_end];
        let ws_len = prefix
            .bytes()
            .rev()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        if ws_len > 0
            && let Some(fmt) = node.format_mut()
            && fmt.before_terminator.is_empty()
        {
            fmt.before_terminator = prefix[node_end - ws_len..node_end].to_string();
        }
    }
}

pub(super) fn parse_v2_lossless(text: &str) -> Result<KdlDocument, EditError> {
    let mut doc = KdlDocument::parse_v2(text).map_err(|e| EditError::Document(e.to_string()))?;
    restore_before_terminator(&mut doc, text);
    Ok(doc)
}

pub fn apply_with_summary(text: &str, command: &Command) -> Result<AppliedEdit, EditError> {
    let updates = updates(command)?;
    let mut doc = parse_v2_lossless(text)?;
    if doc.to_string() != text {
        return Err(EditError::Document("原文の表記を保持できない".into()));
    }
    let header = unique(&doc, &["gfp"], None)?;
    match doc.nodes()[header]
        .get("version")
        .and_then(KdlValue::as_integer)
    {
        Some(v) if (0..=i128::from(crate::SUPPORTED_VERSION)).contains(&v) => {}
        _ => return Err(EditError::Document("未対応の gfp version".into())),
    }
    if let Command::AddWall {
        floor,
        from,
        to,
        points,
        ..
    }
    | Command::SplitRoom {
        floor,
        from,
        to,
        points,
        ..
    } = command
        && !points.is_empty()
    {
        let reserved = match command {
            Command::AddWall { name, .. } => name.as_deref(),
            Command::SplitRoom { name, .. } => Some(name.as_str()),
            _ => unreachable!(),
        };
        let (next, [a, b], added_points) =
            point::prepare(text, &doc, floor, [from, to], points, reserved)?;
        let mut resolved = command.clone();
        match &mut resolved {
            Command::AddWall {
                from, to, points, ..
            }
            | Command::SplitRoom {
                from, to, points, ..
            } => {
                *from = a;
                *to = b;
                points.clear();
            }
            _ => unreachable!(),
        }
        let mut applied = apply_with_summary(&next, &resolved)?;
        if !added_points.is_empty() {
            let names = added_points
                .iter()
                .map(|name| format!("{name:?}"))
                .collect::<Vec<_>>()
                .join("・");
            applied.summary.push_str(&format!("（点 {names} を足す）"));
        }
        return Ok(applied);
    }
    let building = select(&mut doc, &["building"], None)?;
    let children = children(building)?;
    let target = match command {
        Command::AddOpening {
            floor,
            kind,
            wall,
            name,
            ..
        } => {
            let (text, name) =
                opening::add_opening(text, &doc, floor, *kind, wall, name.as_deref(), updates)?;
            let mut resolved = command.clone();
            if let Command::AddOpening { name: target, .. } = &mut resolved {
                *target = Some(name.clone());
            }
            return Ok(AppliedEdit {
                text,
                summary: resolved.summary(),
                added: Some(name),
            });
        }
        Command::RemoveOpening { floor, name } => {
            return opening::remove_opening(text, &doc, floor, name);
        }
        Command::AddWall {
            floor,
            from,
            to,
            name,
            ..
        } => {
            let (text, name) =
                wall::add_wall(text, &doc, floor, [from, to], name.as_deref(), updates)?;
            let mut resolved = command.clone();
            if let Command::AddWall { name: target, .. } = &mut resolved {
                *target = Some(name.clone());
            }
            return Ok(AppliedEdit {
                text,
                summary: resolved.summary(),
                added: Some(name),
            });
        }
        Command::RemoveWall { floor, name } => {
            return wall::remove_wall(text, &doc, floor, name);
        }
        Command::SplitRoom {
            floor,
            room,
            from,
            to,
            name,
            ..
        } => {
            return room::split_room(&doc, floor, room, [from, to], name, updates);
        }
        Command::MoveGrid { axis, name, .. } => {
            let grid = select(children, &["grid"], None)?;
            select(self::children(grid)?, &[axis.code()], Some(name))?
        }
        Command::MovePoint { floor, name, .. } => floor_target(children, floor, &["point"], name)?,
        Command::SetOpening { floor, name, .. } => {
            floor_target(children, floor, &["door", "window"], name)?
        }
        Command::SetWall { floor, name, .. } => floor_target(children, floor, &["wall"], name)?,
    };
    let mut changed = false;
    for (property, value, repr) in updates {
        let index = if let Some(key) = property {
            target
                .entries()
                .iter()
                .rposition(|e| e.name().is_some_and(|n| n.value() == key))
        } else {
            target
                .entries()
                .iter()
                .enumerate()
                .filter(|(_, e)| e.name().is_none())
                .nth(1)
                .map(|(i, _)| i)
        };
        if let Some(index) = index {
            let entry = &mut target.entries_mut()[index];
            if equal(entry.value(), &value) {
                continue;
            }
            entry.set_value(value);
            if let Some(format) = entry.format_mut() {
                format.value_repr = repr;
            }
        } else if let Some(key) = property {
            let mut entry = KdlEntry::new_prop(key, value);
            entry.set_format(KdlEntryFormat {
                leading: " ".into(),
                value_repr: repr,
                ..Default::default()
            });
            target.entries_mut().push(entry);
        } else {
            return Err(EditError::Document("通り芯に位置の引数が無い".into()));
        }
        changed = true;
    }
    if !changed {
        return Err(EditError::NoChange);
    }
    Ok(AppliedEdit {
        text: doc.to_string(),
        summary: command.summary(),
        added: None,
    })
}

fn unique(doc: &KdlDocument, kinds: &[&str], name: Option<&str>) -> Result<usize, EditError> {
    let matches: Vec<_> = doc
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            kinds.contains(&node.name().value())
                && name.is_none_or(|n| node.get(0).and_then(KdlValue::as_string) == Some(n))
        })
        .map(|(i, _)| i)
        .collect();
    let target = format!("{} {:?}", kinds.join("/"), name.unwrap_or(""));
    match matches.as_slice() {
        [index] => Ok(*index),
        [] => Err(EditError::NotFound { target }),
        _ => Err(EditError::Ambiguous { target }),
    }
}
fn select<'a>(
    doc: &'a mut KdlDocument,
    kinds: &[&str],
    name: Option<&str>,
) -> Result<&'a mut KdlNode, EditError> {
    let index = unique(doc, kinds, name)?;
    Ok(&mut doc.nodes_mut()[index])
}
fn children(node: &mut KdlNode) -> Result<&mut KdlDocument, EditError> {
    let target = node.name().value().to_owned();
    node.children_mut()
        .as_mut()
        .ok_or(EditError::NotFound { target })
}
fn floor_target<'a>(
    doc: &'a mut KdlDocument,
    floor: &str,
    kinds: &[&str],
    name: &str,
) -> Result<&'a mut KdlNode, EditError> {
    let floor = select(doc, &["floor"], Some(floor))?;
    select(children(floor)?, kinds, Some(name))
}

type Update = (Option<&'static str>, KdlValue, String);
fn updates(command: &Command) -> Result<Vec<Update>, EditError> {
    let mut out = Vec::new();
    let mut number = |key, field: &str, value: f64, positive: bool| -> Result<(), EditError> {
        if !value.is_finite() || (positive && value <= 0.0) {
            return Err(EditError::InvalidValue {
                field: field.into(),
            });
        }
        // KDL の i128 整数パーサ溢れを避けるため 2^127 以上は指数表記にする。
        let repr = if value.abs() >= 2_f64.powi(127) {
            format!("{value:e}")
        } else {
            value.to_string()
        };
        out.push((key, KdlValue::Float(value), repr));
        Ok(())
    };
    match command {
        Command::MovePoint { x, y, .. } => {
            number(Some("x"), "x", *x, false)?;
            number(Some("y"), "y", *y, false)?;
        }
        Command::MoveGrid { at, .. } => number(None, "at", *at, false)?,
        Command::SetOpening { at, width, .. } => {
            if let Some(v) = at {
                number(Some("at"), "at", *v, false)?;
            }
            if let Some(v) = width {
                number(Some("width"), "width", *v, true)?;
            }
        }
        Command::SetWall {
            thickness, kind, ..
        } => {
            if let Some(v) = thickness {
                number(Some("thickness"), "thickness", *v, true)?;
            }
            if let Some(v) = kind {
                if !matches!(v.as_str(), "exterior" | "partition") {
                    return Err(EditError::InvalidValue {
                        field: "kind".into(),
                    });
                }
                let value = KdlValue::String(v.clone());
                out.push((Some("kind"), value, format!("\"{v}\"")));
            }
        }
        Command::AddOpening {
            kind,
            at,
            width,
            height,
            sill,
            ..
        } => {
            number(Some("at"), "at", *at, false)?;
            number(Some("width"), "width", *width, true)?;
            number(Some("height"), "height", *height, true)?;
            if let Some(sill) = sill {
                if *kind == OpeningKind::Door || *sill < 0.0 {
                    return Err(EditError::InvalidValue {
                        field: "sill".into(),
                    });
                }
                number(Some("sill"), "sill", *sill, false)?;
            }
        }
        Command::AddWall {
            thickness,
            height,
            kind,
            ..
        } => {
            number(Some("thickness"), "thickness", *thickness, true)?;
            if let Some(height) = height {
                number(Some("height"), "height", *height, true)?;
            }
            if !matches!(kind.as_str(), "exterior" | "partition") {
                return Err(EditError::InvalidValue {
                    field: "kind".into(),
                });
            }
            out.insert(
                0,
                (
                    Some("kind"),
                    KdlValue::String(kind.clone()),
                    format!("\"{kind}\""),
                ),
            );
        }
        Command::SplitRoom { wall, .. } => {
            return match wall {
                Some(wall) => updates(&Command::AddWall {
                    floor: String::new(),
                    from: String::new(),
                    to: String::new(),
                    points: Vec::new(),
                    kind: wall.kind.clone(),
                    thickness: wall.thickness,
                    height: None,
                    name: None,
                }),
                None => Ok(out),
            };
        }
        Command::RemoveOpening { .. } | Command::RemoveWall { .. } => return Ok(out),
    }
    if out.is_empty() {
        return Err(EditError::EmptyCommand);
    }
    Ok(out)
}
fn equal(old: &KdlValue, new: &KdlValue) -> bool {
    match (old, new) {
        (KdlValue::Integer(a), KdlValue::Float(b)) => *a as f64 == *b,
        _ => old == new,
    }
}
