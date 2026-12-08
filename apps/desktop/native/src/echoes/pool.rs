#[derive(Debug)]
pub struct LanePool<H> {
    entries: Vec<(String, H)>,
    /// 常駐上限（>= 1 を保証）。
    cap: usize,
}

impl<H> LanePool<H> {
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

    pub fn touch(&mut self, cwd: &str) {
        if let Some(pos) = self.position(cwd)
            && pos != 0
        {
            let entry = self.entries.remove(pos);
            self.entries.insert(0, entry);
        }
    }

    pub fn insert(&mut self, cwd: String, h: H) -> Option<(String, H)> {
        if let Some(pos) = self.position(&cwd) {
            let (old_key, old_host) = self.entries.remove(pos);
            self.entries.insert(0, (cwd, h));
            return Some((old_key, old_host));
        }
        self.entries.insert(0, (cwd, h));
        if self.entries.len() > self.cap {
            return self.entries.pop();
        }
        None
    }

    pub fn remove(&mut self, cwd: &str) -> Option<H> {
        self.position(cwd).map(|pos| self.entries.remove(pos).1)
    }

    pub fn drain(&mut self) -> Vec<(String, H)> {
        std::mem::take(&mut self.entries)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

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
        assert!(pool.insert("/p/c".into(), "c".into()).is_none());
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn touch_promotes_to_most_recent() {
        let mut pool: LanePool<String> = LanePool::new(3);
        pool.insert("/p/a".into(), "a".into());
        pool.insert("/p/b".into(), "b".into());
        pool.insert("/p/c".into(), "c".into());
        pool.touch("/p/a");
        let evicted = pool.insert("/p/d".into(), "d".into());
        assert_eq!(evicted, Some(("/p/b".into(), "b".into())));
        assert_eq!(pool.get("/p/a"), Some(&"a".to_string()));
    }

    #[test]
    fn touch_missing_key_is_noop() {
        let mut pool: LanePool<String> = LanePool::new(2);
        pool.insert("/p/a".into(), "a".into());
        pool.touch("/p/missing");
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.get("/p/a"), Some(&"a".to_string()));
    }

    #[test]
    fn cap_overflow_evicts_lru_and_returns_it() {
        let mut pool: LanePool<String> = LanePool::new(2);
        assert!(pool.insert("/p/a".into(), "a".into()).is_none());
        assert!(pool.insert("/p/b".into(), "b".into()).is_none());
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
        let old = pool.insert("/p/a".into(), "new".into());
        assert_eq!(old, Some(("/p/a".into(), "old".into())));
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.get("/p/a"), Some(&"new".to_string()));
        let mut pool2: LanePool<String> = LanePool::new(2);
        pool2.insert("/p/a".into(), "old".into());
        pool2.insert("/p/b".into(), "b".into());
        pool2.insert("/p/a".into(), "new".into());
        let evicted = pool2.insert("/p/c".into(), "c".into());
        assert_eq!(evicted, Some(("/p/b".into(), "b".into())));
    }

    #[test]
    fn remove_takes_out_host() {
        let mut pool: LanePool<String> = LanePool::new(3);
        pool.insert("/p/a".into(), "a".into());
        pool.insert("/p/b".into(), "b".into());
        assert_eq!(pool.remove("/p/a"), Some("a".to_string()));
        assert_eq!(pool.remove("/p/a"), None);
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.get("/p/b"), Some(&"b".to_string()));
    }

    #[test]
    fn get_does_not_change_order() {
        let mut pool: LanePool<String> = LanePool::new(2);
        pool.insert("/p/a".into(), "a".into());
        pool.insert("/p/b".into(), "b".into());
        assert_eq!(pool.get("/p/a"), Some(&"a".to_string()));
        let evicted = pool.insert("/p/c".into(), "c".into());
        assert_eq!(evicted, Some(("/p/a".into(), "a".into())));
        assert_eq!(pool.get("/p/b"), Some(&"b".to_string()));
    }

    #[test]
    fn new_coerces_zero_cap_to_one() {
        let mut pool: LanePool<String> = LanePool::new(0);
        assert!(pool.insert("/p/a".into(), "a".into()).is_none());
        let evicted = pool.insert("/p/b".into(), "b".into());
        assert_eq!(evicted, Some(("/p/a".into(), "a".into())));
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn default_cap_is_three_when_env_unset() {
        assert_eq!(default_cap(), 3);
    }
}
