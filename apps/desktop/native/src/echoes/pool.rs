//! LanePool — cwd → engine host の LRU プロセスキャッシュ（D4b 新規）。
//!
//! ## なぜ pool か（spec §1）
//! 会話本文の SSOT は claude transcript（`~/.claude/projects/*/<sid>.jsonl`）、cwd →
//! session_id の索引は [`super::catalog::SessionCatalog`] が持つ。**host（engine
//! プロセス）は捨てても会話は死なない** — evict して stop しても transcript + catalog
//! が残るので、次の attach/submit で resume + replay により復元できる。したがって
//! この pool は永続化層ではなく、**純粋な高速化キャッシュ**（直近 N 個の cwd の host
//! を常駐させ、切替を hit=即時 / miss=resume にする）に徹する。
//!
//! ## 実装方針
//! - `Vec<(String, H)>` を **直近順**（先頭 = most-recently-used, 末尾 = LRU）で保持。
//!   cap は一桁想定（default 3）なので線形探索で十分。HashMap は不要（cap 増より
//!   コードの単純さ・順序管理の直截さを優先）。
//! - eviction は純 LRU（busy 考慮なし、D4b MVP。spec §2.3）。
//! - generic `H` — unit test は dummy 型（`String` 等）で実プロセス不要。app 層は
//!   `LanePool<EchoesAgentHost>` として使う。
//!
//! ## API（spec §2.3 で凍結）
//! [`LanePool::get`] は**順序を変えない**（読むだけ）。直近への昇格は
//! [`LanePool::touch`] / [`LanePool::insert`] の責務。この分離により「hit したが
//! まだ active にはしない（background の live event を覗くだけ）」といった呼び元の
//! 意図を pool 側が勝手に上書きしない。
//!
//! data / calculations / actions:
//! - calculations: [`default_cap`]（env パース、純粋）
//! - actions: [`LanePool::insert`] / [`touch`](LanePool::touch) / [`remove`](LanePool::remove)
//!   （内部 Vec を mutate。ただし host の stop 等の副作用は**呼び元**が担う — insert が
//!   返した evictee / 旧値を呼び元が `stop().await` する）

/// cwd（絶対パス文字列）→ host `H` の LRU プール。
///
/// 先頭が most-recently-used、末尾が LRU。cap 超過時は末尾（LRU）を evict する。
#[derive(Debug)]
pub struct LanePool<H> {
    /// 直近順のスロット。`entries[0]` = MRU、`entries[last]` = LRU。
    entries: Vec<(String, H)>,
    /// 常駐上限（>= 1 を保証）。
    cap: usize,
}

impl<H> LanePool<H> {
    /// 上限 `cap` のプールを作る。
    ///
    /// `cap == 0` は 1 に矯正する（debug_assert ではなく矯正を選ぶ理由: env 由来の
    /// 設定値 [`default_cap`] が 0 を返す経路は塞いであるが、呼び元が直接 0 を
    /// 渡した場合でも「1 つは常駐できる」不変を保ち、`insert` が即 evict する
    /// 病的挙動 / panic を避けるため。release でも安全側に倒す）。
    pub fn new(cap: usize) -> Self {
        let cap = cap.max(1);
        Self {
            entries: Vec::with_capacity(cap),
            cap,
        }
    }

    /// cwd の host を借りる。**順序は変えない**（昇格は [`touch`](Self::touch) の責務）。
    pub fn get(&self, cwd: &str) -> Option<&H> {
        self.entries.iter().find(|(k, _)| k == cwd).map(|(_, h)| h)
    }

    /// cwd を直近（先頭）に昇格する。不在キーは no-op。
    pub fn touch(&mut self, cwd: &str) {
        if let Some(pos) = self.position(cwd)
            && pos != 0
        {
            let entry = self.entries.remove(pos);
            self.entries.insert(0, entry);
        }
    }

