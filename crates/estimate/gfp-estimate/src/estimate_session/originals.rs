use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};

use super::case_sources::{self, CaseSources};
use super::model::SessionDocument;

const MAX_ORIGINAL_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct OriginalMeta {
    pub sha256: String,
    pub size: u64,
    pub content_type: &'static str,
}

pub fn sha256_and_size(path: &Path) -> std::io::Result<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        hasher.update(&buf[..n]);
    }
    Ok((format!("{:x}", hasher.finalize()), size))
}

pub async fn persist_original(docs_dir: &Path, src: &Path) -> anyhow::Result<OriginalMeta> {
    let data = tokio::fs::read(src).await.context("原本の読み取りに失敗")?;
    let sha256 = hex::encode(Sha256::digest(&data));
    let size = data.len() as u64;

    tokio::fs::create_dir_all(docs_dir)
        .await
        .with_context(|| format!("原本ディレクトリ作成に失敗: {}", docs_dir.display()))?;
    let relative = PathBuf::from(format!("{sha256}.pdf"));
    match crate::file_boundary::open_read(docs_dir, &relative) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            crate::file_boundary::atomic_write(docs_dir, &relative, &data)
                .context("原本の書き込みに失敗")?;
        }
        Err(error) => return Err(error).context("原本の保存先を安全に開けません"),
    }

    Ok(OriginalMeta {
        sha256,
        size,
        content_type: "application/pdf",
    })
}

pub async fn intake_local(
    case: Option<&CaseSources>,
    docs_dir: &Path,
    src: &Path,
) -> anyhow::Result<(OriginalMeta, Option<String>)> {
    if let Some(rel) = case.and_then(|c| c.relative_path(src)) {
        let path = src.to_path_buf();
        let (sha256, size) = tokio::task::spawn_blocking(move || sha256_and_size(&path))
            .await
            .context("sha256 タスク失敗")?
            .with_context(|| format!("原本の読み取りに失敗: {}", src.display()))?;
        return Ok((
            OriginalMeta {
                sha256,
                size,
                content_type: "application/pdf",
            },
            Some(rel),
        ));
    }
    Ok((persist_original(docs_dir, src).await?, None))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProbeFailure {
    Mismatch,
    Missing,
    Dataless,
    /// ハッシュ照合も私有コピーと同じ上限に収める。
    Oversized,
}

enum Probe {
    Verified(OpenedOriginal),
    Failed(ProbeFailure),
}

// mtime は復元できるため ctime も照合し、rename による別ファイルへの差し替えは inode/device で検出する。
type Stamp = (u64, u128, i128, u64, u64);

fn stamp(md: &std::fs::Metadata) -> Stamp {
    let mtime_ns = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    #[cfg(unix)]
    let (ctime_ns, ino) = {
        use std::os::unix::fs::MetadataExt;
        (
            md.ctime() as i128 * 1_000_000_000 + md.ctime_nsec() as i128,
            md.ino(),
        )
    };
    #[cfg(not(unix))]
    let (ctime_ns, ino) = (0i128, 0u64);
    #[cfg(unix)]
    let device = {
        use std::os::unix::fs::MetadataExt;
        md.dev()
    };
    #[cfg(not(unix))]
    let device = 0;
    (md.len(), mtime_ns, ctime_ns, ino, device)
}

fn verified() -> &'static Mutex<HashMap<(PathBuf, String), Stamp>> {
    static VERIFIED: OnceLock<Mutex<HashMap<(PathBuf, String), Stamp>>> = OnceLock::new();
    VERIFIED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn hash_original(reader: &mut impl Read, max_bytes: u64) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    let mut bounded = reader.take(max_bytes.saturating_add(1));
    let mut size = 0_u64;
    loop {
        let n = bounded.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "原本 PDF が一時読取の上限を超えています",
            ));
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// 第 1 段証跡: `open` が File Provider の暗黙ダウンロードを誘発する前に `symlink_metadata` で `dataless`・上限超過を除外したパス。
struct PrecheckedPath<'a> {
    root: &'a Path,
    relative: &'a Path,
    source_path: PathBuf,
}

impl<'a> PrecheckedPath<'a> {
    fn verify_before_open(root: &'a Path, relative: &'a Path) -> Result<Self, ProbeFailure> {
        let source_path = root.join(relative);
        let metadata =
            std::fs::symlink_metadata(&source_path).map_err(|_| ProbeFailure::Missing)?;
        if case_sources::is_dataless(&metadata) {
            return Err(ProbeFailure::Dataless);
        }
        if metadata.len() > MAX_ORIGINAL_BYTES {
            return Err(ProbeFailure::Oversized);
        }
        Ok(Self {
            root,
            relative,
            source_path,
        })
    }

