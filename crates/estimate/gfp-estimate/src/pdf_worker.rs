//! pdf_oxideを同じバイナリのchildへ隔離し、期限・取消時に回収する（design 03）。
use crate::{extract::BuildingExtract, pdf_jobs::JobControl};
use anyhow::{Context, Result};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

const RESULT_LIMIT: u64 = 64 * 1024 * 1024;
const LOG_LIMIT: u64 = 256 * 1024;

pub(crate) fn extract_to_file(input: &Path, output: &Path) -> Result<()> {
    let result = crate::extract::extract_drawing(input)?;
    // 親が用意したprivate tempだけを使う。書込途中の結果は親が成功として読まない。
    let file = File::options().write(true).truncate(true).open(output)?;
    serde_json::to_writer(file, &result)?;
    Ok(())
}

pub(crate) fn extract(input: &Path, control: JobControl) -> Result<BuildingExtract> {
    let result = tempfile::NamedTempFile::new()?;
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command
        .arg("--pdf-extract-worker")
        .arg(input)
        .arg(result.path());
    #[cfg(test)]
    {
        // unit testのcurrent_exeはlibtestなので、同じ抽出処理をignored fixtureから呼ぶ。
        command.args([
            "--exact",
            "pdf_worker::tests::extract_fixture",
            "--ignored",
            "--nocapture",
        ]);
        command.env("GFP_PDF_WORKER_INPUT", input);
        command.env("GFP_PDF_WORKER_OUTPUT", result.path());
    }
    execute(command, result, control)
}

pub(crate) fn execute(
    mut command: Command,
    mut result: tempfile::NamedTempFile,
    control: JobControl,
) -> Result<BuildingExtract> {
    control.check()?;
    // pipeを継承したhandleのEOFを待たない。結果・logの寿命は親が持つ。
    let stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    control.check()?;
    let mut child = ManagedChild {
        child: command
            .spawn()
            .context("PDF抽出workerを起動できませんでした")?,
        reaped: false,
    };
    let check_output = || -> Result<()> {
        anyhow::ensure!(
            result.as_file().metadata()?.len() <= RESULT_LIMIT
                && stdout.metadata()?.len() <= LOG_LIMIT
                && stderr.metadata()?.len() <= LOG_LIMIT,
            "PDF抽出workerの出力が上限を超えました"
        );
        Ok(())
    };
    let status = loop {
        control.check()?;
        check_output()?;
        if let Some(status) = child.child.try_wait()? {
            child.reaped = true;
            break status;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // 最後の監視と終了確認の間に書かれた分も検査する。
    check_output()?;
    if !status.success() {
        let diagnostic = read_bounded(&mut stderr, LOG_LIMIT)?;
        anyhow::bail!(
            "PDF抽出workerが異常終了しました ({status}): {}",
            String::from_utf8_lossy(&diagnostic[..diagnostic.len().min(4096)])
        );
    }
    let bytes = read_bounded(result.as_file_mut(), RESULT_LIMIT)?;
    serde_json::from_slice(&bytes).context("PDF抽出workerの結果を読み取れませんでした")
}

fn read_bounded(file: &mut File, limit: u64) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() as u64 <= limit,
        "PDF抽出workerの出力が上限を超えました"
    );
    Ok(bytes)
}

// 抽出workerは子を起動しない。直接のchildを、panicや途中のI/O失敗でも回収する。
struct ManagedChild {
    child: Child,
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
    #[test]
    #[ignore = "spawned only by PDF process tests"]
    fn extract_fixture() {
        let input = std::path::PathBuf::from(std::env::var_os("GFP_PDF_WORKER_INPUT").unwrap());
        let output = std::path::PathBuf::from(std::env::var_os("GFP_PDF_WORKER_OUTPUT").unwrap());
        // MCPの取消通知を実transportから確かめるための、testバイナリ限定の停止fixture。
        let bytes = std::fs::read(&input).unwrap();
        if bytes.starts_with(b"GFP_TEST_HANG") {
            let text = String::from_utf8(bytes).unwrap();
            let marker = text
                .strip_prefix("GFP_TEST_HANG:")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| input.clone());
            // exists()を開始通知に使う読手へ、空・書込途中のJSONを見せない。
            let started = marker.with_extension("started");
            let mut notice = tempfile::NamedTempFile::new_in(started.parent().unwrap()).unwrap();
            serde_json::to_writer(
                notice.as_file_mut(),
                &serde_json::json!({
                    "pid":std::process::id(),"input":input,"output":output
                }),
            )
            .unwrap();
            notice.persist(started).unwrap();
            while !marker.with_extension("release").exists() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        if let Err(error) = super::extract_to_file(&input, &output) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
    }
}
