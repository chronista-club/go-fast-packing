//! 資料・成果品・納品画面向けの Pure Core モデル変換・整形・相談文生成。

use gfp_desktop_core::phases::{PhaseFacts, SessionFacts};
use gfp_desktop_core::plan_view::PlanView;
use gfp_desktop_core::sources::{Confidence, FileKind, FileStatus, SourceFile};

/// 成果品・納品画面で一覧表示する CAD 清書物 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CadExportRow {
    pub path: String,
    pub kind: String,
    pub detail: String,
    pub size: Option<u64>,
}

pub fn file_kind_label(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Pdf => "PDF",
        FileKind::Cad => "CAD",
        FileKind::Image => "画像",
        FileKind::Office => "Office",
        FileKind::Other => "その他",
    }
}

pub fn file_status_label(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Indexed => "索引済",
        FileStatus::Listed => "検出",
        FileStatus::IndexFailed => "索引失敗",
        FileStatus::CloudPlaceholder => "クラウド未取得",
        FileStatus::Unreadable => "読込不可",
    }
}

pub fn confidence_label(confidence: Confidence) -> &'static str {
    match confidence {
        Confidence::Confirmed => "確定済",
        Confidence::Assumed => "推定",
        Confidence::Placeholder => "未確定",
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

/// `PlanView` から CAD 清書物（exports と書き出し済み図面シート）を重複なく抽出する。
pub fn collect_cad_exports(plan: Option<&PlanView>) -> Vec<CadExportRow> {
    let Some(plan) = plan else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for doc in &plan.documents {
        for exp in &doc.exports {
            if seen.insert(exp.path.clone()) {
                rows.push(CadExportRow {
                    path: exp.path.clone(),
                    kind: exp.kind.to_uppercase(),
                    detail: format!("図面 {} からの書出", doc.path),
                    size: Some(exp.size),
                });
            }
        }
        for sheet in &doc.sheets {
            if seen.insert(sheet.path.clone()) {
                let kind = sheet
                    .path
                    .rsplit('.')
                    .next()
                    .map(|ext| ext.to_uppercase())
                    .unwrap_or_else(|| "SVG".to_string());
                rows.push(CadExportRow {
                    path: sheet.path.clone(),
                    kind,
                    detail: format!("階 {} の図面シート", sheet.floor),
                    size: None,
                });
            }
        }
    }
    rows.sort_by(|a, b| a.path.cmp(&b.path));
    rows
}

/// 資料ファイルについて `チャットで頼む` 用の下書き文を生成する。
pub fn document_chat_prompt(project_id: &str, file: &SourceFile, sheet_count: usize) -> String {
    let sheets_note = if sheet_count > 0 {
        format!("（索引シート {sheet_count} 件）")
    } else {
        String::new()
    };
    format!(
        "[資料の閲覧対象]\n案件ID: {project_id}\nファイル: {} [{} / {}]{sheets_note}\nこの資料の内容を確認して、図面・積算に必要な情報を整理してください。\n",
        file.path,
        file_kind_label(file.kind),
        file_status_label(file.status),
    )
}

/// CAD 清書物について `チャットで頼む` 用の下書き文を生成する。
pub fn cad_export_chat_prompt(project_id: &str, doc_path: Option<&str>) -> String {
    let target = doc_path.unwrap_or("GFP/plan.gfp");
    format!(
        "[成果品・納品の閲覧対象]\n案件ID: {project_id}\n対象図面: {target}\n画面移動やファイル一覧の表示は、検収済み・承認済みを意味しません。\n\n{target} の最新状態から清書ファイル（SVG / PDF / DXF 等）を GFP/ へ書き出し、出力先を教えてください。\n"
    )
}

/// 積算の確認版 CSV 出力について `チャットで頼む` 用の下書き文を生成する。
pub fn estimate_delivery_chat_prompt(project_id: &str, session: &SessionFacts) -> String {
    let name = if session.project_name.trim().is_empty() {
        session.id.as_str()
    } else {
        session.project_name.as_str()
    };
    format!(
        "[成果品・納品の閲覧対象]\n案件ID: {project_id}\n積算案ID: {}（保存版: {}）\n画面移動やファイル一覧の表示は、検収済み・承認済みを意味しません。\n\n積算案「{name}」（保存版: {}、明細 {} 件、未確定確認 {} 件）を確認し、確認版の納品 CSV を案件フォルダの GFP/ へ出力してください。\n",
        session.id,
        session.revision,
        session.revision,
        session.item_count,
        session.pending_confirmations,
    )
}

/// 成果品・納品画面のサマリ件数を集計する（CAD 清書物 / 積算案 / 納品台帳）。
pub fn deliverables_counts(
    plan: Option<&PlanView>,
    phases: Option<&PhaseFacts>,
) -> (usize, usize, usize) {
    let cad_count = collect_cad_exports(plan).len();
    let session_count = phases.map_or(0, |p| p.sessions.len());
    let delivery_count = phases.map_or(0, |p| p.deliveries.len());
    (cad_count, session_count, delivery_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_scales_b_kb_mb() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3.0 MB");
    }

    #[test]
    fn document_and_delivery_prompts_include_target_and_disclaimer() {
        let sf = SourceFile {
            path: "受領図面/A-01.pdf".into(),
            kind: FileKind::Pdf,
            size: 120_000,
            mtime_ms: 0,
            sha256: None,
            status: FileStatus::Indexed,
        };
        let doc_p = document_chat_prompt("case-1", &sf, 3);
        assert!(doc_p.contains("[資料の閲覧対象]"));
        assert!(doc_p.contains("受領図面/A-01.pdf"));
        assert!(doc_p.contains("索引シート 3 件"));

        let cad_p = cad_export_chat_prompt("case-1", Some("GFP/plan.gfp"));
        assert!(cad_p.contains("[成果品・納品の閲覧対象]"));
        assert!(cad_p.contains("検収済み・承認済みを意味しません"));

        let session = SessionFacts {
            id: "sess-1".into(),
            project_name: "CH-Field One".into(),
            revision: 4,
            item_count: 18,
            pending_confirmations: 2,
            document_count: 1,
            snapshot_id: None,
            updated_at: "2026-12-24T00:00:00Z".into(),
        };
        let est_p = estimate_delivery_chat_prompt("case-1", &session);
        assert!(est_p.contains("CH-Field One"));
        assert!(est_p.contains("保存版: 4"));
        assert!(est_p.contains("検収済み・承認済みを意味しません"));
    }

    #[test]
    fn collect_cad_exports_deduplicates_and_sorts_deterministically() {
        use gfp_desktop_core::plan_view::{ExportFile, PlanDocument, PlanSheet};

        let plan = PlanView {
            documents: vec![PlanDocument {
                path: "GFP/plan.gfp".into(),
                mtime_ms: 0,
                sheets: vec![
                    PlanSheet {
                        floor: "2F".into(),
                        path: "GFP/plan-2F.svg".into(),
                        mtime_ms: 0,
                        svg: String::new(),
                        stale: false,
                        geometry: None,
                    },
                    PlanSheet {
                        floor: "1F".into(),
                        path: "GFP/plan-1F.svg".into(),
                        mtime_ms: 0,
                        svg: String::new(),
                        stale: false,
                        geometry: None,
                    },
                ],
                report: None,
                parse_error: None,
                exports: vec![
                    ExportFile {
                        path: "GFP/plan.dxf".into(),
                        kind: "dxf".into(),
                        mtime_ms: 0,
                        size: 4096,
                    },
                    ExportFile {
                        path: "GFP/plan-1F.svg".into(),
                        kind: "svg".into(),
                        mtime_ms: 0,
                        size: 1024,
                    },
                ],
                orbit: None,
                floors: Vec::new(),
                version: None,
                history: None,
                history_error: None,
            }],
            error: None,
            sketch_state: None,
        };
        let rows = collect_cad_exports(Some(&plan));
        let paths: Vec<_> = rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["GFP/plan-1F.svg", "GFP/plan-2F.svg", "GFP/plan.dxf"]
        );
        assert_eq!(deliverables_counts(Some(&plan), None), (3, 0, 0));
    }
}
