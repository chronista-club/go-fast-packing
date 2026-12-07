//! 図面ページのディスクキャッシュ（`docs/PANE-MECHANISM.md` §8 Q6）— pdftoppm の結果を app support に置く。
//!
//! S3 の `render_page` は毎回 pdftoppm を呼ぶ（150dpi の A3 で数百 ms〜秒、0.3〜1.3 MB）。分冊をめくる
//! たび・案件を開き直すたびに同じページを描き直すのは無駄なので、**マシンに属する**キャッシュとして
//! `<app support>/cache/pages/<sha256>/<page>@<dpi>.png` に置く（PROJECT-LAYOUT §3.2。案件フォルダには
//! GFP の都合のファイルを増やさない）。
//!
//! - **キーはファイルの sha256**（相対パスではない）— 同じパスで差し替えられた改訂図を古い画像で
//!   出さない。sha256 はプロセス内の stamp（size / mtime / ctime / inode、gfp-estimate `originals.rs` と
//!   同じ流儀）で再計算を省く: 図面集は 100 MB 級もあるので、ページを送るたびに読み直さない
//! - 書き込みは temp + rename（途中で落ちた PNG を hit にしない）
//! - 上限（既定 512 MB）を超えたら古い順（mtime）に消す。壊れていても消せばよいだけの派生物
//! - 読み取りが失敗したら miss 扱い（描き直す）。キャッシュの故障で図面が見えなくならない

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// キャッシュの上限（bytes）。超えたら古い順に消す。
pub const DEFAULT_CAP_BYTES: u64 = 512 * 1024 * 1024;

/// 確かめ済みファイルの識別 stat: (size, mtime ns, ctime ns, inode)。`touch` で mtime を戻しても ctime は
/// 動くので、改訂を見逃さない。unix 以外は ctime / inode を 0。
type Stamp = (u64, u128, i128, u64);

fn stamp(md: &std::fs::Metadata) -> Stamp {
    let mtime_ns = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    #[cfg(unix)]
    let (ctime_ns, ino) = {
        use std::os::unix::fs::MetadataExt;
        (
            md.ctime() as i128 * 1_000_000_000 + md.ctime_nsec() as i128,
            md.ino(),
        )
    };
    #[cfg(not(unix))]
    let (ctime_ns, ino) = (0i128, 0u64);
    (md.len(), mtime_ns, ctime_ns, ino)
}

/// このプロセスで sha256 を実計算したファイルの stamp → sha256。
fn memo() -> &'static Mutex<HashMap<PathBuf, (Stamp, String)>> {
    static MEMO: OnceLock<Mutex<HashMap<PathBuf, (Stamp, String)>>> = OnceLock::new();
    MEMO.get_or_init(|| Mutex::new(HashMap::new()))
}

/// ファイルの sha256（hex）。同じ stamp なら再計算しない。
pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    let md = std::fs::metadata(path)?;
    let st = stamp(&md);
    if let Ok(m) = memo().lock()
        && let Some((s, sha)) = m.get(path)
        && *s == st
    {
        return Ok(sha.clone());
    }
    let sha = crate::sources::scan::sha256_of(path)?;
    if let Ok(mut m) = memo().lock() {
        m.insert(path.to_path_buf(), (st, sha.clone()));
    }
    Ok(sha)
}

/// PDF の総ページ数（pdfinfo）を sha256 でメモ化する。中身が同じなら枚数も同じ。
pub fn page_count_cached(sha256: &str, path: &Path) -> Option<usize> {
    static MEMO: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    let memo = MEMO.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(m) = memo.lock()
        && let Some(n) = m.get(sha256)
    {
        return Some(*n);
    }
    let n = cad_pdf::index_sheets::page_count(path).ok()?;
    if let Ok(mut m) = memo.lock() {
        m.insert(sha256.to_string(), n);
    }
    Some(n)
}

/// ディスクキャッシュ。`dir` はキャッシュの根（`<app support>/cache/pages`）。
#[derive(Debug, Clone)]
pub struct PageCache {
    dir: PathBuf,
    cap_bytes: u64,
}

impl PageCache {
    pub fn new(dir: PathBuf, cap_bytes: u64) -> Self {
        Self { dir, cap_bytes }
    }

