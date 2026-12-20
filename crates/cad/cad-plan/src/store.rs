use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    Gui,
    Agent,
    External,
}
#[derive(Debug, Clone)]
pub struct Change {
    pub actor: Actor,
    pub label: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub id: String,
    pub at_ms: u64,
    pub actor: Actor,
    pub label: String,
    pub version: String,
}
#[derive(Debug, Clone, Default, Serialize)]
pub struct History {
    pub entries: Vec<Entry>,
    pub head: usize,
    pub external_change: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct Saved {
    pub version: String,
    pub text: String,
    pub history: History,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("文書の版が変わった: {current}")]
    Conflict { current: String },
    #[error("これより前の版は無い")]
    NoUndo,
    #[error("やり直す版は無い")]
    NoRedo,
    #[error("履歴が壊れている: {0}")]
    Corrupt(String),
    #[error("保存I/O: {0}")]
    Io(#[from] std::io::Error),
}
#[derive(Debug, thiserror::Error)]
pub enum UpdateError<E> {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("編集を保存しなかった: {0}")]
    Edit(E),
}

use club_kdl::{Document, Entry as KEntry, Node, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
};

pub fn version_of(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub fn update<E>(
    doc: &Path,
    expected: Option<&str>,
    change: Change,
    f: impl FnOnce(&str) -> Result<String, E>,
) -> Result<Saved, UpdateError<E>> {
    update_with_change(doc, expected, |current| {
        f(current).map(|text| (text, change))
    })
}

pub fn update_with_change<E>(
    doc: &Path,
    expected: Option<&str>,
    f: impl FnOnce(&str) -> Result<(String, Change), E>,
) -> Result<Saved, UpdateError<E>> {
    let paths = Paths::new(doc)?;
    let locked = paths.begin_write(expected)?;
    let prepared = locked.apply_edit(f)?;
    Ok(prepared.commit()?)
}

pub fn undo(doc: &Path, expected: Option<&str>) -> Result<Saved, StoreError> {
    move_head(doc, expected, false)
}
pub fn redo(doc: &Path, expected: Option<&str>) -> Result<Saved, StoreError> {
    move_head(doc, expected, true)
}

fn move_head(doc: &Path, expected: Option<&str>, forward: bool) -> Result<Saved, StoreError> {
    let paths = Paths::new(doc)?;
    paths.begin_write(expected)?.move_head(forward)
}

pub fn history(doc: &Path) -> Result<History, StoreError> {
    let paths = Paths::new(doc)?;
    let _lock = paths.read_lock()?;
    let mut h = paths.read_index()?;
    let current = read_optional(&paths.doc)?;
    h.external_change = differs(&h, current.as_deref());
    Ok(h)
}

fn differs(h: &History, current: Option<&str>) -> bool {
    match (h.entries.get(h.head), current) {
        (None, None) => false,
        (Some(entry), Some(text)) => entry.version != version_of(text),
        _ => true,
    }
}
fn check_expected(text: &str, expected: Option<&str>) -> Result<(), StoreError> {
    let current = version_of(text);
    if expected.is_some_and(|e| e != current) {
        return Err(StoreError::Conflict { current });
    }
    Ok(())
}
fn saved(text: String, history: History) -> Saved {
    Saved {
        version: version_of(&text),
        text,
        history,
    }
}

struct Paths {
    doc: PathBuf,
    dir: PathBuf,
}
impl Paths {
    fn new(doc: &Path) -> Result<Self, StoreError> {
        let parent = doc
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = parent.canonicalize()?;
        if parent.components().any(|c| {
            c.as_os_str()
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".history")
        }) {
            return Err(StoreError::Corrupt(
                "履歴フォルダ内は編集対象の文書にできない".into(),
            ));
        }
        let name = doc
            .file_name()
            .ok_or_else(|| StoreError::Corrupt("文書名が無い".into()))?;
        let doc = parent.join(name);
        regular_or_missing(&doc, false)?;
        let mut stem = doc
            .file_stem()
            .ok_or_else(|| StoreError::Corrupt("文書名が無い".into()))?
            .to_os_string();
        stem.push(".history");
        let dir = parent.join(stem);
        regular_or_missing(&dir, true)?;
        Ok(Self { doc, dir })
    }
    fn write_lock(&self) -> Result<Lock, StoreError> {
        fs::create_dir_all(&self.dir)?;
        regular_or_missing(&self.dir, true)?;
        let path = self.dir.join("lock");
        regular_or_missing(&path, false)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.lock()?;
        Ok(Lock(file))
    }
    fn read_lock(&self) -> Result<Option<Lock>, StoreError> {
        let path = self.dir.join("lock");
        regular_or_missing(&path, false)?;
        match File::open(path) {
            Ok(file) => {
                file.lock_shared()?;
                Ok(Some(Lock(file)))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn read_index(&self) -> Result<History, StoreError> {
        let Some(text) = read_optional(&self.dir.join("index.kdl"))? else {
            return Ok(History::default());
        };
        decode(&text)
    }
    fn read_verified_index(&self) -> Result<History, StoreError> {
        let h = self.read_index()?;
        for entry in &h.entries {
            self.snapshot(&entry.version)?;
        }
        Ok(h)
    }
    fn snapshot_path(&self, version: &str) -> Result<PathBuf, StoreError> {
        if !valid_hash(version) {
            return Err(StoreError::Corrupt("snapshotのhashが不正".into()));
        }
        let dir = self.dir.join("snapshots");
        regular_or_missing(&dir, true)?;
        Ok(dir.join(format!("{version}.gfp")))
    }
    fn snapshot(&self, version: &str) -> Result<String, StoreError> {
        let path = self.snapshot_path(version)?;
        let text = read_optional(&path)?
            .ok_or_else(|| StoreError::Corrupt(format!("snapshotが無い: {version}")))?;
        if version_of(&text) != version {
            return Err(StoreError::Corrupt(format!(
                "snapshotの内容がhashと違う: {version}"
            )));
        }
        Ok(text)
    }
    fn keep_snapshot(&self, text: &str) -> Result<String, StoreError> {
        let version = version_of(text);
        let path = self.snapshot_path(&version)?;
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        regular_or_missing(parent, true)?;
        regular_or_missing(&path, false)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        tmp.write_all(text.as_bytes())?;
        tmp.as_file().sync_all()?;
        match tmp.persist_noclobber(&path) {
            Ok(_) => sync_dir(parent)?,
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
                self.snapshot(&version)?;
            }
            Err(e) => return Err(e.error.into()),
        }
        Ok(version)
    }
    fn begin_write(&self, expected: Option<&str>) -> Result<LockedPlanWrite<'_>, StoreError> {
        let lock = self.write_lock()?;
        let current = read_optional(&self.doc)?;
        check_expected(current.as_deref().unwrap_or(""), expected)?;
        let history = self.read_verified_index()?;
        Ok(LockedPlanWrite {
            _lock: lock,
            paths: self,
            current,
            history,
        })
    }
}

/// 排他ロック取得・`expected` 照合・検証済み履歴読取を通過した書込証跡。
/// baseline snapshot の保存や正本公開は本型（および編集成功後の [`PreparedEdit`]）経由に限定する。
struct LockedPlanWrite<'a> {
    _lock: Lock,
    paths: &'a Paths,
    current: Option<String>,
    history: History,
}

