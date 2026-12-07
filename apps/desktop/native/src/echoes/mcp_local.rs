//! ローカル stdio MCP（`gfp-estimate` / `gfp-plan` / `gfp-law`）の解決と注入（`docs/LOCAL-FIRST.md`）。
//!
//! `gfp-app` が手元の `gfp-estimate --mcp-stdio` 等を Agent CLI に注入する。
//! 図面は案件フォルダにあるまま直接読み、セッションもマシンの中に残る。
//! 外部 API キーやクラウドログインは不要。
//!
//! ## sandbox との関係（2026-09-02 実測）
//!
//! claude の sandbox（`host.rs::sandbox_settings_json`、書き込みは cwd と一時 dir のみ）は
//! **Bash に掛かり、claude が spawn する MCP サーバには掛からない**。sandbox 有効のまま
//! stdio の積算サーバが cwd 外の app support dir へ `sessions.kdl` と原本を書け、案件フォルダの
//! PDF を読めた。したがって L-1 はデータ置き場を動かさずに成立する（置き場の移動は L-2）。
//!
//! data / calculations / actions:
//! - data: [`McpMode`]
//! - calculations: [`candidates`] / [`resolve_in`] / sandbox の許可パス組立
//! - actions: [`resolve_binary`] / [`mcp_config_json`] / [`inject`]（env・fs と起動元のパス解決）

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::mcp_auth::McpInject;

/// gfp-app 自身の版。`gfp-estimate` は `version.workspace` で必ず同じ版なので、
/// `--version` の応答がこれと違えば別の場所の古いバイナリを掴んでいる。
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// 注入する MCP サーバ名。GUI の「積算 MCP」行は prefix `gfp-estimate` で拾う
/// （`apps/desktop/ui/src/echoes.ts::GFP_MCP_SERVER_PREFIX`）ので live の回転名と同じ prefix にする。
/// tool 名は `mcp__gfp-estimate__ListSessions` 等。
pub const SERVER_NAME: &str = "gfp-estimate";
/// 積算エンジンのバイナリのファイル名。Windows は実体が `gfp-estimate.exe` なので、
/// 拡張子込みで持つ（隣 / app support / PATH のどの候補でも実体名と一致させる）。
#[cfg(windows)]
pub const BIN_NAME: &str = "gfp-estimate.exe";
#[cfg(not(windows))]
pub const BIN_NAME: &str = "gfp-estimate";
/// バイナリの置き場を明示する env（開発用。`target/debug/gfp-estimate` 等）。
pub const ENV_BIN: &str = "GFP_ESTIMATE_BIN";
/// 図面 MCP（`gfp-plan --mcp-stdio`、design 16）。積算 MCP と同じ探索順で隣から見つけ、
/// 案件フォルダが紐付いているときだけ 2 本目のサーバとして注入する（文書は `<案件>/GFP/plan.gfp`）。
pub const PLAN_SERVER_NAME: &str = "gfp-plan";
#[cfg(windows)]
pub const PLAN_BIN_NAME: &str = "gfp-plan.exe";
#[cfg(not(windows))]
pub const PLAN_BIN_NAME: &str = "gfp-plan";
/// 図面 MCP のバイナリを明示する env（開発用）。
pub const ENV_PLAN_BIN: &str = "GFP_PLAN_BIN";
/// 日本法令 MCP（`gfp-law --mcp-stdio`、design 45）。積算 MCP と同じ探索順で隣から見つけ、
/// 案件フォルダの有無に依らずローカルモードで注入する（コーパスは `<support_root>/houritsu`）。
pub const LAW_SERVER_NAME: &str = "gfp-law";
#[cfg(windows)]
pub const LAW_BIN_NAME: &str = "gfp-law.exe";
#[cfg(not(windows))]
pub const LAW_BIN_NAME: &str = "gfp-law";
/// 法令 MCP のバイナリを明示する env（開発用）。
pub const ENV_LAW_BIN: &str = "GFP_LAW_BIN";
/// 法令コーパス（`houritsu`）の置き場を渡す env（`gfp_law::corpus::ENV_HOURITSU_DIR` と同じ値）。
pub const ENV_HOURITSU_DIR: &str = "GFP_HOURITSU_DIR";
/// 注入モードの env。`local`（既定）/ `live`。
pub const ENV_MODE: &str = "GFP_APP_MCP_MODE";
/// app support dir 配下のバイナリ置き場（`docs/PROJECT-LAYOUT.md` §3.2 の `bin/`）。
pub const SUPPORT_BIN_REL: &str = "bin";

