//! 一式の仮置きが工種チェックを通り抜けても、確認する数量を明細ごとに示す。
//! spec/design 17。値や範囲は変更せず、既存の数量確度だけで解除する。

use super::{EstimateSession, ItemConfidence, SessionItem};
use crate::estimate::{BuildingUse, CrossCheckFlag, FlagSeverity, StructureType};

pub(super) fn flags(session: &EstimateSession) -> Vec<CrossCheckFlag> {
    let (use_type, use_inferred) = session.resolved_use();
    if use_type != BuildingUse::Residence {
        return Vec::new();
    }
    let (structure, structure_inferred) = session.resolved_structure();
    session
        .items
        .iter()
        .filter_map(|item| {
            let confidence = item.quantity_confidence();
            if confidence == ItemConfidence::Confirmed
                || !matches!(item.unit.trim(), "式" | "一式" | "1式" | "１式")
            {
                return None;
            }
            let points = confirmation_points(item, structure);
            if points.is_empty() {
                return None;
            }
            let legacy = if item.quantity_confidence.is_none() {
                " 数量と単価の確度が未分離なので、数量の根拠が既にあれば数量の確度を分けて記録してください。"
            } else {
                ""
            };
            let inferred = if use_inferred || structure_inferred {
                " 用途・構造に案件名からの推定を含むため、違っていれば案件の建物属性を訂正してください。"
            } else {
                ""
            };
            Some(CrossCheckFlag {
                check: "quantity_confirmation".into(),
                severity: if confidence == ItemConfidence::Placeholder {
                    FlagSeverity::Warn
                } else {
                    FlagSeverity::Info
                },
                message: format!(
                    "「{} / {}」は{}式の数量の確度が{}です。この行に含む範囲について、{}を図面・内訳で確認してください。\
                     一式の対象範囲と数量根拠を確認できたら、その根拠を記録して数量の確度を確定にできます。\
                     概算の了承だけで確定にはせず、未確認事項を添えて作業を続けられます。{legacy}{inferred}",
                    item.category,
                    item.name,
                    item.quantity,
                    confidence.label(),
                    points.join("、"),
                ),
                field: Some(format!("items.{}.quantity", item.id)),
                suggest_confidence: None,
            })
        })
        .collect()
}

/// 具体的な明細は名前で判定する。カテゴリを使うのは工種のまとめ行だけ。
/// 括弧内の「〜除く」「〜共」などから対象を推測せず、先頭の明細名を見る。
fn confirmation_points(item: &SessionItem, structure: StructureType) -> Vec<&'static str> {
    let name = item.name.split(['（', '(']).next().unwrap_or("").trim();
    let bare = ["一式", "1式", "１式"]
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .unwrap_or(name)
        .trim();
    let subject = if matches!(bare, "" | "工事" | "一括") || bare == item.category.trim() {
        item.category.trim()
    } else {
        bare
    };
    // 材料名を含むだけの運搬費を、材積の一式と取り違えない。
    if [
        "運搬費",
        "運送費",
        "回送費",
        "設計費",
        "設計料",
        "申請費",
        "管理費",
    ]
    .iter()
    .any(|suffix| subject.ends_with(suffix))
    {
        return Vec::new();
    }

    let mut points = Vec::new();
    let foundation = matches!(subject, "基礎" | "基礎工事" | "地業・基礎工事");
    if foundation || contains_any(subject, &["鉄筋", "配筋"]) {
        points.push("鉄筋量（径・長さ・本数または重量、定着・継手を含む範囲）");
    }
    if foundation || subject.contains("型枠") {
        points.push("型枠面積（断面・施工面の範囲）");
    }
    if foundation || subject.contains("アンカー") {
        points.push("アンカーの種別・本数・配置");
    }
    if structure == StructureType::Wood {
        let timber = matches!(subject, "木工" | "木工事" | "大工" | "大工工事");
        if timber || contains_any(subject, &["構造材", "プレカット", "羽柄材", "木材", "材積"])
        {
            points.push("木材の材積・部材数量と加工を含む範囲");
        }
        if timber || contains_any(subject, &["建方", "建て方", "大工手間"]) {
            points.push("建方の施工範囲・人工など数量の根拠");
        }
    }
    if matches!(
        subject,
        "給排水工事"
            | "給排水衛生設備工事"
            | "給排水設備工事"
            | "機械設備工事"
            | "空調・換気設備工事"
            | "空調工事"
            | "換気工事"
    ) || contains_any(subject, &["配管", "ダクト"])
    {
        points.push("配管・ダクトの系統別・径別延長と継手・支持・保温を含む範囲");
    }
    if matches!(subject, "内装" | "内装工事" | "内装仕上工事" | "壁仕上工事")
        || subject.contains("壁紙")
        || (subject.contains("壁") && subject.contains("クロス"))
    {
        points.push("壁クロスの施工範囲・壁面積（高さと開口控除、天井との区別）");
    }
    points
}

fn contains_any(value: &str, words: &[&str]) -> bool {
    words.iter().any(|word| value.contains(word))
}
