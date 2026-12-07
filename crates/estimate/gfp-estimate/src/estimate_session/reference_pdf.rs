//! 比較用 PDF の一時読取。セッション・資料台帳・原本ストアには書き込まない。
use anyhow::{Context, ensure};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::{Read, Write};
use std::path::Path;

const MAX_BYTES: u64 = 256 * 1024 * 1024;

pub(super) struct Snapshot {
    pub file: tempfile::NamedTempFile,
    pub sha256: String,
}

/// Poppler が読む bytes とハッシュを揃える。呼出元の blocking job が一時ファイルを所有する。
pub(super) fn snapshot(
    case_dir: &Path,
    relative: &str,
    expected_sha256: Option<&str>,
) -> anyhow::Result<Snapshot> {
    snapshot_with(
        case_dir,
        relative,
        expected_sha256,
        super::case_sources::is_dataless,
    )
}

fn snapshot_with(
    case_dir: &Path,
    relative: &str,
    expected_sha256: Option<&str>,
    is_dataless: impl Fn(&Metadata) -> bool,
) -> anyhow::Result<Snapshot> {
    let components = relative.split('/').collect::<Vec<_>>();
    ensure!(
        components.len() >= 3
            && components[..2] == ["GFP", "reference"]
            && components
                .iter()
                .all(|c| !c.is_empty() && *c != "." && *c != "..")
            && !relative
                .chars()
                .any(|c| c == '\\' || c == ':' || c.is_control())
            && Path::new(relative)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")),
        "reference_path は案件内の GFP/reference/ 配下にある PDF の相対パスを指定してください"
    );
    if let Some(expected) = expected_sha256 {
        ensure!(
            expected.len() == 64 && expected.bytes().all(|c| c.is_ascii_hexdigit()),
            "expected_sha256 は 64 桁の SHA-256 を指定してください"
        );
    }

    // content を読む前にクラウド placeholder を拒否する。fd 側でも再確認する。
    let mut path = case_dir.to_path_buf();
    for (index, component) in components.iter().enumerate() {
        path.push(component);
        let meta = std::fs::symlink_metadata(&path)
            .with_context(|| format!("reference PDF が見つからないか参照できません: {relative}"))?;
        ensure!(
            !meta.file_type().is_symlink(),
            "reference PDF のシンボリックリンクは読めません: {relative}"
        );
        ensure!(
            !is_dataless(&meta),
            "reference PDF は未取得です。先にファイルをダウンロードしてください: {relative}"
        );
        ensure!(
            if index + 1 == components.len() {
                meta.is_file()
            } else {
                meta.is_dir()
            },
            "reference_path は通常の PDF ファイルを指定してください: {relative}"
        );
    }

    let mut source = open_beneath(case_dir, &components)?;
    let before = source.metadata()?;
    ensure!(
        before.is_file(),
        "reference PDF は通常ファイルではありません"
    );
    ensure!(
        !is_dataless(&before),
        "reference PDF は未取得です。先にファイルをダウンロードしてください: {relative}"
    );
    ensure!(
        before.len() > 0 && before.len() <= MAX_BYTES,
        "reference PDF は空、または読取上限 256 MiB を超えています"
    );

    let mut file = tempfile::Builder::new()
        .prefix("gfp-reference-")
        .suffix(".pdf")
        .tempfile()?;
    let mut hash = Sha256::new();
    let mut bytes = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let n = source
            .read(&mut buffer)
            .context("reference PDF の読取に失敗しました")?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        ensure!(
            bytes <= MAX_BYTES,
            "reference PDF が読取上限 256 MiB を超えました"
        );
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n])?;
    }
    ensure!(
        bytes == before.len() && same_version(&before, &source.metadata()?),
        "reference PDF が読取中に変更されました。読み直してください"
    );
    let sha256 = hex::encode(hash.finalize());
    if let Some(expected) = expected_sha256 {
        ensure!(
            expected.eq_ignore_ascii_case(&sha256),
            "reference PDF の sha256 が変わっています。表を読み直してから画像を確認してください"
        );
    }
    Ok(Snapshot { file, sha256 })
}