    /// キャッシュ上の置き場（純関数）。`<dir>/<sha256>/<page>@<dpi>.png`。
    /// `sha256` は [`file_sha256`] の hex（64 桁）だけを想定 — パスの断片を join しない（家風の封じ込め）。
    pub fn path_for(&self, sha256: &str, page: usize, dpi: u32) -> PathBuf {
        debug_assert!(
            sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "sha256 は hex 64 桁: {sha256}"
        );
        self.dir.join(sha256).join(format!("{page}@{dpi}.png"))
    }

    /// hit なら PNG。無い / 読めない / 空は miss（None）。
    pub fn get(&self, sha256: &str, page: usize, dpi: u32) -> Option<Vec<u8>> {
        let p = self.path_for(sha256, page, dpi);
        let bytes = std::fs::read(&p).ok()?;
        // PNG 署名 8 byte（`\x89PNG\r\n\x1a\n`）が無ければ壊れている（途中で切れた等）→ 消して miss
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            let _ = std::fs::remove_file(&p);
            return None;
        }
        // 触った時刻を進める（古い順の eviction で「最近使った」を残す）。失敗しても hit は hit
        let _ = filetime_touch(&p);
        Some(bytes)
    }

    /// 書く（temp + rename）。書けなくても Err を返すだけ（呼ぶ側は描画結果をそのまま使う）。
    pub fn put(&self, sha256: &str, page: usize, dpi: u32, png: &[u8]) -> std::io::Result<()> {
        let p = self.path_for(sha256, page, dpi);
        let parent = p.parent().expect("path_for は必ず親を持つ");
        std::fs::create_dir_all(parent)?;
        let tmp = parent.join(format!(".{page}@{dpi}.{}.tmp", uuid::Uuid::now_v7()));
        std::fs::write(&tmp, png)?;
        std::fs::rename(&tmp, &p)?;
        self.evict();
        Ok(())
    }

    /// 合計が上限を超えていたら古い順（mtime）に消して上限以下にする。空になった sha ディレクトリも消す。
    pub fn evict(&self) {
        let mut entries: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
        let Ok(shas) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for sha in shas.flatten() {
            let Ok(files) = std::fs::read_dir(sha.path()) else {
                continue;
            };
            for f in files.flatten() {
                let Ok(md) = f.metadata() else { continue };
                if !md.is_file() {
                    continue;
                }
                let mtime = md.modified().unwrap_or(std::time::UNIX_EPOCH);
                entries.push((mtime, md.len(), f.path()));
            }
        }
        let mut total: u64 = entries.iter().map(|e| e.1).sum();
        if total <= self.cap_bytes {
            return;
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
        for (_, size, path) in entries {
            if total <= self.cap_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(size);
                if let Some(dir) = path.parent() {
                    let _ = std::fs::remove_dir(dir); // 空のときだけ消える
                }
            }
        }
    }

    /// 合計サイズ（テスト用）。
    #[cfg(test)]
    fn total_bytes(&self) -> u64 {
        let mut total = 0;
        if let Ok(shas) = std::fs::read_dir(&self.dir) {
            for sha in shas.flatten() {
                if let Ok(files) = std::fs::read_dir(sha.path()) {
                    for f in files.flatten() {
                        if let Ok(md) = f.metadata()
                            && md.is_file()
                        {
                            total += md.len();
                        }
                    }
                }
            }
        }
        total
    }
}

