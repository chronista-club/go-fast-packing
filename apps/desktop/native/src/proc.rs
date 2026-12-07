//! 子プロセスの生成口 — Windows でコンソール窓を出さない。
//!
//! ## なぜ要るか（2026-09-06、Win11 実機）
//!
//! `gfp-app` は console を持たない GUI プロセス。そこから console サブシステムの exe
//! （`claude` / `codex` / `gfp-estimate --version` / `which`）を素の `Command` で起こすと、
//! Windows は**子ごとにコンソールウィンドウを作る**。一瞬で終わる子なら点滅、`claude` の
//! ように長く生きる子なら黒い窓が出っぱなしになる。
//!
//! `CREATE_NO_WINDOW` を立てると子はコンソールを持たずに走る。stdin/stdout のパイプは
//! これまでどおり繋がるので、呼び出し側の挙動は変わらない。
//!
//! poppler（`pdftotext` 等）は `cad-pdf` 側に同じ趣旨の入口がある（`cad_pdf::proc`）。
//! 層をまたいで共有せず、それぞれの層が自分の spawn を持つ。
//!
//! macOS / Linux では素の `Command::new` と同一（フラグの概念が無い）。

/// `winbase.h` の CREATE_NO_WINDOW。子にコンソールを与えない（窓が出ない）。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 同期の子プロセス。Windows では `CREATE_NO_WINDOW` 付き。
///
/// **gfp-app の本体コードは子プロセスをここからしか起こさない**。素の `Command::new` が
/// 混ざると窓が復活するので、[`tests::production_code_spawns_only_through_the_helper`] が
/// src/ を見張っている。
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let cmd = std::process::Command::new(program);
    #[cfg(windows)]
    let mut cmd = cmd;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// 非同期（tokio）の子プロセス。[`command`] の tokio 版。
pub fn async_command(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    hide_console(&mut cmd);
    cmd
}

/// 他の crate が組んだ tokio の [`Command`](tokio::process::Command) に、後から
/// `CREATE_NO_WINDOW` を立てる（vendor の `agent_chat_host::codex_process::command` 用）。
pub fn hide_console(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// helper は普通に動く（プログラム名がそのまま渡り、出力が読める）。
    #[test]
    fn helper_runs_the_program() {
        let probe = if cfg!(windows) { "cmd" } else { "echo" };
        let mut cmd = super::command(probe);
        if cfg!(windows) {
            cmd.arg("/C").arg("echo gfp");
        } else {
            cmd.arg("gfp");
        }
        let Ok(out) = cmd.output() else {
            eprintln!("{probe} 不在のため skip");
            return;
        };
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "gfp");
    }

    /// 本体コード（`#[cfg(test)]` より前）に素の `Command::new` が残っていないこと。
    ///
    /// Windows のコンソール窓は「1 箇所でも素の spawn が残っていれば出る」種類の不具合で、
    /// しかも mac の手元では見えない。だから grep をテストに固定する。
    #[test]
    fn production_code_spawns_only_through_the_helper() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        collect_raw_spawns(&src, &mut offenders);
        assert!(
            offenders.is_empty(),
            "本体コードは proc::command / proc::async_command 経由で spawn すること\
             （Windows のコンソール窓）: {offenders:#?}"
        );
    }

    /// src/ を再帰して、本体部に `Command::new(` を持つ「ファイル:行」を集める。
    fn collect_raw_spawns(dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_raw_spawns(&path, out);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            // この helper 自身が唯一の例外（ここで素の Command::new を呼ぶ）。
            // 丸ごとテストのファイル（`#[cfg(test)] mod tests;` の中身）も見ない。
            if path
                .file_name()
                .is_some_and(|n| n == "proc.rs" || n == "tests.rs")
            {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for (i, line) in production_lines(&text) {
                if line.contains("Command::new(") {
                    out.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
                }
            }
        }
    }

    /// `#[cfg(test)]` の直後に `mod` が来る行（= テストモジュール）より前の行を返す。
    ///
    /// 単独の `#[cfg(test)]`（`use` やフィールドに付くもの）では止まらない — そこで止めると
    /// その後ろの本体コードを見落とす（`codex_host.rs` は 11 行目に `#[cfg(test)] use` がある）。
    fn production_lines(text: &str) -> Vec<(usize, &str)> {
        let lines: Vec<&str> = text.lines().collect();
        let end = lines
            .windows(2)
            .position(|w| {
                w[0].trim() == "#[cfg(test)]" && {
                    let next = w[1].trim_start();
                    next.starts_with("mod ") || next.starts_with("pub mod ")
                }
            })
            .unwrap_or(lines.len());
        lines[..end].iter().copied().enumerate().collect()
    }

    /// 単独の `#[cfg(test)]` で止まらず、テストモジュールの手前までを見る。
    #[test]
    fn production_lines_skip_only_the_test_module() {
        let text = "#[cfg(test)]\nuse a;\nCommand::new(\"x\");\n#[cfg(test)]\nmod tests {\nCommand::new(\"y\");\n}";
        let lines: Vec<&str> = production_lines(text).into_iter().map(|(_, l)| l).collect();
        assert_eq!(lines, ["#[cfg(test)]", "use a;", "Command::new(\"x\");"]);
    }
}
