//! 採用済みの索引からだけ辿る、変更不可の積算履歴・採用原本。
use crate::{
    boundary,
    codec::{self, Kind},
    store::CaseFile,
};
use anyhow::{Context, Result, bail, ensure};
use gfp_estimate_core::update::{
    self, CurrentVersion, Decision, ExclusiveLockWitness, HistoryEntry, Intent,
    LockedCurrentVersion, Target, UpdateRequest, Version,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const MAX_PDF: u64 = 256 * 1024 * 1024;
const MAX_KDL: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentRef {
    pub sha256: String,
    pub size: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordRef {
    pub id: Uuid,
    pub content: ContentRef,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub current: ContentRef,
    #[serde(deserialize_with = "Option::<RecordRef>::deserialize")]
    pub head: Option<RecordRef>,
    pub deleted: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentVersion {
    pub document_id: String,
    pub content: ContentRef,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub format_version: u32,
    pub target: Target,
    pub session: Value,
    pub documents: Vec<DocumentVersion>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub entry: HistoryEntry,
    #[serde(deserialize_with = "Option::<RecordRef>::deserialize")]
    pub previous: Option<RecordRef>,
    pub before: ContentRef,
    pub after: ContentRef,
}
#[derive(Debug, Clone, Serialize)]
pub struct SavedVersion {
    pub content: ContentRef,
    pub snapshot: Snapshot,
}

pub struct Archive {
    root: PathBuf,
    dir: PathBuf,
}
fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn revision(session: &Value) -> Result<u64> {
    session["revision"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| anyhow::anyhow!("積算の版番号が不正です"))
}

fn extract_locked_session<'a>(
    snapshot: Option<&'a Value>,
    session_id: &str,
) -> Result<(Option<&'a Value>, Option<State>)> {
    let Some(snap) = snapshot else {
        return Ok((None, None));
    };
    let sessions = if snap.get("version").is_some() {
        snap.get("sessions")
            .and_then(Value::as_object)
            .ok_or_else(|| anyhow::anyhow!("sessionsの形が不正です"))?
    } else {
        snap.as_object()
            .ok_or_else(|| anyhow::anyhow!("sessionsの形が不正です"))?
    };
    let old = sessions.get(session_id);
    let prior = match snap.get("history").and_then(|h| h.get(session_id)) {
        None | Some(Value::Null) => None,
        Some(raw) => Some(serde_json::from_value(raw.clone())?),
    };
    Ok((old, prior))
}

impl Archive {
    pub fn new(root: &Path, estimate_dir: &Path) -> Result<Self> {
        let dir = boundary::relative(root, estimate_dir)?.to_path_buf();
        ensure!(dir.starts_with("GFP"), "履歴は案件のGFP配下に保存します");
        Ok(Self {
            root: root.into(),
            dir,
        })
    }

    fn verify_locked_case(&self, locked: &crate::store::LockedCase<'_>) -> Result<()> {
        let canonical_root = self
            .root
            .canonicalize()
            .context("案件境界ルートを正規化できません")?;
        let expected_sessions_kdl = canonical_root.join(&self.dir).join("sessions.kdl");
        ensure!(
            locked.kind() == Kind::Sessions
                && locked.uses_default_lock_dir()
                && locked.witness().case_root() == canonical_root
                && locked.canonical_kdl_path() == expected_sessions_kdl,
            "対象案件の積算正本排他証跡が必要です"
        );
        Ok(())
    }
    pub fn project_id(&self) -> Result<String> {
        let value = CaseFile::new(self.root.join("GFP/project.kdl"), Kind::Project)
            .scoped(&self.root)
            .read_value()?
            .ok_or_else(|| anyhow::anyhow!("案件のproject.kdlがありません"))?;
        Ok(value["id"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("案件IDがありません"))?
            .into())
    }
    fn path(&self, kind: Kind, reference: &ContentRef) -> Result<PathBuf> {
        ensure!(valid_hash(&reference.sha256), "内容参照のhashが不正です");
        Ok(self.dir.join(match kind {
            Kind::EstimateSnapshot => format!("history/snapshots/{}.kdl", reference.sha256),
            _ => bail!("未対応の内容参照"),
        }))
    }
    fn read_bytes(&self, path: &Path, reference: &ContentRef, maximum: u64) -> Result<Vec<u8>> {
        ensure!(
            valid_hash(&reference.sha256) && reference.size <= maximum,
            "内容参照が不正または上限超過です"
        );
        let mut bytes = Vec::new();
        boundary::open_read(&self.root, path)?
            .take(reference.size + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 == reference.size && digest(&bytes) == reference.sha256,
            "履歴の内容hash/sizeが一致しません: {}",
            path.display()
        );
        Ok(bytes)
    }
    fn publish(
        &self,
        path: &Path,
        mut input: impl Read,
        expected: Option<&ContentRef>,
        maximum: u64,
    ) -> Result<ContentRef> {
        let temp = path.with_extension(format!("tmp-{}", Uuid::now_v7()));
        let mut file = boundary::create_new(&self.root, &temp)?;
        let result = (|| {
            let mut hash = Sha256::new();
            let mut size = 0;
            let mut buf = [0; 65536];
            loop {
                let n = input.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                ensure!(size <= maximum, "履歴ファイルが保存上限を超えています");
                hash.update(&buf[..n]);
                file.write_all(&buf[..n])?;
            }
            let reference = ContentRef {
                sha256: hex::encode(hash.finalize()),
                size,
            };
            if let Some(expected) = expected {
                ensure!(&reference == expected, "採用PDFのhash/sizeが一致しません");
            }
            file.sync_all()?;
            match boundary::rename_new(&self.root, &temp, path) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    self.verify_file(path, &reference, maximum)?;
                    boundary::remove_file(&self.root, &temp)?;
                }
                Err(error) => return Err(error.into()),
            }
            Ok(reference)
        })();
        if result.is_err() {
            let _ = boundary::remove_file(&self.root, &temp);
        }
        result
    }
    fn verify_file(&self, path: &Path, reference: &ContentRef, maximum: u64) -> Result<()> {
        ensure!(
            valid_hash(&reference.sha256) && reference.size <= maximum,
            "内容参照が不正です"
        );
        let mut file = boundary::open_read(&self.root, path)?.take(reference.size + 1);
        let mut hasher = Sha256::new();
        let mut size = 0;
        let mut buf = [0; 65536];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            size += n as u64;
        }
        ensure!(
            size == reference.size && hex::encode(hasher.finalize()) == reference.sha256,
            "保管ファイルのhash/sizeが一致しません"
        );
        Ok(())
    }
    fn pdf_path(&self, content: &ContentRef) -> Result<PathBuf> {
        ensure!(valid_hash(&content.sha256), "PDFのhashが不正です");
        Ok(self
            .dir
            .join(format!("source-versions/{}.pdf", content.sha256)))
    }
    /// 原本の取得は呼出元が所有する。再利用する場合も保管済みbytesを照合する。
    fn pdf(
        &self,
        doc: &Value,
        open: &mut impl FnMut(&Value) -> Result<File>,
    ) -> Result<DocumentVersion> {
        let reference = ContentRef {
            sha256: doc["sha256"]
                .as_str()
                .ok_or_else(|| {
                    anyhow::anyhow!("採用資料のhashがありません。資料を再登録してください")
                })?
                .into(),
            size: doc["size"]
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("採用資料のsizeがありません"))?,
        };
        let path = self.pdf_path(&reference)?;
        match boundary::entry_kind(&self.root, &path)? {
            boundary::EntryKind::Missing => {
                self.publish(&path, open(doc)?, Some(&reference), MAX_PDF)?;
            }
            _ => self.verify_file(&path, &reference, MAX_PDF)?,
        }
        Ok(DocumentVersion {
            document_id: doc["id"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("資料IDがありません"))?
                .into(),
            content: reference,
        })
    }
    fn save_snapshot(
        &self,
        target: &Target,
        session: &Value,
        open: &mut impl FnMut(&Value) -> Result<File>,
    ) -> Result<ContentRef> {
        let mut documents = Vec::new();
        for doc in session["documents"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("資料一覧がありません"))?
        {
            documents.push(self.pdf(doc, open)?);
        }
        let snapshot = Snapshot {
            format_version: 1,
            target: target.clone(),
            session: session.clone(),
            documents,
        };
        self.validate_snapshot(&snapshot, target, true)?;
        let raw = codec::encode(Kind::EstimateSnapshot, &serde_json::to_value(snapshot)?)?;
        let reference = ContentRef {
            sha256: digest(raw.as_bytes()),
            size: raw.len() as u64,
        };
        self.publish(
            &self.path(Kind::EstimateSnapshot, &reference)?,
            raw.as_bytes(),
            Some(&reference),
            MAX_KDL,
        )?;
        Ok(reference)
    }
    fn validate_snapshot(
        &self,
        snapshot: &Snapshot,
        target: &Target,
        verify_pdf: bool,
    ) -> Result<()> {
        ensure!(
            snapshot.format_version == 1
                && &snapshot.target == target
                && snapshot.session["id"] == target.session_id,
            "保存版の対象・形式が一致しません"
        );
        revision(&snapshot.session)?;
        let docs = snapshot.session["documents"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("保存版の資料が不正です"))?;
        ensure!(
            docs.len() == snapshot.documents.len(),
            "採用資料の対応が一致しません"
        );
        let mut ids = HashSet::new();
        for (doc, archived) in docs.iter().zip(&snapshot.documents) {
            ensure!(
                ids.insert(&archived.document_id)
                    && doc["id"] == archived.document_id
                    && doc["sha256"] == archived.content.sha256
                    && doc["size"].as_u64() == Some(archived.content.size),
                "採用資料ID・hash・sizeが一致しません"
            );
            let path = self.pdf_path(&archived.content)?;
            ensure!(
                archived.content.size <= MAX_PDF,
                "採用PDFが保存上限を超えています"
            );
            if verify_pdf {
                self.verify_file(&path, &archived.content, MAX_PDF)?;
            }
        }
        Ok(())
    }
    pub fn snapshot(&self, reference: &ContentRef, target: &Target) -> Result<Snapshot> {
        self.read_snapshot(reference, target, true)
    }
    fn read_snapshot(
        &self,
        reference: &ContentRef,
        target: &Target,
        verify_pdf: bool,
    ) -> Result<Snapshot> {
        let bytes = self.read_bytes(
            &self.path(Kind::EstimateSnapshot, reference)?,
            reference,
            MAX_KDL,
        )?;
        let snapshot: Snapshot = serde_json::from_value(codec::decode(
            Kind::EstimateSnapshot,
            std::str::from_utf8(&bytes)?,
        )?)?;
        self.validate_snapshot(&snapshot, target, verify_pdf)?;
        Ok(snapshot)
    }
    fn record(&self, reference: &RecordRef) -> Result<Record> {
        ensure!(!reference.id.is_nil(), "履歴IDが不正です");
        let path = self
            .dir
            .join(format!("history/entries/{}.kdl", reference.id));
        let bytes = self.read_bytes(&path, &reference.content, MAX_KDL)?;
        Ok(serde_json::from_value(codec::decode(
            Kind::EstimateHistory,
            std::str::from_utf8(&bytes)?,
        )?)?)
    }
    /// 索引に採用された鎖だけを返す。孤立候補を一覧へ混ぜない。
    pub fn versions(&self, state: &State, target: &Target) -> Result<Vec<SavedVersion>> {
        self.read_versions(state, target, true)
    }
    /// 閲覧専用。鎖・保存版・資料参照は検証するが、PDF実体の存在/内容は未検証。
    /// 更新の判断には使わず、描画時は対象PDFのbytesを別途検証すること。
    pub fn versions_metadata(&self, state: &State, target: &Target) -> Result<Vec<SavedVersion>> {
        self.read_versions(state, target, false)
    }
    fn read_versions(
        &self,
        state: &State,
        target: &Target,
        verify_pdf: bool,
    ) -> Result<Vec<SavedVersion>> {
        let mut versions = vec![SavedVersion {
            content: state.current.clone(),
            snapshot: self.read_snapshot(&state.current, target, verify_pdf)?,
        }];
        let current = Version {
            revision: revision(&versions[0].snapshot.session)?,
            head: state.head.as_ref().map(|r| r.id),
        };
        let mut cursor = state.head.clone();
        let mut entries = HashMap::new();
        while let Some(reference) = cursor {
            ensure!(
                entries.len() < 10000 && !entries.contains_key(&reference.id),
                "履歴鎖が循環または上限超過です"
            );
            let record = self.record(&reference)?;
            ensure!(
                record.entry.id == reference.id
                    && record.after == versions.last().unwrap().content
                    && record.previous.as_ref().map(|r| r.id) == record.entry.request.expected.head,
                "履歴と保存版の接続が一致しません"
            );
            let before = self.read_snapshot(&record.before, target, verify_pdf)?;
            ensure!(
                revision(&before.session)? == record.entry.request.expected.revision
                    && revision(&versions.last().unwrap().snapshot.session)?
                        == record.entry.result.revision,
                "履歴と保存版の版が一致しません"
            );
            versions.push(SavedVersion {
                content: record.before.clone(),
                snapshot: before,
            });
            cursor = record.previous;
            entries.insert(record.entry.id, record.entry);
        }
        update::verify_history_chain(
            &CurrentVersion {
                target: target.clone(),
                version: current,
            },
            &entries,
        )?;
        Ok(versions)
    }
    /// 新しい履歴が旧head/currentまで接続していることを確認する。
    /// versions_metadataで新鎖の整合性を検査した後、旧鎖への差し替え・切断を拒否する。
    pub(crate) fn preserves_history(&self, previous: &State, next: &State) -> Result<()> {
        let mut cursor = next.head.clone();
        let mut content = next.current.clone();
        let mut seen = HashSet::new();
        while cursor != previous.head {
            let reference =
                cursor.ok_or_else(|| anyhow::anyhow!("保存済みの履歴鎖が切断されています"))?;
            ensure!(
                seen.len() < 10000 && seen.insert(reference.id),
                "履歴鎖が循環または上限超過です"
            );
            let record = self.record(&reference)?;
            ensure!(record.after == content, "履歴の接続が一致しません");
            content = record.before;
            cursor = record.previous;
        }
        ensure!(
            content == previous.current,
            "保存済みの履歴を差し替えることはできません"
        );
        Ok(())
    }

    /// currentの採用は呼出元の索引transactionで行う。`old` と `prior` は排他ロック下で読み直した `locked` から直接導出し、外部からの古い写し注入を拒否する。
    pub fn prepare(
        &self,
        locked: &crate::store::LockedCase<'_>,
        target: &Target,
        new: Option<&Value>,
        open: impl FnMut(&Value) -> Result<File>,
    ) -> Result<State> {
        self.prepare_with_request(locked, target, new, None, open)
    }

    /// 現在値と採用済み鎖を排他再読取スナップショットから検証して、呼出元の操作ID・期待版を照合する。
    pub(crate) fn decide(
        &self,
        locked: &crate::store::LockedCase<'_>,
        request: &UpdateRequest,
    ) -> Result<Decision> {
        self.verify_locked_case(locked)?;
        let (old, prior) = extract_locked_session(locked.current(), &request.target.session_id)?;
        let old = old.ok_or_else(|| anyhow::anyhow!("対象の積算案がありません"))?;
        if let Some(prior) = prior.as_ref() {
            ensure!(!prior.deleted, "削除済みの案は更新できません");
            let versions = self.versions(prior, &request.target)?;
            ensure!(
                versions[0].snapshot.session == *old,
                "現在の積算と履歴の保存版が一致しません"
            );
        }
        let mut entries = HashMap::new();
        let mut cursor = prior.as_ref().and_then(|p| p.head.clone());
        while let Some(reference) = cursor {
            let record = self.record(&reference)?;
            cursor = record.previous;
            entries.insert(record.entry.id, record.entry);
        }
        let locked_current =
            LockedCurrentVersion::from_locked_snapshot(locked.witness(), request.target.clone())?
                .ok_or_else(|| anyhow::anyhow!("対象の積算案がありません"))?;
        Ok(update::plan_update(
            &locked_current,
            &entries,
            request,
            Uuid::now_v7(),
        )?)
    }

    pub(crate) fn prepare_with_request(
        &self,
        locked: &crate::store::LockedCase<'_>,
        target: &Target,
        new: Option<&Value>,
        request: Option<&UpdateRequest>,
        open: impl FnMut(&Value) -> Result<File>,
    ) -> Result<State> {
        self.verify_locked_case(locked)?;
        self.prepare_from_witness(locked.witness(), target, new, request, open)
    }

    fn prepare_from_witness(
        &self,
        witness: ExclusiveLockWitness<'_>,
        target: &Target,
        new: Option<&Value>,
        request: Option<&UpdateRequest>,
        mut open: impl FnMut(&Value) -> Result<File>,
    ) -> Result<State> {
        let (old, prior) = extract_locked_session(witness.snapshot(), &target.session_id)?;
        let before = if let Some(prior) = prior.as_ref() {
            ensure!(!prior.deleted, "削除済み案のIDは再使用できません");
            let versions = self.versions(prior, target)?;
            ensure!(
                old == Some(&versions[0].snapshot.session),
                "現在の積算と履歴の保存版が一致しません"
            );
            Some(prior.current.clone())
        } else {
            old.map(|s| self.save_snapshot(target, s, &mut open))
                .transpose()?
        };
        let Some(new) = new else {
            return Ok(State {
                current: before.ok_or_else(|| anyhow::anyhow!("削除対象の保存版がありません"))?,
                head: prior.and_then(|p| p.head),
                deleted: true,
            });
        };
        let after = self.save_snapshot(target, new, &mut open)?;
        if old.is_none() {
            return Ok(State {
                current: after,
                head: None,
                deleted: false,
            });
        };
        let locked_current = LockedCurrentVersion::from_locked_snapshot(witness, target.clone())?
            .ok_or_else(|| anyhow::anyhow!("更新対象の現在版がありません"))?;
        let current = locked_current.get().version.clone();
        ensure!(
            current.revision.checked_add(1) == Some(revision(new)?),
            "履歴の更新版は1つずつ進めます"
        );
        let mut entries = HashMap::new();
        let mut cursor = prior.as_ref().and_then(|p| p.head.clone());
        while let Some(reference) = cursor {
            let record = self.record(&reference)?;
            cursor = record.previous;
            entries.insert(record.entry.id, record.entry);
        }
        let generated_request = UpdateRequest {
            target: target.clone(),
            expected: current,
            operation_id: Uuid::now_v7(),
            intent: Intent {
                kind: "session.update".into(),
                reason: "積算案の保存".into(),
                data: json!({"before":before,"after":after}),
            },
        };
        let request = request.unwrap_or(&generated_request);
        let Decision::Prepare(entry) =
            update::plan_update(&locked_current, &entries, request, Uuid::now_v7())?
        else {
            bail!("新規更新の判定が不正です")
        };
        let record = Record {
            entry,
            previous: prior.and_then(|p| p.head),
            before: before.unwrap(),
            after: after.clone(),
        };
        let raw = codec::encode(Kind::EstimateHistory, &serde_json::to_value(&record)?)?;
        let path = self
            .dir
            .join(format!("history/entries/{}.kdl", record.entry.id));
        let content = self.publish(&path, raw.as_bytes(), None, MAX_KDL)?;
        Ok(State {
            current: after,
            head: Some(RecordRef {
                id: record.entry.id,
                content,
            }),
            deleted: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sessions_file(root: &Path) -> CaseFile {
        CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions).scoped(root)
    }
    fn write_sessions_index(root: &Path, old: Option<&Value>, prior: Option<&State>) {
        let file = sessions_file(root);
        std::fs::create_dir_all(root.join("GFP/estimate")).unwrap();
        match (old, prior) {
            (None, None) => {
                let _ = std::fs::remove_file(file.kdl_path());
            }
            _ => {
                let mut sessions = serde_json::Map::new();
                if let Some(old) = old {
                    sessions.insert("s".into(), old.clone());
                }
                let mut doc = json!({
                    "version": codec::SESSIONS_VERSION,
                    "sessions": sessions,
                });
                if let Some(prior) = prior {
                    doc["history"] = json!({ "s": prior });
                }
                let encoded = codec::encode(Kind::Sessions, &doc).unwrap();
                std::fs::write(file.kdl_path(), encoded).unwrap();
            }
        }
    }
    fn unit_prepare(
        archive: &Archive,
        target: &Target,
        old: Option<&Value>,
        new: Option<&Value>,
        prior: Option<&State>,
        open: impl FnMut(&Value) -> Result<File>,
    ) -> Result<State> {
        write_sessions_index(&archive.root, old, prior);
        sessions_file(&archive.root).transaction_locked_optional(|locked| {
            Ok((None, archive.prepare(locked, target, new, open)?))
        })
    }
    fn session(revision: u64) -> Value {
        json!({"id":"s", "revision":revision, "documents":[], "items":[]})
    }
    fn target() -> Target {
        Target {
            project_id: "p".into(),
            session_id: "s".into(),
        }
    }
    fn no_pdf(_: &Value) -> Result<File> {
        bail!("資料なし")
    }
    #[test]
    fn metadata_keeps_adopted_chain_but_missing_pdf_still_blocks_strict_reads_and_updates() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::new(dir.path(), &dir.path().join("GFP/estimate")).unwrap();
        let bytes = b"%PDF saved";
        let input = dir.path().join("source.pdf");
        std::fs::write(&input, bytes).unwrap();
        let mut old = session(1);
        old["documents"] = json!([{"id":"doc","sha256":digest(bytes),"size":bytes.len()}]);
        let mut next = old.clone();
        next["revision"] = json!(2);
        let state = unit_prepare(&archive, &target(), Some(&old), Some(&next), None, |_| {
            Ok(File::open(&input)?)
        })
        .unwrap();
        let orphan = unit_prepare(
            &archive,
            &target(),
            Some(&next),
            Some(&{
                let mut v = next.clone();
                v["revision"] = json!(3);
                v
            }),
            Some(&state),
            no_pdf,
        )
        .unwrap();
        std::fs::remove_file(dir.path().join(format!(
            "GFP/estimate/source-versions/{}.pdf",
            digest(bytes)
        )))
        .unwrap();
        let versions = archive
            .versions_metadata(&state, &target())
            .expect("PDF欠落を一覧全体の失敗にしない");
        assert_eq!(
            versions
                .iter()
                .map(|v| revision(&v.snapshot.session).unwrap())
                .collect::<Vec<_>>(),
            [2, 1]
        );
        assert_ne!(versions[0].content, orphan.current);
        assert!(archive.versions(&state, &target()).is_err());
        assert!(archive.snapshot(&state.current, &target()).is_err());
        let mut update = next.clone();
        update["revision"] = json!(3);
        assert!(
            unit_prepare(
                &archive,
                &target(),
                Some(&next),
                Some(&update),
                Some(&state),
                |_| Ok(File::open(&input)?)
            )
            .is_err()
        );
        let mut wrong = target();
        wrong.project_id = "other".into();
        assert!(archive.versions_metadata(&state, &wrong).is_err());
        std::fs::write(
            dir.path().join(format!(
                "GFP/estimate/history/entries/{}.kdl",
                state.head.as_ref().unwrap().id
            )),
            b"corrupt",
        )
        .unwrap();
        assert!(archive.versions_metadata(&state, &target()).is_err());
    }

    #[test]
    fn metadata_still_validates_pdf_reference_format_size_and_document_correspondence() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::new(dir.path(), &dir.path().join("GFP/estimate")).unwrap();
        let content = ContentRef {
            sha256: "a".repeat(64),
            size: 4,
        };
        let mut snapshot = Snapshot {
            format_version: 1,
            target: target(),
            session: session(1),
            documents: vec![DocumentVersion {
                document_id: "doc".into(),
                content,
            }],
        };
        snapshot.session["documents"] = json!([{"id":"doc","sha256":"a".repeat(64),"size":4}]);
        assert!(
            archive
                .validate_snapshot(&snapshot, &target(), false)
                .is_ok()
        );
        for (sha, size) in [
            ("../escape".to_string(), 4),
            ("g".repeat(64), 4),
            ("a".repeat(64), MAX_PDF + 1),
        ] {
            let mut invalid = snapshot.clone();
            invalid.documents[0].content = ContentRef {
                sha256: sha.clone(),
                size,
            };
            invalid.session["documents"][0]["sha256"] = json!(sha);
            invalid.session["documents"][0]["size"] = json!(size);
            assert!(
                archive
                    .validate_snapshot(&invalid, &target(), false)
                    .is_err()
            );
        }
        snapshot.session["documents"][0]["id"] = json!("other");
        assert!(
            archive
                .validate_snapshot(&snapshot, &target(), false)
                .is_err()
        );
    }

    #[test]
    fn chain_uses_adopted_pointer_and_preserves_baseline_and_logical_documents() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::new(dir.path(), &dir.path().join("GFP/estimate")).unwrap();
        let baseline = session(244);
        let updated = session(245);
        let adopted = unit_prepare(
            &archive,
            &target(),
            Some(&baseline),
            Some(&updated),
            None,
            no_pdf,
        )
        .unwrap();
        let _orphan = unit_prepare(
            &archive,
            &target(),
            Some(&updated),
            Some(&session(246)),
            Some(&adopted),
            no_pdf,
        )
        .unwrap();
        let versions = archive.versions(&adopted, &target()).unwrap();
        assert_eq!(
            versions
                .iter()
                .map(|v| v.snapshot.session["revision"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [245, 244]
        );
        let mut wrong = target();
        wrong.project_id = "other".into();
        assert!(archive.versions(&adopted, &wrong).is_err());
        let mut drift = updated.clone();
        drift["items"] = json!([{"id":"changed"}]);
        assert!(
            unit_prepare(
                &archive,
                &target(),
                Some(&drift),
                Some(&session(246)),
                Some(&adopted),
                no_pdf
            )
            .is_err()
        );
        let record_path = dir.path().join(format!(
            "GFP/estimate/history/entries/{}.kdl",
            adopted.head.as_ref().unwrap().id
        ));
        std::fs::write(record_path, b"corrupt").unwrap();
        assert!(archive.versions(&adopted, &target()).is_err());
    }
    #[test]
    fn shared_pdf_bytes_keep_distinct_ids_and_old_content_survives_source_change() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::new(dir.path(), &dir.path().join("GFP/estimate")).unwrap();
        let input = dir.path().join("source.pdf");
        let bytes = b"%PDF saved";
        std::fs::write(&input, bytes).unwrap();
        let mut value = session(1);
        value["snapshot_id"] = json!("receipt-1");
        value["documents"] = json!([
            {"id":"a", "sha256":digest(bytes), "size":bytes.len(), "source_path":"a.pdf"},
            {"id":"b", "sha256":digest(bytes), "size":bytes.len(), "source_path":"b.pdf"}
        ]);
        let mut opens = 0;
        let saved = unit_prepare(&archive, &target(), None, Some(&value), None, |_| {
            opens += 1;
            Ok(File::open(&input)?)
        })
        .unwrap();
        assert_eq!(opens, 1);
        std::fs::write(&input, b"revised").unwrap();
        let mut next = value.clone();
        next["revision"] = json!(2);
        let updated = unit_prepare(
            &archive,
            &target(),
            Some(&value),
            Some(&next),
            Some(&saved),
            no_pdf,
        )
        .unwrap();
        let versions = archive.versions(&updated, &target()).unwrap();
        assert_eq!(versions[1].snapshot.documents.len(), 2);
        assert_eq!(versions[1].snapshot.session["snapshot_id"], "receipt-1");
        let blob = dir.path().join(format!(
            "GFP/estimate/source-versions/{}.pdf",
            digest(bytes)
        ));
        std::fs::write(blob, b"corrupt").unwrap();
        assert!(archive.versions(&updated, &target()).is_err());
    }
    #[test]
    fn deletion_retains_chain_and_missing_baseline_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::new(dir.path(), &dir.path().join("GFP/estimate")).unwrap();
        let state = unit_prepare(
            &archive,
            &target(),
            Some(&session(1)),
            Some(&session(2)),
            None,
            no_pdf,
        )
        .unwrap();
        let deleted = unit_prepare(
            &archive,
            &target(),
            Some(&session(2)),
            None,
            Some(&state),
            no_pdf,
        )
        .unwrap();
        assert!(deleted.deleted);
        assert_eq!(archive.versions(&deleted, &target()).unwrap().len(), 2);
        assert!(
            unit_prepare(
                &archive,
                &target(),
                None,
                Some(&session(1)),
                Some(&deleted),
                no_pdf
            )
            .is_err()
        );
        let record = archive.record(state.head.as_ref().unwrap()).unwrap();
        std::fs::remove_file(
            dir.path().join(
                archive
                    .path(Kind::EstimateSnapshot, &record.before)
                    .unwrap(),
            ),
        )
        .unwrap();
        assert!(archive.versions(&state, &target()).is_err());
    }
    #[test]
    fn missing_previous_reference_is_not_treated_as_an_explicit_first_record() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::new(dir.path(), &dir.path().join("GFP/estimate")).unwrap();
        let state = unit_prepare(
            &archive,
            &target(),
            Some(&session(1)),
            Some(&session(2)),
            None,
            no_pdf,
        )
        .unwrap();
        let record = archive.record(state.head.as_ref().unwrap()).unwrap();
        let mut raw = serde_json::to_value(record).unwrap();
        raw.as_object_mut().unwrap().remove("previous");
        assert!(
            serde_json::from_value::<Record>(raw).is_err(),
            "前版参照の欠落は初回の明示nullと区別する"
        );
    }

    #[test]
    fn missing_head_is_not_treated_as_an_explicit_baseline() {
        let raw = json!({"current":{"sha256":"a".repeat(64),"size":10},"deleted":false});
        assert!(
            serde_json::from_value::<State>(raw.clone()).is_err(),
            "headの欠落はbaselineの明示nullと区別する"
        );
        let mut baseline = raw;
        baseline["head"] = Value::Null;
        assert!(serde_json::from_value::<State>(baseline).is_ok());
    }

    #[test]
    fn failure_after_preparing_candidates_does_not_publish_current_state() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let archive = Archive::new(root, &root.join("GFP/estimate")).unwrap();
        let file =
            CaseFile::new(root.join("GFP/estimate/sessions.kdl"), Kind::Sessions).scoped(root);
        let state = file
            .transaction_locked(|locked| {
                let st = archive.prepare(locked, &target(), Some(&session(1)), no_pdf)?;
                Ok((
                    json!({"version":codec::SESSIONS_VERSION,"sessions":{"s":session(1)},"history":{"s":st.clone()}}),
                    st,
                ))
            })
            .unwrap();
        let original = file.read_value().unwrap();
        let result: Result<()> = file.transaction_locked(|locked| {
            assert_eq!(locked.cloned_current(), original);
            archive.prepare(locked, &target(), Some(&session(2)), no_pdf)?;
            bail!("索引公開前に中断");
        });
        assert!(result.is_err());
        assert_eq!(file.read_value().unwrap(), original);
        assert_eq!(archive.versions(&state, &target()).unwrap().len(), 1);
        assert_eq!(
            std::fs::read_dir(root.join("GFP/estimate/history/entries"))
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn prepare_rejects_locked_case_from_foreign_case_or_non_sessions_file() {
        let case_a = tempfile::tempdir().unwrap();
        let case_b = tempfile::tempdir().unwrap();
        let archive_a = Archive::new(case_a.path(), &case_a.path().join("GFP/estimate")).unwrap();

        let foreign_sessions = CaseFile::new(
            case_b.path().join("GFP/estimate/sessions.kdl"),
            Kind::Sessions,
        )
        .scoped(case_b.path());
        std::fs::create_dir_all(case_b.path().join("GFP/estimate")).unwrap();
        let err = foreign_sessions
            .transaction_locked(|locked| {
                archive_a.prepare(locked, &target(), Some(&session(1)), no_pdf)?;
                Ok((json!({"version":codec::SESSIONS_VERSION,"sessions":{}}), ()))
            })
            .unwrap_err();
        assert!(err.to_string().contains("対象案件の積算正本排他証跡"));

        std::fs::create_dir_all(case_a.path().join("GFP/estimate")).unwrap();
        let project_file = CaseFile::new(case_a.path().join("GFP/project.kdl"), Kind::Project)
            .scoped(case_a.path());
        let err = project_file
            .transaction_locked(|locked| {
                archive_a.prepare(locked, &target(), Some(&session(1)), no_pdf)?;
                Ok((json!({"id":"p"}), ()))
            })
            .unwrap_err();
        assert!(err.to_string().contains("対象案件の積算正本排他証跡"));

        let other_sessions =
            CaseFile::new(case_a.path().join("GFP/estimate/other.kdl"), Kind::Sessions)
                .scoped(case_a.path());
        let err = other_sessions
            .transaction_locked(|locked| {
                archive_a.prepare(locked, &target(), Some(&session(1)), no_pdf)?;
                Ok((json!({"version":codec::SESSIONS_VERSION,"sessions":{}}), ()))
            })
            .unwrap_err();
        assert!(err.to_string().contains("対象案件の積算正本排他証跡"));

        let custom_locks = CaseFile::new(
            case_a.path().join("GFP/estimate/sessions.kdl"),
            Kind::Sessions,
        )
        .scoped(case_a.path())
        .with_locks(case_a.path().join("custom-locks"));
        let err = custom_locks
            .transaction_locked(|locked| {
                archive_a.prepare(locked, &target(), Some(&session(1)), no_pdf)?;
                Ok((json!({"version":codec::SESSIONS_VERSION,"sessions":{}}), ()))
            })
            .unwrap_err();
        assert!(err.to_string().contains("対象案件の積算正本排他証跡"));
    }

    #[cfg(unix)]
    #[test]
    fn archive_does_not_follow_a_symlink_outside_the_case() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("GFP/estimate")).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("GFP/estimate/history"))
            .unwrap();
        let archive = Archive::new(dir.path(), &dir.path().join("GFP/estimate")).unwrap();
        assert!(unit_prepare(&archive, &target(), None, Some(&session(1)), None, no_pdf).is_err());
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}
