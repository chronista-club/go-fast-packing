//! 台帳 / セッション由来の相対パスを**案件フォルダに閉じ込めて**解く（S3、図面ページの描画）。
//!
//! gfp-estimate `CaseSources::resolve_in_case` と同じ規律（`docs/LOCAL-FIRST.md` §4）: 絶対パス /
//! `..` / 外向き symlink を拒否する。`sources.json` も `sessions.json` も Box 共有の相手が書ける
//! 可視ファイルで、GUI が `render_page` で渡す `file` はそこから来る — native はそれを信用しない。
//! クラウド同期の placeholder（dataless）は**読まない**（`open()` した瞬間に暗黙ダウンロードが走る。
//! 「Finder でダウンロードして」と案内する方が対話として正しい、LOCAL-FIRST §4）。

use std::path::{Component, Path, PathBuf};

use super::scan::is_dataless;

/// 解決できなかった理由。GUI にそのまま出せる文（[`std::fmt::Display`]）を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    /// 案件フォルダの外を指す（絶対パス / `..` / symlink）
    Escapes(String),
    /// 無い / ファイルではない
    NotFound(String),
    /// クラウド同期の placeholder（未ダウンロード）
    CloudPlaceholder(String),
    /// 読み取りエラー（権限 / I/O）
    Io(String),
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Escapes(p) => write!(f, "案件フォルダの外は読みません: {p}"),
            Self::NotFound(p) => write!(f, "図面が見つかりません（移動 / 削除された可能性）: {p}"),
            Self::CloudPlaceholder(p) => write!(
                f,
                "未ダウンロードの図面です。Finder で開く（ダウンロード）と表示できます: {p}"
            ),
            Self::Io(p) => write!(f, "図面を読めません: {p}"),
        }
    }
}

/// `<案件>/<rel>` を解く。`rel` は `/` 区切りの相対パス（台帳の `files[].path` / セッションの
/// `documents[].source_path`）。返るのは通常ファイルの絶対パス。
pub fn resolve_in_case(case_dir: &Path, rel: &str) -> Result<PathBuf, ResolveError> {
    if rel.is_empty() {
        return Err(ResolveError::Escapes(rel.to_string()));
    }
    let mut cur = case_dir.to_path_buf();
    for c in Path::new(rel).components() {
        let Component::Normal(seg) = c else {
            // RootDir（絶対パス）/ Prefix / ParentDir（`..`）/ CurDir（`.`）は全部拒否 — 台帳はどれも書かない
            return Err(ResolveError::Escapes(rel.to_string()));
        };
        cur.push(seg);
        // 途中の段も含めて symlink を辿らない（案件フォルダの外へ出ない。scan と同じ警戒）
        let md = match std::fs::symlink_metadata(&cur) {
            Ok(md) => md,
            // 途中の段がファイルだと ENOTDIR（NotADirectory）。「無い」と同じ案内でよい（台帳が書く形ではない）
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
            // まだ途中の段: ディレクトリでなければ先が無い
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

    /// 絶対パス / `..` / `.` / 空は案件フォルダの外（または不定）として拒否。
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

    /// 無い / ディレクトリは NotFound（Escapes ではない = 「移動された」と案内できる）。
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
        // 途中の段がファイル（ENOTDIR）も NotFound（Io ではなく人向けの案内になる）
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
                .contains("Finder")
        );
        assert!(
            ResolveError::Escapes("x".into())
                .to_string()
                .contains("案件フォルダの外")
        );
    }
}
