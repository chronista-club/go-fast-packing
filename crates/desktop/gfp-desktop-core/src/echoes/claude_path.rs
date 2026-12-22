use std::path::PathBuf;

use super::cli_locate;

pub fn resolve(config_path: Option<&str>) -> String {
    if let Some(path) = config_path {
        return path.to_string();
    }
    locate()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "claude".to_string())
}

pub fn is_installed() -> bool {
    locate().is_some()
}

// Finder / Dock 起動の .app はシェルプロファイルを読まず PATH に ~/.local/bin 等が入らないため既知パスも探す。
fn locate() -> Option<PathBuf> {
    cli_locate::on_path("claude").or_else(|| cli_locate::first_existing(well_known_candidates()))
}

fn well_known_candidates() -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    if cfg!(windows) {
        let mut v = vec![home.join(".local").join("bin").join("claude.exe")];
        if let Some(appdata) = dirs::config_dir() {
            v.push(appdata.join("npm").join("claude.cmd"));
        }
        return v;
    }
    vec![
        home.join(".local/bin/claude"),
        home.join(".claude/local/claude"),
        PathBuf::from("/usr/local/bin/claude"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_path_takes_precedence() {
        assert_eq!(resolve(Some("/opt/custom/claude")), "/opt/custom/claude");
    }

    #[test]
    fn resolve_returns_nonempty() {
        assert!(!resolve(None).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn windows_candidates_are_windows_executables() {
        let c = well_known_candidates();
        assert!(
            c.iter().any(|p| p.ends_with(".local/bin/claude.exe")),
            "{c:?}"
        );
        for p in &c {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            assert!(matches!(ext, "exe" | "cmd"), "{p:?}");
        }
    }
}
