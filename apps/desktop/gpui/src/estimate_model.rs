//! 積算・案件ホーム画面向けの Pure Core ビューモデル（集計・金額整形・相談下書き生成）。

use std::collections::BTreeMap;

use gfp_desktop_core::estimate::{ItemView, SessionView};
use gfp_estimate_core::session::ItemConfidence;
use gfp_estimate_core::session::quantity_calculation::{
    Calculation, Input as CalcInput, Review as CalcReview,
};
use gfp_estimate_core::session::review_version::{
    ReviewInput, ReviewVersion, SavedSource, Summary as ReviewSummary, validate_input,
};
use gfp_estimate_core::update::{Intent, Target, UpdateRequest, Version};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EstimateTab {
    #[default]
    Takeoff,
    Items,
    Confirmations,
    Flags,
    Premises,
    Reviews,
}

impl EstimateTab {
    pub const ALL: [Self; 6] = [
        Self::Takeoff,
        Self::Items,
        Self::Confirmations,
        Self::Flags,
        Self::Premises,
        Self::Reviews,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Takeoff => "数量を拾う",
            Self::Items => "見積もる（単価・金額）",
            Self::Confirmations => "確認事項",
            Self::Flags => "チェック指摘",
            Self::Premises => "前提・方針",
            Self::Reviews => "確認版・履歴",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct HistoryChoiceView {
    pub source: SavedSource,
    pub total: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReviewReadView {
    pub target: Target,
    pub current: Version,
    pub summary: ReviewSummary,
    pub versions: Vec<ReviewVersion>,
    pub history: Vec<HistoryChoiceView>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReviewPreviewView {
    pub target: Target,
    pub current: Version,
    pub source: SavedSource,
    pub input: ReviewInput,
    pub summary: ReviewSummary,
    pub digest: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RestorePreviewView {
    pub target: Target,
    pub current: Version,
    pub source: SavedSource,
    pub before: ReviewSummary,
    pub after: ReviewSummary,
    pub difference: i64,
    pub restored_fields: Vec<String>,
    pub retained_fields: Vec<String>,
    pub changed_fields: Vec<String>,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstimateSessionRow {
    pub id: String,
    pub project_name: String,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstimateVersionRow {
    pub revision: u64,
    pub updated_at: String,
    pub project_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TakeoffSummary {
    pub calculation_count: usize,
    pub computed_calculation_count: usize,
    pub excluded_calculation_count: usize,
    pub item_count: usize,
    pub quantity_confirmed_count: usize,
    pub sourced_item_count: usize,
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

pub fn quantity_confidence_badge(item: &ItemView) -> &'static str {
    match item.quantity_confidence {
        Some(c) => c.label(),
        None => confidence_badge(&item.confidence),
    }
}

pub fn is_quantity_confirmed(item: &ItemView) -> bool {
    match item.quantity_confidence {
        Some(c) => matches!(c, ItemConfidence::Confirmed),
        None => item.confidence == "confirmed",
    }
}

/// `SessionView` から単価・金額を切り離した「数量を拾う」進捗を決定論的に集計する。
pub fn summarize_takeoff(session: &SessionView) -> TakeoffSummary {
    let mut computed_calculation_count = 0usize;
    let mut excluded_calculation_count = 0usize;
    for calc in &session.quantity_calculations {
        if calc.result.is_some() {
            computed_calculation_count += 1;
        }
        if matches!(calc.draft.input, CalcInput::Excluded { .. }) {
            excluded_calculation_count += 1;
        }
    }

    let mut quantity_confirmed_count = 0usize;
    let mut sourced_item_count = 0usize;
    for item in &session.items {
        if is_quantity_confirmed(item) {
            quantity_confirmed_count += 1;
        }
        if !item.sources.is_empty() || !item.source.trim().is_empty() {
            sourced_item_count += 1;
        }
    }

    TakeoffSummary {
        calculation_count: session.quantity_calculations.len(),
        computed_calculation_count,
        excluded_calculation_count,
        item_count: session.items.len(),
        quantity_confirmed_count,
        sourced_item_count,
    }
}

/// 数量算定レコード 1 件の状態ラベルと要約文を整形する（Pure Core）。
pub fn format_calculation_summary(calc: &Calculation) -> (&'static str, String) {
    match &calc.draft.input {
        CalcInput::Excluded { reason } => ("対象外", format!("対象外理由: {reason}")),
        CalcInput::Included { model } => {
            let dims = format!(
                "{}×{}×{} mm{}",
                model.width.mm,
                model.length.mm,
                model.thickness.mm,
                if model.deductions.is_empty() {
                    String::new()
                } else {
                    format!("（控除 {} 件）", model.deductions.len())
                }
            );
            if let Some(res) = &calc.result {
                (
                    "算定済",
                    format!(
                        "{dims} → 候補 {} m³（式: {}）",
                        res.output.candidate_m3, res.output.formula
                    ),
                )
            } else {
                ("下書き", format!("{dims}（未算定）"))
            }
        }
    }
}

/// 数量算定レビュー結果に要再確認フラグが 1 つ以上立っているか判定する（Pure Core）。
pub fn calculation_needs_review(review: &CalcReview) -> bool {
    review.draft_changed
        || review.strategy_changed
        || review.upstream_changed
        || review.target_changed
        || review.invalid_sources
        || review.basis_unconfirmed
        || !review.missing_item_ids.is_empty()
}

/// ISO 8601 の更新日時を履歴チップ表示用に短縮する（例: `2026-12-24T09:30:00Z` → `12/24 09:30`）。
pub fn short_timestamp(raw: &str) -> String {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 16
        && bytes[..16].is_ascii()
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && matches!(bytes[10], b'T' | b' ')
        && bytes[13] == b':'
    {
        let md = &trimmed[5..10];
        let hm = &trimmed[11..16];
        return format!("{} {hm}", md.replace('-', "/"));
    }
    trimmed.to_string()
}

/// 差額を符号付きの日本円表記に整形する（例: `+¥12,000` / `-¥5,000` / `±¥0`）。
pub fn format_signed_jpy(diff: i64) -> String {
    if diff > 0 {
        format!("+{}", format_jpy(diff))
    } else if diff < 0 {
        format_jpy(diff)
    } else {
        "±¥0".to_string()
    }
}

/// 確認版保存（`review.create`）用の `UpdateRequest` をプレビュー結果から決定論的に組み立てる。
pub fn build_review_create_request(
    preview: &ReviewPreviewView,
    operation_id: Uuid,
) -> Result<UpdateRequest, String> {
    validate_input(&preview.input).map_err(|e| e.to_string())?;
    if preview.digest.trim().is_empty() {
        return Err(
            "確認プレビューのダイジェストが空です。もう一度プレビューを取得してください".into(),
        );
    }
    Ok(UpdateRequest {
        target: preview.target.clone(),
        expected: preview.current.clone(),
        operation_id,
        intent: Intent {
            kind: "review.create".into(),
            reason: format!("確認版保存: {}", preview.input.name.trim()),
            data: json!({
                "input": preview.input,
                "preview_digest": preview.digest,
            }),
        },
    })
}

/// 過去版からの復元（`review.restore`）用の `UpdateRequest` をプレビュー結果と復元理由から決定論的に組み立てる。
pub fn build_review_restore_request(
    preview: &RestorePreviewView,
    reason: &str,
    operation_id: Uuid,
) -> Result<UpdateRequest, String> {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        return Err("復元理由を入力してください".into());
    }
    if trimmed.len() > 32_000 {
        return Err("復元理由が長すぎます（32,000 バイト以内）".into());
    }
    if preview.digest.trim().is_empty() {
        return Err(
            "復元プレビューのダイジェストが空です。もう一度プレビューを取得してください".into(),
        );
    }
    Ok(UpdateRequest {
        target: preview.target.clone(),
        expected: preview.current.clone(),
        operation_id,
        intent: Intent {
            kind: "review.restore".into(),
            reason: trimmed.to_string(),
            data: json!({
                "source": preview.source,
                "preview_digest": preview.digest,
            }),
        },
    })
}

/// 積算案について現在のタブに応じた `チャットで頼む` 下書きを生成する。
pub fn estimate_step_chat_prompt(
    project_id: &str,
    session: &SessionView,
    tab: EstimateTab,
    historical: bool,
) -> String {
    let name = if session.project_name.trim().is_empty() {
        session.id.as_str()
    } else {
        session.project_name.as_str()
    };
    let summary = summarize_session(session);
    let takeoff = summarize_takeoff(session);
    let rev_note = if historical {
        format!("過去版 v{}（閲覧専用）", session.revision)
    } else {
        format!("保存版 v{}", session.revision)
    };
    let instruction = match tab {
        EstimateTab::Takeoff => {
            "図面・資料から拾った数量・寸法・算定根拠を確認し、単価や金額とは切り分けて、不足している拾い項目や要確認の数量を整理してください。"
        }
        EstimateTab::Items => {
            "明細の単価・金額・価格根拠を確認し、不足項目や修正が必要な箇所を提案してください。"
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
        EstimateTab::Reviews => {
            "確認版・未解決事項・保存版履歴を確認し、確認版として残すべき範囲や、過去版と現在版の差分・復元時の注意点を整理してください。"
        }
    };
    format!(
        "[積算の閲覧対象]\n案件ID: {project_id}\n積算案: {name}（ID: {} / {rev_note} / 数量算定 {} 件・明細 {} 件 / 試算合計: {} / 未確定確認 {} 件）\n表示・相談内容は試算・作業中であり、数量確定・金額確定・有資格者の承認を意味しません。\n\n{instruction}\n",
        session.id,
        takeoff.calculation_count,
        summary.item_count,
        format_jpy(summary.total_jpy),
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

        let prompt = estimate_step_chat_prompt("p-1", &session, EstimateTab::Flags, false);
        assert!(prompt.contains("CH-Field One"));
        assert!(prompt.contains("¥605,000"));
        assert!(prompt.contains("有資格者の承認を意味しません"));

        let takeoff = summarize_takeoff(&session);
        assert_eq!(takeoff.calculation_count, 0);
        assert_eq!(takeoff.item_count, 3);
        assert_eq!(takeoff.quantity_confirmed_count, 2);
        assert_eq!(takeoff.sourced_item_count, 0);

        let takeoff_prompt = estimate_step_chat_prompt("p-1", &session, EstimateTab::Takeoff, true);
        assert!(takeoff_prompt.contains("過去版 v2（閲覧専用）"));
        assert!(takeoff_prompt.contains("単価や金額とは切り分けて"));
        assert!(takeoff_prompt.contains("有資格者の承認を意味しません"));
    }

    #[test]
    fn short_timestamp_formats_iso_and_handles_multibyte_safely() {
        assert_eq!(short_timestamp("2026-12-24T09:30:00Z"), "12/24 09:30");
        assert_eq!(short_timestamp("2026-12-24 09:30:00"), "12/24 09:30");
        assert_eq!(short_timestamp("v1"), "v1");
        assert_eq!(
            short_timestamp("2026-日本語の文字列です"),
            "2026-日本語の文字列です"
        );
    }

    #[test]
    fn takeoff_helpers_cover_calculations_confidence_and_reviews() {
        use gfp_estimate_core::session::quantity_calculation::{
            ArithmeticCheck, CalculationResult, Deduction, Dimension, Draft, Evidence, Output,
            Slab, Target,
        };
        use uuid::Uuid;

        let ev = Evidence {
            note: "図面A-01".into(),
            sources: vec![],
            confidence: ItemConfidence::Confirmed,
        };
        let slab = Slab {
            width: Dimension {
                mm: 4000,
                evidence: ev.clone(),
            },
            length: Dimension {
                mm: 5000,
                evidence: ev.clone(),
            },
            thickness: Dimension {
                mm: 150,
                evidence: ev.clone(),
            },
            deductions: vec![Deduction {
                id: "d1".into(),
                counterpart_item_id: "i2".into(),
                x_mm: 0,
                y_mm: 0,
                width_mm: 500,
                length_mm: 500,
                evidence: ev,
            }],
        };
        let draft = Draft {
            revision: 1,
            saved_revision: 1,
            target: Target {
                id: "i1".into(),
                name: "土間コンクリート".into(),
                unit: "m³".into(),
            },
            input: CalcInput::Included { model: slab },
            strategy: None,
        };
        let calc_draft = Calculation {
            id: Uuid::nil(),
            item_id: "i1".into(),
            draft: draft.clone(),
            result: None,
        };
        let (badge, detail) = format_calculation_summary(&calc_draft);
        assert_eq!(badge, "下書き");
        assert!(detail.contains("4000×5000×150 mm（控除 1 件）"));

        let calc_done = Calculation {
            id: Uuid::nil(),
            item_id: "i1".into(),
            draft: draft.clone(),
            result: Some(CalculationResult {
                id: Uuid::nil(),
                revision: 1,
                saved_revision: 1,
                draft,
                output: Output {
                    model: "slab".into(),
                    rule_version: 1,
                    formula: "4*5*0.15".into(),
                    exact_mm3: "2962500000".into(),
                    raw_m3: "2.9625".into(),
                    candidate_m3: "3.0".into(),
                    rounding: "0.1".into(),
                    deductions: vec![],
                    check: ArithmeticCheck {
                        method: "exact".into(),
                        exact_mm3: "2962500000".into(),
                        difference_mm3: "0".into(),
                        tolerance_mm3: "0".into(),
                    },
                },
            }),
        };
        let (badge_done, detail_done) = format_calculation_summary(&calc_done);
        assert_eq!(badge_done, "算定済");
        assert!(detail_done.contains("候補 3.0 m³"));

        let calc_excl = Calculation {
            id: Uuid::nil(),
            item_id: "i2".into(),
            draft: Draft {
                revision: 1,
                saved_revision: 1,
                target: Target {
                    id: "i2".into(),
                    name: "除外対象".into(),
                    unit: "m³".into(),
                },
                input: CalcInput::Excluded {
                    reason: "別途工事".into(),
                },
                strategy: None,
            },
            result: None,
        };
        let (badge_excl, detail_excl) = format_calculation_summary(&calc_excl);
        assert_eq!(badge_excl, "対象外");
        assert!(detail_excl.contains("別途工事"));

        let clean_review = CalcReview {
            id: Uuid::nil(),
            draft_changed: false,
            strategy_changed: false,
            upstream_changed: false,
            target_changed: false,
            missing_item_ids: vec![],
            invalid_sources: false,
            basis_unconfirmed: false,
        };
        assert!(!calculation_needs_review(&clean_review));
        let dirty_review = CalcReview {
            invalid_sources: true,
            ..clean_review
        };
        assert!(calculation_needs_review(&dirty_review));

        let mut item = ItemView {
            quantity_evidence: None,
            id: "i1".into(),
            category: "躯体".into(),
            name: "土間".into(),
            spec: String::new(),
            quantity: 3.0,
            quantity_decimal: None,
            unit: "m³".into(),
            unit_price: 20_000,
            base_price: None,
            note: String::new(),
            confidence: "assumed".into(),
            quantity_confidence: Some(ItemConfidence::Confirmed),
            price_basis: None,
            source: "A-01".into(),
            amount: 60_000,
            sources: vec![],
        };
        assert!(is_quantity_confirmed(&item));
        assert_eq!(quantity_confidence_badge(&item), "確定");
        item.quantity_confidence = Some(ItemConfidence::Placeholder);
        assert!(!is_quantity_confirmed(&item));
    }

    #[test]
    fn review_create_and_restore_request_builders_validate_and_preserve_contract() {
        let target = Target {
            project_id: "proj-1".into(),
            session_id: "sess-1".into(),
        };
        let current = Version {
            revision: 3,
            head: None,
        };
        let source = SavedSource {
            revision: 3,
            sha256: "abc123".into(),
            size: 100,
        };
        let summary = ReviewSummary {
            revision: 3,
            total: 500_000,
            rows: vec![],
            documents: vec![],
            issues: vec![],
            confirmations: vec![],
            premises: vec![],
            strategy: None,
        };
        let input = ReviewInput {
            name: "第1回確認版".into(),
            reviewer: "担当者A".into(),
            scope: "1F土間".into(),
            comment: "仮条件あり".into(),
            acknowledged_unresolved: true,
        };
        let preview = ReviewPreviewView {
            target: target.clone(),
            current: current.clone(),
            source: source.clone(),
            input: input.clone(),
            summary: summary.clone(),
            digest: "digest-hex-1".into(),
        };
        let op_id = Uuid::now_v7();
        let req = build_review_create_request(&preview, op_id).expect("valid create request");
        assert_eq!(req.operation_id, op_id);
        assert_eq!(req.intent.kind, "review.create");
        assert_eq!(req.intent.data["preview_digest"], "digest-hex-1");

        let unack = ReviewPreviewView {
            input: ReviewInput {
                acknowledged_unresolved: false,
                ..input
            },
            ..preview
        };
        assert!(build_review_create_request(&unack, op_id).is_err());

        let restore_preview = RestorePreviewView {
            target,
            current,
            source: SavedSource {
                revision: 2,
                ..source
            },
            before: summary.clone(),
            after: ReviewSummary {
                total: 450_000,
                ..summary
            },
            difference: -50_000,
            restored_fields: vec!["明細".into()],
            retained_fields: vec!["確認事項".into()],
            changed_fields: vec!["明細".into()],
            digest: "restore-digest-1".into(),
        };
        assert!(build_review_restore_request(&restore_preview, "   ", op_id).is_err());
        let restore_req =
            build_review_restore_request(&restore_preview, "単価誤記の修正前に戻す", op_id)
                .expect("valid restore request");
        assert_eq!(restore_req.intent.kind, "review.restore");
        assert_eq!(restore_req.intent.reason, "単価誤記の修正前に戻す");
        assert_eq!(
            restore_req.intent.data["preview_digest"],
            "restore-digest-1"
        );

        assert_eq!(format_signed_jpy(12_000), "+¥12,000");
        assert_eq!(format_signed_jpy(-50_000), "-¥50,000");
        assert_eq!(format_signed_jpy(0), "±¥0");
    }
}