/// 排他ロック下の編集クロージャ `f` が `Ok` を返した後にのみ構築される線形証跡型。
/// 編集失敗時に孤立した baseline snapshot をディスクへ書き込む経路を型で塞ぐ。
struct PreparedEdit<'a> {
    write: LockedPlanWrite<'a>,
    next: String,
    change: Change,
}

impl<'a> LockedPlanWrite<'a> {
    fn apply_edit<E>(
        self,
        f: impl FnOnce(&str) -> Result<(String, Change), E>,
    ) -> Result<PreparedEdit<'a>, UpdateError<E>> {
        let (next, change) = f(self.current.as_deref().unwrap_or("")).map_err(UpdateError::Edit)?;
        Ok(PreparedEdit {
            write: self,
            next,
            change,
        })
    }

    fn capture_current(&mut self) -> Result<(), StoreError> {
        if let Some(text) = self.current.as_deref() {
            if differs(&self.history, Some(text)) {
                let label = if self.history.entries.is_empty() {
                    "履歴を取り始める前の文書"
                } else {
                    "外部で変更された文書"
                };
                Self::append_to(
                    self.paths,
                    &mut self.history,
                    text,
                    Change {
                        actor: Actor::External,
                        label: label.into(),
                    },
                )?;
            }
        } else if !self.history.entries.is_empty() {
            return Err(StoreError::Corrupt(
                "履歴のある文書が無い。削除からの復元は未対応".into(),
            ));
        }
        Ok(())
    }

    fn append(&mut self, text: &str, change: Change) -> Result<(), StoreError> {
        Self::append_to(self.paths, &mut self.history, text, change)
    }

    fn append_to(
        paths: &Paths,
        history: &mut History,
        text: &str,
        change: Change,
    ) -> Result<(), StoreError> {
        let version = paths.keep_snapshot(text)?;
        history.entries.truncate(if history.entries.is_empty() {
            0
        } else {
            history.head + 1
        });
        let id = uuid::Uuid::now_v7();
        history.entries.push(Entry {
            id: id.to_string(),
            at_ms: id.get_timestamp().unwrap().to_unix().0 * 1000
                + u64::from(id.get_timestamp().unwrap().to_unix().1) / 1_000_000,
            actor: change.actor,
            label: change.label,
            version,
        });
        history.head = history.entries.len() - 1;
        history.external_change = false;
        Ok(())
    }

    fn write_index(&self) -> Result<(), StoreError> {
        atomic(
            &self.paths.dir.join("index.kdl"),
            encode(&self.history).as_bytes(),
        )
    }

    fn publish(&self, text: &str) -> Result<(), StoreError> {
        atomic(&self.paths.doc, text.as_bytes())?;
        self.write_index()
    }

    fn move_head(mut self, forward: bool) -> Result<Saved, StoreError> {
        let external = differs(&self.history, self.current.as_deref());
        self.capture_current()?;
        let next_head = if forward {
            self.history
                .head
                .checked_add(1)
                .filter(|i| *i < self.history.entries.len())
        } else {
            self.history.head.checked_sub(1)
        };
        let Some(next_head) = next_head else {
            if external && !self.history.entries.is_empty() {
                self.write_index()?;
            }
            return Err(if forward {
                StoreError::NoRedo
            } else {
                StoreError::NoUndo
            });
        };
        self.history.head = next_head;
        let text = self
            .paths
            .snapshot(&self.history.entries[self.history.head].version)?;
        self.publish(&text)?;
        Ok(saved(text, self.history))
    }
}

