//! 積算v2の読取。案の選択と閲覧は積算正本を書き換えない。
use crate::estimate::SessionView;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Default, Serialize)]
pub struct WorkspaceView {
    pub document_states: Vec<crate::estimate_documents::DocumentState>,
    pub sessions: Vec<SessionSummary>,
    pub session: Option<SessionView>,
    pub error: Option<String>,
    pub versions: Vec<VersionSummary>,
    pub comparison: Option<SessionView>,
    pub archived: bool,
    pub historical: bool,
    pub confirmation_state: Option<gfp_case_store::confirmations::ReadState>,
    pub confirmation_error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct VersionSummary {
    pub revision: u64,
    pub updated_at: String,
    pub project_name: String,
}

#[derive(Debug, Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub project_name: String,
    pub revision: u64,
}

pub fn gather(case_dir: &Path, session_id: Option<&str>) -> WorkspaceView {
    gather_version(case_dir, session_id, None, None)
}

pub fn gather_version(
    case_dir: &Path,
    session_id: Option<&str>,
    revision: Option<u64>,
    compare_revision: Option<u64>,
) -> WorkspaceView {
    gather_result(case_dir, session_id, revision, compare_revision, true).unwrap_or_else(|error| {
        WorkspaceView {
            error: Some(error.to_string()),
            ..Default::default()
        }
    })
}
fn gather_result(
    case_dir: &Path,
    session_id: Option<&str>,
    revision: Option<u64>,
    compare_revision: Option<u64>,
    inspect_documents: bool,
) -> anyhow::Result<WorkspaceView> {
    use gfp_case_store::{
        codec::{self, Kind},
        history::{Archive, State},
        store::CaseFile,
    };
    let estimate_dir = crate::echoes::workspace::case_estimate_dir(case_dir);
    let file = CaseFile::new(estimate_dir.join("sessions.kdl"), Kind::Sessions).scoped(case_dir);
    let value = file.read_value()?.unwrap_or_else(|| serde_json::json!({"version":gfp_estimate_core::storage::SESSIONS_VERSION,"sessions":{}}));
    let history: std::collections::HashMap<String, State> = serde_json::from_value(
        value
            .get("history")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({})),
    )?;
    let raw = codec::encode(Kind::Sessions, &value)?;
    let map = gfp_estimate_core::storage::decode_sessions::<serde_json::Value>(&raw)
        .map_err(anyhow::Error::msg)?;
    let mut sessions: Vec<_> = map
        .iter()
        .map(|(id, value)| {
            Ok(SessionSummary {
                id: id.clone(),
                project_name: value["project_name"].as_str().unwrap_or_default().into(),
                revision: value["revision"]
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("積算版が不正です"))?,
            })
        })
        .collect::<anyhow::Result<_>>()?;
    sessions.sort_by(|a, b| a.project_name.cmp(&b.project_name).then(a.id.cmp(&b.id)));
    let mut result = WorkspaceView {
        sessions,
        ..Default::default()
    };
    let Some(id) = session_id else {
        anyhow::ensure!(
            revision.is_none() && compare_revision.is_none(),
            "履歴閲覧には積算案の選択が必要です"
        );
        return Ok(result);
    };
    let selected = map
        .get(id)
        .ok_or_else(|| anyhow::anyhow!("選択した積算案が見つかりません: {id}"))?;
    anyhow::ensure!(selected["id"] == id, "積算案のIDが保存索引と一致しません");
    if let Some(state) = history.get(id) {
        anyhow::ensure!(
            !state.deleted,
            "削除済みの履歴が現在案として参照されています"
        );
        let archive = Archive::new(case_dir, &estimate_dir)?;
        let target = gfp_estimate_core::update::Target {
            project_id: archive.project_id()?,
            session_id: id.into(),
        };
        let versions = archive.versions_metadata(state, &target)?;
        anyhow::ensure!(
            versions
                .first()
                .is_some_and(|v| &v.snapshot.session == selected),
            "現在の積算と履歴の保存版が一致しません"
        );
        let select = |rev: u64| -> anyhow::Result<SessionView> {
            let saved = versions
                .iter()
                .find(|v| v.snapshot.session["revision"].as_u64() == Some(rev))
                .ok_or_else(|| anyhow::anyhow!("採用済みの履歴に版{rev}がありません"))?;
            project_session(saved.snapshot.session.clone())
        };
        let current_revision = selected["revision"].as_u64().unwrap();
        result.session = Some(select(revision.unwrap_or(current_revision))?);
        result.comparison = compare_revision.map(select).transpose()?;
        result.historical = revision.is_some_and(|r| r != current_revision);
        result.archived = true;
        result.versions = versions
            .iter()
            .map(|v| VersionSummary {
                revision: v.snapshot.session["revision"].as_u64().unwrap(),
                updated_at: v.snapshot.session["updated_at"]
                    .as_str()
                    .unwrap_or_default()
                    .into(),
                project_name: v.snapshot.session["project_name"]
                    .as_str()
                    .unwrap_or_default()
                    .into(),
            })
            .collect();
    } else {
        anyhow::ensure!(
            revision.is_none() && compare_revision.is_none(),
            "この積算案の履歴はまだ保存されていません"
        );
        // 履歴導入前だけ、現行の導出flagを投影する。保存版は当時の値を保持する。
        let mut selected = selected.clone();
        if let Ok(mut session) =
            serde_json::from_value::<gfp_estimate_core::session::EstimateSession>(selected.clone())
        {
            gfp_estimate_core::session::recompute_derived_flags(&mut session);
            selected["flags"] = serde_json::to_value(session.flags)?;
        }
        result.session = Some(project_session(selected)?);
    }
    if inspect_documents && let Some(session) = &result.session {
        result.document_states =
            crate::estimate_documents::inspect(case_dir, session, result.archived);
    }
    if inspect_documents && revision.is_none() {
        match gfp_case_store::confirmations::context_metadata(
            case_dir,
            &estimate_dir.join("sessions.kdl"),
            &value,
            id,
        ) {
            Ok(state) => result.confirmation_state = Some(state),
            Err(error) => result.confirmation_error = Some(error.to_string()),
        }
    }
    Ok(result)
}

