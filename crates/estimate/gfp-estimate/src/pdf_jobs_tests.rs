// 設計記録: 応答終了後、実childを回収して後続PDFの枠を取り戻す。
use super::*;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

struct Fixture {
    dir: tempfile::TempDir,
    reaped: Arc<AtomicBool>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            reaped: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // REDでもfixtureを残さない。通常の検査はこの協調終了より前に行う。
        let _ = std::fs::write(self.dir.path().join("release"), b"");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !self.reaped.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

struct Reaped(Arc<AtomicBool>);
impl Drop for Reaped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn fixture_command(root: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args([
        "--exact",
        "pdf_jobs::recovery_tests::child_fixture",
        "--ignored",
        "--nocapture",
    ]);
    command.env("GFP_PDF_JOB_FIXTURE_ROOT", root);
    command
}

async fn run_fixture(
    jobs: &PdfJobs,
    root: PathBuf,
    input: tempfile::NamedTempFile,
    reaped: Arc<AtomicBool>,
) -> anyhow::Result<()> {
    run_fixture_mode(jobs, root, input, reaped, "hang").await
}

async fn run_fixture_mode(
    jobs: &PdfJobs,
    root: PathBuf,
    input: tempfile::NamedTempFile,
    reaped: Arc<AtomicBool>,
    mode: &'static str,
) -> anyhow::Result<()> {
    jobs.run_controlled(move |control| {
        let _reaped = Reaped(reaped);
        let _input = input;
        let result = tempfile::NamedTempFile::new_in(&root)?;
        let mut command = if mode == "spawn_failure" {
            Command::new(root.join("no-such-worker"))
        } else {
            fixture_command(&root)
        };
        command.env("GFP_PDF_JOB_FIXTURE_MODE", mode);
        command.env("GFP_PDF_JOB_FIXTURE_RESULT", result.path());
        crate::pdf_worker::execute(command, result, control).map(|_| ())
    })
    .await
}

async fn ready(path: &Path) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("child did not start");
}

async fn recovers_without_cooperative_release(cancel: bool) {
    let fixture = Fixture::new();
    let root = fixture.dir.path().to_path_buf();
    let input = tempfile::NamedTempFile::new_in(&root).unwrap();
    let input_path = input.path().to_path_buf();
    let jobs = Arc::new(PdfJobs::new(1, Duration::from_secs(2)));
    let worker_jobs = jobs.clone();
    let reaped = fixture.reaped.clone();
    let request = tokio::spawn(async move { run_fixture(&worker_jobs, root, input, reaped).await });
    ready(&fixture.dir.path().join("ready")).await;
    assert!(input_path.exists(), "処理中の入力を保持する");
    if cancel {
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
    } else {
        assert!(
            request
                .await
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("タイムアウト")
        );
    }

    let next = jobs.run(|| Ok(())).await;
    let reaped_before_release = fixture.reaped.load(Ordering::SeqCst);
    let input_removed = !input_path.exists();
    drop(fixture);
    assert!(
        next.is_ok(),
        "ハングを回収し、協調終了なしで後続のPDF枠を受け付ける: {next:?}"
    );
    assert!(reaped_before_release, "枠を返す前にchildを回収する");
    assert!(input_removed, "回収後は処理中の入力も解放する");
}

#[tokio::test]
async fn timeout_recovers_pdf_capacity_without_cooperative_release() {
    recovers_without_cooperative_release(false).await;
}

#[tokio::test]
async fn cancellation_recovers_pdf_capacity_without_cooperative_release() {
    recovers_without_cooperative_release(true).await;
}

