//! 図面抽出から初期明細・保存用 digest への変換。REST / MCP / 資料追加の共通処理。
use super::model::items_from_estimate;
use crate::{estimate, extract};
use serde_json::{Value, json};

/// PDF 図面ファイル名から拡張子を落として案件名候補にする
pub(crate) fn name_from_filename(filename: &str) -> String {
    filename
        .trim_end_matches(".pdf")
        .trim_end_matches(".PDF")
        .to_string()
}

/// 抽出済みの図面から初期積算 (明細行 + 決定論クロスチェック検出) を生成する。用途は案件名から推定
/// (明示があるときは [`initial_items_with_attrs`])。
#[cfg(test)]
pub(crate) fn initial_items_from(
    project_name: &str,
    extracted: &extract::BuildingExtract,
) -> (
    Vec<super::model::SessionItem>,
    Vec<estimate::CrossCheckFlag>,
) {
    initial_items_with_attrs(
        project_name,
        extracted,
        estimate::BuildingUse::infer(project_name),
        estimate::StructureType::infer(project_name),
    )
}

/// 抽出済みの図面から初期積算を生成する（用途・構造の明示指定、B-4）。原単位・用途スコープ・坪単価レンジが用途で分岐し、
/// 木造 / RC では鉄骨・ALC の行を立てない。
pub(crate) fn initial_items_with_attrs(
    project_name: &str,
    extracted: &extract::BuildingExtract,
    use_type: estimate::BuildingUse,
    structure: estimate::StructureType,
) -> (
    Vec<super::model::SessionItem>,
    Vec<estimate::CrossCheckFlag>,
) {
    // 抽出が外形を取れていない / 桁が現実離れしている (2026-09-04 架空鉄工所: 面積 1.44e74 ㎡) ときは初期積算を
    // 作らない — 数量が破綻するだけでなく、金額の整数和が overflow で panic して MCP が無応答になった。
    // critical flag で「面積表から補正して」と積算士に渡す
    if !geometry_is_plausible(extracted) {
        return (
            Vec::new(),
            vec![estimate::CrossCheckFlag {
                check: "extraction_invalid".into(),
                severity: estimate::FlagSeverity::Critical,
                message: format!(
                    "図面から建物の外形・面積を読めませんでした (床面積 {:.3e}㎡、幅 {:.3e}mm、出典 {}) — ラスタ図面か外形線が細線のみの可能性。初期積算は作っていません。ExtractTable で面積表・求積表を読み、UpdateDocument(patch={{floor_area_m2, width_mm, depth_mm}}) で補正してから AddItem で計上してください",
                    extracted.floor_area_m2, extracted.width_mm, extracted.floor_area_source
                ),
                field: Some("geometry.floor_area_m2".into()),
                suggest_confidence: None,
            }],
        );
    }
    let profile = estimate::BuildingProfile {
        floor_area_m2: extracted.floor_area_m2,
        width_mm: extracted.width_mm,
        depth_mm: extracted.height_mm,
        stories: 1,
        use_type,
        structure,
    };
    let result = estimate::generate_estimate(project_name, &profile);
    let items = items_from_estimate(&result);
    let mut flags = result.flags;

    // I1 (MCP-FEEDBACK-2026-08-30): 面積が図面の面積表から取れず bbox 推定に落ちた場合、
    // 全数量の前提が崩れている可能性を初手から可視化する。B5 の「面積と金額が同方向に
    // 誤ると坪単価チェックを素通りする」盲点への防波堤。人が UpdateDocument で面積を
    // 確定するとこの flag は外れる (store::update_document)。
    if extracted.floor_area_source == "bbox" {
        flags.push(estimate::CrossCheckFlag {
            check: "extraction_source".into(),
            severity: estimate::FlagSeverity::Warn,
            message: format!(
                "床面積 {:.1}㎡ は面積表・㎡表記が読めず作図範囲 (bbox) から推定した値 (信頼度低)。\
                 ExtractTable で面積表を確認し、UpdateDocument で floor_area_m2 を補正すること",
                extracted.floor_area_m2
            ),
            field: Some("geometry.floor_area_m2".into()),
            suggest_confidence: None,
        });
    }
    (items, flags)
}

