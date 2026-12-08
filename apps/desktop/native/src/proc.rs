/// `winbase.h` の CREATE_NO_WINDOW。子にコンソールを与えない（窓が出ない）。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

    #[test]
    fn production_lines_skip_only_the_test_module() {
        let text = "#[cfg(test)]\nuse a;\nCommand::new(\"x\");\n#[cfg(test)]\nmod tests {\nCommand::new(\"y\");\n}";
        let lines: Vec<&str> = production_lines(text).into_iter().map(|(_, l)| l).collect();
        assert_eq!(lines, ["#[cfg(test)]", "use a;", "Command::new(\"x\");"]);
    }
}
