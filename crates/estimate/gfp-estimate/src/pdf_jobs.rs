use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

static JOBS: LazyLock<PdfJobs> = LazyLock::new(|| PdfJobs::new(4, Duration::from_secs(120)));

struct PdfJobs {
    slots: Arc<Semaphore>,
    timeout: Duration,
}

/// blocking 側で実行枠 (`OwnedSemaphorePermit`) を保持し、かつ開始前の取消・期限検査を
/// 通過した作業にだけ渡される証跡型。[`AcquiredSlot::spawn_blocking_work`] 経由でのみ生成される。
pub(crate) struct JobControl {
    deadline: std::time::Instant,
    cancelled: Arc<AtomicBool>,
}

impl JobControl {
    fn new_checked(
        deadline: std::time::Instant,
        cancelled: Arc<AtomicBool>,
    ) -> anyhow::Result<Self> {
        let control = Self {
            deadline,
            cancelled,
        };
        control.check()?;
        Ok(control)
    }

    pub(crate) fn check(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.cancelled.load(Ordering::Relaxed),
            "PDF処理が取り消されました"
        );
        anyhow::ensure!(
            std::time::Instant::now() < self.deadline,
            "PDF処理がタイムアウトしました"
        );
        Ok(())
    }
}

/// 完了した作業の戻り値と `OwnedSemaphorePermit` を束ねる証跡型。
/// Rust の構造体フィールド宣言順 drop により、応答 future のキャンセル／タイムアウトで
/// 未受領の `JoinHandle` 結果が破棄される際も、必ず `value`（一時ファイル等）の解放後に
/// `_permit` が `Semaphore` へ返却される。
struct PermittedOutput<T> {
    value: T,
    _permit: OwnedSemaphorePermit,
}

/// 取得済み Semaphore 枠を async 側へ残さず blocking スレッドへ移譲するための線形証跡型。
struct AcquiredSlot {
    permit: OwnedSemaphorePermit,
    deadline: std::time::Instant,
    cancelled: Arc<AtomicBool>,
}

impl AcquiredSlot {
    /// `self` を消費して `permit` を blocking スレッドへ移譲し、開始前検査失敗・エラー・
    /// パニック・未受領結果破棄のいずれの経路でも一時ファイル・子プロセスの解放後にのみ枠を返却する。
    fn spawn_blocking_work<T: Send + 'static>(
        self,
        work: impl FnOnce(JobControl) -> anyhow::Result<T> + Send + 'static,
    ) -> tokio::task::JoinHandle<anyhow::Result<PermittedOutput<T>>> {
        let Self {
            permit,
            deadline,
            cancelled,
        } = self;
        tokio::task::spawn_blocking(move || {
            // permit を先頭、work を直後にローカル束縛することで、new_checked()? の早期 return や
            // work 失敗／パニック時はローカル変数逆順 drop により work 側の資源が先に解放される。
            // 正常完了時は PermittedOutput へ permit を移し、未受領結果の破棄時も value → _permit の
            // フィールド宣言順 drop によって競合窓なしで資源解放後の枠返却を保証する。
            let permit = permit;
            let work = work;
            let control = JobControl::new_checked(deadline, cancelled)?;
            let value = work(control)?;
            Ok(PermittedOutput {
                value,
                _permit: permit,
            })
        })
    }
}

struct CancelOnDrop(Arc<AtomicBool>);
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl PdfJobs {
    fn new(capacity: usize, timeout: Duration) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(capacity)),
            timeout,
        }
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
    ) -> anyhow::Result<T> {
        self.run_controlled(move |_| work()).await
    }

    async fn acquire_slot(
        &self,
        deadline: tokio::time::Instant,
    ) -> anyhow::Result<(AcquiredSlot, CancelOnDrop)> {
        let permit = tokio::time::timeout_at(deadline, self.slots.clone().acquire_owned())
            .await
            .map_err(|_| anyhow::anyhow!("PDF処理の受付待ちがタイムアウトしました"))??;
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_on_drop = CancelOnDrop(cancelled.clone());
        Ok((
            AcquiredSlot {
                permit,
                deadline: deadline.into_std(),
                cancelled,
            },
            cancel_on_drop,
        ))
    }

    async fn run_controlled<T: Send + 'static>(
        &self,
        work: impl FnOnce(JobControl) -> anyhow::Result<T> + Send + 'static,
    ) -> anyhow::Result<T> {
        let deadline = tokio::time::Instant::now() + self.timeout;
        let (slot, _cancel_on_drop) = self.acquire_slot(deadline).await?;
        let task = slot.spawn_blocking_work(work);
        let output = tokio::time::timeout_at(deadline, task)
            .await
            .map_err(|_| {
                anyhow::anyhow!(
                    "PDF処理がタイムアウトしました ({:.0}s)",
                    self.timeout.as_secs_f64()
                )
            })?
            .map_err(|error| anyhow::anyhow!("PDF処理タスク失敗: {error}"))??;
        let PermittedOutput { value, _permit } = output;
        drop(_permit);
        Ok(value)
    }
}