/// mtime を今にする（eviction の「最近使った」印）。`File::set_modified` は std 1.75+。
fn filetime_touch(p: &Path) -> std::io::Result<()> {
    let f = std::fs::OpenOptions::new().write(true).open(p)?;
    f.set_modified(std::time::SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(n: usize) -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
        v.resize(n, 0xAB);
        v
    }

    /// put → get で同じ bytes。page / dpi / sha が違えば miss。
    #[test]
    fn put_get_roundtrip_and_misses() {
        let tmp = tempfile::tempdir().unwrap();
        let c = PageCache::new(tmp.path().join("pages"), DEFAULT_CAP_BYTES);
        let sha = "a".repeat(64);
        assert!(c.get(&sha, 1, 150).is_none());
        c.put(&sha, 1, 150, &png(100)).unwrap();
        assert_eq!(c.get(&sha, 1, 150).unwrap(), png(100));
        assert!(c.get(&sha, 2, 150).is_none());
        assert!(c.get(&sha, 1, 72).is_none());
        assert!(c.get(&"b".repeat(64), 1, 150).is_none());
        assert_eq!(c.path_for(&sha, 3, 110).file_name().unwrap(), "3@110.png");
        assert!(
            !tmp.path().join("pages").join(&sha).join(".1@150").exists(),
            "temp は残らない"
        );
    }

    /// 壊れた（PNG でない / 空の）キャッシュは miss にして消す。
    #[test]
    fn corrupt_entries_are_misses_and_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let c = PageCache::new(tmp.path().join("pages"), DEFAULT_CAP_BYTES);
        let sha = "a".repeat(64);
        let p = c.path_for(&sha, 1, 150);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"not a png at all").unwrap();
        assert!(c.get(&sha, 1, 150).is_none());
        assert!(!p.exists(), "壊れた entry は消える");
        std::fs::write(&p, b"").unwrap();
        assert!(c.get(&sha, 1, 150).is_none());
    }

    /// 上限を超えたら古い順に消える。最近 get したものは残る。
    #[test]
    fn evicts_oldest_first_and_keeps_recently_used() {
        let tmp = tempfile::tempdir().unwrap();
        let c = PageCache::new(tmp.path().join("pages"), 250);
        let sha = "a".repeat(64);
        c.put(&sha, 1, 150, &png(100)).unwrap();
        let old = c.path_for(&sha, 1, 150);
        // 1 を「昔」にする
        let f = std::fs::OpenOptions::new().write(true).open(&old).unwrap();
        f.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000))
            .unwrap();
        c.put(&sha, 2, 150, &png(100)).unwrap();
        assert_eq!(c.total_bytes(), 200);
        // get で 1 を「最近」にしてから 3 を足す → 2 が消える
        assert!(c.get(&sha, 1, 150).is_some());
        let two = c.path_for(&sha, 2, 150);
        let f = std::fs::OpenOptions::new().write(true).open(&two).unwrap();
        f.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(2_000))
            .unwrap();
        c.put(&sha, 3, 150, &png(100)).unwrap();
        assert!(c.total_bytes() <= 250);
        assert!(c.get(&sha, 2, 150).is_none(), "一番古い 2 が消える");
        assert!(c.get(&sha, 1, 150).is_some() && c.get(&sha, 3, 150).is_some());
    }

    /// 空の sha ディレクトリは eviction で消える。
    #[test]
    fn evict_removes_empty_sha_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let c = PageCache::new(tmp.path().join("pages"), 50);
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        c.put(&a, 1, 150, &png(40)).unwrap();
        let old = c.path_for(&a, 1, 150);
        std::fs::OpenOptions::new()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(10))
            .unwrap();
        c.put(&b, 1, 150, &png(40)).unwrap();
        assert!(
            !tmp.path().join("pages").join(&a).exists(),
            "空になった a/ は消える"
        );
        assert!(c.get(&b, 1, 150).is_some());
    }

    /// sha256 は stamp が同じなら再計算しない（memo）、中身が変われば変わる。
    #[test]
    fn file_sha256_memoizes_by_stamp() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("x.pdf");
        std::fs::write(&p, b"%PDF-1").unwrap();
        let s1 = file_sha256(&p).unwrap();
        assert_eq!(s1.len(), 64);
        assert_eq!(file_sha256(&p).unwrap(), s1);
        // memo を本当に参照している証拠: 同じ stamp で番兵を差し込むと、それが返る（再計算していない）
        let st = stamp(&std::fs::metadata(&p).unwrap());
        memo()
            .lock()
            .unwrap()
            .insert(p.clone(), (st, "f".repeat(64)));
        assert_eq!(
            file_sha256(&p).unwrap(),
            "f".repeat(64),
            "stamp が同じなら memo を返す"
        );
        std::fs::write(&p, "%PDF-2 (改訂)".as_bytes()).unwrap();
        let s2 = file_sha256(&p).unwrap();
        assert_ne!(s1, s2, "中身が変われば stamp が変わり再計算される");
    }
}
