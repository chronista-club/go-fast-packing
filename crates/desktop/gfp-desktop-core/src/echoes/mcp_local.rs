use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::mcp_auth::McpInject;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const SERVER_NAME: &str = "gfp-estimate";

#[cfg(windows)]
pub const BIN_NAME: &str = "gfp-estimate.exe";
#[cfg(not(windows))]
pub const BIN_NAME: &str = "gfp-estimate";
pub const ENV_BIN: &str = "GFP_ESTIMATE_BIN";

pub const PLAN_SERVER_NAME: &str = "gfp-plan";
#[cfg(windows)]
pub const PLAN_BIN_NAME: &str = "gfp-plan.exe";
#[cfg(not(windows))]
pub const PLAN_BIN_NAME: &str = "gfp-plan";
pub const ENV_PLAN_BIN: &str = "GFP_PLAN_BIN";

pub const LAW_SERVER_NAME: &str = "gfp-law";
#[cfg(windows)]
pub const LAW_BIN_NAME: &str = "gfp-law.exe";
#[cfg(not(windows))]
pub const LAW_BIN_NAME: &str = "gfp-law";
pub const ENV_LAW_BIN: &str = "GFP_LAW_BIN";
pub const ENV_HOURITSU_DIR: &str = "GFP_HOURITSU_DIR";
pub const SUPPORT_BIN_REL: &str = "bin";

pub const MUTATING_TOOLS: &[&str] = &[
    "CreateSession",
    "AddItem",
    "UpdateItem",
    "DeleteItem",
    "AddDocument",
    "UpdateDocument",
    "UpdateSession",
    "DeleteSession",
    "DeleteDocument",
    "ExportCsv",
];

pub fn is_estimate_mutation(tool_name: &str) -> bool {
    matches!(split_tool(tool_name), Some((server, tool)) if server == SERVER_NAME && MUTATING_TOOLS.contains(&tool))
}

pub fn is_estimate_mutation_call(tool_name: &str, input: &serde_json::Value) -> bool {
    is_estimate_mutation(tool_name)
        || matches!(
            split_acp_tool(tool_name, input, SERVER_NAME),
            Some((server, tool)) if server == SERVER_NAME && MUTATING_TOOLS.contains(&tool)
        )
}

pub const PLAN_MUTATING_TOOLS: &[&str] = &[
    "plan_write",
    "plan_patch",
    "plan_render",
    "plan_export",
    "plan_trace",
    "plan_unfold",
];

pub fn is_plan_mutation(tool_name: &str) -> bool {
    matches!(split_tool(tool_name), Some((server, tool)) if server == PLAN_SERVER_NAME && PLAN_MUTATING_TOOLS.contains(&tool))
}

pub fn is_plan_mutation_call(tool_name: &str, input: &serde_json::Value) -> bool {
    is_plan_mutation(tool_name)
        || matches!(
            split_acp_tool(tool_name, input, PLAN_SERVER_NAME),
            Some((server, tool)) if server == PLAN_SERVER_NAME && PLAN_MUTATING_TOOLS.contains(&tool)
        )
}

fn split_tool(tool_name: &str) -> Option<(&str, &str)> {
    tool_name.strip_prefix("mcp__")?.rsplit_once("__")
}

fn split_acp_tool<'a>(
    tool_name: &'a str,
    input: &'a serde_json::Value,
    server_prefix: &'a str,
) -> Option<(&'a str, &'a str)> {
    let server_from_input = ["ServerName", "server_name", "server"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()));
    let tool_from_input = ["ToolName", "tool_name", "tool"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()));
    if let (Some(server), Some(tool)) = (server_from_input, tool_from_input) {
        return Some((server, tool));
    }
    if let Some(rest) = tool_name.strip_prefix(server_prefix)
        && let Some(tool) = rest
            .strip_prefix('_')
            .or_else(|| rest.strip_prefix(':'))
            .or_else(|| rest.strip_prefix('/'))
    {
        return Some((server_prefix, tool));
    }
    None
}

