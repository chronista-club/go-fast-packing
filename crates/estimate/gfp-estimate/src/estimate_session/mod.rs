pub mod case_sources;
pub mod mcp;
pub use gfp_estimate_core::session as model;
pub mod originals;
pub(crate) mod prepare;
mod reference_pdf;
pub mod store;

pub(crate) async fn add_document_from_base64(
    store: &store::EstimateSessionStore,
    docs_dir: &std::path::Path,
    session_id: &str,
    filename: &str,
    pdf_base64: &str,
    cancelled: impl std::future::Future<Output = ()>,
) -> anyhow::Result<(String, u64)> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(pdf_base64.trim())
        .map_err(|e| anyhow::anyhow!("pdf_base64 のデコードに失敗: {e}"))?;
    if bytes.is_empty() {
        anyhow::bail!("pdf_base64 が空です");
    }
    // inline 上限 (MCP メッセージ肥大を避ける)。超過は将来の upload URL 経路。
    const INLINE_MAX: usize = 10 * 1024 * 1024;
    if bytes.len() > INLINE_MAX {
        anyhow::bail!(
            "inline は {}MB まで ({:.1}MB は大きすぎ)。pdf_path でローカルファイルを指定してください",
            INLINE_MAX / (1024 * 1024),
            bytes.len() as f64 / (1024.0 * 1024.0)
        );
    }
    if store.get(session_id).await.is_none() {
        anyhow::bail!(
            "session not found: {session_id} — ListSessions で有効な id を確認してください"
        );
    }

    let tmp = tempfile::NamedTempFile::new()
        .map_err(|e| anyhow::anyhow!("一時ファイル作成に失敗: {e}"))?;
    std::fs::write(tmp.path(), &bytes)
        .map_err(|e| anyhow::anyhow!("一時ファイル書き込みに失敗: {e}"))?;
    let (tmp, extracted) =
        crate::pdf_jobs::cancellable(crate::pdf_jobs::extract_upload(tmp), cancelled)
            .await
            .map_err(|e| anyhow::anyhow!("抽出に失敗 ({filename}): {e}"))?;
    let original = originals::persist_original(docs_dir, tmp.path())
        .await
        .map_err(|e| anyhow::anyhow!("原本保存に失敗 ({filename}): {e}"))?;
    drop(tmp);

    bundle_document(
        store, session_id, filename, &extracted, original, None, None,
    )
    .await
}

pub(crate) struct Bundled {
    pub doc_id: String,
    pub revision: u64,
    pub pinned: Option<case_sources::SnapshotMin>,
    pub pin_stale: bool,
}

pub(crate) async fn add_document_from_path(
    store: &store::EstimateSessionStore,
    case: Option<&case_sources::CaseSources>,
    docs_dir: &std::path::Path,
    session_id: &str,
    filename: &str,
    path: &std::path::Path,
    cancelled: impl std::future::Future<Output = ()>,
) -> anyhow::Result<Bundled> {
    if !path.is_file() {
        anyhow::bail!("ファイルが見つかりません: {}", path.display());
    }
    if store.get(session_id).await.is_none() {
        anyhow::bail!(
            "session not found: {session_id} — ListSessions で有効な id を確認してください"
        );
    }
    let extracted =
        crate::pdf_jobs::cancellable(crate::pdf_jobs::extract_path(path.to_path_buf()), cancelled)
            .await
            .map_err(|e| anyhow::anyhow!("抽出に失敗 ({filename}): {e}"))?;
    let (original, source_path) = originals::intake_local(case, docs_dir, path)
        .await
        .map_err(|e| anyhow::anyhow!("原本の受け入れに失敗 ({filename}): {e}"))?;
    // 台帳は 1 回だけ読み、判定と pin を同じスナップショットに対して行う (二重読みの TOCTOU を避ける)
    let (pinned, pin_stale) = match (&source_path, case.and_then(|c| c.latest_snapshot())) {
        (Some(_), Some(latest)) if latest.has_sha256(&original.sha256) => (Some(latest), false),
        (Some(_), Some(_)) => (None, true),
        _ => (None, false),
    };
    let pin = pinned.as_ref().map(|s| s.id.clone());
    let (doc_id, revision) = bundle_document(
        store,
        session_id,
        filename,
        &extracted,
        original,
        source_path,
        pin,
    )
    .await?;
    Ok(Bundled {
        doc_id,
        revision,
        pinned,
        pin_stale,
    })
}

async fn bundle_document(
    store: &store::EstimateSessionStore,
    session_id: &str,
    filename: &str,
    extracted: &crate::extract::BuildingExtract,
    original: originals::OriginalMeta,
    source_path: Option<String>,
    pin: Option<String>,
) -> anyhow::Result<(String, u64)> {
    let doc = model::SessionDocument {
        id: uuid::Uuid::now_v7().to_string(),
        filename: filename.to_string(),
        extract: prepare::extract_digest(extracted),
        is_primary: false,
        uploaded_at: chrono::Utc::now(),
        sha256: Some(original.sha256),
        size: Some(original.size),
        content_type: Some(original.content_type.to_string()),
        source_path,
    };
    let doc_id = doc.id.clone();
    let revision = store
        .add_document_with_pin(session_id, doc, None, pin)
        .await?;
    Ok((doc_id, revision))
}

#[cfg(test)]
mod add_document_tests {
    use base64::Engine as _;
    use tempfile::tempdir;

    #[tokio::test]
    async fn add_document_from_base64_bundles_pdf() {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../sample/fixtures/pdf/sample-drawing-ja.pdf");
        if !fixture.exists() {
            eprintln!("fixture 不在のため skip: {}", fixture.display());
            return;
        }
        let bytes = std::fs::read(&fixture).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);

        let dir = tempdir().unwrap();
        let docs_dir = dir.path().join("docs");
        std::fs::create_dir_all(&docs_dir).unwrap();
        let store = super::store::EstimateSessionStore::open(dir.path().join("s.json"))
            .await
            .unwrap();
        let s = store.create("案件", vec![], vec![], vec![]).await.unwrap();

        let (doc_id, rev) = super::add_document_from_base64(
            &store,
            &docs_dir,
            &s.id,
            "14-residence.pdf",
            &b64,
            std::future::pending(),
        )
        .await
        .unwrap();
        assert!(!doc_id.is_empty());
        assert_eq!(rev, 2);
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.documents.len(), 1);
        assert_eq!(got.documents[0].id, doc_id);
        assert!(got.documents[0].sha256.is_some());

        assert!(
            super::add_document_from_base64(
                &store,
                &docs_dir,
                &s.id,
                "x.pdf",
                "",
                std::future::pending(),
            )
            .await
            .is_err()
        );
        assert!(
            super::add_document_from_base64(
                &store,
                &docs_dir,
                "nope",
                "x.pdf",
                &b64,
                std::future::pending(),
            )
            .await
            .is_err()
        );
    }
}
