//! club-kdlのASTへ、モデルのフィールドを構造として写す。
//! serde_json::Valueは既存serdeモデルとの境界の値で、JSON文字列をKDLへ格納しない。
//! 空のmap/配列を区別し、整数をf64へ丸めず、曖昧な重複フィールドは拒否する。
use anyhow::{Result, bail, ensure};
use club_kdl::{Document, Entry, Node, Value as KdlValue};
use serde_json::{Map, Number, Value};

const FORMAT_VERSION: i128 = 1;
const MAX_DEPTH: usize = 96;
pub const SESSIONS_VERSION: u32 = 13;
pub const SOURCES_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Sessions,
    Sources,
    Project,
    BoxSource,
    Tasks,
    Preferences,
    Appearance,
    Echoes,
    EstimateSnapshot,
    EstimateHistory,
    SketchState,
}

impl Kind {
    pub fn root_name(self) -> &'static str {
        match self {
            Self::Sessions => "gfp-sessions",
            Self::Sources => "gfp-sources",
            Self::Project => "gfp-project",
            Self::BoxSource => "gfp-box-source",
            Self::Tasks => "gfp-tasks",
            Self::Preferences => "gfp-preferences",
            Self::Appearance => "gfp-appearance",
            Self::Echoes => "gfp-echoes",
            Self::EstimateSnapshot => "gfp-estimate-snapshot",
            Self::EstimateHistory => "gfp-estimate-history",
            Self::SketchState => "gfp-sketch-state",
        }
    }
}

pub fn encode(kind: Kind, value: &Value) -> Result<String> {
    let fields = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("案件正本の最上位はobjectが必要です"))?;
    let mut root = Node::new(kind.root_name());
    root.entries_mut()
        .push(Entry::prop("version", KdlValue::Integer(FORMAT_VERSION)));
    for (name, value) in fields {
        root.children_mut().push(encode_node(name, value, 0)?);
    }
    Ok(Document::from_nodes(vec![root]).to_string())
}

fn encode_node(name: &str, value: &Value, depth: usize) -> Result<Node<'static>> {
    ensure!(depth < MAX_DEPTH, "KDLの入れ子が深すぎます");
    let mut node = Node::new(name.to_owned());
    let scalar = match value {
        Value::Null => Some(KdlValue::Null),
        Value::Bool(v) => Some(KdlValue::Bool(*v)),
        Value::String(v) => Some(KdlValue::String(v.clone().into())),
        Value::Number(v) => Some(if let Some(v) = v.as_i64() {
            KdlValue::Integer(v.into())
        } else if let Some(v) = v.as_u64() {
            KdlValue::Integer(v.into())
        } else {
            KdlValue::Float(
                v.as_f64()
                    .ok_or_else(|| anyhow::anyhow!("小数を表現できません"))?,
            )
        }),
        Value::Object(fields) => {
            node.entries_mut()
                .push(Entry::prop("type", KdlValue::String("object".into())));
            for (key, value) in fields {
                node.children_mut()
                    .push(encode_node(key, value, depth + 1)?);
            }
            None
        }
        Value::Array(items) => {
            node.entries_mut()
                .push(Entry::prop("type", KdlValue::String("array".into())));
            for item in items {
                node.children_mut()
                    .push(encode_node("item", item, depth + 1)?);
            }
            None
        }
    };
    if let Some(value) = scalar {
        node.entries_mut().push(Entry::arg(value));
    }
    Ok(node)
}

pub fn decode(kind: Kind, text: &str) -> Result<Value> {
    let document = Document::parse(text)?;
    ensure!(
        document.nodes().len() == 1,
        "KDL正本には最上位ノードが1つ必要です"
    );
    let root = &document.nodes()[0];
    ensure!(
        root.name() == kind.root_name(),
        "KDL正本の種類が違います: {}",
        root.name()
    );
    ensure!(root.ty().is_none(), "未知のKDL型注釈です");
    ensure!(
        root.entries().len() == 1
            && root.entries()[0].name() == Some("version")
            && root.entries()[0].ty().is_none(),
        "KDL正本の版指定が不正です"
    );
    ensure!(
        root.prop("version").and_then(KdlValue::as_integer) == Some(FORMAT_VERSION),
        "未対応のKDL正本の版です"
    );
    decode_object(root.children(), 0)
}