// 前提の表示と影響は同じ保存版から導出する。原本のbytes一致を意味しない。
fn project_session(value: serde_json::Value) -> anyhow::Result<SessionView> {
    let mut view: SessionView = serde_json::from_value(value.clone())?;
    if let Some(items) = value["items"].as_array() {
        for (item, raw) in view.items.iter_mut().zip(items) {
            item.quantity_evidence = Some(crate::estimate::QuantityEvidence {
                value: raw["quantity"].as_f64(),
                unit: raw["unit"].as_str().map(str::to_owned),
                confidence: raw["quantity_confidence"].as_str().map(str::to_owned),
                legacy_confidence: raw["confidence"].as_str().map(str::to_owned),
            });
        }
    }
    if !view.premises.is_empty()
        || view.strategy.is_some()
        || !view.quantity_calculations.is_empty()
        || view.costing.is_some()
    {
        let session = serde_json::from_value::<gfp_estimate_core::session::EstimateSession>(value)?;
        view.costing_review = gfp_estimate_core::session::costing::inspect(&session);
        view.premise_reviews = gfp_estimate_core::session::premise::inspect(&session);
        view.strategy_review = gfp_estimate_core::session::strategy::inspect(&session);
        view.quantity_calculation_reviews =
            gfp_estimate_core::session::quantity_calculation::inspect(&session);
    }
    Ok(crate::estimate::with_amounts(view))
}

/// 描画要求では選択対象だけを検証し、全資料の再コピーは行わない。
pub(crate) fn document_view(
    case_dir: &Path,
    session_id: &str,
    revision: u64,
) -> anyhow::Result<WorkspaceView> {
    let current = gather_result(case_dir, Some(session_id), None, None, false)?;
    if current
        .session
        .as_ref()
        .is_some_and(|s| s.revision == revision)
    {
        Ok(current)
    } else {
        gather_result(case_dir, Some(session_id), Some(revision), None, false)
    }
}

/// 原本の開き方だけをnativeが所有し、保存判定と履歴公開はMCPと共用する。
pub fn record_confirmation(
    case_dir: &Path,
    request: &gfp_estimate_core::update::UpdateRequest,
) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::confirmations::execute(case_dir, &path, request, |doc| {
        confirmation_original(case_dir, doc)
    })
}

pub fn record_premise(
    case_dir: &Path,
    request: &gfp_estimate_core::update::UpdateRequest,
) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::premises::execute(case_dir, &path, request, |doc| {
        confirmation_original(case_dir, doc)
    })
}

pub fn record_strategy(
    case_dir: &Path,
    request: &gfp_estimate_core::update::UpdateRequest,
) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::strategies::execute(case_dir, &path, request, |doc| {
        confirmation_original(case_dir, doc)
    })
}