    fn open_and_recheck_fd(self) -> Result<PostOpenCheckedFd, ProbeFailure> {
        let file = crate::file_boundary::open_read(self.root, self.relative)
            .map_err(|_| ProbeFailure::Missing)?;
        let metadata = file.metadata().map_err(|_| ProbeFailure::Missing)?;
        if case_sources::is_dataless(&metadata) {
            return Err(ProbeFailure::Dataless);
        }
        if metadata.len() > MAX_ORIGINAL_BYTES {
            return Err(ProbeFailure::Oversized);
        }
        Ok(PostOpenCheckedFd {
            file,
            source_path: self.source_path,
            stat: stamp(&metadata),
        })
    }
}

/// 第 2 段証跡: `file_boundary::open_read` 後に開いた fd 自身の `metadata` で `dataless`・サイズ上限を再確認した状態。
struct PostOpenCheckedFd {
    file: std::fs::File,
    source_path: PathBuf,
    stat: Stamp,
}

impl PostOpenCheckedFd {
    fn verify_content_and_stamp(
        mut self,
        expected_sha: &str,
    ) -> Result<VerifiedOriginalFd, ProbeFailure> {
        let key = (self.source_path.clone(), expected_sha.to_ascii_lowercase());
        let cached = verified()
            .lock()
            .ok()
            .is_some_and(|m| m.get(&key) == Some(&self.stat));
        if !cached {
            let actual_sha = match hash_original(&mut self.file, MAX_ORIGINAL_BYTES) {
                Ok(sha) => sha,
                Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                    return Err(ProbeFailure::Oversized);
                }
                Err(_) => return Err(ProbeFailure::Missing),
            };
            if !actual_sha.eq_ignore_ascii_case(expected_sha)
                || self
                    .file
                    .metadata()
                    .map_or(true, |after| stamp(&after) != self.stat)
            {
                return Err(ProbeFailure::Mismatch);
            }
            if let Ok(mut cache) = verified().lock() {
                cache.insert(key, self.stat);
            }
            if self.file.rewind().is_err() {
                return Err(ProbeFailure::Missing);
            }
        }
        Ok(VerifiedOriginalFd {
            file: self.file,
            source_path: self.source_path,
            verified_stamp: self.stat,
        })
    }
}

/// 最終証跡: open 前検査・open 後 fd 再検査・SHA-256 照合・読取後 stamp 不変確認をすべて通過した原本 fd。
/// [`OpenedOriginal`] は本型からのみ生成できる。
struct VerifiedOriginalFd {
    file: std::fs::File,
    source_path: PathBuf,
    verified_stamp: Stamp,
}

fn probe(sha: &str, root: &Path, relative: &Path) -> Probe {
    let result = PrecheckedPath::verify_before_open(root, relative)
        .and_then(PrecheckedPath::open_and_recheck_fd)
        .and_then(|fd| fd.verify_content_and_stamp(sha));
    match result {
        Ok(verified_fd) => Probe::Verified(OpenedOriginal::from_verified(verified_fd)),
        Err(failure) => Probe::Failed(failure),
    }
}

#[derive(Debug)]
pub struct OpenedOriginal {
    file: std::fs::File,
    source_path: PathBuf,
    verified_stamp: Stamp,
}

impl OpenedOriginal {
    fn from_verified(verified: VerifiedOriginalFd) -> Self {
        Self {
            file: verified.file,
            source_path: verified.source_path,
            verified_stamp: verified.verified_stamp,
        }
    }
}

