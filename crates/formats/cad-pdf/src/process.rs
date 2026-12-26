use crate::error::{PdfError, Result};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

pub(crate) fn command(program: &str) -> Command {
    let resolved = resolve_program(
        program,
        std::env::var_os("GFP_POPPLER_DIR"),
        std::env::current_exe().ok().as_deref(),
    );
    let mut command = Command::new(&resolved);
    if std::env::var_os("FONTCONFIG_FILE").is_none()
        && let Some(conf) = bundled_fontconfig(Path::new(&resolved))
    {
        command.env("FONTCONFIG_FILE", conf);
    }
    command
}

// Homebrew の無い Mac でも同梱 Poppler が代替フォントを引けるよう同梱 fonts.conf を渡す。
fn bundled_fontconfig(program: &Path) -> Option<PathBuf> {
    let conf = program
        .parent()?
        .parent()?
        .join("etc")
        .join("fonts")
        .join("fonts.conf");
    conf.is_file().then_some(conf)
}

// Git for Windows 同梱の xpdf 版 pdftotext（-bbox 非対応）を避けるため GFP_POPPLER_DIR → 同梱 → PATH の順に解決する。
fn resolve_program(program: &str, env_dir: Option<OsString>, exe: Option<&Path>) -> OsString {
    let file = if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_string()
    };
    let env = env_dir
        .filter(|d| !d.is_empty())
        .map(|d| PathBuf::from(d).join(&file));
    let bundled = exe
        .map(|e| bundled_candidates(e, &file))
        .unwrap_or_default();
    env.into_iter()
        .chain(bundled)
        .find(|p| p.is_file())
        .map(PathBuf::into_os_string)
        .unwrap_or_else(|| program.into())
}

fn bundled_candidates(exe: &Path, file: &str) -> Vec<PathBuf> {
    let Some(dir) = exe.parent() else {
        return Vec::new();
    };
    let mut v = vec![
        // Windows 同梱版 (conda-forge 由来): poppler.dll が ../../share/poppler に和文 CMap を探すため
        // Library/bin と share/poppler の階層関係を保つ配置を最優先する。
        dir.join("poppler").join("Library").join("bin").join(file),
        dir.join("poppler").join("bin").join(file),
    ];
    if let Some(contents) = dir.parent() {
        v.push(
            contents
                .join("Resources")
                .join("poppler")
                .join("bin")
                .join(file),
        );
    }
    v
}

#[derive(Clone, Copy)]
struct Limits {
    timeout: Duration,
    stdout: u64,
    stderr: u64,
}

pub(crate) fn output(command: &mut Command) -> Result<Output> {
    output_with_limits(
        command,
        Limits {
            timeout: Duration::from_secs(60),
            stdout: 16 * 1024 * 1024,
            stderr: 256 * 1024,
        },
    )
}

// パイプ満杯や継承ハンドルの EOF 待ち詰まりを避けるため一時ファイルへ流す。
fn output_with_limits(command: &mut Command, limits: Limits) -> Result<Output> {
    use std::{
        io::{Read, Seek, SeekFrom},
        process::Stdio,
        time::Instant,
    };
    let name = command.get_program().to_string_lossy().into_owned();
    let deadline = Instant::now() + limits.timeout;
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // `winbase.h` の CREATE_NO_WINDOW。子にコンソールを与えない（窓が出ない）。
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    let child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            PdfError::Extract(format!(
                "{name} が見つかりません — poppler-utils をインストールしてください"
            ))
        } else {
            PdfError::Extract(format!("{name} 実行失敗: {error}"))
        }
    })?;
    let mut child = ManagedChild {
        child,
        reaped: false,
    };
    let status = loop {
        if stdout.metadata()?.len() > limits.stdout || stderr.metadata()?.len() > limits.stderr {
            return Err(PdfError::ExecutionLimit(format!(
                "{name} の出力が上限を超えました"
            )));
        }
        if let Some(status) = child.child.try_wait()? {
            child.reaped = true;
            break status;
        }
        if Instant::now() >= deadline {
            return Err(PdfError::ExecutionLimit(format!(
                "{name} がタイムアウトしました ({:.1}s)",
                limits.timeout.as_secs_f64()
            )));
        }
        std::thread::sleep(
            Duration::from_millis(10).min(deadline.saturating_duration_since(Instant::now())),
        );
    };
    let read_stream = |file: &mut std::fs::File, max: u64| -> Result<Vec<u8>> {
        file.seek(SeekFrom::Start(0))?;
        let mut bytes = Vec::new();
        file.take(max + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max {
            return Err(PdfError::ExecutionLimit(format!(
                "{name} の出力が上限を超えました"
            )));
        }
        Ok(bytes)
    };
    Ok(Output {
        status,
        stdout: read_stream(&mut stdout, limits.stdout)?,
        stderr: read_stream(&mut stderr, limits.stderr)?,
    })
}