/// 積算セッション / 納品台帳を**変える** tool（S3、`docs/PANE-MECHANISM.md` §4）。結果が返ったら
/// 案件フォルダの事実（工程 + 明細）を読み直して GUI へ配る = local-first の SessionChanged。
/// 読み取り系（GetSession / ListSessions / GetExtract / IndexSheets / ExtractTable / RenderRegion）と
/// GenerateApiKey は含めない。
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

/// engine の tool 名（`mcp__<server>__<Tool>`）が積算 MCP の変更系 tool か（純関数）。
/// server は [`SERVER_NAME`] を prefix に持つもの（live の回転名 `gfp-estimate-…` も同じ prefix）。
pub fn is_estimate_mutation(tool_name: &str) -> bool {
    matches!(split_tool(tool_name), Some((server, tool)) if server.starts_with(SERVER_NAME) && MUTATING_TOOLS.contains(&tool))
}

/// engine の tool 呼出し（name + input）が積算 MCP の変更系 tool か（純関数、design 44）。
///
/// `mcp__<server>__<Tool>` に加え、ACP / Gemini の `<server>_<Tool>` や
/// `call_mcp_tool`（`input.ServerName` / `input.ToolName`）も判定する。
pub fn is_estimate_mutation_call(tool_name: &str, input: &serde_json::Value) -> bool {
    is_estimate_mutation(tool_name)
        || matches!(
            split_acp_tool(tool_name, input, SERVER_NAME),
            Some((server, tool)) if server.starts_with(SERVER_NAME) && MUTATING_TOOLS.contains(&tool)
        )
}

/// 図面 MCP（`gfp-plan`、design 16）の、案件フォルダの `GFP/` を**変える** tool。結果が返ったら
/// 図面の事実（`plan.gfp` と `plan-<階>.svg`）を読み直して GUI へ配る（積算の SessionChanged と同型）。
pub const PLAN_MUTATING_TOOLS: &[&str] = &[
    "plan_write",
    "plan_patch",
    "plan_render",
    "plan_export",
    "plan_trace",
    "plan_unfold",
];

/// engine の tool 名が図面 MCP の変更系 tool か（純関数）。
pub fn is_plan_mutation(tool_name: &str) -> bool {
    matches!(split_tool(tool_name), Some((server, tool)) if server == PLAN_SERVER_NAME && PLAN_MUTATING_TOOLS.contains(&tool))
}

/// engine の tool 呼出し（name + input）が図面 MCP の変更系 tool か（純関数、design 44）。
pub fn is_plan_mutation_call(tool_name: &str, input: &serde_json::Value) -> bool {
    is_plan_mutation(tool_name)
        || matches!(
            split_acp_tool(tool_name, input, PLAN_SERVER_NAME),
            Some((server, tool)) if server == PLAN_SERVER_NAME && PLAN_MUTATING_TOOLS.contains(&tool)
        )
}

/// `mcp__<server>__<tool>` を (server, tool) に割る（純関数）。形が違えば None
fn split_tool(tool_name: &str) -> Option<(&str, &str)> {
    tool_name.strip_prefix("mcp__")?.rsplit_once("__")
}

/// ACP / Gemini の tool 呼出しから `(server, tool)` を取り出す（純関数、design 44）。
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