fn decode_object(nodes: &[Node<'_>], depth: usize) -> Result<Value> {
    let mut result = Map::new();
    for node in nodes {
        ensure!(
            !result.contains_key(node.name()),
            "KDLのフィールドが重複しています: {}",
            node.name()
        );
        result.insert(node.name().into(), decode_node(node, depth)?);
    }
    Ok(Value::Object(result))
}

fn decode_node(node: &Node<'_>, depth: usize) -> Result<Value> {
    ensure!(depth < MAX_DEPTH, "KDLの入れ子が深すぎます");
    ensure!(node.ty().is_none(), "未知のKDL型注釈です: {}", node.name());
    ensure!(
        node.entries().len() == 1 && node.entries()[0].ty().is_none(),
        "KDLノードの値は1つ必要です: {}",
        node.name()
    );
    let entry = &node.entries()[0];
    if let Some(key) = entry.name() {
        ensure!(key == "type", "未知のKDLプロパティです: {key}");
        return match entry.value().as_string() {
            Some("object") => decode_object(node.children(), depth + 1),
            Some("array") => {
                let mut values = Vec::new();
                for child in node.children() {
                    ensure!(child.name() == "item", "KDL配列の要素名が不正です");
                    values.push(decode_node(child, depth + 1)?);
                }
                Ok(Value::Array(values))
            }
            _ => bail!("未知のKDLコンテナ型です"),
        };
    }
    ensure!(
        node.children().is_empty(),
        "KDLの値と子ノードを併記できません"
    );
    Ok(match entry.value() {
        KdlValue::Null => Value::Null,
        KdlValue::Bool(v) => Value::Bool(*v),
        KdlValue::String(v) => Value::String(v.to_string()),
        KdlValue::Integer(v) => {
            if let Ok(v) = i64::try_from(*v) {
                Value::Number(v.into())
            } else if let Ok(v) = u64::try_from(*v) {
                Value::Number(v.into())
            } else {
                bail!("案件モデルの整数範囲を超えています: {v}");
            }
        }
        KdlValue::Float(v) => Value::Number(
            Number::from_f64(*v)
                .ok_or_else(|| anyhow::anyhow!("非有限の数値は案件正本に保存できません"))?,
        ),
    })
}

// 設計記録: 変換・再読取と故障時の原本保全。
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn all_existing_session_and_source_fixture_fields_round_trip() {
        for (kind, raw) in [
            (
                Kind::Sessions,
                include_str!("../../../../sample/fixtures/gfp-sessions/sessions.json"),
            ),
            (
                Kind::Sources,
                include_str!("../../../../sample/fixtures/gfp-sources/sources.json"),
            ),
        ] {
            let value: Value = serde_json::from_str(raw).unwrap();
            let kdl = encode(kind, &value).unwrap();
            assert_eq!(decode(kind, &kdl).unwrap(), value);
            assert!(!kdl.contains("\\\"sessions\\\""), "JSON文字列を包まない");
        }
        let value = json!({"integer": u64::MAX, "negative": i64::MIN, "float": -0.0, "objects": [{}, {"x": []}], "text":"\\\"\n\t日本語"});
        let text = encode(Kind::Project, &value).unwrap();
        assert_eq!(decode(Kind::Project, &text).unwrap(), value);
        assert!(
            decode(Kind::Project, &text).unwrap()["float"]
                .as_f64()
                .unwrap()
                .is_sign_negative()
        );
    }

    #[test]
    fn unknown_or_ambiguous_kdl_is_rejected() {
        for text in [
            "gfp-project version=99 {}",
            "gfp-project version=1 version=1 {}",
            "gfp-project version=1 { a 1; a 2; }",
            "gfp-project version=1 { a type=object type=array; }",
            "gfp-project version=1 { a #inf; }",
            "gfp-project version=1 { a 18446744073709551616; }",
            "gfp-project version=1 { a type=array { wrong 1; }; }",
            "gfp-project version=1 { (unknown)a 1; }",
            "gfp-project version=1 { a 1 { hidden 2; }; }",
            "gfp-project version=1; extra 2",
        ] {
            assert!(decode(Kind::Project, text).is_err(), "{text}");
        }
    }
}
