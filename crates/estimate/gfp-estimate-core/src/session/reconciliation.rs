//! 図面・範囲表・明細の照合。読取事実と確認後の判断を分ける (design 18)。
use super::{EstimateSession, SessionItem, SourceRef};
use crate::estimate::{CrossCheckFlag, FlagSeverity};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadingMethod {
    Text,
    Vision,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadingCertainty {
    Clear,
    Uncertain,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceReading {
    pub source: SourceRef,
    pub method: ReadingMethod,
    pub text: String,
    pub certainty: ReadingCertainty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScopeStatus {
    Included,
    Excluded,
    Blank,
    NotListed,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopeReading {
    pub reading: EvidenceReading,
    pub status: ScopeStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecidedScope {
    Included,
    Excluded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopeDecision {
    pub scope: DecidedScope,
    pub reason: String,
    #[serde(default)]
    pub sources: Vec<SourceRef>,
}

/// IDが同じでも別の明細へ編集されれば、従前の対応を使わない。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemIdentity {
    pub category: String,
    pub name: String,
    pub spec: String,
    pub unit: String,
    #[serde(default)]
    pub sources: Vec<SourceRef>,
}

impl ItemIdentity {
    pub fn of(item: &SessionItem) -> Self {
        Self {
            category: item.category.clone(),
            name: item.name.clone(),
            spec: item.spec.clone(),
            unit: item.unit.clone(),
            sources: item.sources.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReconciliationLink {
    pub item_id: String,
    pub identity: ItemIdentity,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReconciliationEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub drawings: Vec<EvidenceReading>,
    #[serde(default)]
    pub scope: Vec<ScopeReading>,
    #[serde(default)]
    pub links: Vec<ReconciliationLink>,
    #[serde(default)]
    pub decision: Option<ScopeDecision>,
}

impl ReconciliationEntry {
    pub fn readings(&self) -> impl Iterator<Item = &EvidenceReading> {
        self.drawings
            .iter()
            .chain(self.scope.iter().map(|r| &r.reading))
    }

    pub fn references_document(&self, document_id: &str) -> bool {
        self.readings().any(|r| r.source.document_id == document_id)
            || self
                .decision
                .iter()
                .flat_map(|d| &d.sources)
                .any(|r| r.document_id == document_id)
            || self
                .links
                .iter()
                .flat_map(|l| &l.identity.sources)
                .any(|r| r.document_id == document_id)
    }
}

pub(super) fn flags(s: &EstimateSession) -> Vec<CrossCheckFlag> {
    let mut out = Vec::new();
    for entry in &s.reconciliation {
        let valid_reading =
            |r: &EvidenceReading| r.source.validate(s).is_ok() && !r.text.trim().is_empty();
        let clear =
            |r: &EvidenceReading| valid_reading(r) && r.certainty == ReadingCertainty::Clear;
        let link_valid = |link: &ReconciliationLink| {
            s.items
                .iter()
                .any(|i| i.id == link.item_id && ItemIdentity::of(i) == link.identity)
        };
        let mut labels = Vec::new();
        for source in entry
            .readings()
            .map(|r| &r.source)
            .chain(entry.decision.iter().flat_map(|d| &d.sources))
        {
            let label = source.label(s);
            if !labels.contains(&label) {
                labels.push(label);
            }
        }
        let provenance = labels.join(" / ");
        let mut push = |check: &str, message: &str| {
            out.push(CrossCheckFlag {
                check: check.into(),
                severity: FlagSeverity::Warn,
                message: format!("{}（{}）: {message}", entry.name, provenance),
                field: Some(format!("reconciliation.{}", entry.id)),
                suggest_confidence: None,
            })
        };
        if entry.readings().any(|r| r.source.validate(s).is_err())
            || entry
                .decision
                .iter()
                .flat_map(|d| &d.sources)
                .any(|r| r.validate(s).is_err())
            || entry.links.iter().any(|l| !link_valid(l))
        {
            push(
                "reconciliation_reference",
                "出典資料または対応明細を参照できないか、明細の工種・名称・仕様・単位・出典が変わっています。対応と根拠を再確認してください",
            );
        }
        if entry.readings().any(|r| {
            r.source.validate(s).is_ok()
                && (r.certainty == ReadingCertainty::Uncertain || r.text.trim().is_empty())
        }) {
            push(
                "reconciliation_reading",
                "読取が不確かです。出典の領域を読み直し、記載内容を確認してください",
            );
        }
        let has_drawing = entry.drawings.iter().any(clear);
        let has_link = entry.links.iter().any(link_valid);
        let scope: Vec<_> = entry.scope.iter().filter(|r| clear(&r.reading)).collect();
        let included = scope.iter().any(|r| r.status == ScopeStatus::Included);
        let excluded = scope.iter().any(|r| r.status == ScopeStatus::Excluded);
        let decision = entry.decision.as_ref().filter(|d| {
            !d.reason.trim().is_empty() && d.sources.iter().all(|r| r.validate(s).is_ok())
        });
        let resolved = decision.map(|d| d.scope).or(match (included, excluded) {
            (true, false) => Some(DecidedScope::Included),
            (false, true) => Some(DecidedScope::Excluded),
            _ => None,
        });
        if decision.is_none() && included && excluded {
            push(
                "scope_conflict",
                "範囲の「含む」と「別途」が競合しています。各出典を照合し、理由付きで範囲を確認してください",
            );
        } else {
            match resolved {
                Some(DecidedScope::Included) if !has_link => push(
                    "scope_item_missing",
                    "範囲内ですが対応明細が未確認です。明細との対応を記録するか、未計上なら計上内容を確認してください",
                ),
                Some(DecidedScope::Excluded) if has_link => push(
                    "scope_conflict",
                    "別途の対象に対応明細があります。明細に含める範囲を確認してください",
                ),
                Some(DecidedScope::Excluded) if has_drawing && decision.is_none() => push(
                    "scope_conflict",
                    "別途の記載と図面の実体が併存しています。別途の理由・対象範囲を確認してください（別途が誤りとは断定しません）",
                ),
                None if !scope.is_empty() => push(
                    "scope_undefined",
                    "範囲表が空欄・該当行なし・判読不能で範囲が未定義です。別途とは扱わず、担当範囲を確認してください",
                ),
                None if has_drawing && !has_link && entry.scope.is_empty() => push(
                    "drawing_item_missing",
                    "図面に実体がありますが対応明細が未確認です。工事範囲は未読です。範囲と計上内容を確認してください",
                ),
                None if has_drawing && entry.scope.is_empty() => push(
                    "scope_undefined",
                    "対応明細はありますが工事範囲は未読です。範囲表と担当範囲を確認してください",
                ),
                _ => (),
            }
        }
    }
    out
}
