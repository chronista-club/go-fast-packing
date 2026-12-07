//! 積算セッション — AI Estimate MVP Phase 1
//!
//! 設計: docs/superpowers/specs/2026-06-12-ai-estimate-mvp-design.md

pub mod case_sources;
pub mod mcp;
pub use gfp_estimate_core::session as model;
pub mod originals;
pub(crate) mod prepare;
mod reference_pdf;
pub mod store;

/// SessionChanged broadcast 用イベントバス (kernel channels/mod.rs と同パターン)
pub type EventSender = tokio::sync::broadcast::Sender<serde_json::Value>;

pub fn new_event_bus() -> EventSender {
    let (tx, _) = tokio::sync::broadcast::channel(64);
    tx
}

/// AddDocument の共通ロジック: base64 PDF → 抽出 → 原本保存 → セッションに追加。
/// mcp.rs (tool) と channel.rs (unison) の両入り口から呼ぶ (入り口可換・ロジック一本化)。
/// inline 経路 (小さい資料向け)。戻り値は (doc_id, revision)。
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
            "inline は {}MB まで ({:.1}MB は大きすぎ)。大容量の図面は web アップロードを使ってください",
            INLINE_MAX / (1024 * 1024),
            bytes.len() as f64 / (1024.0 * 1024.0)
        );
    }
    if store.get(session_id).await.is_none() {
        anyhow::bail!(
            "session not found: {session_id} — ListSessions で有効な id を確認してください"
        );
    }

    // 一時ファイルに書いて既存パイプライン (抽出→原本保存) を再利用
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

    // base64 経路は台帳を知らない: source_path 無し (コピー済み)、pin は保つ (None)
    bundle_document(
        store, session_id, filename, &extracted, original, None, None,
    )
    .await
}

/// [`add_document_from_path`] の結果。
pub(crate) struct Bundled {
    pub doc_id: String,
    pub revision: u64,
    /// 実際に pin した受領スナップショット (応答用。台帳を二重読みしない)。進めなければ None
    pub pinned: Option<case_sources::SnapshotMin>,
    /// 案件フォルダ内の PDF だが台帳の最新スナップショットに載っていない (受領後に再スキャンされて
    /// いない)。pin は進めていない — LLM に資料 Screen の再スキャンを促させる
    pub pin_stale: bool,
}

/// AddDocument のローカルパス経路 (stdio 専用、L-3): 抽出 → **案件フォルダ内なら複製せず台帳参照**
/// (`originals::intake_local`) → セッションに追加 → 台帳の最新スナップショットへ pin。
///
/// pin を進めるのは**案件フォルダ内の PDF を束ねたとき**だけ (`source_path` が Some)、かつその PDF が
/// **最新スナップショットに載っているとき**だけ (レビュー指摘: 載っていない PDF で進めると「その図面を
/// 含まない受領図による」という嘘になる)。案件外 (`~/Downloads` の内訳書) を束ねても受領セットは
/// 変わっていないので pin は保つ。台帳が無ければ当然 None。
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

/// 抽出済みの資料をセッションに束ねる (両経路の合流点)。戻り値は (doc_id, revision)。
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
    // 既存の積算は潰さない (initial_estimate=None)。主図面は床面積で再計算される
    let revision = store
        .add_document_with_pin(session_id, doc, None, pin)
        .await?;
    Ok((doc_id, revision))
}

#[cfg(test)]
mod add_document_tests {
    use base64::Engine as _;
    use tempfile::tempdir;

    /// 追跡 fixture PDF を base64 で AddDocument → セッションに束ねられ doc_id が返る。
    /// fixture 欠落時は skip (CI 互換)。extract_drawing は pdf_oxide なので外部バイナリ不要。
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

        // 束ねる → doc_id + revision、document_count が増える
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
        assert_eq!(rev, 2); // create=1 → add=2
        let got = store.get(&s.id).await.unwrap();
        assert_eq!(got.documents.len(), 1);
        assert_eq!(got.documents[0].id, doc_id);
        // 原本が content-addressed 保存されている
        assert!(got.documents[0].sha256.is_some());

        // 空 base64 は拒否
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
        // 存在しないセッションは拒否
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