impl PreparedEdit<'_> {
    fn commit(mut self) -> Result<Saved, StoreError> {
        self.write.capture_current()?;
        self.write.append(&self.next, self.change)?;
        self.write.publish(&self.next)?;
        Ok(saved(self.next, self.write.history))
    }
}

// Dropで明示unlock。子processがfdを継承していても操作完了後に排他を残さない。
struct Lock(File);
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
fn regular_or_missing(path: &Path, directory: bool) -> Result<(), StoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => Ok(()),
        Ok(_) => Err(StoreError::Corrupt(format!(
            "通常の{}ではない: {}",
            if directory { "directory" } else { "file" },
            path.display()
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
fn read_optional(path: &Path) -> Result<Option<String>, StoreError> {
    regular_or_missing(path, false)?;
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    regular_or_missing(path, false)?;
    let parent = path.parent().unwrap();
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    if let Ok(meta) = fs::metadata(path) {
        tmp.as_file().set_permissions(meta.permissions())?;
    }
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    sync_dir(parent)
}
fn sync_dir(path: &Path) -> Result<(), StoreError> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn actor_code(actor: Actor) -> &'static str {
    match actor {
        Actor::Gui => "gui",
        Actor::Agent => "agent",
        Actor::External => "external",
    }
}
fn encode(h: &History) -> String {
    let mut root = Node::new("gfp-plan-history");
    root.entries_mut().extend([
        KEntry::prop("version", Value::Integer(1)),
        KEntry::prop("head", Value::Integer(h.head as i128)),
    ]);
    for entry in &h.entries {
        let mut node = Node::new("entry");
        node.entries_mut().extend([
            KEntry::prop("id", Value::String(entry.id.clone().into())),
            KEntry::prop("at-ms", Value::Integer(entry.at_ms.into())),
            KEntry::prop("actor", Value::String(actor_code(entry.actor).into())),
            KEntry::prop("label", Value::String(entry.label.clone().into())),
            KEntry::prop("version", Value::String(entry.version.clone().into())),
        ]);
        root.children_mut().push(node);
    }
    Document::from_nodes(vec![root]).to_string()
}
fn corrupt(reason: &str) -> StoreError {
    StoreError::Corrupt(reason.into())
}
fn shape(node: &Node<'_>, name: &str, keys: &[&str]) -> Result<(), StoreError> {
    let names: HashSet<_> = node.entries().iter().filter_map(|e| e.name()).collect();
    if node.name() != name
        || node.ty().is_some()
        || node.entries().iter().any(|e| e.ty().is_some())
        || node.entries().len() != keys.len()
        || names.len() != keys.len()
        || !keys.iter().all(|k| names.contains(k))
    {
        return Err(corrupt("未知/重複/欠落した索引の項目"));
    }
    Ok(())
}
fn string(node: &Node<'_>, key: &str) -> Result<String, StoreError> {
    node.prop(key)
        .and_then(Value::as_string)
        .map(str::to_owned)
        .ok_or_else(|| corrupt("文字列でない索引の値"))
}
fn integer(node: &Node<'_>, key: &str) -> Result<u64, StoreError> {
    node.prop(key)
        .and_then(Value::as_integer)
        .and_then(|v| u64::try_from(v).ok())
        .ok_or_else(|| corrupt("非負整数でない索引の値"))
}
fn decode(text: &str) -> Result<History, StoreError> {
    let doc = Document::parse(text).map_err(|e| StoreError::Corrupt(e.to_string()))?;
    if doc.nodes().len() != 1 {
        return Err(corrupt("索引のrootは1つ必要"));
    }
    let root = &doc.nodes()[0];
    shape(root, "gfp-plan-history", &["version", "head"])?;
    if integer(root, "version")? != 1 {
        return Err(corrupt("未対応の索引版"));
    }
    let head = usize::try_from(integer(root, "head")?).map_err(|_| corrupt("headが範囲外"))?;
    let mut entries = Vec::new();
    let mut ids = HashSet::new();
    for node in root.children() {
        shape(node, "entry", &["id", "at-ms", "actor", "label", "version"])?;
        if !node.children().is_empty() {
            return Err(corrupt("entryに未知の子がある"));
        }
        let id = string(node, "id")?;
        let uuid = uuid::Uuid::parse_str(&id).map_err(|_| corrupt("entry idがUUIDでない"))?;
        if uuid.get_version_num() != 7 || !ids.insert(uuid) {
            return Err(corrupt("entry idがv7でない/重複している"));
        }
        let actor = match string(node, "actor")?.as_str() {
            "gui" => Actor::Gui,
            "agent" => Actor::Agent,
            "external" => Actor::External,
            _ => return Err(corrupt("未知のactor")),
        };
        let version = string(node, "version")?;
        if !valid_hash(&version) {
            return Err(corrupt("不正なsnapshot hash"));
        }
        entries.push(Entry {
            id,
            at_ms: integer(node, "at-ms")?,
            actor,
            label: string(node, "label")?,
            version,
        });
    }
    if entries.is_empty() || head >= entries.len() {
        return Err(corrupt("索引のheadが範囲外/空"));
    }
    Ok(History {
        entries,
        head,
        external_change: false,
    })
}