    /// cwd → host を挿入し、直近（先頭）に置く。
    ///
    /// - **同一キーへの再挿入は置換**とし、旧値を `Some((cwd, old))` で返す（呼び元が
    ///   古い host を `stop` できるように）。置換後は先頭に来る。
    /// - 新規挿入で cap を超えたら **LRU（末尾）を取り出して返す**（呼び元が stop する）。
    /// - どちらでもなければ `None`。
    ///
    /// 返り値の `String` は evict / 置換された **元の cwd キー**。
    pub fn insert(&mut self, cwd: String, h: H) -> Option<(String, H)> {
        // 同一キーは置換。旧値を返し、新値を先頭へ。
        if let Some(pos) = self.position(&cwd) {
            let (old_key, old_host) = self.entries.remove(pos);
            self.entries.insert(0, (cwd, h));
            return Some((old_key, old_host));
        }
        // 新規は先頭へ。
        self.entries.insert(0, (cwd, h));
        // cap 超過なら末尾（LRU）を evict。
        if self.entries.len() > self.cap {
            return self.entries.pop();
        }
        None
    }

    /// cwd の host を取り除いて返す（不在なら `None`）。
    pub fn remove(&mut self, cwd: &str) -> Option<H> {
        self.position(cwd).map(|pos| self.entries.remove(pos).1)
    }

    /// 全 host を取り出してプールを空にする（MRU → LRU 順）。
    ///
    /// credential が変わったとき（積算 MCP の Login / Logout、`docs/ECHOES-MCP-AUTH.md` §3.1）に
    /// 全 engine を撤収し、次 submit で新しい注入材料付きの spawn に倒す経路。host は捨てても
    /// 会話は死なない（transcript / replay log が SSOT）。stop は呼び元の責務。
    pub fn drain(&mut self) -> Vec<(String, H)> {
        std::mem::take(&mut self.entries)
    }

    /// 常駐している host 数。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 空か。
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// cwd のスロット位置（線形探索。cap は一桁想定）。
    fn position(&self, cwd: &str) -> Option<usize> {
        self.entries.iter().position(|(k, _)| k == cwd)
    }
}

