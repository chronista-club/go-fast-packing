//! 文書の原子的な保存と、GUI・Agent・外部編集に共通の版履歴。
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

/// 本文のUTF-8バイト列のsha256。整形や改行を正規化しない。
pub fn version_of(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// 排他の中で現在値を読み、期待版を確認してから編集・保存する。
/// fが失敗すれば文書・索引・snapshotは公開しない（排他用dir/lockは残る）。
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

/// 本文に依存する見出しも排他の中で確定する。期待版の確認後に一度だけ f を呼ぶ。
/// f が検証に失敗したら、本文・履歴のどちらも公開しない。
pub fn update_with_change<E>(
    doc: &Path,
    expected: Option<&str>,
    f: impl FnOnce(&str) -> Result<(String, Change), E>,
) -> Result<Saved, UpdateError<E>> {
    let paths = Paths::new(doc)?;
    let _lock = paths.write_lock()?;
    let current = read_optional(&paths.doc)?;
    check_expected(current.as_deref().unwrap_or(""), expected)?;
    let mut h = paths.read_verified_index()?;
    let (next, change) = f(current.as_deref().unwrap_or("")).map_err(UpdateError::Edit)?;
    // 編集や検証の失敗後にbaselineだけが増えることも防ぐ。
    paths.capture_current(&mut h, current.as_deref())?;
    paths.append(&mut h, &next, change)?;
    paths.publish(&next, &h)?;
    Ok(saved(next, h))
}

pub fn undo(doc: &Path, expected: Option<&str>) -> Result<Saved, StoreError> {
    move_head(doc, expected, false)
}
pub fn redo(doc: &Path, expected: Option<&str>) -> Result<Saved, StoreError> {
    move_head(doc, expected, true)
}

fn move_head(doc: &Path, expected: Option<&str>, forward: bool) -> Result<Saved, StoreError> {
    let paths = Paths::new(doc)?;
    let _lock = paths.write_lock()?;
    let current = read_optional(&paths.doc)?;
    check_expected(current.as_deref().unwrap_or(""), expected)?;
    let mut h = paths.read_verified_index()?;
    let external = differs(&h, current.as_deref());
    // 外部編集のあとにredoすべき枝は無い。現在値を確保して古いredoを外す。
    paths.capture_current(&mut h, current.as_deref())?;
    let next_head = if forward {
        h.head.checked_add(1).filter(|i| *i < h.entries.len())
    } else {
        h.head.checked_sub(1)
    };
    let Some(next_head) = next_head else {
        if external && !h.entries.is_empty() {
            paths.write_index(&h)?;
        }
        return Err(if forward {
            StoreError::NoRedo
        } else {
            StoreError::NoUndo
        });
    };
    h.head = next_head;
    let text = paths.snapshot(&h.entries[h.head].version)?;
    paths.publish(&text, &h)?;
    Ok(saved(text, h))
}

/// 読むだけ。dir/lockも新設しない。未記録の現在値はexternal_changeで知らせる。
/// 索引の形とhash書式を確認するがsnapshotは開かない。実体の破損は更新・復元時に検出する。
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
        let parent = parent.canonicalize()?; // 無い案件フォルダを再作成しない。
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
    // 書き込み側は参照している全版の実体を検証する。閲覧のたびには走らせない。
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
    fn capture_current(&self, h: &mut History, current: Option<&str>) -> Result<(), StoreError> {
        if let Some(text) = current {
            if differs(h, current) {
                let label = if h.entries.is_empty() {
                    "履歴を取り始める前の文書"
                } else {
                    "外部で変更された文書"
                };
                self.append(
                    h,
                    text,
                    Change {
                        actor: Actor::External,
                        label: label.into(),
                    },
                )?;
            }
        } else if !h.entries.is_empty() {
            return Err(StoreError::Corrupt(
                "履歴のある文書が無い。削除からの復元は未対応".into(),
            ));
        }
        Ok(())
    }
    fn append(&self, h: &mut History, text: &str, change: Change) -> Result<(), StoreError> {
        let version = self.keep_snapshot(text)?;
        h.entries
            .truncate(if h.entries.is_empty() { 0 } else { h.head + 1 });
        let id = uuid::Uuid::now_v7();
        h.entries.push(Entry {
            id: id.to_string(),
            at_ms: id.get_timestamp().unwrap().to_unix().0 * 1000
                + u64::from(id.get_timestamp().unwrap().to_unix().1) / 1_000_000,
            actor: change.actor,
            label: change.label,
            version,
        });
        h.head = h.entries.len() - 1;
        h.external_change = false;
        Ok(())
    }
    fn write_index(&self, h: &History) -> Result<(), StoreError> {
        atomic(&self.dir.join("index.kdl"), encode(h).as_bytes())
    }
    fn publish(&self, text: &str, h: &History) -> Result<(), StoreError> {
        atomic(&self.doc, text.as_bytes())?;
        self.write_index(h)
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