pub fn resolve_original(
    case: Option<&CaseSources>,
    docs_dir: &Path,
    doc: &SessionDocument,
) -> anyhow::Result<OpenedOriginal> {
    let Some(sha) = doc.sha256.as_deref() else {
        bail!("原本が未保存です (旧データ)。資料を再アップロードしてください");
    };
    anyhow::ensure!(
        sha.len() == 64 && sha.bytes().all(|c| c.is_ascii_hexdigit()),
        "原本の sha256 は 64 桁の hex である必要があります"
    );
    let mut dataless: Option<String> = None;
    let mut oversized = false;
    if let Some(case) = case {
        let candidates = doc
            .source_path
            .iter()
            .cloned()
            .chain(case.paths_for_sha256(sha))
            .chain(std::iter::once(format!(
                "GFP/estimate/source-versions/{sha}.pdf"
            )));
        for relative in candidates {
            let Some(path) = case.resolve_in_case(&relative) else {
                continue;
            };
            let Ok(relative_path) = path.strip_prefix(case.case_dir()) else {
                continue;
            };
            match probe(sha, case.case_dir(), relative_path) {
                Probe::Verified(file) => return Ok(file),
                Probe::Failed(ProbeFailure::Dataless) => {
                    dataless.get_or_insert(relative);
                }
                Probe::Failed(ProbeFailure::Oversized) => oversized = true,
                Probe::Failed(ProbeFailure::Mismatch | ProbeFailure::Missing) => {}
            }
        }
    }
    let copy = format!("{sha}.pdf");
    match probe(sha, docs_dir, Path::new(&copy)) {
        Probe::Verified(file) => return Ok(file),
        Probe::Failed(ProbeFailure::Dataless) => {
            dataless.get_or_insert(copy);
        }
        Probe::Failed(ProbeFailure::Oversized) => oversized = true,
        Probe::Failed(ProbeFailure::Mismatch | ProbeFailure::Missing) => {}
    }
    anyhow::ensure!(
        !oversized,
        "原本 PDF が一時読取の上限 256 MiB を超えています"
    );
    if let Some(relative) = dataless {
        bail!(
            "この図面はまだ手元にありません (クラウド同期の未ダウンロード): {relative}。Finder で開いてダウンロードしてから再実行してください"
        );
    }
    match doc.source_path.as_deref() {
        Some(relative) => bail!(
            "原本が見つからないか改訂されています: {relative} (sha256 不一致)。案件フォルダの図面が差し替わった可能性があります — 資料 Screen で再スキャンし、新しい図面を AddDocument(pdf_path) で束ね直してください"
        ),
        None => bail!(
            "原本が見つかりません ({sha}.pdf)。資料を再アップロードするか AddDocument で束ね直してください"
        ),
    }
}

pub(super) struct OriginalSnapshot(tempfile::NamedTempFile);
impl AsRef<Path> for OriginalSnapshot {
    fn as_ref(&self) -> &Path {
        self.0.path()
    }
}
impl std::ops::Deref for OriginalSnapshot {
    type Target = Path;
    fn deref(&self) -> &Path {
        self.0.path()
    }
}

pub(super) fn snapshot_original(
    case: Option<&CaseSources>,
    docs_dir: &Path,
    doc: &SessionDocument,
) -> anyhow::Result<OriginalSnapshot> {
    snapshot_opened(resolve_original(case, docs_dir, doc)?)
}

fn snapshot_opened(mut source: OpenedOriginal) -> anyhow::Result<OriginalSnapshot> {
    let before = source.file.metadata().with_context(|| {
        format!(
            "原本の状態を確認できません: {}",
            source.source_path.display()
        )
    })?;
    anyhow::ensure!(
        stamp(&before) == source.verified_stamp,
        "原本 PDF が検証後に変更されました。読み直してください"
    );
    anyhow::ensure!(
        before.len() <= MAX_ORIGINAL_BYTES,
        "原本 PDF が一時読取の上限 256 MiB を超えています"
    );
    let mut temporary = tempfile::Builder::new()
        .prefix("gfp-original-")
        .suffix(".pdf")
        .tempfile()?;
    let copied = std::io::copy(
        &mut (&mut source.file).take(MAX_ORIGINAL_BYTES + 1),
        &mut temporary,
    )?;
    anyhow::ensure!(
        copied == before.len() && source.verified_stamp == stamp(&source.file.metadata()?),
        "原本 PDF が読取中に変更されました。読み直してください"
    );
    Ok(OriginalSnapshot(temporary))
}

