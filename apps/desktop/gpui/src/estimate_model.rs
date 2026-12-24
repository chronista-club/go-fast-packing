//! 積算・案件ホーム画面向けの Pure Core ビューモデル（集計・金額整形・相談下書き生成）。

use std::collections::BTreeMap;

use gfp_desktop_core::estimate::SessionView;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EstimateTab {
    #[default]
    Items,
    Confirmations,
    Flags,
    Premises,
}

impl EstimateTab {
    pub const ALL: [Self; 4] = [
        Self::Items,
        Self::Confirmations,
        Self::Flags,
        Self::Premises,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Items => "明細・集計",
            Self::Confirmations => "確認事項",
            Self::Flags => "チェック指摘",
            Self::Premises => "前提・方針",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstimateSessionRow {
    pub id: String,
    pub project_name: String,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategorySubtotal {
    pub category: String,
    pub count: usize,
    pub amount_jpy: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EstimateSummary {
    pub total_jpy: i64,
    pub item_count: usize,
    pub confirmed_item_count: usize,
    pub pending_confirmations: usize,
    pub answered_confirmations: usize,
    pub flag_count: usize,
    pub premise_count: usize,
    pub adopted_premise_count: usize,
    pub strategy_confirmed: bool,
    pub categories: Vec<CategorySubtotal>,
}

/// `SessionView` からカテゴリ別小計・合計金額・確認件数を決定論的に集計する。
pub fn summarize_session(session: &SessionView) -> EstimateSummary {
    let mut by_cat: BTreeMap<String, (usize, i64)> = BTreeMap::new();
    let mut total_jpy: i64 = 0;
    let mut confirmed_item_count = 0usize;

    for item in &session.items {
        total_jpy = total_jpy.saturating_add(item.amount);
        if item.confidence == "confirmed" {
            confirmed_item_count += 1;
        }
        let key = if item.category.trim().is_empty() {
            "（未分類）".to_string()
        } else {
            item.category.trim().to_string()
        };
        let entry = by_cat.entry(key).or_insert((0, 0));
        entry.0 += 1;
        entry.1 = entry.1.saturating_add(item.amount);
    }

    let pending_confirmations = session
        .confirmations
        .iter()
        .filter(|c| c.answer.is_none())
        .count();
    let answered_confirmations = session
        .confirmations
        .len()
        .saturating_sub(pending_confirmations);
    let adopted_premise_count = session
        .premises
        .iter()
        .filter(|p| p.adopted.is_some())
        .count();
    let strategy_confirmed = session
        .strategy
        .as_ref()
        .is_some_and(|s| s.confirmed.is_some());

    let categories = by_cat
        .into_iter()
        .map(|(category, (count, amount_jpy))| CategorySubtotal {
            category,
            count,
            amount_jpy,
        })
        .collect();

    EstimateSummary {
        total_jpy,
        item_count: session.items.len(),
        confirmed_item_count,
        pending_confirmations,
        answered_confirmations,
        flag_count: session.flags.len(),
        premise_count: session.premises.len(),
        adopted_premise_count,
        strategy_confirmed,
        categories,
    }
}

/// 日本円金額を 3 桁カンマ区切りで整形する（例: `¥1,234,567` / `-¥5,000`）。
pub fn format_jpy(amount: i64) -> String {
    let negative = amount < 0;
    let abs_str = amount.unsigned_abs().to_string();
    let mut out = String::with_capacity(abs_str.len() + abs_str.len() / 3 + 3);
    if negative {
        out.push('-');
    }
    out.push('¥');
    let len = abs_str.len();
    for (i, ch) in abs_str.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// 数量を表示用に整形する（正確数量文字列 `quantity_decimal` を優先）。
pub fn format_qty(quantity: f64, exact: Option<&str>) -> String {
    if let Some(s) = exact.map(str::trim).filter(|s| !s.is_empty()) {
        return s.to_string();
    }
    if !quantity.is_finite() {
        return "—".to_string();
    }
    let rounded = if (quantity - quantity.round()).abs() < 1e-6 {
        format!("{:.0}", quantity.round())
    } else {
        let s = format!("{quantity:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    if rounded == "-0" {
        "0".to_string()
    } else {
        rounded
    }
}

pub fn confidence_badge(raw: &str) -> &'static str {
    match raw {
        "confirmed" => "確定",
        "assumed" => "仮定",
        "placeholder" => "要確認",
        _ => "未設定",
    }
}

/// 積算案について現在のタブに応じた `チャットで頼む` 下書きを生成する。
pub fn estimate_step_chat_prompt(
    project_id: &str,
    session: &SessionView,
    tab: EstimateTab,
) -> String {
    let name = if session.project_name.trim().is_empty() {
        session.id.as_str()
    } else {
        session.project_name.as_str()
    };
    let summary = summarize_session(session);
    let instruction = match tab {
        EstimateTab::Items => {
            "明細の数量・単価・根拠を確認し、不足項目や修正が必要な箇所を提案してください。"
        }
        EstimateTab::Confirmations => {
            "未回答の確認事項を整理し、図面や資料から確認できる内容と、発注者/設計者へ確認すべき質問を分けて提示してください。"
        }
        EstimateTab::Flags => {
            "クロスチェック指摘を確認し、対応方針と修正案を優先度順に整理してください。"
        }
        EstimateTab::Premises => {
            "積算の前提条件と積算方針を見直し、漏れや矛盾がないか確認してください。"
        }
    };
    format!(
        "[積算の閲覧対象]\n案件ID: {project_id}\n積算案: {name}（ID: {} / 保存版: {} / 試算合計: {} / 明細 {} 件 / 未確定確認 {} 件）\n表示・相談内容は試算・作業中であり、数量確定・金額確定・有資格者の承認を意味しません。\n\n{instruction}\n",
        session.id,
        session.revision,
        format_jpy(summary.total_jpy),
        summary.item_count,
        summary.pending_confirmations,
    )
}

/// 積算案がまだない案件で積算を始めるための `チャットで頼む` 下書きを生成する。
pub fn estimate_new_chat_prompt(project_id: &str) -> String {
    format!(
        "[積算の閲覧対象]\n案件ID: {project_id}\n表示・相談内容は試算・作業中であり、数量確定・金額確定・有資格者の承認を意味しません。\n\nこの案件の図面・受領資料を確認し、積算 MCP（gfp-estimate）で積算案を作成してください。図面から数量が確認できない項目は要確認として残してください。\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfp_desktop_core::estimate::{FlagView, ItemView};

    #[test]
    fn format_jpy_handles_zero_positive_and_negative() {
        assert_eq!(format_jpy(0), "¥0");
        assert_eq!(format_jpy(950), "¥950");
        assert_eq!(format_jpy(1_234_567), "¥1,234,567");
        assert_eq!(format_jpy(-25_000), "-¥25,000");
    }

    #[test]
    fn format_qty_prefers_exact_decimal_and_trims_trailing_zeros() {
        assert_eq!(format_qty(12.0, Some("12.50")), "12.50");
        assert_eq!(format_qty(15.0, None), "15");
        assert_eq!(format_qty(12.34, None), "12.34");
        assert_eq!(format_qty(f64::NAN, None), "—");
    }

    #[test]
    fn summarize_session_aggregates_categories_and_totals_deterministically() {
        let session = SessionView {
            costing: None,
            costing_review: None,
            quantity_calculations: vec![],
            quantity_calculation_reviews: vec![],
            strategy: None,
            strategy_review: None,
            premises: vec![],
            premise_reviews: vec![],
            id: "s-1".into(),
            project_name: "CH-Field One".into(),
            revision: 2,
            updated_at: "2026-12-24T00:00:00Z".into(),
            snapshot_id: None,
            documents: vec![],
            items: vec![
                ItemView {
                    quantity_evidence: None,
                    id: "i1".into(),
                    category: "内装工事".into(),
                    name: "フローリング".into(),
                    spec: "オーク".into(),
                    quantity: 40.0,
                    quantity_decimal: None,
                    unit: "m²".into(),
                    unit_price: 12_000,
                    base_price: None,
                    note: String::new(),
                    confidence: "confirmed".into(),
                    quantity_confidence: None,
                    price_basis: None,
                    source: String::new(),
                    amount: 480_000,
                    sources: vec![],
                },
                ItemView {
                    quantity_evidence: None,
                    id: "i2".into(),
                    category: "内装工事".into(),
                    name: "巾木".into(),
                    spec: String::new(),
                    quantity: 30.0,
                    quantity_decimal: None,
                    unit: "m".into(),
                    unit_price: 1_500,
                    base_price: None,
                    note: String::new(),
                    confidence: "assumed".into(),
                    quantity_confidence: None,
                    price_basis: None,
                    source: String::new(),
                    amount: 45_000,
                    sources: vec![],
                },
                ItemView {
                    quantity_evidence: None,
                    id: "i3".into(),
                    category: "仮設工事".into(),
                    name: "養生".into(),
                    spec: String::new(),
                    quantity: 1.0,
                    quantity_decimal: None,
                    unit: "式".into(),
                    unit_price: 80_000,
                    base_price: None,
                    note: String::new(),
                    confidence: "confirmed".into(),
                    quantity_confidence: None,
                    price_basis: None,
                    source: String::new(),
                    amount: 80_000,
                    sources: vec![],
                },
            ],
            flags: vec![FlagView {
                check: "unit_price".into(),
                severity: "warning".into(),
                message: "単価根拠が未設定".into(),
                field: None,
                suggest_confidence: None,
            }],
            confirmations: vec![],
        };

        let sum = summarize_session(&session);
        assert_eq!(sum.total_jpy, 605_000);
        assert_eq!(sum.item_count, 3);
        assert_eq!(sum.confirmed_item_count, 2);
        assert_eq!(sum.flag_count, 1);
        assert_eq!(sum.categories.len(), 2);
        assert_eq!(sum.categories[0].category, "仮設工事");
        assert_eq!(sum.categories[0].amount_jpy, 80_000);
        assert_eq!(sum.categories[1].category, "内装工事");
        assert_eq!(sum.categories[1].amount_jpy, 525_000);

        let prompt = estimate_step_chat_prompt("p-1", &session, EstimateTab::Flags);
        assert!(prompt.contains("CH-Field One"));
        assert!(prompt.contains("¥605,000"));
        assert!(prompt.contains("有資格者の承認を意味しません"));
    }
}
