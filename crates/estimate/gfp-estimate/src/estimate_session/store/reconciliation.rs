//! 一件ずつの照合記録編集。親storeのflock内でrevisionと参照を検証する。
use super::EstimateSession;
use anyhow::{Context, anyhow, bail};
use gfp_estimate_core::session::reconciliation::{
    EvidenceReading, ItemIdentity, ReconciliationEntry, ReconciliationLink,
};
use serde_json::{Map, Value};

fn text<'a>(obj: &'a Map<String, Value>, key: &str) -> anyhow::Result<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("reconciliation.{key} は空でない文字列が必要です"))
}

fn validate_reading(r: &EvidenceReading, s: &EstimateSession) -> anyhow::Result<()> {
    if r.text.trim().is_empty() {
        bail!("読取内容 text は空にできません");
    }
    r.source.validate(s)
}

/// 共通SourceRefへ変換する前に、照合入力の出典を黙って欠落させない。
fn validate_source_keys(value: &Value) -> anyhow::Result<()> {
    let source = value
        .as_object()
        .ok_or_else(|| anyhow!("出典 source はobjectで指定してください"))?;
    for key in source.keys() {
        if !["document_id", "page", "drawing_no", "region", "note"].contains(&key.as_str()) {
            bail!("unknown source key '{key}'");
        }
    }
    if let Some(region) = source.get("region").and_then(Value::as_object) {
        for key in region.keys() {
            if !["x0", "y0", "x1", "y1"].contains(&key.as_str()) {
                bail!("unknown source.region key '{key}'");
            }
        }
    }
    Ok(())
}

pub(super) fn apply(s: &mut EstimateSession, value: &Value) -> anyhow::Result<()> {
    let obj = value
        .as_object()
        .ok_or_else(|| anyhow!("reconciliation は一件の編集objectです"))?;
    let action = text(obj, "action")?;
    let expected = obj
        .get("expected_revision")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            anyhow!("reconciliation.expected_revision にGetSessionのrevisionが必要です")
        })?;
    if expected != s.revision {
        bail!(
            "セッションが変更されています (revision {expected} → {})。GetSessionで読み直してください",
            s.revision
        );
    }
    let fields: &[&str] = match action {
        "add" => &[
            "action",
            "expected_revision",
            "name",
            "drawings",
            "scope",
            "item_ids",
            "decision",
        ],
        "update" => &[
            "action",
            "expected_revision",
            "id",
            "name",
            "drawings",
            "scope",
            "item_ids",
            "decision",
        ],
        "delete" => &["action", "expected_revision", "id"],
        _ => bail!("reconciliation.action は add / update / delete です"),
    };
    for key in obj.keys() {
        if !fields.contains(&key.as_str()) {
            bail!("unknown reconciliation key '{key}'");
        }
    }
    let idx = if action == "add" {
        None
    } else {
        let id = text(obj, "id")?;
        Some(
            s.reconciliation
                .iter()
                .position(|e| e.id == id)
                .ok_or_else(|| {
                    anyhow!("照合記録が見つかりません: {id} — GetSessionでIDを確認してください")
                })?,
        )
    };
    if action == "delete" {
        s.reconciliation.remove(idx.expect("deleteにはIDが必要"));
        return Ok(());
    }
    if action == "update"
        && !obj
            .keys()
            .any(|k| !["action", "expected_revision", "id"].contains(&k.as_str()))
    {
        bail!("照合記録の変更フィールドがありません");
    }
    let mut entry = match idx {
        Some(i) => s.reconciliation[i].clone(),
        None => ReconciliationEntry {
            id: uuid::Uuid::now_v7().to_string(),
            name: text(obj, "name")?.into(),
            drawings: vec![],
            scope: vec![],
            links: vec![],
            decision: None,
        },
    };
    if obj.contains_key("name") {
        let name = text(obj, "name")?;
        if entry.name != name {
            entry.links.clear();
            entry.decision = None;
        }
        entry.name = name.into();
    }
    if let Some(v) = obj.get("drawings") {
        for reading in v.as_array().into_iter().flatten() {
            validate_source_keys(&reading["source"])?;
        }
        let readings: Vec<EvidenceReading> =
            serde_json::from_value(v.clone()).context("drawingsの形式が不正です")?;
        for r in &readings {
            validate_reading(r, s)?;
        }
        if entry.drawings != readings {
            entry.decision = None;
            entry.links.clear();
        }
        entry.drawings = readings;
    }
    if let Some(v) = obj.get("scope") {
        for reading in v.as_array().into_iter().flatten() {
            validate_source_keys(&reading["reading"]["source"])?;
        }
        let readings: Vec<gfp_estimate_core::session::reconciliation::ScopeReading> =
            serde_json::from_value(v.clone()).context("scopeの形式が不正です")?;
        for r in &readings {
            validate_reading(&r.reading, s)?;
        }
        if entry.scope != readings {
            entry.decision = None;
        }
        entry.scope = readings;
    }
    if entry.drawings.is_empty() && entry.scope.is_empty() {
        bail!(
            "drawingsまたはscopeに出典付きの読取を記録してください。記録を消す場合はaction=deleteを使います"
        );
    }
    if let Some(v) = obj.get("item_ids") {
        let ids: Vec<String> =
            serde_json::from_value(v.clone()).context("item_idsは明細IDの配列です")?;
        let mut unique = std::collections::HashSet::new();
        let mut links = Vec::new();
        for id in ids {
            if !unique.insert(id.clone()) {
                bail!("item_idsに重複があります: {id}");
            }
            let item = s.items.iter().find(|i| i.id == id).ok_or_else(|| {
                anyhow!("対応明細が見つかりません: {id} — GetSessionでIDを確認してください")
            })?;
            links.push(ReconciliationLink {
                item_id: id,
                identity: ItemIdentity::of(item),
            });
        }
        entry.links = links;
    }
    if let Some(v) = obj.get("decision") {
        if let Some(sources) = v.get("sources").and_then(Value::as_array) {
            for source in sources {
                validate_source_keys(source)?;
            }
        }
        entry.decision = serde_json::from_value(v.clone()).context("decisionの形式が不正です")?;
        if let Some(d) = &entry.decision {
            if d.reason.trim().is_empty() {
                bail!("範囲を確認した理由 decision.reason が必要です");
            }
            for source in &d.sources {
                source.validate(s)?;
            }
        }
    }
    match idx {
        Some(i) => s.reconciliation[i] = entry,
        None => s.reconciliation.push(entry),
    }
    Ok(())
}