pub fn record_quantity_calculation(
    case_dir: &Path,
    request: &gfp_estimate_core::update::UpdateRequest,
) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::quantity_calculations::execute(case_dir, &path, request, |doc| {
        confirmation_original(case_dir, doc)
    })
}

pub fn query_review(
    case_dir: &Path,
    session_id: &str,
    query: gfp_case_store::review_versions::Query,
) -> anyhow::Result<serde_json::Value> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::review_versions::query(case_dir, &path, session_id, query)
}
pub fn record_review(
    case_dir: &Path,
    request: &gfp_estimate_core::update::UpdateRequest,
) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::review_versions::execute(case_dir, &path, request, |doc| {
        confirmation_original(case_dir, doc)
    })
}
pub fn export_review(
    case_dir: &Path,
    session_id: &str,
    version_id: uuid::Uuid,
) -> anyhow::Result<gfp_case_store::review_versions::ExportReceipt> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::review_versions::export_csv(case_dir, &path, session_id, version_id)
}

pub fn preview_costing(
    case_dir: &Path,
    session_id: &str,
    correction: Option<gfp_estimate_core::session::costing::PriceCorrection>,
) -> anyhow::Result<gfp_case_store::costing::PreviewState> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::costing::preview(case_dir, &path, session_id, correction)
}
pub fn record_costing(
    case_dir: &Path,
    request: &gfp_estimate_core::update::UpdateRequest,
) -> anyhow::Result<gfp_case_store::confirmations::Receipt> {
    let path = crate::echoes::workspace::case_estimate_dir(case_dir).join("sessions.kdl");
    gfp_case_store::costing::execute(case_dir, &path, request, |doc| {
        confirmation_original(case_dir, doc)
    })
}