/// 積算 MCP をどこから使うか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpMode {
    /// 手元の `gfp-estimate --mcp-stdio`（既定）。
    Local,
    /// live の HTTP MCP + API キー（凍結。opt-in）。
    Live,
}

impl McpMode {
    /// env [`ENV_MODE`] から。未設定 / 不明値は Local。
    pub fn from_env() -> Self {
        Self::parse(std::env::var(ENV_MODE).ok().as_deref())
    }

    /// 文字列から（純関数）。`live` だけが Live、それ以外は全部 Local に倒す
    /// （typo で live に落ちて鍵の層が復活するより、local で止まる方が安全）。
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("live") => Self::Live,
            _ => Self::Local,
        }
    }

    pub fn is_local(self) -> bool {
        matches!(self, Self::Local)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Live => "live",
        }
    }
}

/// バイナリの探索候補（純関数）。順に **env 明示 → gfp-app 自身の隣 → app support `bin/` → PATH**。
///
/// - 隣: `cargo build` の `target/debug/` でも、将来の `.app/Contents/MacOS/` でも同じ規則で見つかる
/// - app support `bin/`: Claude Desktop 用に手で置いていた場所（PROJECT-LAYOUT §1.1）。そのまま活きる
/// - PATH: `cargo install` した人向け
pub fn candidates(
    env_bin: Option<&str>,
    exe: Option<&Path>,
    support_root: &Path,
    path_var: Option<&str>,
) -> Vec<PathBuf> {
    candidates_for(BIN_NAME, env_bin, exe, support_root, path_var)
}

/// [`candidates`] のファイル名違い（図面 MCP `gfp-plan` も同じ順で探す）。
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

/// 候補の中で最初に**実在する実行ファイル**を返す。
pub fn resolve_in<'a>(candidates: impl IntoIterator<Item = &'a PathBuf>) -> Option<PathBuf> {
    candidates
        .into_iter()
        .find(|p| is_executable_file(p))
        .cloned()
}

