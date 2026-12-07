//! 小規模なJSON storeの保存基盤。同一instanceをArcで共有する単一サーバ向け。
//! 業務判定は呼出元が持ち、保存失敗した候補を公開しない。

use serde::{Serialize, de::DeserializeOwned};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::{RwLock, RwLockReadGuard};

pub(crate) struct JsonFile<T> {
    path: PathBuf,
    state: Arc<RwLock<T>>,
}

impl<T> JsonFile<T>
where
    T: Serialize + DeserializeOwned + Clone + Default + Send + Sync + 'static,
{
    /// 不在は空。seedがある場合だけ不在時に保存する。空ファイルはseedに置き換えない。
    pub(crate) async fn open(path: PathBuf, seed: Option<T>) -> anyhow::Result<Self> {
        let read_path = path.clone();
        let state = tokio::task::spawn_blocking(move || -> anyhow::Result<T> {
            match std::fs::read_to_string(&read_path) {
                Ok(raw) if raw.trim().is_empty() => Ok(T::default()),
                Ok(raw) => Ok(serde_json::from_str(&raw)?),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    if let Some(seed) = seed {
                        save(&read_path, &seed)?;
                        Ok(seed)
                    } else {
                        Ok(T::default())
                    }
                }
                Err(error) => Err(error.into()),
            }
        })
        .await??;
        Ok(Self {
            path,
            state: Arc::new(RwLock::new(state)),
        })
    }

    pub(crate) async fn read(&self) -> RwLockReadGuard<'_, T> {
        self.state.read().await
    }

    /// Some = 保存して結果を返す。None = 変更せず、ファイルにも触れない。
    pub(crate) async fn update<R: Send + 'static>(
        &self,
        change: impl FnOnce(&mut T) -> Option<R> + Send + 'static,
    ) -> anyhow::Result<Option<R>> {
        let mut guard = self.state.clone().write_owned().await;
        let path = self.path.clone();
        // 呼出元が中断してもcommitを完結させるため、guardもblocking taskに所有させる。
        // この中にはawaitを置かず、保存成功から公開までの間にキャンセル点を作らない。
        tokio::task::spawn_blocking(move || -> anyhow::Result<Option<R>> {
            let mut candidate = guard.clone();
            let Some(result) = change(&mut candidate) else {
                return Ok(None);
            };
            save(&path, &candidate)?;
            *guard = candidate;
            Ok(Some(result))
        })
        .await?
    }
}

/// 同じディレクトリの一意なtempへ書き、保存先を原子的に置換する。失敗時はtempをdropで除去。
fn save<T: Serialize>(path: &Path, state: &T) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec_pretty(state)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".gfp-json-")
        .tempfile_in(parent)?;
    temporary.write_all(&bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    // 設計記録: HTTP要求のキャンセルで保存とメモリを分裂させない。
    use super::*;
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;
    use tokio::sync::Notify;

    struct SerializationGate {
        started: Notify,
        release: Mutex<mpsc::Receiver<()>>,
    }

    #[derive(Clone, Default, serde::Deserialize)]
    struct State {
        value: u32,
        #[serde(skip)]
        gate: Option<Arc<SerializationGate>>,
    }

    impl Serialize for State {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            if let Some(gate) = &self.gate {
                gate.started.notify_one();
                gate.release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .map_err(serde::ser::Error::custom)?;
            }
            #[derive(Serialize)]
            struct DiskState {
                value: u32,
            }
            DiskState { value: self.value }.serialize(serializer)
        }
    }

    #[tokio::test]
    async fn cancelled_caller_does_not_split_disk_and_memory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let store = Arc::new(
            JsonFile::open(path.clone(), Some(State::default()))
                .await
                .unwrap(),
        );
        let (release, receiver) = mpsc::channel();
        let gate = Arc::new(SerializationGate {
            started: Notify::new(),
            release: Mutex::new(receiver),
        });
        let writer = store.clone();
        let write_gate = gate.clone();
        let request = tokio::spawn(async move {
            writer
                .update(move |state| {
                    state.value = 1;
                    state.gate = Some(write_gate);
                    Some(())
                })
                .await
        });
        tokio::time::timeout(Duration::from_secs(10), gate.started.notified())
            .await
            .unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        release.send(()).unwrap();

        // sleepの長さに頼らず、開始済みの実ファイル保存が終わるまで観測する。
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let raw = tokio::fs::read_to_string(&path).await.unwrap();
                if serde_json::from_str::<State>(&raw).unwrap().value == 1 {
                    break;
                }
                tokio::task::yield_now().await;
            }
            assert_eq!(
                store.read().await.value,
                1,
                "保存したcommitはキャンセル後もメモリへ公開する"
            );
        })
        .await
        .unwrap();
    }
}
