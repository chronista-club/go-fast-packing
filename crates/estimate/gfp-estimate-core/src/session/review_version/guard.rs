use super::*;
use serde_json::Map;
fn sessions(v: &Value) -> Result<&Map<String, Value>> {
    let v = if v.get("version").is_some() {
        &v["sessions"]
    } else {
        v
    };
    v.as_object()
        .ok_or_else(|| anyhow::anyhow!("sessionsが不正です"))
}
fn ledger(v: &Value, key: &str) -> Result<Vec<Value>> {
    match v.get(key) {
        None => Ok(vec![]),
        Some(v) => Ok(serde_json::from_value(v.clone())?),
    }
}
pub fn protected(v: &Value) -> bool {
    ["review_versions", "restorations"].iter().any(|k| {
        v.get(k)
            .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
    })
}
fn source(r: &SavedSource, recorded: u64, current: u64) -> Result<()> {
    ensure!(
        r.revision > 0
            && r.revision < recorded
            && recorded <= current
            && current <= money::MAX_SAFE as u64,
        "確認版・復元の参照版が不正です"
    );
    ensure!(
        r.sha256.len() == 64
            && r.sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && r.size > 0
            && r.size <= 64 * 1024 * 1024,
        "確認版・復元の内容参照が不正です"
    );
    Ok(())
}
pub fn validate_saved(s: &EstimateSession) -> Result<()> {
    ensure!(
        s.review_versions.len() <= 1000 && s.restorations.len() <= 1000,
        "確認版・復元記録が上限を超えています"
    );
    let mut ids = HashSet::new();
    let mut prior = 0;
    for v in &s.review_versions {
        source(&v.source, v.recorded_revision, s.revision)?;
        validate_input(&v.input)?;
        ensure!(
            !v.id.is_nil() && ids.insert(v.id) && v.recorded_revision > prior,
            "確認版のID・順序が不正です"
        );
        prior = v.recorded_revision;
        ensure!(
            v.summary.revision == v.source.revision,
            "確認版サマリの版が一致しません"
        );
        money::safe(i128::from(v.summary.total))?;
    }
    prior = 0;
    for v in &s.restorations {
        source(&v.source, v.recorded_revision, s.revision)?;
        ensure!(
            !v.id.is_nil() && ids.insert(v.id) && v.recorded_revision > prior,
            "復元記録のID・順序が不正です"
        );
        prior = v.recorded_revision;
        ensure!(
            !v.reason.trim().is_empty() && v.reason.len() <= 32_000 && v.preview_digest.len() == 64,
            "復元理由・差分参照が不正です"
        );
    }
    Ok(())
}
pub fn validate_read(value: &Value) -> Result<()> {
    for (id, raw) in sessions(value)? {
        let reviews = ledger(raw, "review_versions")?;
        let restores = ledger(raw, "restorations")?;
        if !reviews.is_empty() || !restores.is_empty() {
            ensure!(
                value["version"].as_u64().is_some_and(|v| v >= 13),
                "確認版・復元記録にはschema13以降が必要です"
            );
            let s: EstimateSession = serde_json::from_value(raw.clone())?;
            ensure!(&s.id == id, "案IDが一致しません");
            validate_saved(&s)?;
        }
    }
    Ok(())
}
/// 確認版・復元台帳の追記権限証跡。通常更新は [`Self::Ordinary`] とし、生の `bool` フラグを受け付けない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewTarget<'a> {
    Ordinary,
    AppendReview(&'a str),
    AppendRestore(&'a str),
}

impl<'a> ReviewTarget<'a> {
    fn session_and_restore(self) -> (Option<&'a str>, bool) {
        match self {
            Self::Ordinary => (None, false),
            Self::AppendReview(id) => (Some(id), false),
            Self::AppendRestore(id) => (Some(id), true),
        }
    }
}

pub fn transition(
    before: crate::update::LockedBefore<'_>,
    after: &Value,
    review_target: ReviewTarget<'_>,
) -> Result<()> {
    let before = before.value();
    let (target, restore) = review_target.session_and_restore();
    validate_read(after)?;
    let empty = Map::new();
    let old = before.map(sessions).transpose()?.unwrap_or(&empty);
    let new = sessions(after)?;
    for id in old.keys().chain(new.keys()).collect::<HashSet<_>>() {
        let prior = old.get(id);
        let next = new.get(id);
        if target.is_some() && target != Some(id) {
            ensure!(prior == next, "確認版・復元は別案を変更できません");
        }
        if !prior.is_some_and(protected) && !next.is_some_and(protected) {
            continue;
        }
        let (Some(prior), Some(next)) = (prior, next) else {
            anyhow::bail!("確認版・復元記録を持つ案の旧作成・削除はできません")
        };
        for key in ["review_versions", "restorations"] {
            let a = ledger(prior, key)?;
            let b = ledger(next, key)?;
            let append = target == Some(id)
                && (if restore {
                    key == "restorations"
                } else {
                    key == "review_versions"
                });
            ensure!(
                if append {
                    b.len() == a.len() + 1 && b.starts_with(&a)
                } else {
                    a == b
                },
                "確認版・復元台帳の変更は専用操作だけが行えます"
            );
        }
        if prior != next {
            ensure!(
                next["revision"].as_u64()
                    == prior["revision"].as_u64().and_then(|r| r.checked_add(1)),
                "確認版を持つ案は新しい保存版として更新してください"
            );
        }
        if let Some(history) = before
            .and_then(|v| v.get("history"))
            .and_then(|v| v.get(id))
        {
            let next_history = after.get("history").and_then(|v| v.get(id));
            ensure!(
                next_history.is_some_and(|v| v.is_object() && v["deleted"] == false),
                "確認版・復元の履歴は除去できません"
            );
            if prior == next {
                ensure!(
                    next_history == Some(history),
                    "同じ保存版の履歴は差し替えできません"
                );
            }
        }
    }
    Ok(())
}