#[cfg(unix)]
fn open_beneath(case_dir: &Path, components: &[&str]) -> anyhow::Result<File> {
    use rustix::fs::{Mode, OFlags, open, openat};
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut fd = open(case_dir, flags | OFlags::DIRECTORY, Mode::empty())?;
    for (index, component) in components.iter().enumerate() {
        let directory = if index + 1 == components.len() {
            OFlags::empty()
        } else {
            OFlags::DIRECTORY
        };
        fd = openat(&fd, *component, flags | directory, Mode::empty()).context(
            "reference PDF を開けません。シンボリックリンク・読取中の移動も確認してください",
        )?;
    }
    Ok(File::from(fd))
}

#[cfg(not(unix))]
fn open_beneath(_case_dir: &Path, _components: &[&str]) -> anyhow::Result<File> {
    anyhow::bail!("reference PDF の安全なローカル読取はこの OS では未対応です")
}

fn same_version(before: &Metadata, after: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        before.dev() == after.dev()
            && before.ino() == after.ino()
            && before.size() == after.size()
            && before.mtime() == after.mtime()
            && before.mtime_nsec() == after.mtime_nsec()
            && before.ctime() == after.ctime()
            && before.ctime_nsec() == after.ctime_nsec()
    }
    #[cfg(not(unix))]
    {
        before.len() == after.len() && before.modified().ok() == after.modified().ok()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const RELATIVE: &str = "GFP/reference/123/estimate.pdf";

    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("GFP/reference/123")).unwrap();
        std::fs::write(root.path().join(RELATIVE), b"reference bytes").unwrap();
        root
    }

    #[test]
    fn snapshot_is_private_version_pinned_and_removed_on_drop() {
        let root = fixture();
        let snapshot = snapshot(root.path(), RELATIVE, None).unwrap();
        assert_eq!(
            snapshot.sha256,
            hex::encode(Sha256::digest(b"reference bytes"))
        );
        let temporary = snapshot.file.path().to_path_buf();
        assert!(!temporary.starts_with(root.path()));
        std::fs::write(root.path().join(RELATIVE), b"changed reference").unwrap();
        assert_eq!(std::fs::read(&temporary).unwrap(), b"reference bytes");
        let error = super::snapshot(root.path(), RELATIVE, Some(&snapshot.sha256))
            .err()
            .unwrap();
        assert!(error.to_string().contains("sha256"), "{error}");
        drop(snapshot);
        assert!(!temporary.exists());
    }

    #[test]
    fn unhydrated_pdf_is_rejected_before_reading() {
        let root = fixture();
        // SF_DATALESS を通常ファイルへ設定できないため、metadata 判定だけを差し替える。
        // directories は通し、実在するファイルの読取直前で未取得として扱う。
        let result = snapshot_with(root.path(), RELATIVE, None, |metadata| metadata.is_file());
        let error = result.err().expect("unhydrated reference must not be read");
        assert!(error.to_string().contains("未取得"), "{error}");
    }

    #[test]
    fn missing_directory_empty_and_oversized_references_are_rejected() {
        let root = fixture();
        assert!(snapshot(root.path(), "GFP/reference/missing.pdf", None).is_err());
        std::fs::create_dir(root.path().join("GFP/reference/directory.pdf")).unwrap();
        assert!(snapshot(root.path(), "GFP/reference/directory.pdf", None).is_err());
        let file = File::create(root.path().join(RELATIVE)).unwrap();
        assert!(
            snapshot(root.path(), RELATIVE, None)
                .err()
                .unwrap()
                .to_string()
                .contains("空")
        );
        // sparse file: 上限拒否のために 256 MiB の内容を読んだり確保したりしない。
        file.set_len(MAX_BYTES + 1).unwrap();
        assert!(
            snapshot(root.path(), RELATIVE, None)
                .err()
                .unwrap()
                .to_string()
                .contains("256 MiB")
        );
    }

    #[test]
    fn fd_walk_rejects_symlinks_even_after_preflight() {
        let root = fixture();
        let outside = fixture();
        let original_dir = root.path().join("GFP/reference/123");
        // metadata 検査後に親ディレクトリが symlink へ置換された場合も openat が拒否する。
        std::fs::rename(&original_dir, root.path().join("GFP/reference/original")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("GFP/reference/123"), &original_dir)
            .unwrap();
        assert!(open_beneath(root.path(), &RELATIVE.split('/').collect::<Vec<_>>()).is_err());
        std::fs::remove_file(&original_dir).unwrap();
        std::fs::create_dir(&original_dir).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join(RELATIVE),
            original_dir.join("estimate.pdf"),
        )
        .unwrap();
        assert!(open_beneath(root.path(), &RELATIVE.split('/').collect::<Vec<_>>()).is_err());
    }
}