/// 既定の常駐上限。`GFP_ECHOES_POOL_CAP` をパースし、未設定 / 無効 / 0 は 3 に倒す。
pub fn default_cap() -> usize {
    std::env::var("GFP_ECHOES_POOL_CAP")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    // dummy host = String。実プロセス不要で LRU ロジックだけを検証する。

    #[test]
    fn insert_get_roundtrip() {
        let mut pool: LanePool<String> = LanePool::new(3);
        assert!(pool.is_empty());
        assert!(pool.insert("/p/a".into(), "host-a".into()).is_none());
        assert_eq!(pool.get("/p/a"), Some(&"host-a".to_string()));
        assert_eq!(pool.get("/p/missing"), None);
        assert_eq!(pool.len(), 1);
        assert!(!pool.is_empty());
    }

    /// drain は全 host を返して空にする（credential 変化時の全撤収経路）。drain 後も再利用できる。
    #[test]
    fn drain_returns_all_and_empties() {
        let mut pool: LanePool<String> = LanePool::new(3);
        pool.insert("/p/a".into(), "a".into());
        pool.insert("/p/b".into(), "b".into());
        let mut keys: Vec<String> = pool.drain().into_iter().map(|(k, _)| k).collect();
        keys.sort();
        assert_eq!(keys, vec!["/p/a".to_string(), "/p/b".to_string()]);
        assert!(pool.is_empty());
        assert_eq!(pool.get("/p/a"), None);
        // drain 後も insert できる（cap は保持）。
        assert!(pool.insert("/p/c".into(), "c".into()).is_none());
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn touch_promotes_to_most_recent() {
        let mut pool: LanePool<String> = LanePool::new(3);
        pool.insert("/p/a".into(), "a".into());
        pool.insert("/p/b".into(), "b".into());
        pool.insert("/p/c".into(), "c".into());
        // 現在の LRU 順（末尾）は a（最古の挿入）。a を touch すると先頭に昇格し、
        // 新たな LRU は b になる。次の cap 超過 insert で b が evict されることで検証。
        pool.touch("/p/a");
        let evicted = pool.insert("/p/d".into(), "d".into());
        assert_eq!(evicted, Some(("/p/b".into(), "b".into())));
        // a は touch で守られ、まだ残っている。
        assert_eq!(pool.get("/p/a"), Some(&"a".to_string()));
    }

    #[test]
    fn touch_missing_key_is_noop() {
        let mut pool: LanePool<String> = LanePool::new(2);
        pool.insert("/p/a".into(), "a".into());
        pool.touch("/p/missing"); // no-op
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.get("/p/a"), Some(&"a".to_string()));
    }

    #[test]
    fn cap_overflow_evicts_lru_and_returns_it() {
        let mut pool: LanePool<String> = LanePool::new(2);
        assert!(pool.insert("/p/a".into(), "a".into()).is_none());
        assert!(pool.insert("/p/b".into(), "b".into()).is_none());
        // cap=2 を超える 3 つめ。LRU（最古の a）が evict され返る。
        let evicted = pool.insert("/p/c".into(), "c".into());
        assert_eq!(evicted, Some(("/p/a".into(), "a".into())));
        assert_eq!(pool.len(), 2);
        assert!(pool.get("/p/a").is_none());
        assert_eq!(pool.get("/p/b"), Some(&"b".to_string()));
        assert_eq!(pool.get("/p/c"), Some(&"c".to_string()));
    }

    #[test]
    fn reinsert_same_key_replaces_and_returns_old() {
        let mut pool: LanePool<String> = LanePool::new(3);
        pool.insert("/p/a".into(), "old".into());
        pool.insert("/p/b".into(), "b".into());
        // 同一キー再挿入 = 置換。旧値を返す（呼び元が古い host を stop する契約）。
        let old = pool.insert("/p/a".into(), "new".into());
        assert_eq!(old, Some(("/p/a".into(), "old".into())));
        // 置換で len は増えず、値は差し替わる。
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.get("/p/a"), Some(&"new".to_string()));
        // 置換後は先頭（MRU）へ。b が LRU になったことを cap 超過で検証。
        let mut pool2: LanePool<String> = LanePool::new(2);
        pool2.insert("/p/a".into(), "old".into());
        pool2.insert("/p/b".into(), "b".into());
        pool2.insert("/p/a".into(), "new".into()); // a を先頭へ、b が LRU
        let evicted = pool2.insert("/p/c".into(), "c".into());
        assert_eq!(evicted, Some(("/p/b".into(), "b".into())));
    }

    #[test]
    fn remove_takes_out_host() {
        let mut pool: LanePool<String> = LanePool::new(3);
        pool.insert("/p/a".into(), "a".into());
        pool.insert("/p/b".into(), "b".into());
        assert_eq!(pool.remove("/p/a"), Some("a".to_string()));
        assert_eq!(pool.remove("/p/a"), None); // 二度目は不在
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.get("/p/b"), Some(&"b".to_string()));
    }

    #[test]
    fn get_does_not_change_order() {
        // get は順序を変えない = 昇格しない。get 後に cap 超過 insert して、
        // get したキーが（昇格されず）依然 LRU のままで evict されることで検証。
        let mut pool: LanePool<String> = LanePool::new(2);
        pool.insert("/p/a".into(), "a".into()); // 挿入後: a が LRU
        pool.insert("/p/b".into(), "b".into()); // 挿入後: [b, a]、a が LRU
        // a を get しても順序は不変（touch なら a が先頭に来て b が LRU になるはず）。
        assert_eq!(pool.get("/p/a"), Some(&"a".to_string()));
        // cap 超過 insert → get で昇格していないので a が evict される。
        let evicted = pool.insert("/p/c".into(), "c".into());
        assert_eq!(evicted, Some(("/p/a".into(), "a".into())));
        assert_eq!(pool.get("/p/b"), Some(&"b".to_string()));
    }

    #[test]
    fn new_coerces_zero_cap_to_one() {
        // cap 0 は 1 に矯正。1 つは常駐でき、2 つめで最初が evict される。
        let mut pool: LanePool<String> = LanePool::new(0);
        assert!(pool.insert("/p/a".into(), "a".into()).is_none());
        let evicted = pool.insert("/p/b".into(), "b".into());
        assert_eq!(evicted, Some(("/p/a".into(), "a".into())));
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn default_cap_is_three_when_env_unset() {
        // env 未設定前提（テスト実行環境で GFP_ECHOES_POOL_CAP を立てない）。
        assert_eq!(default_cap(), 3);
    }
}
