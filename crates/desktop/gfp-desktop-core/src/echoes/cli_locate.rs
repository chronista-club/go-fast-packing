use std::ffi::OsStr;
use std::path::{Path, PathBuf};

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

fn file_names(name: &str, pathext: Option<&OsStr>) -> Vec<String> {
    if !cfg!(windows) {
        let _ = pathext;
        return vec![name.to_string()];
    }
    let exts = pathext
        .and_then(OsStr::to_str)
        .unwrap_or(".COM;.EXE;.BAT;.CMD");
    exts.split(';')
        .map(str::trim)
        .filter(|e| e.starts_with('.') && e.len() > 1)
        .map(|e| format!("{name}{}", e.to_ascii_lowercase()))
        .collect()
}

pub fn on_path(name: &str) -> Option<PathBuf> {
    search_path(
        name,
        std::env::var_os("PATH").as_deref(),
        std::env::var_os("PATHEXT").as_deref(),
    )
}

pub fn first_existing(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|p| is_runnable(p))
}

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

    #[cfg(unix)]
    #[test]
    fn unix_requires_executable_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::write(a.join("tool"), b"x").unwrap();
        fs::create_dir_all(b.join("tool")).unwrap();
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
        fs::create_dir_all(tmp.path().join("ccc")).unwrap();
        assert_eq!(newest_in_subdirs(tmp.path(), "codex.exe"), Some(new));
        assert_eq!(
            newest_in_subdirs(&tmp.path().join("none"), "codex.exe"),
            None
        );
    }
}