struct ManagedChild {
    child: std::process::Child,
    reaped: bool,
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, time::Instant};

    fn child(mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args([
            "--exact",
            "process::tests::child_fixture",
            "--ignored",
            "--nocapture",
        ]);
        command.env("GFP_PROCESS_TEST_MODE", mode);
        command
    }

    fn exe_name(program: &str) -> String {
        if cfg!(windows) {
            format!("{program}.exe")
        } else {
            program.to_string()
        }
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    #[test]
    fn falls_back_to_path_lookup() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("bin").join(exe_name("gfp-app"));
        assert_eq!(resolve_program("pdftotext", None, Some(&exe)), "pdftotext");
        assert_eq!(resolve_program("pdftotext", None, None), "pdftotext");
    }

    #[test]
    fn uses_poppler_next_to_the_executable() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join(exe_name("gfp-estimate"));
        let bundled = tmp
            .path()
            .join("poppler")
            .join("bin")
            .join(exe_name("pdftotext"));
        touch(&bundled);
        assert_eq!(
            resolve_program("pdftotext", None, Some(&exe)),
            bundled.into_os_string()
        );
    }

    #[test]
    fn prefers_conda_library_bin_layout_so_poppler_dll_finds_cjk_share() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join(exe_name("gfp-gpui"));
        let conda_bin = tmp
            .path()
            .join("poppler")
            .join("Library")
            .join("bin")
            .join(exe_name("pdftotext"));
        touch(&conda_bin);
        assert_eq!(
            resolve_program("pdftotext", None, Some(&exe)),
            conda_bin.into_os_string()
        );
    }

    #[test]
    fn uses_poppler_in_app_bundle_resources() {
        let tmp = tempfile::tempdir().unwrap();
        let contents = tmp.path().join("GFP.app").join("Contents");
        let exe = contents.join("MacOS").join(exe_name("gfp-app"));
        let bundled = contents
            .join("Resources")
            .join("poppler")
            .join("bin")
            .join(exe_name("pdfinfo"));
        touch(&bundled);
        assert_eq!(
            resolve_program("pdfinfo", None, Some(&exe)),
            bundled.into_os_string()
        );
    }

    #[test]
    fn env_dir_takes_precedence_when_present() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join(exe_name("gfp-app"));
        let bundled = tmp
            .path()
            .join("poppler")
            .join("bin")
            .join(exe_name("pdftoppm"));
        touch(&bundled);
        let custom = tmp.path().join("custom");
        let chosen = custom.join(exe_name("pdftoppm"));
        touch(&chosen);
        assert_eq!(
            resolve_program(
                "pdftoppm",
                Some(custom.clone().into_os_string()),
                Some(&exe)
            ),
            chosen.into_os_string()
        );
        let empty = tmp.path().join("empty");
        assert_eq!(
            resolve_program("pdftoppm", Some(empty.into_os_string()), Some(&exe)),
            bundled.into_os_string()
        );
    }

    #[test]
    fn bundled_poppler_gets_its_fontconfig() {
        let tmp = tempfile::tempdir().unwrap();
        let poppler = tmp.path().join("Resources").join("poppler");
        let program = poppler.join("bin").join(exe_name("pdftoppm"));
        touch(&program);
        assert_eq!(bundled_fontconfig(&program), None, "設定が無ければ渡さない");
        let conf = poppler.join("etc").join("fonts").join("fonts.conf");
        touch(&conf);
        assert_eq!(bundled_fontconfig(&program), Some(conf));
        assert_eq!(
            bundled_fontconfig(Path::new("pdftoppm")),
            None,
            "PATH に委ねる"
        );
    }

    #[test]
    fn production_code_spawns_only_through_this_boundary() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        collect_raw_spawns(&src, &mut offenders);
        assert!(
            offenders.is_empty(),
            "本体コードは process::command で組み process::output で起動すること（Windows のコンソール窓・同梱 Poppler）: {offenders:#?}"
        );
    }

    fn collect_raw_spawns(dir: &std::path::Path, out: &mut Vec<String>) {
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
            if path.file_name().is_some_and(|n| n == "process.rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let lines: Vec<&str> = text.lines().collect();
            let end = lines
                .windows(2)
                .position(|w| {
                    w[0].trim() == "#[cfg(test)]" && w[1].trim_start().starts_with("mod ")
                })
                .unwrap_or(lines.len());
            for (i, line) in lines[..end].iter().enumerate() {
                if line.contains(".spawn()")
                    || line.contains(".output()")
                    || line.contains("Command::new(")
                {
                    out.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
                }
            }
        }
    }

    fn limits() -> Limits {
        Limits {
            timeout: Duration::from_secs(5),
            stdout: 4096,
            stderr: 4096,
        }
    }

    #[test]
    fn deadline_stops_the_child() {
        let mut command = child("slow");
        let started = Instant::now();
        let result = output_with_limits(
            &mut command,
            Limits {
                timeout: Duration::from_millis(100),
                ..limits()
            },
        );
        assert!(
            matches!(result, Err(PdfError::ExecutionLimit(_))),
            "遅いchildを期限で止める: {result:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn oversized_streams_are_errors_instead_of_truncated_success() {
        for stream in ["stdout", "stderr"] {
            let result = output_with_limits(&mut child(stream), limits());
            assert!(
                matches!(result, Err(PdfError::ExecutionLimit(_))),
                "{stream}の超過を検出する"
            );
        }
    }

    #[test]
    fn captures_both_streams_and_exit_status() {
        let result = output_with_limits(&mut child("failure"), limits()).unwrap();
        assert_eq!(result.status.code(), Some(7));
        assert!(String::from_utf8_lossy(&result.stdout).contains("payload"));
        assert!(String::from_utf8_lossy(&result.stderr).contains("diagnostic"));
    }

    #[test]
    #[ignore = "parent testから別プロセスとしてだけ実行する"]
    fn child_fixture() {
        match std::env::var("GFP_PROCESS_TEST_MODE").unwrap().as_str() {
            "slow" => std::thread::sleep(Duration::from_secs(5)),
            "stdout" => std::io::stdout().write_all(&vec![b'x'; 65536]).unwrap(),
            "stderr" => std::io::stderr().write_all(&vec![b'x'; 65536]).unwrap(),
            "failure" => {
                print!("payload");
                eprint!("diagnostic");
                std::process::exit(7);
            }
            _ => panic!("unknown child mode"),
        }
    }
}
