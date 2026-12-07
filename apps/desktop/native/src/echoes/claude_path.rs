//! claude CLI パス解決 — VP `agent::get_claude_cli_path` の GFP-local 移植（seam①）。
//!
//! GUI ランチャー（Dock / Finder から起動した .app）はシェルプロファイルを読まないため
//! PATH に `~/.local/bin` 等が含まれないことがある。well-known locations への
//! フォールバックで確実に CLI を見つける。
//!
//! docs/DESKTOP-APP.md §4 の二層モデル（claude CLI 導入済 → ChatWindow フル /
//! 未導入 → 従来 MCP 案内）の「検出」もここが土台になる（[`is_installed`]）。
//!
//! 探し方は [`super::cli_locate`]（`which` を起こさず PATH を自前で走査。Windows 対応）。

use std::path::PathBuf;

use super::cli_locate;

/// claude CLI の実行パスを解決する。
///
/// 1. `config_path` 指定があればそれ
/// 2. PATH で見つかればそのパス
/// 3. well-known locations のフォールバック
/// 4. いずれも無ければ `"claude"`（PATH に委ねる）
pub fn resolve(config_path: Option<&str>) -> String {
    // 1. 設定で指定されていればそれを使用
    if let Some(path) = config_path {
        return path.to_string();
    }
    // 2〜3. PATH → well-known
    locate()
        .map(|p| p.display().to_string())
        // 4. 見つからなければデフォルト（PATH に委ねる）
        .unwrap_or_else(|| "claude".to_string())
}

/// claude CLI が実機に存在するか（二層モデルの分岐判定に使う）。
/// 見つからない場合のみ `false`（= 未導入。従来 MCP 案内へ）。
pub fn is_installed() -> bool {
    locate().is_some()
}

/// PATH → well-known の順に実体を探す。
fn locate() -> Option<PathBuf> {
    cli_locate::on_path("claude").or_else(|| cli_locate::first_existing(well_known_candidates()))
}

/// フォールバック探索する well-known パス群。
fn well_known_candidates() -> Vec<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    if cfg!(windows) {
        let mut v = vec![home.join(".local").join("bin").join("claude.exe")]; // 公式インストーラー
        if let Some(appdata) = dirs::config_dir() {
            v.push(appdata.join("npm").join("claude.cmd")); // npm -g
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
        // config 無しでも必ず何か（最低 "claude"）を返す。
        assert!(!resolve(None).is_empty());
    }

    /// Windows の既知パスは起動できる拡張子付き（`$HOME/.local/bin/claude` のような Unix 形を探さない）。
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