#[cfg(test)]
async fn resolve_original_async(
    case: Option<CaseSources>,
    docs_dir: PathBuf,
    doc: SessionDocument,
) -> anyhow::Result<OriginalSnapshot> {
    tokio::task::spawn_blocking(move || snapshot_original(case.as_ref(), &docs_dir, &doc)).await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn boundary_hash_rejects_oversize_without_reading_to_eof() {
        let mut source = std::io::Cursor::new(vec![1_u8; 128]);
        let error = hash_original(&mut source, 32).expect_err("hash must be bounded");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(source.position(), 33, "read at most limit + 1 bytes");
    }

    #[test]
    fn boundary_oversize_candidate_can_fall_back_to_verified_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let case = CaseSources::new(tmp.path().to_path_buf());
        let source = case.case_dir().join("drawing.pdf");
        std::fs::File::create(&source)
            .unwrap()
            .set_len(MAX_ORIGINAL_BYTES + 1)
            .unwrap();
        let docs = tmp.path().join("docs");
        std::fs::create_dir(&docs).unwrap();
        let original = b"verified original PDF";
        let sha = hex::encode(Sha256::digest(original));
        let document = doc(Some(&sha), Some("drawing.pdf"));
        let error = resolve_original(Some(&case), &docs, &document).unwrap_err();
        assert!(error.to_string().contains("256 MiB"));
        std::fs::write(docs.join(format!("{sha}.pdf")), original).unwrap();
        let snapshot = snapshot_original(Some(&case), &docs, &document).unwrap();
        assert_eq!(std::fs::read(snapshot).unwrap(), original);
    }

    #[test]
    fn boundary_rejects_in_place_edit_between_hash_and_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let case = CaseSources::new(tmp.path().to_path_buf());
        let path = case.case_dir().join("drawing.pdf");
        std::fs::write(&path, b"verified bytes").unwrap();
        let sha = sha256_and_size(&path).unwrap().0;
        let opened = resolve_original(
            Some(&case),
            &tmp.path().join("docs"),
            &doc(Some(&sha), Some("drawing.pdf")),
        )
        .unwrap();
        std::fs::write(&path, b"unverified replacement bytes on the same inode").unwrap();
        assert!(
            snapshot_opened(opened).is_err(),
            "copy must retain the stamp that was actually verified"
        );
    }

    #[test]
    fn boundary_rejects_paths_in_sha256() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        std::fs::create_dir(&docs).unwrap();
        let outside = tmp.path().join("outside.pdf");
        std::fs::write(&outside, b"outside marker").unwrap();
        for sha in [
            "../outside".to_string(),
            outside.with_extension("").to_string_lossy().into_owned(),
        ] {
            assert!(
                resolve_original(None, &docs, &doc(Some(&sha), None)).is_err(),
                "untrusted sha: {sha}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn boundary_rejects_original_copy_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        std::fs::create_dir(&docs).unwrap();
        let outside = tmp.path().join("outside.pdf");
        std::fs::write(&outside, b"outside marker").unwrap();
        let sha = sha256_and_size(&outside).unwrap().0;
        std::os::unix::fs::symlink(&outside, docs.join(format!("{sha}.pdf"))).unwrap();
        assert!(resolve_original(None, &docs, &doc(Some(&sha), None)).is_err());
    }

    #[tokio::test]
    async fn boundary_resolved_pdf_keeps_verified_bytes_after_path_replacement() {
        let tmp = tempfile::tempdir().unwrap();
        let case = CaseSources::new(tmp.path().to_path_buf());
        let source = case.case_dir().join("inside.pdf");
        std::fs::write(&source, b"verified PDF").unwrap();
        let sha = sha256_and_size(&source).unwrap().0;
        let resolved = resolve_original_async(
            Some(case),
            tmp.path().join("docs"),
            doc(Some(&sha), Some("inside.pdf")),
        )
        .await
        .unwrap();
        std::fs::remove_file(&source).unwrap();
        std::fs::write(&source, b"changed after validation").unwrap();
        assert_eq!(std::fs::read(&resolved).unwrap(), b"verified PDF");
    }

    #[tokio::test]
    async fn persist_and_dedup() {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        let src = dir.path().join("src.pdf");
        tokio::fs::write(&src, b"%PDF-1.7 test").await.unwrap();

        let meta = persist_original(&docs, &src).await.expect("persist");
        assert_eq!(meta.size, 13);
        assert_eq!(meta.content_type, "application/pdf");
        assert_eq!(meta.sha256.len(), 64, "hex 64 桁");
        assert!(docs.join(format!("{}.pdf", meta.sha256)).exists());

        let meta2 = persist_original(&docs, &src).await.expect("dedup persist");
        assert_eq!(meta2.sha256, meta.sha256);

        tokio::fs::write(&src, b"%PDF-1.7 other").await.unwrap();
        let meta3 = persist_original(&docs, &src).await.expect("persist other");
        assert_ne!(meta3.sha256, meta.sha256);
    }

    fn doc(sha256: Option<&str>, source_path: Option<&str>) -> SessionDocument {
        SessionDocument {
            id: "d1".into(),
            filename: "A-01.pdf".into(),
            extract: serde_json::json!({}),
            is_primary: false,
            uploaded_at: Utc::now(),
            sha256: sha256.map(str::to_string),
            size: None,
            content_type: None,
            source_path: source_path.map(str::to_string),
        }
    }

    #[tokio::test]
    async fn intake_inside_case_references_without_copy_but_outside_copies() {
        let tmp = tempfile::tempdir().unwrap();
        let case_dir = tmp.path().join("案件");
        std::fs::create_dir_all(case_dir.join("01_意匠図")).unwrap();
        let inside = case_dir.join("01_意匠図/A-01.pdf");
        std::fs::write(&inside, b"%PDF inside").unwrap();
        let outside = tmp.path().join("Downloads-A-01.pdf");
        std::fs::write(&outside, b"%PDF outside").unwrap();
        let docs = tmp.path().join("docs");
        let case = CaseSources::new(case_dir.clone());

        let (meta, rel) = intake_local(Some(&case), &docs, &inside).await.unwrap();
        assert_eq!(rel.as_deref(), Some("01_意匠図/A-01.pdf"));
        assert_eq!(meta.size, 11);
        assert_eq!(meta.sha256, sha256_and_size(&inside).unwrap().0);
        assert!(
            !docs.exists() || std::fs::read_dir(&docs).unwrap().next().is_none(),
            "コピーしない"
        );

        let (meta, rel) = intake_local(Some(&case), &docs, &outside).await.unwrap();
        assert_eq!(rel, None, "案件外は参照できない");
        assert!(
            docs.join(format!("{}.pdf", meta.sha256)).exists(),
            "従来どおりコピー"
        );

        let (meta, rel) = intake_local(None, &docs, &inside).await.unwrap();
        assert_eq!(rel, None);
        assert!(docs.join(format!("{}.pdf", meta.sha256)).exists());
    }

    // Linux の粗い時刻粒度では同一 tick 内の書換えで stat が変わらず検証キャッシュが短絡し得るため、ctime が進むまで書き直す。
    fn rewrite_after_tick(path: &std::path::Path, contents: &[u8], before: &std::fs::Metadata) {
        let before = stamp(before);
        for _ in 0..1000 {
            std::fs::write(path, contents).unwrap();
            if stamp(&std::fs::metadata(path).unwrap()).2 != before.2 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("ctime が進まない: {}", path.display());
    }

    #[test]
    fn resolve_verifies_sha256_then_falls_back_to_ledger_then_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let case_dir = tmp.path().join("案件");
        std::fs::create_dir_all(case_dir.join("GFP")).unwrap();
        std::fs::create_dir_all(case_dir.join("旧")).unwrap();
        let cur = case_dir.join("A-01.pdf");
        std::fs::write(&cur, b"%PDF v1").unwrap();
        let (sha_v1, _) = sha256_and_size(&cur).unwrap();
        let docs = tmp.path().join("docs");
        let case = CaseSources::new(case_dir.clone());
        let d = doc(Some(&sha_v1), Some("A-01.pdf"));

        assert_eq!(
            resolve_original(Some(&case), &docs, &d)
                .unwrap()
                .source_path,
            case.case_dir().join("A-01.pdf")
        );
        let md_v1 = std::fs::metadata(&cur).unwrap();

        rewrite_after_tick(&cur, b"%PDF v2", &md_v1);
        std::fs::write(case_dir.join("旧/A-01.pdf"), b"%PDF v1").unwrap();
        std::fs::write(
            case.ledger_path(),
            serde_json::json!({
                "version": 1,
                "snapshots": [
                    {"id": "s1", "taken_at": "", "confidence": "assumed",
                     "files": [{"path": "A-01.pdf", "kind": "pdf", "size": 7, "mtime_ms": 0, "sha256": sha_v1, "status": "indexed"}],
                     "sheets": []},
                    {"id": "s2", "taken_at": "", "confidence": "assumed",
                     "files": [{"path": "旧/A-01.pdf", "kind": "pdf", "size": 7, "mtime_ms": 0, "sha256": sha_v1, "status": "indexed"}],
                     "sheets": []}
                ]
            })
            .to_string(),
        )
        .unwrap();
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(case.ledger_path()).unwrap()).unwrap();
        std::fs::remove_file(case.ledger_path()).unwrap();
        gfp_case_store::store::CaseFile::new(
            case.ledger_path(),
            gfp_case_store::codec::Kind::Sources,
        )
        .scoped(case.case_dir())
        .save(&value)
        .unwrap();
        assert_eq!(
            resolve_original(Some(&case), &docs, &d)
                .unwrap()
                .source_path,
            case.case_dir().join("旧/A-01.pdf"),
            "台帳の sha256 で旧版を掴む"
        );

        std::fs::remove_file(case_dir.join("旧/A-01.pdf")).unwrap();
        let err = resolve_original(Some(&case), &docs, &d)
            .unwrap_err()
            .to_string();
        assert!(err.contains("改訂") && err.contains("A-01.pdf"), "{err}");

        std::fs::write(tmp.path().join("outside.pdf"), b"%PDF v1").unwrap();
        let escaped = doc(Some(&sha_v1), Some("../outside.pdf"));
        assert!(
            resolve_original(Some(&case), &docs, &escaped).is_err(),
            "案件フォルダの外は解決しない"
        );

        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join(format!("{sha_v1}.pdf")), b"%PDF v1").unwrap();
        assert_eq!(
            resolve_original(Some(&case), &docs, &d)
                .unwrap()
                .source_path,
            docs.join(format!("{sha_v1}.pdf"))
        );

        assert_eq!(
            resolve_original(None, &docs, &doc(Some(&sha_v1), None))
                .unwrap()
                .source_path,
            docs.join(format!("{sha_v1}.pdf"))
        );
        assert!(
            resolve_original(None, &docs, &doc(None, None))
                .unwrap_err()
                .to_string()
                .contains("旧データ")
        );
    }

    #[test]
    fn verified_cache_short_circuits_the_hash() {
        let tmp = tempfile::tempdir().unwrap();
        let case_dir = tmp.path().join("案件");
        std::fs::create_dir_all(case_dir.join("GFP")).unwrap();
        let pdf = case_dir.join("A-01.pdf");
        std::fs::write(&pdf, b"%PDF v1").unwrap();
        let (sha, _) = sha256_and_size(&pdf).unwrap();
        let md = std::fs::metadata(&pdf).unwrap();
        let case = CaseSources::new(case_dir.clone());
        let docs = tmp.path().join("docs");
        let d = doc(Some(&sha), Some("A-01.pdf"));
        assert_eq!(
            resolve_original(Some(&case), &docs, &d)
                .unwrap()
                .source_path,
            case.case_dir().join("A-01.pdf")
        );

        assert!(resolve_original(Some(&case), &docs, &d).is_ok());

        rewrite_after_tick(&pdf, b"%PDF v2", &md);
        std::fs::File::options()
            .write(true)
            .open(&pdf)
            .unwrap()
            .set_modified(md.modified().unwrap())
            .unwrap();
        let err = resolve_original(Some(&case), &docs, &d)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("改訂"),
            "size + mtime を戻しても再ハッシュされる: {err}"
        );
    }

    #[test]
    fn two_stage_witness_rejects_post_open_oversize_or_content_swap() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pdf = root.join("A-01.pdf");
        std::fs::write(&pdf, b"%PDF v1").unwrap();
        let (sha, _) = sha256_and_size(&pdf).unwrap();

        let prechecked = PrecheckedPath::verify_before_open(root, Path::new("A-01.pdf"))
            .expect("open 前検査通過");
        // open 前の検査と実際の open_read の間（TOCTOU 窓）で上限超過ファイルに差し替わったケースを再現
        std::fs::File::create(&pdf)
            .unwrap()
            .set_len(MAX_ORIGINAL_BYTES + 1)
            .unwrap();
        assert!(
            matches!(
                prechecked.open_and_recheck_fd(),
                Err(ProbeFailure::Oversized)
            ),
            "open 後の fd 再検査で上限超過を確実に遮断する"
        );

        std::fs::write(&pdf, b"%PDF v1").unwrap();
        let prechecked2 = PrecheckedPath::verify_before_open(root, Path::new("A-01.pdf")).unwrap();
        std::fs::write(&pdf, b"%PDF swapped before open").unwrap();
        let post_open = prechecked2.open_and_recheck_fd().unwrap();
        assert!(
            matches!(
                post_open.verify_content_and_stamp(&sha),
                Err(ProbeFailure::Mismatch)
            ),
            "open 前に内容が差し替わった fd は VerifiedOriginalFd へ昇格できない"
        );
    }
}