pub fn candidates(
    env_bin: Option<&str>,
    exe: Option<&Path>,
    support_root: &Path,
    path_var: Option<&str>,
) -> Vec<PathBuf> {
    candidates_for(BIN_NAME, env_bin, exe, support_root, path_var)
}

pub fn candidates_for(
    bin_name: &str,
    env_bin: Option<&str>,
    exe: Option<&Path>,
    support_root: &Path,
    path_var: Option<&str>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = env_bin.map(str::trim).filter(|p| !p.is_empty()) {
        out.push(PathBuf::from(p));
    }
    if let Some(dir) = exe.and_then(Path::parent) {
        out.push(dir.join(bin_name));
    }
    out.push(support_root.join(SUPPORT_BIN_REL).join(bin_name));
    if let Some(path) = path_var {
        for dir in std::env::split_paths(path) {
            if !dir.as_os_str().is_empty() {
                out.push(dir.join(bin_name));
            }
        }
    }
    out
}

pub fn resolve_in<'a>(candidates: impl IntoIterator<Item = &'a PathBuf>) -> Option<PathBuf> {
    candidates
        .into_iter()
        .find(|p| is_executable_file(p))
        .cloned()
}

fn is_executable_file(p: &Path) -> bool {
    let Ok(md) = std::fs::metadata(p) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        md.is_file() && md.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        md.is_file()
    }
}

pub fn resolve_binary(support_root: &Path) -> Option<PathBuf> {
    resolve_named(BIN_NAME, ENV_BIN, support_root)
}

pub fn resolve_plan_binary(support_root: &Path) -> Option<PathBuf> {
    resolve_named(PLAN_BIN_NAME, ENV_PLAN_BIN, support_root)
}

pub fn resolve_law_binary(support_root: &Path) -> Option<PathBuf> {
    resolve_named(LAW_BIN_NAME, ENV_LAW_BIN, support_root)
}