/// 実在する通常ファイルで、unix なら実行ビットが立っているか。
fn is_executable_file(p: &Path) -> bool {
    let Ok(md) = std::fs::metadata(p) else {
        return false;
    };
    if !md.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        md.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// env / 自分の隣 / app support / PATH の順に `gfp-estimate` を探す。
///
/// `current_exe()` は **symlink を解決しない**（macOS は `_NSGetExecutablePath` の値そのまま）。
/// symlink farm（`~/.local/bin/gfp-app` 等）経由で起動すると隣候補がそのディレクトリになり、
/// 別途入っている古い `gfp-estimate` を掴みうるので canonicalize してから隣を見る
/// （レビュー指摘、2026-09-03）。
pub fn resolve_binary(support_root: &Path) -> Option<PathBuf> {
    resolve_named(BIN_NAME, ENV_BIN, support_root)
}

/// 図面 MCP `gfp-plan` を同じ順で探す（env は [`ENV_PLAN_BIN`]）。
pub fn resolve_plan_binary(support_root: &Path) -> Option<PathBuf> {
    resolve_named(PLAN_BIN_NAME, ENV_PLAN_BIN, support_root)
}

/// 法令 MCP `gfp-law` を同じ順で探す（env は [`ENV_LAW_BIN`]）。
pub fn resolve_law_binary(support_root: &Path) -> Option<PathBuf> {
    resolve_named(LAW_BIN_NAME, ENV_LAW_BIN, support_root)
}

fn resolve_named(bin_name: &str, env_name: &str, support_root: &Path) -> Option<PathBuf> {
    let env_bin = std::env::var(env_name).ok();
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

/// 注入先の判定（純関数、L-2）。紐付け済みの案件フォルダが**見つからない**ときは注入しない。
///
/// cwd の fallback（`project_cwd`）は作業場所の退避に過ぎないが、store の fallback は**データが
/// 2 つのファイルに分裂する**（Box 未マウント中に作った積算セッションが、戻った後に UI から消える）。
/// 黙って別の場所に書くより「案件フォルダが見つからないので積算を開けない」と止める方が、
/// 「セッションは案件に属する」という L-2 の趣旨に合う（レビュー指摘、2026-09-03）。
/// サイドバーの「見つからない」バッジがユーザーへの信号になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InjectTarget<'a> {
    /// 未紐付け（L2 移行前のレコード）: app support の `estimate/` に注入する。
    Unlinked,
    /// 案件フォルダが実在する: その `GFP/estimate/` に注入する。
    Case(&'a Path),
    /// 紐付け済みだが見つからない（未マウント / 外付け未接続）: **注入しない**。
    Unmounted(&'a Path),
}

/// [`InjectTarget`] を決める（fs に触るのは `is_dir` だけ）。
pub fn inject_target(case_dir: Option<&Path>) -> InjectTarget<'_> {
    match case_dir {
        None => InjectTarget::Unlinked,
        Some(d) if d.is_dir() => InjectTarget::Case(d),
        Some(d) => InjectTarget::Unmounted(d),
    }
}

/// 積算セッション（`sessions.kdl`）の置き場（純関数、`docs/LOCAL-FIRST.md` L-2）。
///
/// 案件フォルダが紐付いていれば **`<案件>/GFP/estimate/`**（案件に属する。フォルダごとコピーで
/// 復元する）。未紐付け（L2 移行前のレコード / 案件フォルダが読めない）は従来どおり app support の
/// `estimate/`（= Claude Desktop の `gfp-local` と同じ場所）。
pub fn estimate_store_dir(case_dir: Option<&Path>, support_root: &Path) -> PathBuf {
    match case_dir {
        Some(c) => super::workspace::case_estimate_dir(c),
        None => support_root.join("estimate"),
    }
}

/// 案件フォルダを積算 MCP に渡す env（L-3）。gfp-estimate `case_sources::ENV_CASE_DIR` と同じ値
/// （別 crate なので文字列で一致させる。`config_json_is_stdio_without_key` が形を固定する）。
pub const ENV_CASE_DIR: &str = "GFP_CASE_DIR";

/// `--mcp-config` に渡す inline JSON。信頼する起動元だけ canonicalize する。
///
/// gfp-estimate `run_mcp_stdio` が読む保存先の env（support / session / original / delivery）
/// を全部明示する。stdio サーバは claude
/// 経由で gfp-app の環境を継承するので、root だけ渡すとシェルの `GFP_ESTIMATE_*` に負けて静かに
/// 別の場所へ書く（レビュー指摘、2026-09-03）。
///
/// - `store_dir`（`sessions.kdl` の親）は案件ごと（[`estimate_store_dir`]、L-2）
/// - `case_dir` があれば [`ENV_CASE_DIR`] で渡す（L-3）。積算 MCP は案件フォルダ内の PDF を
///   **複製せず**台帳 `sources.kdl` と同じ相対パス + sha256 で参照し、セッションを受領
///   スナップショットに pin する
/// - 原本コピー（`docs/`）は**マシン側**の app support `estimate/docs/` に固定。案件フォルダ外の
///   PDF（`~/Downloads` 等）と旧データのためにだけ残る。案件フォルダにハッシュ名の複製を置かない
///   （[`super::workspace::case_estimate_dir`] の理由）
pub fn mcp_config_json(
    server: &str,
    bin: &Path,
    support_root: &Path,
    store_dir: &Path,
    case_dir: Option<&Path>,
) -> String {
    // 起動元の別名は正規化するが、共有 GFP/ 以下のリンクは解決して許可範囲に取り込まない。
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
    let temporary = support_root.join("estimate/mcp-tmp");
    let mut env = serde_json::json!({
        "GFP_APP_SUPPORT_DIR": support_root.to_string_lossy(),
        // 同梱MCPへKDL正本の保存先を明示する。
        "GFP_ESTIMATE_STORE_PATH": store_dir.join("sessions.kdl").to_string_lossy(),
        "GFP_ESTIMATE_DOCS_PATH": support_root.join("estimate/docs").to_string_lossy(),
        "GFP_DELIVERY_STORE_PATH": store_dir.join("deliveries.jsonl").to_string_lossy(),
        "GFP_CASE_DIR": canonical_case.as_deref().map(|c| c.to_string_lossy()).unwrap_or_default(),
    });
    let (command, args) = estimate_stdio_command(bin, &support_root, canonical_case.as_deref());
    if canonical_case.is_some() {
        // PDF worker / Poppler / font cache も同じ専用領域を使う。一般の OS temp は許可しない。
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

/// Agent 側の権限とは独立した積算 MCP の書込境界（design 20）。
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
        // estimate/ 自体の初回作成だけは必要。その配下の保存先は上の明示リストに限る。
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

/// `<bin> --version` を叩いて版を読む（`gfp-estimate 0.3.2` の末尾トークン）。
///
/// 古い `gfp-estimate`（`--version` 未実装）はサーバ起動に入って**返ってこない**ことがあるので、
/// 2 秒で諦めて kill する。読めなければ `None`（= 不明。注入は続行し、GUI は版を出さない）。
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

/// `gfp-estimate 0.3.2` → `0.3.2`（純関数）。先頭行の末尾トークン。
pub fn parse_version_line(out: &str) -> Option<String> {
    out.lines()
        .next()?
        .split_whitespace()
        .last()
        .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_string)
}

/// 版が gfp-app と一致するか（純関数）。`None` = 不明（判定しない）。
pub fn version_ok(reported: Option<&str>) -> Option<bool> {
    reported.map(|v| v == APP_VERSION)
}

/// claude spawn への注入材料（純関数）。キーは無い（`api_key: None`）。
/// `case_dir` が `Some` ならセッションはその案件フォルダの `GFP/estimate/` に置かれ（L-2）、
/// 案件フォルダ自体も渡す（L-3: 台帳参照 + pin）。
pub fn inject(bin: &Path, support_root: &Path, case_dir: Option<&Path>) -> McpInject {
    inject_with_plan(bin, None, support_root, case_dir)
}

/// [`inject`] に図面 MCP（`gfp-plan`）を足す。**案件フォルダが紐付いているときだけ**
/// （文書の置き場 `<案件>/GFP/plan.gfp` が決まらないと動かせない）。`plan_bin` が無ければ積算だけ。
pub fn inject_with_plan(
    bin: &Path,
    plan_bin: Option<&Path>,
    support_root: &Path,
    case_dir: Option<&Path>,
) -> McpInject {
    inject_with_plan_and_law(bin, plan_bin, None, support_root, case_dir)
}

/// [`inject_with_plan`] に法令 MCP（`gfp-law`、design 45）も足す。
/// `gfp-law` は案件フォルダの有無に依らず解決できていれば注入する。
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

/// 解決できたローカル MCP（`gfp-estimate` / `gfp-plan` / `gfp-law` の任意の部分集合）を組み立てる。
/// 1 本も解決できていなければ `None` を返す。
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
        api_key: None,
        mcp_config_json: config.to_string(),
    })
}