pub(crate) async fn run<T: Send + 'static>(
    work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    JOBS.run(work).await
}

pub(crate) async fn cancellable<T>(
    work: impl std::future::Future<Output = anyhow::Result<T>>,
    cancelled: impl std::future::Future<Output = ()>,
) -> anyhow::Result<T> {
    tokio::select! {
        biased;
        _ = cancelled => anyhow::bail!("PDF処理が取り消されました"),
        result = work => result,
    }
}

pub(crate) async fn extract_upload(
    tmp: tempfile::NamedTempFile,
) -> anyhow::Result<(tempfile::NamedTempFile, crate::extract::BuildingExtract)> {
    JOBS.run_controlled(move |control| {
        let extracted = crate::pdf_worker::extract(tmp.path(), control)?;
        Ok((tmp, extracted))
    })
    .await
}

pub(crate) async fn extract_path(
    path: std::path::PathBuf,
) -> anyhow::Result<crate::extract::BuildingExtract> {
    JOBS.run_controlled(move |control| crate::pdf_worker::extract(&path, control))
        .await
}

#[cfg(test)]
#[path = "pdf_jobs_tests.rs"]
mod recovery_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::Notify;

    async fn capacity_after_response(abort: bool) {
        let jobs = Arc::new(PdfJobs::new(1, Duration::from_millis(100)));
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let path = tmp.path().to_path_buf();
        let started = Arc::new(Notify::new());
        let began = started.clone();
        let (release, wait) = std::sync::mpsc::channel();
        let worker = jobs.clone();
        let request = tokio::spawn(async move {
            worker
                .run(move || {
                    began.notify_one();
                    wait.recv_timeout(Duration::from_secs(5))?;
                    assert!(tmp.path().exists());
                    Ok(())
                })
                .await
        });
        tokio::time::timeout(Duration::from_secs(5), started.notified())
            .await
            .unwrap();
        if abort {
            request.abort();
            assert!(request.await.unwrap_err().is_cancelled());
        } else {
            assert!(request.await.unwrap().is_err());
        }
        let input_alive = path.exists();
        let second = jobs.run(|| Ok(())).await;
        release.send(()).unwrap();
        assert!(input_alive, "応答後も処理中の入力を保持する");
        assert!(second.is_err(), "裏で作業中なのに同時実行枠を空けない");
        jobs.run(|| Ok(())).await.unwrap();
        assert!(!path.exists(), "終了後は入力を解放する");
    }

    #[tokio::test]
    async fn timeout_keeps_capacity_until_work_finishes() {
        capacity_after_response(false).await;
    }

    #[tokio::test]
    async fn cancellation_keeps_capacity_until_work_finishes() {
        capacity_after_response(true).await;
    }

    #[test]
    fn expired_work_does_not_start_when_blocking_pool_is_busy() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let started = Arc::new(Notify::new());
            let began = started.clone();
            let (release, wait) = std::sync::mpsc::channel();
            let blocker = tokio::task::spawn_blocking(move || {
                began.notify_one();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
            });
            started.notified().await;
            let ran = Arc::new(AtomicBool::new(false));
            let observed = ran.clone();
            let jobs = PdfJobs::new(1, Duration::from_millis(100));
            let result = jobs
                .run(move || {
                    observed.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .await;
            release.send(()).unwrap();
            blocker.await.unwrap();
            tokio::task::spawn_blocking(|| ()).await.unwrap();
            assert!(result.is_err());
            assert!(
                !ran.load(Ordering::SeqCst),
                "期限切れの待機作業は開始しない"
            );
        });
    }

    #[test]
    fn expired_work_drops_captured_resources_before_releasing_permit() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct DropOrderProbe {
            slots: Arc<Semaphore>,
            permit_held_on_drop: Arc<AtomicBool>,
            dropped: Arc<AtomicBool>,
        }
        impl Drop for DropOrderProbe {
            fn drop(&mut self) {
                self.permit_held_on_drop
                    .store(self.slots.available_permits() == 0, Ordering::SeqCst);
                self.dropped.store(true, Ordering::SeqCst);
            }
        }

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let started = Arc::new(Notify::new());
            let began = started.clone();
            let (release, wait) = std::sync::mpsc::channel();
            let blocker = tokio::task::spawn_blocking(move || {
                began.notify_one();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
            });
            started.notified().await;

            let jobs = PdfJobs::new(1, Duration::from_millis(50));
            let permit_held_on_drop = Arc::new(AtomicBool::new(false));
            let dropped = Arc::new(AtomicBool::new(false));
            let probe = DropOrderProbe {
                slots: jobs.slots.clone(),
                permit_held_on_drop: permit_held_on_drop.clone(),
                dropped: dropped.clone(),
            };
            let result = jobs
                .run(move || {
                    let _probe = probe;
                    Ok(())
                })
                .await;
            release.send(()).unwrap();
            blocker.await.unwrap();
            // 期限切れタスクの blocking 側終了（drop 完了）を待つ。
            tokio::task::spawn_blocking(|| ()).await.unwrap();

            assert!(result.is_err());
            assert!(
                dropped.load(Ordering::SeqCst),
                "未実行 work のキャプチャ資源が解放される"
            );
            assert!(
                permit_held_on_drop.load(Ordering::SeqCst),
                "開始前検査失敗時もキャプチャ資源の drop 完了まで Semaphore 枠を保持する"
            );
            assert_eq!(jobs.slots.available_permits(), 1);
        });
    }

    #[tokio::test]
    async fn cancelled_after_work_ok_drops_returned_resource_before_releasing_permit() {
        #[derive(Debug)]
        struct ReturnDropProbe {
            slots: Arc<Semaphore>,
            permit_held_on_drop: Arc<AtomicBool>,
            dropped: Arc<AtomicBool>,
        }
        impl Drop for ReturnDropProbe {
            fn drop(&mut self) {
                self.permit_held_on_drop
                    .store(self.slots.available_permits() == 0, Ordering::SeqCst);
                self.dropped.store(true, Ordering::SeqCst);
            }
        }

        let jobs = Arc::new(PdfJobs::new(1, Duration::from_secs(5)));
        let permit_held_on_drop = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicBool::new(false));
        let started = Arc::new(Notify::new());
        let began = started.clone();
        let (release, wait) = std::sync::mpsc::channel();

        let worker_jobs = jobs.clone();
        let slots = jobs.slots.clone();
        let held_flag = permit_held_on_drop.clone();
        let drop_flag = dropped.clone();
        let request = tokio::spawn(async move {
            worker_jobs
                .run(move || {
                    began.notify_one();
                    wait.recv_timeout(Duration::from_secs(5))?;
                    Ok(ReturnDropProbe {
                        slots,
                        permit_held_on_drop: held_flag,
                        dropped: drop_flag,
                    })
                })
                .await
        });

        tokio::time::timeout(Duration::from_secs(5), started.notified())
            .await
            .unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());

        // 応答 future キャンセル後に work が Ok(ReturnDropProbe) を返しても、
        // 戻り値の破棄が _permit 返却より先に完了することを確認する。
        release.send(()).unwrap();
        jobs.run(|| Ok(())).await.unwrap();
        assert!(dropped.load(Ordering::SeqCst));
        assert!(
            permit_held_on_drop.load(Ordering::SeqCst),
            "キャンセル競合時の戻り値資源も Semaphore 枠返却前に破棄する"
        );
    }

    #[tokio::test]
    async fn work_runs_off_the_async_thread() {
        let caller = std::thread::current().id();
        let jobs = PdfJobs::new(1, Duration::from_secs(5));
        let actual = jobs.run(|| Ok(std::thread::current().id())).await.unwrap();
        assert_ne!(caller, actual);
    }
}
