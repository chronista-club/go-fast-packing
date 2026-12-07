//! U5: 読取専用の資料状態とPDF閲覧。保存版の参照だけを許可する。
use crate::estimate::{DocumentView, SessionView};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::Path,
};

const MAX_PDF: u64 = 256 * 1024 * 1024;
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Original {
    Adopted,
    Current,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DocumentRequest {
    pub project_id: String,
    pub session_id: String,
    pub revision: u64,
    pub document_id: String,
    pub original: Original,
    pub page: usize,
    pub request_id: String,
}
#[derive(Debug, Serialize)]
pub struct DocumentState {
    pub document_id: String,
    pub adopted: &'static str,
    pub current: &'static str,
    pub adopted_error: Option<String>,
    pub current_error: Option<String>,
}
fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
/// 同じFDからprivate tempへ写し、検証したbytesだけをPopplerへ渡す。
fn copy_pdf(root: &Path, relative: &str) -> Result<(tempfile::NamedTempFile, String, u64)> {
    copy_pdf_checked(root, relative, crate::sources::scan::is_dataless)
}
fn copy_pdf_checked(
    root: &Path,
    relative: &str,
    is_placeholder: impl Fn(&std::fs::Metadata) -> bool,
) -> Result<(tempfile::NamedTempFile, String, u64)> {
    let path =
        crate::sources::resolve::resolve_in_case(root, relative).map_err(anyhow::Error::msg)?;
    ensure!(
        !is_placeholder(&std::fs::symlink_metadata(path)?),
        "未取得のPDFです。Finderでダウンロードしてください"
    );
    let mut input = gfp_case_store::boundary::open_read(root, Path::new(relative))?;
    let metadata = input.metadata()?;
    ensure!(
        !is_placeholder(&metadata),
        "未取得のPDFです。Finderでダウンロードしてください"
    );
    ensure!(metadata.len() <= MAX_PDF, "PDFが256MiBを超えています");
    let mut output = tempfile::Builder::new()
        .prefix("gfp-estimate-view-")
        .suffix(".pdf")
        .tempfile()?;
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut buffer = [0; 65536];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        ensure!(size <= MAX_PDF, "PDFが256MiBを超えています");
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
    }
    output.flush()?;
    Ok((output, format!("{:x}", hash.finalize()), size))
}
fn adopted_pdf(root: &Path, doc: &DocumentView) -> Result<tempfile::NamedTempFile> {
    let sha = doc
        .sha256
        .as_deref()
        .filter(|sha| valid_hash(sha))
        .ok_or_else(|| anyhow::anyhow!("採用PDFの内容識別値が不明です"))?;
    let size = doc
        .size
        .filter(|n| *n <= MAX_PDF)
        .ok_or_else(|| anyhow::anyhow!("採用PDFのサイズが不正です"))?;
    let (file, actual, actual_size) =
        copy_pdf(root, &format!("GFP/estimate/source-versions/{sha}.pdf"))?;
    ensure!(
        actual == sha && actual_size == size,
        "採用PDFの内容が保存版と一致しません。現在原本への代用はしません"
    );
    Ok(file)
}
fn current_pdf(root: &Path, doc: &DocumentView) -> Result<(tempfile::NamedTempFile, String, u64)> {
    if let Some(path) = &doc.source_path {
        return copy_pdf(root, path);
    }
    let sha = doc
        .sha256
        .as_deref()
        .filter(|sha| valid_hash(sha))
        .ok_or_else(|| anyhow::anyhow!("原本の参照先が不明です"))?;
    copy_pdf(
        &crate::echoes::workspace::root().join("estimate/docs"),
        &format!("{sha}.pdf"),
    )
}
pub fn inspect(root: &Path, session: &SessionView, archived: bool) -> Vec<DocumentState> {
    session
        .documents
        .iter()
        .map(|doc| {
            let (adopted, adopted_error) = if archived {
                match adopted_pdf(root, doc) {
                    Ok(_) => ("available", None),
                    Err(e) => ("unavailable", Some(e.to_string())),
                }
            } else {
                ("unrecorded", None)
            };
            let (current, current_error) = match current_pdf(root, doc) {
                Ok((_, sha, _)) => (
                    match doc.sha256.as_deref().filter(|s| valid_hash(s)) {
                        Some(expected) if expected == sha => "matching",
                        Some(_) => "changed",
                        None => "unknown",
                    },
                    None,
                ),
                Err(e) => ("unavailable", Some(e.to_string())),
            };
            DocumentState {
                document_id: doc.id.clone(),
                adopted,
                current,
                adopted_error,
                current_error,
            }
        })
        .collect()
}
pub fn prepare_pdf(root: &Path, request: &DocumentRequest) -> Result<tempfile::NamedTempFile> {
    ensure!(
        request.page > 0 && request.page <= 100000,
        "ページ番号が不正です"
    );
    let archive = gfp_case_store::history::Archive::new(root, &root.join("GFP/estimate"))?;
    ensure!(
        archive.project_id()? == request.project_id,
        "選択案件と資料の案件IDが一致しません"
    );
    let view =
        crate::estimate_workspace::document_view(root, &request.session_id, request.revision)?;
    let session = view
        .session
        .ok_or_else(|| anyhow::anyhow!("積算案が見つかりません"))?;
    ensure!(
        session.id == request.session_id && session.revision == request.revision,
        "選択した案・版が一致しません"
    );
    let doc = session
        .documents
        .iter()
        .find(|d| d.id == request.document_id)
        .ok_or_else(|| anyhow::anyhow!("選択した版に参照資料がありません"))?;
    match request.original {
        Original::Adopted => {
            ensure!(view.archived, "この版の採用PDFは未記録です");
            adopted_pdf(root, doc)
        }
        Original::Current => Ok(current_pdf(root, doc)?.0),
    }
}
pub fn render_prepared(pdf: &tempfile::NamedTempFile, page: usize) -> Result<serde_json::Value> {
    use base64::Engine;
    let png = cad_pdf::render::render_region(pdf.path(), page, None, 110)?;
    let pages = cad_pdf::index_sheets::page_count(pdf.path()).ok();
    Ok(
        serde_json::json!({"png":format!("data:image/png;base64,{}",base64::engine::general_purpose::STANDARD.encode(png)),"pages":pages,"error":null}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn document(value: serde_json::Value) -> DocumentView {
        serde_json::from_value(value).unwrap()
    }
    #[test]
    fn unknown_hash_never_means_matching_and_unadopted_blob_is_not_history() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("source.pdf"), b"%PDF source").unwrap();
        let sha = format!("{:x}", Sha256::digest(b"%PDF source"));
        std::fs::create_dir_all(dir.path().join("GFP/estimate/source-versions")).unwrap();
        std::fs::write(
            dir.path()
                .join(format!("GFP/estimate/source-versions/{sha}.pdf")),
            b"%PDF source",
        )
        .unwrap();
        for hash in [serde_json::Value::Null, serde_json::json!("unknown")] {
            let session:SessionView=serde_json::from_value(serde_json::json!({"id":"s","documents":[{"id":"d","source_path":"source.pdf","sha256":hash}]})).unwrap();
            let states = inspect(dir.path(), &session, false);
            assert_eq!(states[0].current, "unknown");
            assert_eq!(states[0].adopted, "unrecorded");
        }
    }
    #[test]
    fn legacy_original_copy_is_app_owned_and_paths_cannot_escape() {
        let dir = tempfile::tempdir().unwrap();
        let support = dir.path().join("support");
        let root = dir.path().join("case");
        std::fs::create_dir_all(&root).unwrap();
        let bytes = b"%PDF old copy";
        let sha = format!("{:x}", Sha256::digest(bytes));
        std::fs::create_dir_all(support.join("estimate/docs")).unwrap();
        std::fs::write(support.join(format!("estimate/docs/{sha}.pdf")), bytes).unwrap();
        crate::echoes::workspace::with_env_root(&support, || {
            let pdf = current_pdf(&root, &document(serde_json::json!({"id":"d","sha256":sha})))
                .unwrap()
                .0;
            assert_eq!(std::fs::read(pdf.path()).unwrap(), bytes);
        });
        assert!(
            current_pdf(
                &root,
                &document(serde_json::json!({"id":"d","source_path":"../support/secret.pdf"}))
            )
            .is_err()
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                support.join(format!("estimate/docs/{sha}.pdf")),
                root.join("link.pdf"),
            )
            .unwrap();
            assert!(copy_pdf(&root, "link.pdf").is_err());
        }
    }
    #[test]
    fn placeholder_is_rejected_before_open_and_when_fd_metadata_changes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("source.pdf"), b"%PDF local stand-in").unwrap();
        // OSのdataless判定だけを置換。実際のファイル・境界open・一時copyは製品コード。
        let calls = std::cell::Cell::new(0);
        let result = copy_pdf_checked(dir.path(), "source.pdf", |_| {
            calls.set(calls.get() + 1);
            true
        });
        assert!(result.unwrap_err().to_string().contains("未取得"));
        assert_eq!(calls.get(), 1, "open前に停止");
        calls.set(0);
        let result = copy_pdf_checked(dir.path(), "source.pdf", |_| {
            calls.set(calls.get() + 1);
            calls.get() > 1
        });
        assert!(result.unwrap_err().to_string().contains("未取得"));
        assert_eq!(calls.get(), 2, "open後、read前にも検査");
    }
    #[test]
    fn verified_copy_renders_real_png_and_rejects_out_of_range_page() {
        let dir = tempfile::tempdir().unwrap();
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80] /Resources << >> /Contents 4 0 R >>",
            "<< /Length 24 >>\nstream\n0 0 0 rg 10 10 40 20 re f\nendstream",
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{obj}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str("xref\n0 5\n0000000000 65535 f \n");
        for offset in offsets {
            pdf.push_str(&format!("{offset:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        ));
        std::fs::write(dir.path().join("source.pdf"), pdf).unwrap();
        let (file, _, _) = copy_pdf(dir.path(), "source.pdf").unwrap();
        std::fs::write(dir.path().join("source.pdf"), b"changed after validation").unwrap();
        let rendered = render_prepared(&file, 1).unwrap();
        assert_eq!(rendered["pages"], 1);
        assert!(
            rendered["png"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,iVBORw0KGgo")
        );
        assert!(render_prepared(&file, 2).is_err());
    }
}