/// 図面 MCP の 1 サーバ分（純関数）。渡す env は [`ENV_CASE_DIR`] だけ。
pub fn plan_server_json(plan_bin: &Path, case_dir: &Path) -> serde_json::Value {
    serde_json::json!({
        "type": "stdio",
        "command": plan_bin.to_string_lossy(),
        "args": ["--mcp-stdio"],
        "env": { ENV_CASE_DIR: case_dir.to_string_lossy() },
    })
}

/// 法令 MCP の 1 サーバ分（純関数、design 45）。コーパス置き場 `<support_root>/houritsu` を [`ENV_HOURITSU_DIR`] で渡す。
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
    fn mode_defaults_to_local_and_only_live_opts_in() {
        assert_eq!(McpMode::parse(None), McpMode::Local);
        assert_eq!(McpMode::parse(Some("")), McpMode::Local);
        assert_eq!(McpMode::parse(Some("local")), McpMode::Local);
        assert_eq!(McpMode::parse(Some(" LIVE ")), McpMode::Live);
        assert_eq!(
            McpMode::parse(Some("lvie")),
            McpMode::Local,
            "typo は local に倒す"
        );
    }

    /// 探索順: env → 自分の隣 → app support bin/ → PATH。
    #[test]
    fn candidate_order() {
        // PATH の区切りは OS で違う（unix `:` / Windows `;`）ので join_paths で組む。
        // 候補のファイル名も BIN_NAME 由来（Windows は `.exe` 付き）で期待値を作る。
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
                // env 明示は指定されたパスをそのまま使う（拡張子を足さない）。
                PathBuf::from("/explicit/gfp-estimate"),
                PathBuf::from("/app/Contents/MacOS").join(BIN_NAME),
                PathBuf::from("/support/bin").join(BIN_NAME),
                PathBuf::from("/usr/local/bin").join(BIN_NAME),
                PathBuf::from("/opt/bin").join(BIN_NAME),
            ]
        );
        // env が空文字なら候補に入れない。
        let c = candidates(Some("  "), None, Path::new("/s"), None);
        assert_eq!(c, vec![PathBuf::from("/s/bin").join(BIN_NAME)]);
    }

    /// 実在する実行ファイルだけが解決される（無い / ディレクトリ / 実行ビット無しは飛ばす）。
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

    /// `--version` を返さず居座るバイナリでも 2 秒で諦める（旧 gfp-estimate がサーバ起動に入る事故）。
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

    /// 注入 JSON: stdio / command / `--mcp-stdio` / support dir の env。キーは無い。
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
        // 置き場を決める 3 つの env を全部固定する（root だけだと GFP_ESTIMATE_* に負ける）。
        // 値はパス結合で組み立てられるので、区切り文字は OS 依存（Windows は `\`）。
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
        assert_eq!(inj.api_key, None, "キーは無い");
        assert!(inj.mcp_config_json.contains("--mcp-stdio"));
    }

    /// design 16: 図面 MCP の変更系 tool だけが図面の事実の読み直しを起こす。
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

    /// design 16: 図面 MCP は「バイナリがあり、案件フォルダが紐付いている」ときだけ 2 本目として入る。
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
        assert_eq!(law["env"]["GFP_HOURITSU_DIR"], "/s/houritsu");
    }

    /// L-2: 紐付け済みで見つからない案件には注入しない（未紐付けは app support、実在は案件側）。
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

    /// L-2: 案件フォルダがあればセッションは `<案件>/GFP/estimate/sessions.kdl`、原本コピーは
    /// マシン側のまま（案件フォルダにハッシュ名の複製を置かない）。無ければ従来の app support。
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
        // 値はパス結合で組み立てられるので、区切り文字は OS 依存（Windows は `\`）。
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
        // L-3: 案件フォルダを渡す → 積算 MCP は案件内の PDF を複製せず台帳参照 + pin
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

    /// 実 stdio の検証用。パスは使い捨て案件を指定し、秘密情報や実ユーザー設定を読まない。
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

    /// S3: 変更系 tool だけが「明細を配り直す」引き金。読み取り系・他 MCP・素の tool は違う。
    #[test]
    fn estimate_mutation_tools_are_recognized_by_name() {
        for t in MUTATING_TOOLS {
            assert!(
                is_estimate_mutation(&format!("mcp__gfp-estimate__{t}")),
                "{t}"
            );
        }
        // live の回転名（prefix が同じ）も拾う
        assert!(is_estimate_mutation("mcp__gfp-estimate-live-2__AddItem"));
        for t in [
            "mcp__gfp-estimate__GetSession",
            "mcp__gfp-estimate__ListSessions",
            "mcp__gfp-estimate__RenderRegion",
            "mcp__gfp-estimate__GenerateApiKey",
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