fn resolve_named(bin_name: &str, env_name: &str, support_root: &Path) -> Option<PathBuf> {
    let env_bin = std::env::var(env_name).ok();
    // current_exe() は symlink を解決しないため、symlink 経由の起動でも隣候補がずれないよう canonicalize する。
    let exe = std::env::current_exe()
        .ok()
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p));
    let path_var = std::env::var("PATH").ok();
    resolve_in(&candidates_for(
        bin_name,
        env_bin.as_deref(),
        exe.as_deref(),
        support_root,
        path_var.as_deref(),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InjectTarget<'a> {
    Unlinked,
    Case(&'a Path),
    Unmounted(&'a Path),
}

pub fn inject_target(case_dir: Option<&Path>) -> InjectTarget<'_> {
    match case_dir {
        None => InjectTarget::Unlinked,
        Some(d) if d.is_dir() => InjectTarget::Case(d),
        Some(d) => InjectTarget::Unmounted(d),
    }
}

pub fn estimate_store_dir(case_dir: Option<&Path>, support_root: &Path) -> PathBuf {
    match case_dir {
        Some(c) => super::workspace::case_estimate_dir(c),
        None => support_root.join("estimate"),
    }
}

pub const ENV_CASE_DIR: &str = "GFP_CASE_DIR";

pub fn mcp_config_json(
    server: &str,
    bin: &Path,
    support_root: &Path,
    store_dir: &Path,
    case_dir: Option<&Path>,
) -> String {
    let support_root = support_root
        .canonicalize()
        .unwrap_or_else(|_| support_root.to_path_buf());
    let canonical_case = case_dir.map(|c| c.canonicalize().unwrap_or_else(|_| c.to_path_buf()));
    let store_dir = match (case_dir, canonical_case.as_deref()) {
        (Some(original), Some(canonical)) => store_dir
            .strip_prefix(original)
            .map(|relative| canonical.join(relative))
            .unwrap_or_else(|_| store_dir.to_path_buf()),
        _ => store_dir.to_path_buf(),
    };
    let temporary = support_root.join("estimate").join("mcp-tmp");
    // 子プロセスが継承した親シェルの GFP_ESTIMATE_* で別パスへ誤保存されないよう、各保存先を明示上書きする。
    let mut env = serde_json::json!({
        "GFP_APP_SUPPORT_DIR": support_root.to_string_lossy(),
        "GFP_ESTIMATE_STORE_PATH": store_dir.join("sessions.kdl").to_string_lossy(),
        "GFP_ESTIMATE_DOCS_PATH": support_root.join("estimate").join("docs").to_string_lossy(),
        "GFP_DELIVERY_STORE_PATH": store_dir.join("deliveries.jsonl").to_string_lossy(),
        "GFP_CASE_DIR": canonical_case.as_deref().map(|c| c.to_string_lossy()).unwrap_or_default(),
    });
    let (command, args) = estimate_stdio_command(bin, &support_root, canonical_case.as_deref());
    if canonical_case.is_some() {
        env["TMPDIR"] = serde_json::json!(temporary);
        env["XDG_CACHE_HOME"] = serde_json::json!(temporary.join("cache"));
        env["GFP_MCP_TEMP_DIR"] = serde_json::json!(temporary);
    }
    serde_json::json!({
        "mcpServers": {
            server: { "type": "stdio", "command": command, "args": args, "env": env }
        }
    })
    .to_string()
}

fn estimate_stdio_command(
    bin: &Path,
    support: &Path,
    case: Option<&Path>,
) -> (String, Vec<String>) {
    #[cfg(target_os = "macos")]
    if let Some(case) = case {
        let roots = [
            case.join("GFP"),
            support.join("estimate/docs"),
            support.join("locks"),
            support.join("estimate/mcp-tmp"),
        ];
        let exclusions = roots
            .iter()
            .map(|path| {
                format!(
                    "(require-not (subpath {}))",
                    serde_json::to_string(&path.to_string_lossy()).unwrap()
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        let parent = serde_json::to_string(&support.join("estimate").to_string_lossy()).unwrap();
        let profile = format!(
            "(version 1)\n(allow default)\n(deny network*)\n(deny file-write* (require-all {exclusions} (require-not (literal {parent})) (require-not (literal \"/dev/null\"))))\n"
        );
        return (
            "/usr/bin/sandbox-exec".into(),
            vec![
                "-p".into(),
                profile,
                bin.to_string_lossy().into_owned(),
                "--mcp-stdio".into(),
            ],
        );
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (support, case);
    (
        bin.to_string_lossy().into_owned(),
        vec!["--mcp-stdio".into()],
    )
}

pub fn probe_version(bin: &Path) -> Option<String> {
    use std::process::Stdio;
    let mut child = crate::proc::command(bin)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                break;
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    use std::io::Read;
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    parse_version_line(&out)
}

pub fn parse_version_line(out: &str) -> Option<String> {
    out.lines()
        .next()?
        .split_whitespace()
        .last()
        .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_string)
}

pub fn version_ok(reported: Option<&str>) -> Option<bool> {
    reported.map(|v| v == APP_VERSION)
}

pub fn inject(bin: &Path, support_root: &Path, case_dir: Option<&Path>) -> McpInject {
    inject_with_plan(bin, None, support_root, case_dir)
}

pub fn inject_with_plan(
    bin: &Path,
    plan_bin: Option<&Path>,
    support_root: &Path,
    case_dir: Option<&Path>,
) -> McpInject {
    inject_with_plan_and_law(bin, plan_bin, None, support_root, case_dir)
}

pub fn inject_with_plan_and_law(
    bin: &Path,
    plan_bin: Option<&Path>,
    law_bin: Option<&Path>,
    support_root: &Path,
    case_dir: Option<&Path>,
) -> McpInject {
    inject_available(Some(bin), plan_bin, law_bin, support_root, case_dir)
        .expect("estimate_bin が Some なので必ず 1 サーバ以上注入される")
}

pub fn inject_available(
    estimate_bin: Option<&Path>,
    plan_bin: Option<&Path>,
    law_bin: Option<&Path>,
    support_root: &Path,
    case_dir: Option<&Path>,
) -> Option<McpInject> {
    let mut config = if let Some(bin) = estimate_bin {
        let store_dir = estimate_store_dir(case_dir, support_root);
        serde_json::from_str::<serde_json::Value>(&mcp_config_json(
            SERVER_NAME,
            bin,
            support_root,
            &store_dir,
            case_dir,
        ))
        .expect("mcp_config_json は JSON")
    } else {
        serde_json::json!({ "mcpServers": {} })
    };
    if let (Some(plan), Some(case)) = (plan_bin, case_dir) {
        config["mcpServers"][PLAN_SERVER_NAME] = plan_server_json(plan, case);
    }
    if let Some(law) = law_bin {
        config["mcpServers"][LAW_SERVER_NAME] = law_server_json(law, support_root);
    }
    if config["mcpServers"]
        .as_object()
        .is_none_or(serde_json::Map::is_empty)
    {
        return None;
    }
    Some(McpInject {
        mcp_config_json: config.to_string(),
    })
}

pub fn plan_server_json(plan_bin: &Path, case_dir: &Path) -> serde_json::Value {
    serde_json::json!({
        "type": "stdio",
        "command": plan_bin.to_string_lossy(),
        "args": ["--mcp-stdio"],
        "env": { ENV_CASE_DIR: case_dir.to_string_lossy() },
    })
}

pub fn law_server_json(law_bin: &Path, support_root: &Path) -> serde_json::Value {
    let support_root = support_root
        .canonicalize()
        .unwrap_or_else(|_| support_root.to_path_buf());
    serde_json::json!({
        "type": "stdio",
        "command": law_bin.to_string_lossy(),
        "args": ["--mcp-stdio"],
        "env": {
            "GFP_APP_SUPPORT_DIR": support_root.to_string_lossy(),
            ENV_HOURITSU_DIR: support_root.join("houritsu").to_string_lossy(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_order() {
        let path_var = std::env::join_paths(["/usr/local/bin", "/opt/bin"]).unwrap();
        let c = candidates(
            Some("/explicit/gfp-estimate"),
            Some(Path::new("/app/Contents/MacOS/gfp-app")),
            Path::new("/support"),
            path_var.to_str(),
        );
        assert_eq!(
            c,
            vec![
                PathBuf::from("/explicit/gfp-estimate"),
                PathBuf::from("/app/Contents/MacOS").join(BIN_NAME),
                PathBuf::from("/support/bin").join(BIN_NAME),
                PathBuf::from("/usr/local/bin").join(BIN_NAME),
                PathBuf::from("/opt/bin").join(BIN_NAME),
            ]
        );
        let c = candidates(Some("  "), None, Path::new("/s"), None);
        assert_eq!(c, vec![PathBuf::from("/s/bin").join(BIN_NAME)]);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_picks_first_existing_executable() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("missing/gfp-estimate");
        let dir = tmp.path().join("dir");
        std::fs::create_dir_all(&dir).unwrap();
        let plain = tmp.path().join("plain");
        std::fs::write(&plain, "#!/bin/sh\n").unwrap();
        let exec = tmp.path().join("exec");
        std::fs::write(&exec, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exec, std::fs::Permissions::from_mode(0o755)).unwrap();

        let cands = vec![missing, dir, plain, exec.clone()];
        assert_eq!(resolve_in(&cands), Some(exec));
        assert_eq!(resolve_in(&cands[..3]), None);
    }

    #[test]
    fn version_line_and_match() {
        assert_eq!(
            parse_version_line("gfp-estimate 0.3.2\n").as_deref(),
            Some("0.3.2")
        );
        assert_eq!(parse_version_line("").as_deref(), None);
        assert_eq!(
            parse_version_line("Error: AUTH0_DOMAIN 未設定").as_deref(),
            None,
            "旧バイナリの出力は版にしない"
        );
        assert_eq!(version_ok(Some(APP_VERSION)), Some(true));
        assert_eq!(version_ok(Some("0.0.1")), Some(false));
        assert_eq!(version_ok(None), None, "不明は判定しない");
    }

    #[cfg(unix)]
    #[test]
    fn probe_gives_up_on_hanging_binary() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let hang = tmp.path().join("hang");
        std::fs::write(&hang, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&hang, std::fs::Permissions::from_mode(0o755)).unwrap();
        let t = Instant::now();
        assert_eq!(probe_version(&hang), None);
        assert!(t.elapsed() < Duration::from_secs(5), "2 秒で kill する");

        let ok = tmp.path().join("ok");
        std::fs::write(&ok, "#!/bin/sh\necho gfp-estimate 9.9.9\n").unwrap();
        std::fs::set_permissions(&ok, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(probe_version(&ok).as_deref(), Some("9.9.9"));
    }

    #[test]
    fn injected_store_points_to_the_kdl_document() {
        use gfp_case_store::{codec::Kind, store::CaseFile};
        let dir = tempfile::tempdir().unwrap();
        let file = CaseFile::new(dir.path().join("sessions.kdl"), Kind::Sessions)
            .with_locks(dir.path().join("locks"));
        file.save(&serde_json::json!({"version":6,"sessions":{}}))
            .unwrap();
        let before = std::fs::read(file.kdl_path()).unwrap();
        let config: serde_json::Value = serde_json::from_str(&mcp_config_json(
            SERVER_NAME,
            Path::new("/dummy/gfp-estimate"),
            dir.path(),
            dir.path(),
            None,
        ))
        .unwrap();
        let injected = Path::new(
            config["mcpServers"][SERVER_NAME]["env"]["GFP_ESTIMATE_STORE_PATH"]
                .as_str()
                .unwrap(),
        );
        assert!(injected.ends_with("sessions.kdl"));
        assert_eq!(std::fs::read(injected).unwrap(), before);
        assert_eq!(std::fs::read(file.kdl_path()).unwrap(), before);
        assert!(
            CaseFile::new(injected, Kind::Sessions)
                .with_locks(dir.path().join("locks"))
                .read()
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn config_json_is_stdio_without_key() {
        let support = Path::new("/Users/x/Library/Application Support/works.gfp.app");
        let json = mcp_config_json(
            SERVER_NAME,
            Path::new("/Applications/GFP.app/Contents/MacOS/gfp-estimate"),
            support,
            &estimate_store_dir(None, support),
            None,
        );
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let s = &v["mcpServers"]["gfp-estimate"];
        assert_eq!(s["type"], "stdio");
        assert_eq!(
            s["command"],
            "/Applications/GFP.app/Contents/MacOS/gfp-estimate"
        );
        assert_eq!(s["args"], serde_json::json!(["--mcp-stdio"]));
        assert_eq!(
            s["env"]["GFP_APP_SUPPORT_DIR"],
            "/Users/x/Library/Application Support/works.gfp.app"
        );
        let store = support.join("estimate").join("sessions.kdl");
        let docs_dir = support.join("estimate").join("docs");
        assert_eq!(
            s["env"]["GFP_ESTIMATE_STORE_PATH"],
            store.to_string_lossy().as_ref()
        );
        assert_eq!(
            s["env"]["GFP_ESTIMATE_DOCS_PATH"],
            docs_dir.to_string_lossy().as_ref()
        );
        assert!(s.get("headersHelper").is_none(), "helper は無い");
        assert!(s.get("url").is_none());
        assert!(
            s["env"]["GFP_CASE_DIR"] == "",
            "未紐付けでは案件フォルダを渡さない（積算 MCP は従来どおり原本コピー）"
        );

        let inj = inject(Path::new("/b/gfp-estimate"), Path::new("/s"), None);
        assert!(inj.mcp_config_json.contains("--mcp-stdio"));
    }

    #[test]
    fn plan_mutations_are_recognized_by_server_and_tool() {
        assert!(is_plan_mutation("mcp__gfp-plan__plan_write"));
        assert!(is_plan_mutation("mcp__gfp-plan__plan_render"));
        assert!(
            is_plan_mutation("mcp__gfp-plan__plan_trace"),
            "下図の取り込みも文書を変える"
        );
        assert!(
            is_plan_mutation("mcp__gfp-plan__plan_unfold"),
            "平面から展開図を起こすのも文書を変える"
        );
        assert!(!is_plan_mutation("mcp__gfp-plan__plan_read"), "読むだけ");
        assert!(
            !is_plan_mutation("mcp__gfp-estimate__AddItem"),
            "積算の tool は積算側"
        );
        assert!(!is_estimate_mutation("mcp__gfp-plan__plan_write"));
        assert!(!is_plan_mutation("plan_write"), "prefix が無い");
    }

    #[test]
    fn plan_server_is_added_only_with_binary_and_case() {
        let support = Path::new("/s");
        let case = Path::new("/Users/x/Box/青葉邸");
        let both = inject_with_plan(
            Path::new("/b/gfp-estimate"),
            Some(Path::new("/b/gfp-plan")),
            support,
            Some(case),
        );
        let v: serde_json::Value = serde_json::from_str(&both.mcp_config_json).unwrap();
        let plan = &v["mcpServers"]["gfp-plan"];
        assert_eq!(plan["type"], "stdio");
        assert_eq!(plan["command"], "/b/gfp-plan");
        assert_eq!(plan["args"], serde_json::json!(["--mcp-stdio"]));
        assert_eq!(plan["env"]["GFP_CASE_DIR"], case.to_string_lossy().as_ref());
        assert!(
            v["mcpServers"]["gfp-estimate"].is_object(),
            "積算 MCP は残る"
        );

        let no_case = inject_with_plan(
            Path::new("/b/gfp-estimate"),
            Some(Path::new("/b/gfp-plan")),
            support,
            None,
        );
        let v: serde_json::Value = serde_json::from_str(&no_case.mcp_config_json).unwrap();
        assert!(
            v["mcpServers"].get("gfp-plan").is_none(),
            "案件フォルダが無ければ入れない"
        );

        let no_bin = inject_with_plan(Path::new("/b/gfp-estimate"), None, support, Some(case));
        let v: serde_json::Value = serde_json::from_str(&no_bin.mcp_config_json).unwrap();
        assert!(
            v["mcpServers"].get("gfp-plan").is_none(),
            "バイナリが無ければ積算だけ"
        );

        let with_law = inject_with_plan_and_law(
            Path::new("/b/gfp-estimate"),
            None,
            Some(Path::new("/b/gfp-law")),
            support,
            None,
        );
        let v: serde_json::Value = serde_json::from_str(&with_law.mcp_config_json).unwrap();
        let law = &v["mcpServers"]["gfp-law"];
        assert_eq!(law["type"], "stdio");
        assert_eq!(law["command"], "/b/gfp-law");
        assert_eq!(law["args"], serde_json::json!(["--mcp-stdio"]));
        assert_eq!(
            law["env"]["GFP_HOURITSU_DIR"],
            support.join("houritsu").to_string_lossy().as_ref()
        );
    }

    #[test]
    fn unmounted_case_folder_is_not_injected() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(inject_target(None), InjectTarget::Unlinked);
        assert_eq!(
            inject_target(Some(tmp.path())),
            InjectTarget::Case(tmp.path())
        );
        let gone = tmp.path().join("Box/未マウント");
        assert_eq!(inject_target(Some(&gone)), InjectTarget::Unmounted(&gone));
    }

    #[test]
    fn sessions_live_in_case_folder_but_originals_stay_on_machine() {
        let support = Path::new("/Users/x/Library/Application Support/works.gfp.app");
        let case = Path::new("/Users/x/Box/架空製作所第1工場");
        assert_eq!(
            estimate_store_dir(Some(case), support),
            PathBuf::from("/Users/x/Box/架空製作所第1工場/GFP/estimate")
        );
        assert_eq!(
            estimate_store_dir(None, support),
            PathBuf::from("/Users/x/Library/Application Support/works.gfp.app/estimate")
        );

        let inj = inject(Path::new("/b/gfp-estimate"), support, Some(case));
        let v: serde_json::Value = serde_json::from_str(&inj.mcp_config_json).unwrap();
        let env = &v["mcpServers"]["gfp-estimate"]["env"];
        let case_store = case.join("GFP").join("estimate").join("sessions.kdl");
        let machine_docs = support.join("estimate").join("docs");
        assert_eq!(
            env["GFP_ESTIMATE_STORE_PATH"],
            case_store.to_string_lossy().as_ref(),
            "セッションは案件に属する"
        );
        assert_eq!(
            env["GFP_ESTIMATE_DOCS_PATH"],
            machine_docs.to_string_lossy().as_ref(),
            "原本コピーはマシン側（案件フォルダ外の PDF と旧データ用）"
        );
        assert_eq!(
            env["GFP_CASE_DIR"], "/Users/x/Box/架空製作所第1工場",
            "案件フォルダ（gfp-estimate case_sources::ENV_CASE_DIR と同じ名前）"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn boundary_case_estimate_uses_os_write_sandbox_and_pins_delivery_path() {
        let case = Path::new("/case");
        let support = Path::new("/support");
        let value: serde_json::Value = serde_json::from_str(&mcp_config_json(
            SERVER_NAME,
            Path::new("/bin/gfp-estimate"),
            support,
            &case.join("GFP/estimate"),
            Some(case),
        ))
        .unwrap();
        let server = &value["mcpServers"][SERVER_NAME];
        assert_eq!(server["command"], "/usr/bin/sandbox-exec");
        assert_eq!(
            server["env"]["GFP_DELIVERY_STORE_PATH"],
            "/case/GFP/estimate/deliveries.jsonl"
        );
        assert_eq!(server["env"]["TMPDIR"], "/support/estimate/mcp-tmp");
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "uses an explicitly supplied disposable MCP fixture"]
    fn boundary_emit_fixture_config() {
        let root = std::path::PathBuf::from(
            std::env::var("GFP_BOUNDARY_FIXTURE_ROOT").expect("fixture root"),
        );
        let binary = std::path::PathBuf::from(
            std::env::var("GFP_BOUNDARY_ESTIMATE_BIN").expect("fixture binary"),
        );
        let case = root.join("case");
        let config = mcp_config_json(
            SERVER_NAME,
            &binary,
            &root.join("support"),
            &case.join("GFP/estimate"),
            Some(&case),
        );
        println!("GFP_BOUNDARY_CONFIG={config}");
    }

    #[test]
    fn estimate_mutation_tools_are_recognized_by_name() {
        for t in MUTATING_TOOLS {
            assert!(
                is_estimate_mutation(&format!("mcp__gfp-estimate__{t}")),
                "{t}"
            );
        }
        for t in [
            "mcp__gfp-estimate__GetSession",
            "mcp__gfp-estimate__ListSessions",
            "mcp__gfp-estimate__RenderRegion",
            "mcp__creo-memories__AddItem",
            "AddItem",
            "Bash",
            "mcp__gfp-estimate__",
            "",
        ] {
            assert!(!is_estimate_mutation(t), "{t}");
        }
    }

    #[test]
    fn mutation_call_recognizes_acp_and_call_mcp_tool_forms() {
        assert!(is_estimate_mutation_call(
            "gfp-estimate_CreateSession",
            &serde_json::json!({})
        ));
        assert!(is_estimate_mutation_call(
            "call_mcp_tool",
            &serde_json::json!({
                "ServerName": "gfp-estimate",
                "ToolName": "AddItem"
            })
        ));
        assert!(!is_estimate_mutation_call(
            "call_mcp_tool",
            &serde_json::json!({
                "ServerName": "gfp-estimate",
                "ToolName": "GetSession"
            })
        ));
        assert!(is_plan_mutation_call(
            "gfp-plan_plan_write",
            &serde_json::json!({})
        ));
        assert!(is_plan_mutation_call(
            "call_mcp_tool",
            &serde_json::json!({
                "ServerName": "gfp-plan",
                "ToolName": "plan_patch"
            })
        ));
        assert!(!is_plan_mutation_call(
            "call_mcp_tool",
            &serde_json::json!({
                "ServerName": "gfp-plan",
                "ToolName": "plan_read"
            })
        ));
    }
}