fn confirmation_original(
    case_dir: &Path,
    doc: &serde_json::Value,
) -> anyhow::Result<std::fs::File> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek};
    let sha = doc["sha256"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("資料hashがありません"))?;
    let size = doc["size"]
        .as_u64()
        .ok_or_else(|| anyhow::anyhow!("資料sizeがありません"))?;
    anyhow::ensure!(size <= 256 * 1024 * 1024, "原本PDFが256MiBを超えています");
    let verified = |root: &Path, relative: &str| -> anyhow::Result<std::fs::File> {
        crate::sources::resolve::resolve_in_case(root, relative)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut file = gfp_case_store::boundary::open_read(root, Path::new(relative))?;
        let metadata = file.metadata()?;
        anyhow::ensure!(
            !crate::sources::scan::is_dataless(&metadata) && metadata.len() == size,
            "未取得または原本サイズが異なります"
        );
        let mut reader = (&mut file).take(size + 1);
        let mut hash = Sha256::new();
        let mut total = 0;
        let mut buffer = [0; 65536];
        loop {
            let n = reader.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            total += n as u64;
        }
        anyhow::ensure!(
            total == size && format!("{:x}", hash.finalize()) == sha,
            "原本の内容が一致しません"
        );
        file.rewind()?;
        Ok(file)
    };
    if let Some(source) = doc["source_path"].as_str()
        && let Ok(file) = verified(case_dir, source)
    {
        return Ok(file);
    }
    // 台帳は移動した原本の候補。壊れた候補を採用せず、bytesのhashで一致を確認する。
    if let Ok(ledger) = crate::sources::SourcesLedger::load(case_dir) {
        for source in ledger
            .snapshots
            .iter()
            .rev()
            .flat_map(|snapshot| &snapshot.files)
        {
            if source.sha256.as_deref() == Some(sha)
                && let Ok(file) = verified(case_dir, &source.path)
            {
                return Ok(file);
            }
        }
    }
    let docs = crate::echoes::workspace::root().join("estimate/docs");
    verified(&docs, &format!("{sha}.pdf")).map_err(|_| {
        anyhow::anyhow!(
            "記録した内容と一致する原本PDFがありません。資料を取得し、採用版を確認してください"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn document_fixture() -> tempfile::TempDir {
        use gfp_case_store::{codec::Kind, history::Archive, store::CaseFile};
        use sha2::{Digest, Sha256};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let pdf = b"%PDF adopted fixture";
        std::fs::write(root.join("drawing.pdf"), pdf).unwrap();
        std::fs::write(root.join("second.pdf"), b"%PDF second fixture").unwrap();
        CaseFile::new(root.join("GFP/project.kdl"), Kind::Project)
            .scoped(root)
            .save(&serde_json::json!({"id":"p"}))
            .unwrap();
        let session = serde_json::json!({"id":"s","project_name":"資料確認","revision":1,
            "created_at":"2026-11-05T00:00:00Z","updated_at":"2026-11-05T00:00:00Z",
            "documents":[{"id":"doc","filename":"drawing.pdf","source_path":"drawing.pdf",
                "extract":{},"is_primary":true,"uploaded_at":"2026-11-05T00:00:00Z",
                "sha256":format!("{:x}",Sha256::digest(pdf)),"size":pdf.len()},
                {"id":"second","filename":"second.pdf","source_path":"second.pdf",
                "extract":{},"is_primary":false,"uploaded_at":"2026-11-05T00:00:00Z",
                "sha256":format!("{:x}",Sha256::digest(b"%PDF second fixture")),"size":19}],"items":[]});
        let archive = Archive::new(root, &root.join("GFP/estimate")).unwrap();
        let state = archive
            .prepare(
                &gfp_estimate_core::update::Target {
                    project_id: "p".into(),
                    session_id: "s".into(),
                },
                None,
                Some(&session),
                None,
                |doc| {
                    Ok(std::fs::File::open(
                        root.join(doc["source_path"].as_str().unwrap()),
                    )?)
                },
            )
            .unwrap();
        CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions)
            .scoped(root)
            .save(&serde_json::json!({"version":8,"sessions":{"s":session},"history":{"s":state}}))
            .unwrap();
        dir
    }
    #[test]
    fn costing_projection_preserves_model_and_review() {
        let value = serde_json::json!({"id":"s","project_name":"架空","items":[],"revision":1,"created_at":"2026-11-07T00:00:00Z","updated_at":"2026-11-07T00:00:00Z",
          "costing":{"id":"01900000-0000-7000-8000-000000000002","draft":{"currency":"JPY","rule_version":1,"rounding":"half_up_yen","revision":1,"saved_revision":1,"content":{"calculation_id":"01900000-0000-7000-8000-000000000001","nodes":[],"unrelated":[]}},"adopted":null}});
        let view = serde_json::to_value(project_session(value.clone()).unwrap()).unwrap();
        assert_eq!(view["costing"], value["costing"]);
        assert_eq!(view["costing_review"]["can_adopt"], false);
    }

    #[test]
    fn quantity_readout_distinguishes_saved_zero_from_missing_without_changing_snapshot() {
        let value = serde_json::json!({"id":"old","revision":3,"items":[
            {"id":"zero","quantity":0,"unit":"m3","confidence":"confirmed","quantity_confidence":"placeholder"},
            {"id":"missing","note":"L×W=0。対象外というメモだが状態欄は無い"}
        ]});
        let before = value.clone();
        let view = serde_json::to_value(project_session(value.clone()).unwrap()).unwrap();
        assert_eq!(
            view["items"][0]["quantity_evidence"]["value"].as_f64(),
            Some(0.0)
        );
        assert_eq!(
            view["items"][0]["quantity_evidence"]["confidence"],
            "placeholder"
        );
        assert_eq!(
            view["items"][0]["quantity_evidence"]["legacy_confidence"],
            "confirmed"
        );
        assert_eq!(
            view["items"][1]["quantity_evidence"]["value"],
            serde_json::Value::Null
        );
        assert_eq!(
            view["items"][1]["quantity_evidence"]["legacy_confidence"],
            serde_json::Value::Null
        );
        assert_eq!(value, before);
    }

    #[test]
    fn quantity_readout_rejects_malformed_values_and_keeps_saved_precision() {
        for quantity in [
            serde_json::json!("0"),
            serde_json::json!({}),
            serde_json::Value::Null,
        ] {
            assert!(
                project_session(
                    serde_json::json!({"id":"s","items":[{"id":"i","quantity":quantity}]})
                )
                .is_err()
            );
        }
        for quantity in [200.328, 0.0000001] {
            let view=project_session(serde_json::json!({"id":"s","items":[{"id":"i","quantity":quantity,"quantity_evidence":{"value":999}}]})).unwrap();
            assert_eq!(
                view.items[0].quantity_evidence.as_ref().unwrap().value,
                Some(quantity)
            );
        }
    }

    fn tree_bytes(root: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        fn collect(
            root: &Path,
            at: &Path,
            result: &mut std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
        ) {
            for entry in std::fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect(root, &path, result);
                } else {
                    result.insert(
                        path.strip_prefix(root).unwrap().to_owned(),
                        std::fs::read(path).unwrap(),
                    );
                }
            }
        }
        let mut result = std::collections::BTreeMap::new();
        collect(root, root, &mut result);
        result
    }

    #[test]
    fn quantity_calculation_projection_is_same_version_and_read_only() {
        let dir = fixture(false);
        let file = gfp_case_store::store::CaseFile::new(
            dir.path().join("GFP/estimate/sessions.kdl"),
            gfp_case_store::codec::Kind::Sessions,
        )
        .scoped(dir.path());
        let mut value = file.read_value().unwrap().unwrap();
        value["sessions"]["older"]["created_at"] = serde_json::json!("2026-11-07T00:00:00Z");
        value["sessions"]["older"]["documents"] = serde_json::json!([]);
        value["sessions"]["older"]["items"] = serde_json::json!([{"id":"slab","name":"床","category":"躯体","quantity":2,"unit":"m3","unit_price":100,"source":"manual"}]);
        let mut session: gfp_estimate_core::session::EstimateSession =
            serde_json::from_value(value["sessions"]["older"].clone()).unwrap();
        let id = uuid::Uuid::now_v7();
        gfp_estimate_core::session::quantity_calculation::apply(&mut session,"quantity_calculation.save",&serde_json::json!({"id":id,"item_id":"slab","input":{"kind":"excluded","reason":"架空の対象外"}})).unwrap();
        session.revision += 1;
        value["sessions"]["older"] = serde_json::to_value(&session).unwrap();
        file.save(&value).unwrap();
        let before = tree_bytes(dir.path());
        let view = serde_json::to_value(gather(dir.path(), Some("older"))).unwrap();
        assert!(view["error"].is_null(), "{view}");
        assert_eq!(
            view["session"]["quantity_calculations"],
            value["sessions"]["older"]["quantity_calculations"]
        );
        assert_eq!(
            view["session"]["quantity_calculation_reviews"][0]["basis_unconfirmed"],
            true
        );
        assert_eq!(tree_bytes(dir.path()), before);
    }

    #[test]
    fn strategy_native_projection_uses_the_same_saved_session_without_writing() {
        let dir = fixture(false);
        let file = gfp_case_store::store::CaseFile::new(
            dir.path().join("GFP/estimate/sessions.kdl"),
            gfp_case_store::codec::Kind::Sessions,
        )
        .scoped(dir.path());
        let mut value = file.read_value().unwrap().unwrap();
        value["sessions"]["older"]["created_at"] = serde_json::json!("2026-11-06T00:00:00Z");
        value["sessions"]["older"]["items"] = serde_json::json!([]);
        value["sessions"]["older"]["documents"] = serde_json::json!([]);
        let mut session: gfp_estimate_core::session::EstimateSession =
            serde_json::from_value(value["sessions"]["older"].clone()).unwrap();
        gfp_estimate_core::session::strategy::apply(&mut session,"strategy.save",&serde_json::json!({"content":{"summary":"床を先行","work_order":["図面を確認"],"hold_policy":"未回答は保留"}})).unwrap();
        session.revision += 1;
        value["sessions"]["older"] = serde_json::to_value(&session).unwrap();
        file.save(&value).unwrap();
        let before = file.read().unwrap();
        let view = serde_json::to_value(gather(dir.path(), Some("older"))).unwrap();
        assert!(view["error"].is_null(), "{view}");
        assert_eq!(
            view["session"]["strategy"],
            value["sessions"]["older"]["strategy"]
        );
        assert_eq!(
            view["session"]["strategy_review"],
            serde_json::to_value(gfp_estimate_core::session::strategy::inspect(&session)).unwrap()
        );
        assert_eq!(file.read().unwrap(), before);
    }

    #[test]
    fn premise_native_projection_retains_draft_adoption_and_review() {
        let dir = fixture(false);
        let file = gfp_case_store::store::CaseFile::new(
            dir.path().join("GFP/estimate/sessions.kdl"),
            gfp_case_store::codec::Kind::Sessions,
        )
        .scoped(dir.path());
        let mut value = file.read_value().unwrap().unwrap();
        value["sessions"]["older"]["created_at"] = serde_json::json!("2026-11-06T00:00:00Z");
        value["sessions"]["older"]["items"] = serde_json::json!([]);
        value["sessions"]["older"]["documents"] = serde_json::json!([]);
        value["sessions"]["older"]["premises"] = serde_json::json!([{
            "id":"01900000-0000-7000-8000-000000000001", "draft":{
                "title":"土間の対象","statement":"本体","application":"1階","scope":{"kind":"unspecified"},
                "status":"provisional","evidence":"図面","confirmation_ids":[],"sources":[]},
            "adopted":null,"review_item_ids":[]}]);
        file.save(&value).unwrap();
        let before = file.read().unwrap();
        let view = serde_json::to_value(gather(dir.path(), Some("older"))).unwrap();
        assert!(view["error"].is_null(), "{view}");
        assert_eq!(
            view["session"]["premises"],
            value["sessions"]["older"]["premises"]
        );
        assert_eq!(
            view["session"]["premise_reviews"][0]["draft_changed"],
            false
        );
        assert_eq!(file.read().unwrap(), before);
    }

    #[test]
    fn adopted_pdf_bytes_are_fixed_and_reject_wrong_target_missing_and_tampered_files() {
        use crate::estimate_documents::{DocumentRequest, Original, prepare_pdf};
        let dir = document_fixture();
        let root = dir.path();
        let request = DocumentRequest {
            project_id: "p".into(),
            session_id: "s".into(),
            revision: 1,
            document_id: "doc".into(),
            original: Original::Adopted,
            page: 1,
            request_id: "r".into(),
        };
        std::fs::write(root.join("drawing.pdf"), b"%PDF replacement").unwrap();
        let pdf = prepare_pdf(root, &request).unwrap();
        assert_eq!(std::fs::read(pdf.path()).unwrap(), b"%PDF adopted fixture");
        for bad in [
            DocumentRequest {
                project_id: "other".into(),
                ..request.clone()
            },
            DocumentRequest {
                session_id: "other".into(),
                ..request.clone()
            },
            DocumentRequest {
                revision: 2,
                ..request.clone()
            },
            DocumentRequest {
                document_id: "orphan".into(),
                ..request.clone()
            },
            DocumentRequest {
                page: 0,
                ..request.clone()
            },
        ] {
            assert!(prepare_pdf(root, &bad).is_err());
        }
        let other = document_fixture();
        gfp_case_store::store::CaseFile::new(
            other.path().join("GFP/project.kdl"),
            gfp_case_store::codec::Kind::Project,
        )
        .scoped(other.path())
        .save(&serde_json::json!({"id":"other"}))
        .unwrap();
        assert!(prepare_pdf(other.path(), &request).is_err());
        let view = gather(root, Some("s"));
        let sha = view.session.unwrap().documents[0].sha256.clone().unwrap();
        let saved = root.join(format!("GFP/estimate/source-versions/{sha}.pdf"));
        std::fs::write(&saved, b"%PDF tampered").unwrap();
        assert!(prepare_pdf(root, &request).is_err());
        // 既に検証したprivate copyは共有ファイルの変更に影響されない。
        assert_eq!(std::fs::read(pdf.path()).unwrap(), b"%PDF adopted fixture");
        std::fs::remove_file(saved).unwrap();
        assert!(prepare_pdf(root, &request).is_err());
        let current = prepare_pdf(
            root,
            &DocumentRequest {
                original: Original::Current,
                ..request
            },
        )
        .unwrap();
        assert_eq!(std::fs::read(current.path()).unwrap(), b"%PDF replacement");
    }

    #[test]
    fn documents_report_replacement_and_missing_adopted_pdf_without_hiding_the_plan() {
        let dir = document_fixture();
        let root = dir.path();
        let path = root.join("GFP/estimate/sessions.kdl");
        let before = std::fs::read(&path).unwrap();
        std::fs::write(root.join("drawing.pdf"), b"%PDF replacement").unwrap();
        let view = serde_json::to_value(gather(root, Some("s"))).unwrap();
        assert_eq!(view["document_states"][0]["current"], "changed");
        assert_eq!(view["document_states"][0]["adopted"], "available");
        let sha = view["session"]["documents"][0]["sha256"].as_str().unwrap();
        std::fs::remove_file(root.join(format!("GFP/estimate/source-versions/{sha}.pdf"))).unwrap();
        let missing = serde_json::to_value(gather(root, Some("s"))).unwrap();
        assert!(
            missing["error"].is_null(),
            "PDFの欠落を資料ごとに表示する: {missing}"
        );
        assert_eq!(missing["session"]["id"], "s");
        assert!(
            missing["confirmation_error"].is_null(),
            "確認事項の閲覧がPDF実体を再読してはいけない: {missing}"
        );
        assert_eq!(missing["confirmation_state"]["current"]["revision"], 1);
        assert_eq!(missing["document_states"][0]["adopted"], "unavailable");
        assert_eq!(missing["document_states"][1]["adopted"], "available");
        let other = crate::estimate_documents::prepare_pdf(
            root,
            &crate::estimate_documents::DocumentRequest {
                project_id: "p".into(),
                session_id: "s".into(),
                revision: 1,
                document_id: "second".into(),
                original: crate::estimate_documents::Original::Adopted,
                page: 1,
                request_id: "r".into(),
            },
        )
        .unwrap();
        assert_eq!(std::fs::read(other.path()).unwrap(), b"%PDF second fixture");
        assert_eq!(std::fs::read(path).unwrap(), before);
    }

    #[test]
    fn confirmation_answers_are_projected_without_a_write() {
        let dir = fixture(false);
        let file = gfp_case_store::store::CaseFile::new(
            dir.path().join("GFP/estimate/sessions.kdl"),
            gfp_case_store::codec::Kind::Sessions,
        )
        .scoped(dir.path());
        let mut value = file.read_value().unwrap().unwrap();
        value["sessions"]["older"]["confirmations"] = serde_json::json!([{
            "id":"01900000-0000-7000-8000-000000000001", "question":"土間厚さ", "evidence":"S-09",
            "item_ids":["i"], "answer":{"text":"設計者へ確認中", "status":"awaiting_design"}
        }]);
        file.save(&value).unwrap();
        let before = file.read().unwrap();
        let view = serde_json::to_value(gather(dir.path(), Some("older"))).unwrap();
        assert_eq!(
            view["session"]["confirmations"],
            value["sessions"]["older"]["confirmations"]
        );
        assert_eq!(file.read().unwrap(), before);
    }

    #[test]
    fn native_confirmation_uses_the_app_owned_original_copy() {
        use gfp_case_store::{codec::Kind, store::CaseFile};
        use sha2::{Digest, Sha256};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("case");
        let support = dir.path().join("support");
        std::fs::create_dir_all(&root).unwrap();
        let pdf = b"%PDF fixture";
        let sha = format!("{:x}", Sha256::digest(pdf));
        std::fs::create_dir_all(support.join("estimate/docs")).unwrap();
        std::fs::write(support.join(format!("estimate/docs/{sha}.pdf")), pdf).unwrap();
        CaseFile::new(root.join("GFP/project.kdl"), Kind::Project)
            .scoped(&root)
            .save(&serde_json::json!({"id":"p"}))
            .unwrap();
        let path = root.join("GFP/estimate/sessions.kdl");
        CaseFile::new(&path,Kind::Sessions).scoped(&root).save(&serde_json::json!({"version":7,"sessions":{"s":{
            "id":"s","project_name":"旧資料の検証","revision":1,"created_at":"2026-11-05T00:00:00Z","updated_at":"2026-11-05T00:00:00Z","items":[],
            "documents":[{"id":"doc","filename":"図面.pdf","extract":{},"is_primary":true,"uploaded_at":"2026-11-05T00:00:00Z","sha256":sha,"size":pdf.len()}]
        }}})).unwrap();
        let request=serde_json::from_value(serde_json::json!({"target":{"project_id":"p","session_id":"s"},"expected":{"revision":1,"head":null},
            "operation_id":uuid::Uuid::now_v7(),"intent":{"kind":"confirmation.add","reason":"確認","data":{"id":uuid::Uuid::now_v7(),"question":"仕様を確認","evidence":"旧資料","item_ids":[]}}})).unwrap();
        crate::echoes::workspace::with_env_root(&support, || {
            let receipt = record_confirmation(&root, &request).unwrap();
            assert_eq!(receipt.current.revision, 2);
        });
        assert_eq!(
            std::fs::read(root.join(format!("GFP/estimate/source-versions/{sha}.pdf"))).unwrap(),
            pdf
        );
    }
    fn fixture(single_file: bool) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("GFP/estimate/sessions.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let data = serde_json::json!({"version":gfp_estimate_core::storage::SESSIONS_VERSION,"sessions":{
            "older": {"id":"older","project_name":"採用案","revision":3,"updated_at":"2026-01-01T00:00:00Z",
                "items":[{"id":"i","quantity":2.5,"unit_price":100,"base_price":20}]},
            "newer": {"id":"newer","project_name":"比較案","revision":7,"updated_at":"2026-02-01T00:00:00Z"}
        }});
        let file =
            gfp_case_store::store::CaseFile::new(&path, gfp_case_store::codec::Kind::Sessions)
                .scoped(dir.path());
        if single_file {
            std::fs::write(
                file.kdl_path(),
                gfp_case_store::codec::encode(gfp_case_store::codec::Kind::Sessions, &data)
                    .unwrap(),
            )
            .unwrap();
        } else {
            file.save(&data).unwrap();
        }
        dir
    }

    #[test]
    fn adopted_history_is_available_without_changing_current() {
        let dir = fixture(false);
        let root = dir.path();
        let file = gfp_case_store::store::CaseFile::new(
            root.join("GFP/estimate/sessions.kdl"),
            gfp_case_store::codec::Kind::Sessions,
        )
        .scoped(root);
        let mut value = file.read_value().unwrap().unwrap();
        value["sessions"]["older"]["documents"] = serde_json::json!([]);
        let old = value["sessions"]["older"].clone();
        let mut new = old.clone();
        new["revision"] = serde_json::json!(4);
        new["items"][0]["quantity"] = serde_json::json!(200.328);
        let archive =
            gfp_case_store::history::Archive::new(root, &root.join("GFP/estimate")).unwrap();
        gfp_case_store::store::CaseFile::new(
            root.join("GFP/project.kdl"),
            gfp_case_store::codec::Kind::Project,
        )
        .scoped(root)
        .save(&serde_json::json!({"id":"p"}))
        .unwrap();
        let state = archive
            .prepare(
                &gfp_estimate_core::update::Target {
                    project_id: "p".into(),
                    session_id: "older".into(),
                },
                Some(&old),
                Some(&new),
                None,
                |_| anyhow::bail!("no documents"),
            )
            .unwrap();
        value["sessions"]["older"] = new;
        value["history"] = serde_json::json!({"older":state});
        file.save(&value).unwrap();
        let before = tree_bytes(root);
        let view = serde_json::to_value(gather(root, Some("older"))).unwrap();
        assert_eq!(view["versions"][0]["revision"], 4);
        assert_eq!(view["versions"][1]["revision"], 3);
        let past = gather_version(root, Some("older"), Some(3), Some(4));
        let past_session = past.session.unwrap();
        assert_eq!(past_session.revision, 3);
        assert_eq!(
            past_session.items[0]
                .quantity_evidence
                .as_ref()
                .unwrap()
                .value,
            Some(2.5)
        );
        assert_eq!(
            view["session"]["items"][0]["quantity_evidence"]["value"].as_f64(),
            Some(200.328)
        );
        assert_eq!(past.comparison.unwrap().revision, 4);
        assert!(past.historical);
        assert!(
            gather_version(root, Some("older"), Some(999), None)
                .error
                .is_some()
        );
        assert_eq!(tree_bytes(root), before);
    }

    #[test]
    fn explicit_id_selects_older_plan_without_rewriting_single_or_split_kdl() {
        for single_file in [false, true] {
            let dir = fixture(single_file);
            let file = gfp_case_store::store::CaseFile::new(
                dir.path().join("GFP/estimate/sessions.json"),
                gfp_case_store::codec::Kind::Sessions,
            )
            .scoped(dir.path());
            let before = file.read().unwrap();
            let view = gather(dir.path(), Some("older"));
            let session = view.session.unwrap();
            assert_eq!(session.id, "older");
            assert_eq!(session.items[0].amount, 270);
            assert_eq!(view.sessions.len(), 2);
            assert!(view.error.is_none());
            assert_eq!(file.read().unwrap(), before);
        }
    }

    #[test]
    fn no_selection_and_missing_selection_never_fall_back_to_newest() {
        let dir = fixture(false);
        let view = gather(dir.path(), None);
        assert!(view.session.is_none());
        assert_eq!(view.sessions.len(), 2);
        assert!(view.error.is_none());
        let missing = gather(dir.path(), Some("deleted"));
        assert!(missing.session.is_none());
        assert!(missing.error.is_some());
    }

    #[test]
    fn malformed_history_index_is_not_displayed_as_unarchived() {
        let dir = fixture(false);
        let file = gfp_case_store::store::CaseFile::new(
            dir.path().join("GFP/estimate/sessions.kdl"),
            gfp_case_store::codec::Kind::Sessions,
        )
        .scoped(dir.path());
        let mut value = file.read_value().unwrap().unwrap();
        value["history"] = serde_json::json!([]);
        file.save(&value).unwrap();
        assert!(
            gather(dir.path(), Some("older")).error.is_some(),
            "履歴索引の破損を履歴なしへ倒さない"
        );
    }

    #[test]
    fn missing_store_and_unreadable_store_are_distinct() {
        let dir = tempfile::tempdir().unwrap();
        let empty = gather(dir.path(), None);
        assert!(empty.sessions.is_empty() && empty.error.is_none());
        let path = dir.path().join("GFP/estimate/sessions.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, r#"{"version":999,"sessions":{}}"#).unwrap();
        assert!(gather(dir.path(), None).error.is_some());
    }
}
