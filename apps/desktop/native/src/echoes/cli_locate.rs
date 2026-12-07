//! 外部 CLI（claude / codex）の実体を探す — `which` を起こさず、PATH をアプリ内で走査する。
//!
//! ## なぜ要るか（2026-10-20、Win11 実機）
//!
//! 以前は `which claude` を子プロセスで起こしていた。Windows の標準環境には `which` が無いので
//! 必ず失敗し、既知パスも `$HOME/.local/bin/claude` のような Unix 形だけだったため、
//! claude / codex が入っていても「未導入」と判定されていた。
//!
//! - PATH の走査は自前で行う（プロセスを起こさない = コンソール窓とも無縁）。
//! - Windows は `PATHEXT` の拡張子付きだけを候補にする。npm は `codex.cmd` の隣に拡張子なしの
//!   シェルスクリプト `codex` を置くが、これは CreateProcess で起動できない。
//! - macOS / Linux は実行ビットの立った通常ファイルだけを候補にする。

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// `name` を PATH（`path_var`）から探す。見つかった最初の実体を返す。
///
/// `path_var` / `pathext` は `std::env::var_os("PATH")` / `("PATHEXT")` を渡す（テストでは差し替える）。
pub fn search_path(
    name: &str,
    path_var: Option<&OsStr>,
    pathext: Option<&OsStr>,
) -> Option<PathBuf> {
    let names = file_names(name, pathext);
    std::env::split_paths(path_var?)
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| is_runnable(p))
}

/// 1 つのディレクトリで試すファイル名（Windows は PATHEXT の順、それ以外は名前そのもの）。
fn file_names(name: &str, pathext: Option<&OsStr>) -> Vec<String> {
    if !cfg!(windows) {
        let _ = pathext;
        return vec![name.to_string()];
    }
    // PATHEXT 未設定は Windows の既定と同じ扱い。
    let exts = pathext
        .and_then(OsStr::to_str)
        .unwrap_or(".COM;.EXE;.BAT;.CMD");
    exts.split(';')
        .map(str::trim)
        .filter(|e| e.starts_with('.') && e.len() > 1)
        .map(|e| format!("{name}{}", e.to_ascii_lowercase()))
        .collect()
}

/// 現在のプロセスの PATH から探す（[`search_path`] の本番入口）。
pub fn on_path(name: &str) -> Option<PathBuf> {
    search_path(
        name,
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("PATHEXT").as_deref(),
    )
}

/// 候補のうち、起動できる実体として存在する最初のもの。
pub fn first_existing(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|p| is_runnable(p))
}

/// `dir/*/file` のうち最も新しい（更新日時が最後の）もの。
///
/// Codex デスクトップアプリ（Windows）は同梱 CLI を `%LOCALAPPDATA%\OpenAI\Codex\bin\<版ごとのハッシュ>\codex.exe`
/// に置き、ハッシュは版ごとに変わる。古い版のディレクトリが残ることがあるので最新を採る。
pub fn newest_in_subdirs(dir: &Path, file: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join(file))
        .filter(|p| is_runnable(p))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, p)| p)
}

/// 起動できる実体か（通常ファイルで、Unix では実行ビットが立っている）。
fn is_runnable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// 起動できるファイルを作る（Unix では実行ビットを立てる）。
    fn runnable(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn path_of(dirs: &[&Path]) -> std::ffi::OsString {
        std::env::join_paths(dirs).unwrap()
    }

    /// PATH の前にある方を採る。
    #[test]
    fn earlier_path_entry_wins() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        let exe = if cfg!(windows) { "tool.exe" } else { "tool" };
        runnable(&a.join(exe));
        runnable(&b.join(exe));
        let path = path_of(&[&a, &b]);
        assert_eq!(
            search_path("tool", Some(&path), Some(OsStr::new(".EXE;.CMD"))),
            Some(a.join(exe))
        );
    }

    /// 無ければ None（空の PATH・PATH 未設定も含む）。
    #[test]
    fn missing_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        let path = path_of(&[tmp.path()]);
        assert_eq!(
            search_path("tool", Some(&path), Some(OsStr::new(".EXE"))),
            None
        );
        assert_eq!(search_path("tool", None, None), None);
    }

    /// Windows: npm が置く拡張子なしのシェルスクリプトは選ばず、`.cmd` を採る。
    #[cfg(windows)]
    #[test]
    fn windows_prefers_pathext_over_extensionless_script() {
        let tmp = tempfile::tempdir().unwrap();
        runnable(&tmp.path().join("codex"));
        runnable(&tmp.path().join("codex.cmd"));
        let path = path_of(&[tmp.path()]);
        assert_eq!(
            search_path(
                "codex",
                Some(&path),
                Some(OsStr::new(".COM;.EXE;.BAT;.CMD"))
            ),
            Some(tmp.path().join("codex.cmd"))
        );
    }

    /// Windows: PATHEXT の順に試す（`.EXE` が `.CMD` より前なら `.exe`）。PATHEXT 未設定でも既定で探せる。
    #[cfg(windows)]
    #[test]
    fn windows_follows_pathext_order_and_default() {
        let tmp = tempfile::tempdir().unwrap();
        runnable(&tmp.path().join("claude.cmd"));
        runnable(&tmp.path().join("claude.exe"));
        let path = path_of(&[tmp.path()]);
        assert_eq!(
            search_path("claude", Some(&path), Some(OsStr::new(".EXE;.CMD"))),
            Some(tmp.path().join("claude.exe"))
        );
        assert_eq!(
            search_path("claude", Some(&path), None),
            Some(tmp.path().join("claude.exe"))
        );
    }

    /// Unix: 実行ビットの無いファイル・ディレクトリは選ばない。
    #[cfg(unix)]
    #[test]
    fn unix_requires_executable_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::write(a.join("tool"), b"x").unwrap(); // 実行ビット無し
        fs::create_dir_all(b.join("tool")).unwrap(); // 同名ディレクトリ
        let c = tmp.path().join("c");
        runnable(&c.join("tool"));
        let path = path_of(&[&a, &b, &c]);
        assert_eq!(search_path("tool", Some(&path), None), Some(c.join("tool")));
    }

    #[test]
    fn first_existing_skips_missing_and_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("dir");
        fs::create_dir_all(&dir).unwrap();
        let real = tmp.path().join("real");
        runnable(&real);
        assert_eq!(
            first_existing([tmp.path().join("none"), dir, real.clone()]),
            Some(real)
        );
        assert_eq!(first_existing([tmp.path().join("none")]), None);
    }

    /// Codex アプリ同梱の CLI: 版ごとのディレクトリのうち最新を採る。
    #[test]
    fn newest_in_subdirs_picks_latest() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("aaa/codex.exe");
        let new = tmp.path().join("bbb/codex.exe");
        runnable(&old);
        runnable(&new);
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(past)
            .unwrap();
        fs::create_dir_all(tmp.path().join("ccc")).unwrap(); // 中身の無い版
        assert_eq!(newest_in_subdirs(tmp.path(), "codex.exe"), Some(new));
        assert_eq!(
            newest_in_subdirs(&tmp.path().join("none"), "codex.exe"),
            None
        );
    }
}