/// 初期積算に使ってよい外形か (純関数): 床面積は有限で 0 < a < 10,000,000 ㎡、幅・奥行は有限で
/// 0 ≤ d < 1,000,000 mm (0 = 不明は許す。負・NaN・桁違いは弾く)。
pub(crate) fn geometry_is_plausible(e: &extract::BuildingExtract) -> bool {
    let area_ok = e.floor_area_m2.is_finite() && e.floor_area_m2 > 0.0 && e.floor_area_m2 < 1.0e7;
    let dim_ok = |d: f64| d.is_finite() && (0.0..1.0e6).contains(&d);
    area_ok && dim_ok(e.width_mm) && dim_ok(e.height_mm)
}

/// 抽出結果の digest — 壁線セグメント配列は落とし、数量根拠と図面テキストだけ残す。
/// (LLM コンテキストと JSON store の両方を肥大化させないため)
pub(crate) fn extract_digest(e: &extract::BuildingExtract) -> Value {
    let texts: Vec<&str> = e
        .texts
        .iter()
        .map(|t| t.text.as_str())
        .filter(|t| !t.trim().is_empty())
        .take(300)
        .collect();
    json!({
        "width_mm": e.width_mm,
        "height_mm": e.height_mm,
        "floor_area_m2": e.floor_area_m2,
        "floor_area_source": e.floor_area_source,
        "scale": e.scale,
        "paper_scale": e.paper_scale,
        "scale_source": e.scale_source,
        "raw_line_count": e.raw_line_count,
        "wall_line_count": e.lines.len(),
        "texts": texts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extract_digest_drops_wall_lines_and_keeps_quantities() {
        let extracted = crate::extract::BuildingExtract {
            width_mm: 10_000.0,
            height_mm: 8_000.0,
            floor_area_m2: 80.0,
            scale: 17.6357,
            paper_scale: "1:50".into(),
            floor_area_source: "area_table".into(),
            scale_source: "text".into(),
            lines: vec![],
            texts: vec![],
            raw_line_count: 1234,
        };
        let digest = extract_digest(&extracted);
        assert_eq!(digest["floor_area_m2"], 80.0);
        assert_eq!(digest["wall_line_count"], 0);
        assert!(digest.get("lines").is_none()); // 壁線セグメントは落とす
    }
    /// 再現（2026-09-04 架空鉄工所）: 線分ゼロの PDF で bbox が f32::MAX/MIN のまま → 床面積 1.44e74 ㎡ /
    /// 幅 -1.2e40 mm。この値で初期積算が固まらず、妥当な時間で返ること（固まれば 90 秒の外側 timeout で落ちる）。
    #[test]
    fn initial_items_do_not_hang_on_absurd_extract() {
        let extracted = crate::extract::BuildingExtract {
            width_mm: -1.2004405006414766e40,
            height_mm: -1.2004405006414766e40,
            floor_area_m2: 1.441057395580359e74,
            scale: 25.4 / 72.0 * 50.0,
            paper_scale: "1:50".into(),
            floor_area_source: "bbox".into(),
            scale_source: "default".into(),
            lines: vec![],
            texts: vec![],
            raw_line_count: 0,
        };
        let t0 = std::time::Instant::now();
        let (items, flags) = initial_items_from("架空鉄工所工場新築工事", &extracted);
        assert!(t0.elapsed() < std::time::Duration::from_secs(5));
        assert!(items.is_empty(), "初期積算は作らない");
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].check, "extraction_invalid");
        assert_eq!(flags[0].severity, estimate::FlagSeverity::Critical);
        assert!(flags[0].message.contains("UpdateDocument"));
        // 外形 0 (= 不明、新しい extract の "none") も初期積算は作らない
        let unknown = crate::extract::BuildingExtract {
            width_mm: 0.0,
            height_mm: 0.0,
            floor_area_m2: 0.0,
            floor_area_source: "none".into(),
            ..extracted
        };
        assert!(!geometry_is_plausible(&unknown));
        assert!(initial_items_from("x", &unknown).0.is_empty());
        // 普通の外形は通る
        let ok = crate::extract::BuildingExtract {
            width_mm: 18_000.0,
            height_mm: 29_580.0,
            floor_area_m2: 532.44,
            floor_area_source: "area_table".into(),
            ..unknown
        };
        assert!(geometry_is_plausible(&ok));
        assert!(!initial_items_from("工場", &ok).0.is_empty());
    }
}