#[tokio::test]
async fn all_four_slots_recover_and_cancelled_queued_work_never_starts() {
    let jobs = Arc::new(PdfJobs::new(4, Duration::from_secs(10)));
    let mut fixtures = Vec::new();
    let mut inputs = Vec::new();
    let mut requests = Vec::new();
    for _ in 0..4 {
        let fixture = Fixture::new();
        let root = fixture.dir.path().to_path_buf();
        let input = tempfile::NamedTempFile::new_in(&root).unwrap();
        inputs.push(input.path().to_path_buf());
        let reaped = fixture.reaped.clone();
        let jobs = jobs.clone();
        requests.push(tokio::spawn(async move {
            run_fixture(&jobs, root, input, reaped).await
        }));
        ready(&fixture.dir.path().join("ready")).await;
        fixtures.push(fixture);
    }
    assert_eq!(jobs.slots.available_permits(), 0);
    let queued = Fixture::new();
    let root = queued.dir.path().to_path_buf();
    let input = tempfile::NamedTempFile::new_in(&root).unwrap();
    let queued_input = input.path().to_path_buf();
    let reaped = queued.reaped.clone();
    let waiting = Arc::new(tokio::sync::Notify::new());
    let began = waiting.clone();
    let queue_jobs = jobs.clone();
    let request = tokio::spawn(async move {
        began.notify_one();
        run_fixture(&queue_jobs, root, input, reaped).await
    });
    waiting.notified().await;
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    assert!(!queued_input.exists(), "待機中の取消は入力を解放する");
    assert!(
        !queued.dir.path().join("ready").exists(),
        "待機中の取消でchildを起動しない"
    );
    queued.reaped.store(true, Ordering::SeqCst); // childは未起動。

    for request in &requests {
        request.abort();
    }
    for request in requests {
        assert!(request.await.unwrap_err().is_cancelled());
    }
    let all = tokio::time::timeout(
        Duration::from_secs(5),
        jobs.slots.clone().acquire_many_owned(4),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(fixtures.iter().all(|f| f.reaped.load(Ordering::SeqCst)));
    assert!(inputs.iter().all(|p| !p.exists()));
    for fixture in &fixtures {
        assert_eq!(
            std::fs::read_dir(fixture.dir.path()).unwrap().count(),
            1,
            "ready以外の入力・出力tempを残さない"
        );
    }
    drop(all);
    jobs.run(|| Ok(())).await.unwrap();
}

#[tokio::test]
async fn failed_workers_release_capacity_and_temporary_files() {
    let jobs = PdfJobs::new(1, Duration::from_secs(5));
    for (mode, message) in [
        ("spawn_failure", "起動できません"),
        ("crash", "異常終了"),
        ("malformed", "結果を読み取れません"),
        ("oversized_result", "出力が上限"),
        ("oversized_stdout", "出力が上限"),
        ("oversized_stderr", "出力が上限"),
    ] {
        let fixture = Fixture::new();
        let root = fixture.dir.path().to_path_buf();
        let input = tempfile::NamedTempFile::new_in(&root).unwrap();
        let error = run_fixture_mode(&jobs, root, input, fixture.reaped.clone(), mode)
            .await
            .unwrap_err();
        assert!(error.to_string().contains(message), "{mode}: {error:#}");
        assert!(fixture.reaped.load(Ordering::SeqCst));
        let count = std::fs::read_dir(fixture.dir.path()).unwrap().count();
        assert_eq!(
            count,
            usize::from(mode != "spawn_failure"),
            "{mode}: tempを残さない"
        );
        let healthy = Fixture::new();
        let root = healthy.dir.path().to_path_buf();
        let input = tempfile::NamedTempFile::new_in(&root).unwrap();
        run_fixture_mode(&jobs, root, input, healthy.reaped.clone(), "success")
            .await
            .unwrap();
    }
}

fn pdf_fixture() -> tempfile::NamedTempFile {
    let stream =
        "0.5 w 40 40 m 140 40 l 140 120 l 40 120 l h S\nBT /F1 12 Tf 40 150 Td (S=1/100) Tj ET\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = pdf.len();
    pdf.push_str("xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), pdf).unwrap();
    file
}

#[tokio::test]
async fn worker_preserves_extraction_and_upload_input_ownership() {
    let input = pdf_fixture();
    let path = input.path().to_path_buf();
    let expected = crate::extract::extract_drawing(&path).unwrap();
    assert!(!expected.lines.is_empty());
    assert_eq!(expected.paper_scale, "1:100");
    let actual = extract_path(path.clone()).await.unwrap();
    assert_eq!(
        serde_json::to_value(&actual).unwrap(),
        serde_json::to_value(&expected).unwrap()
    );
    let (input, uploaded) = extract_upload(input).await.unwrap();
    assert_eq!(
        serde_json::to_value(&uploaded).unwrap(),
        serde_json::to_value(&expected).unwrap()
    );
    assert_eq!(input.path(), path);
    assert!(path.exists(), "成功時は原本保存のため入力を呼出元へ返す");
    drop(input);
    assert!(!path.exists());
}

#[test]
#[ignore = "spawned only by PDF process tests"]
fn child_fixture() {
    let root = PathBuf::from(std::env::var_os("GFP_PDF_JOB_FIXTURE_ROOT").unwrap());
    let result = PathBuf::from(std::env::var_os("GFP_PDF_JOB_FIXTURE_RESULT").unwrap());
    let mode = std::env::var("GFP_PDF_JOB_FIXTURE_MODE").unwrap();
    std::fs::write(root.join("ready"), std::process::id().to_string()).unwrap();
    std::fs::write(
        &result,
        serde_json::to_vec(&serde_json::json!({
            "width_mm":1.0,"height_mm":1.0,"floor_area_m2":1.0,"scale":1.0,
            "paper_scale":"1:100","floor_area_source":"bbox","scale_source":"default",
            "lines":[],"texts":[],"raw_line_count":0
        }))
        .unwrap(),
    )
    .unwrap();
    match mode.as_str() {
        "success" => return,
        "crash" => {
            eprintln!("fixture failure");
            std::process::exit(7);
        }
        "malformed" => {
            std::fs::write(result, b"{}").unwrap();
            return;
        }
        "oversized_result" => std::fs::File::options()
            .write(true)
            .open(result)
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap(),
        "oversized_stdout" => {
            use std::io::Write;
            std::io::stdout()
                .write_all(&vec![b'x'; 256 * 1024 + 1])
                .unwrap();
        }
        "oversized_stderr" => {
            use std::io::Write;
            std::io::stderr()
                .write_all(&vec![b'x'; 256 * 1024 + 1])
                .unwrap();
        }
        "hang" => {}
        _ => panic!("unknown fixture mode"),
    }
    while !root.join("release").exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
}
