use std::path::{Component, Path, PathBuf};

use super::scan::is_dataless;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    /// 案件フォルダの外を指す（絶対パス / `..` / symlink）
    Escapes(String),
    NotFound(String),
    CloudPlaceholder(String),
    Io(String),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Escapes(p) => write!(f, "案件フォルダの外は読みません: {p}"),
            Self::NotFound(p) => write!(f, "図面が見つかりません（移動 / 削除された可能性）: {p}"),
            Self::CloudPlaceholder(p) => write!(
                f,
                "未ダウンロードの図面です。{}（ダウンロード）と表示できます: {p}",
                crate::file_manager::open_label()
            ),
            Self::Io(p) => write!(f, "図面を読めません: {p}"),
        }
    }
}

pub fn resolve_in_case(case_dir: &Path, rel: &str) -> Result<PathBuf, ResolveError> {
    if rel.is_empty() {
        return Err(ResolveError::Escapes(rel.to_string()));
    }
    let mut cur = case_dir.to_path_buf();
    for c in Path::new(rel).components() {
        let Component::Normal(seg) = c else {
            return Err(ResolveError::Escapes(rel.to_string()));
        };
        cur.push(seg);
        // 途中の段も含めて symlink を辿らない（案件フォルダの外へ出ない。scan と同じ警戒）
        let md = match std::fs::symlink_metadata(&cur) {
            Ok(md) => md,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Err(ResolveError::NotFound(rel.to_string()));
            }
            Err(e) => return Err(ResolveError::Io(format!("{rel}: {e}"))),
        };
        if md.file_type().is_symlink() {
            return Err(ResolveError::Escapes(rel.to_string()));
        }
        if cur != case_dir.join(rel) {
            continue;
        }
        if !md.is_file() {
            return Err(ResolveError::NotFound(rel.to_string()));
        }
        if is_dataless(&md) {
            return Err(ResolveError::CloudPlaceholder(rel.to_string()));
        }
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("01_意匠図")).unwrap();
        std::fs::write(tmp.path().join("01_意匠図/A-01 配置図.pdf"), b"%PDF").unwrap();
        tmp
    }

    #[test]
    fn resolves_plain_relative_path() {
        let tmp = case();
        let p = resolve_in_case(tmp.path(), "01_意匠図/A-01 配置図.pdf").unwrap();
        assert_eq!(p, tmp.path().join("01_意匠図/A-01 配置図.pdf"));
    }

    #[test]
    fn rejects_absolute_parent_and_empty() {
        let tmp = case();
        let abs = tmp.path().join("01_意匠図/A-01 配置図.pdf");
        for rel in [
            abs.to_str().unwrap(),
            "../secret.pdf",
            "01_意匠図/../../secret.pdf",
            "./01_意匠図/A-01 配置図.pdf",
            "",
        ] {
            assert!(
                matches!(
                    resolve_in_case(tmp.path(), rel),
                    Err(ResolveError::Escapes(_))
                ),
                "{rel}"
            );
        }
    }

    #[test]
    fn missing_or_directory_is_not_found() {
        let tmp = case();
        assert!(matches!(
            resolve_in_case(tmp.path(), "01_意匠図/無い.pdf"),
            Err(ResolveError::NotFound(_))
        ));
        assert!(matches!(
            resolve_in_case(tmp.path(), "01_意匠図"),
            Err(ResolveError::NotFound(_))
        ));
        assert!(matches!(
            resolve_in_case(tmp.path(), "無いフォルダ/x.pdf"),
            Err(ResolveError::NotFound(_))
        ));
        assert!(matches!(
            resolve_in_case(tmp.path(), "01_意匠図/A-01 配置図.pdf/x.pdf"),
            Err(ResolveError::NotFound(_))
        ));
    }

    /// symlink は途中の段でも末尾でも辿らない（案件フォルダの外へ出ない）。
    #[cfg(unix)]
    #[test]
    fn symlinks_are_rejected_at_any_depth() {
        let tmp = case();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("秘密.pdf"), b"%PDF").unwrap();
        std::os::unix::fs::symlink(outside.path(), tmp.path().join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("秘密.pdf"), tmp.path().join("link.pdf"))
            .unwrap();
        assert!(matches!(
            resolve_in_case(tmp.path(), "link/秘密.pdf"),
            Err(ResolveError::Escapes(_))
        ));
        assert!(matches!(
            resolve_in_case(tmp.path(), "link.pdf"),
            Err(ResolveError::Escapes(_))
        ));
    }

    #[test]
    fn messages_are_user_facing() {
        assert!(
            ResolveError::CloudPlaceholder("a.pdf".into())
                .to_string()
                .contains(crate::file_manager::open_label())
        );
        assert!(
            ResolveError::Escapes("x".into())
                .to_string()
                .contains("案件フォルダの外")
        );
    }
}
