//! LLM 結果キャッシュ (Phase 3 前段)
//!
//! ## 目的
//! 同じラベル・規則に対する LLM 問合せを再利用し、API コストを削減する。
//! 「使うほど賢くなる」ナレッジベースとして機能。
//!
//! ## 現在の実装
//! - `FileCache`: JSON 永続化 (`~/.cache/gfp-audit/*.json`)
//!
//! ## 将来
//! - `CreoCache`: creo-memories MCP 経由 (Claude Code セッション内)
//! - `RemoteCache`: チーム共有キャッシュサーバ
//!
//! 全キャッシュは `LabelCache` trait で統一。

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// キャッシュに保存される結果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedResult {
    /// 値 (任意の JSON)
    pub value: serde_json::Value,
    /// 確信度
    #[serde(default)]
    pub confidence: f64,
    /// 出所 ("llm", "manual", "rule")
    pub source: String,
    /// 作成日時 (RFC3339)
    pub created_at: String,
}

impl CachedResult {
    pub fn from_llm(value: serde_json::Value, confidence: f64) -> Self {
        Self {
            value,
            confidence,
            source: "llm".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        }
    }
}

/// キャッシュ抽象 (ファイル・creo・リモート共通)
pub trait LabelCache {
    fn get(&self, key: &str) -> Option<&CachedResult>;
    fn put(&mut self, key: String, value: CachedResult);
    fn save(&self) -> std::io::Result<()>;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// JSON ファイルベースのキャッシュ
#[derive(Debug)]
pub struct FileCache {
    path: PathBuf,
    data: HashMap<String, CachedResult>,
    dirty: bool,
}

impl FileCache {
    /// 指定パスからキャッシュを読み込む。ファイルがなければ空のキャッシュ。
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let data: HashMap<String, CachedResult> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            data,
            dirty: false,
        }
    }

    /// デフォルトキャッシュ位置 (`~/.cache/gfp-audit/labels.json`)
    pub fn default_path() -> PathBuf {
        if let Some(home) = std::env::var_os("HOME") {
            PathBuf::from(home)
                .join(".cache")
                .join("gfp-audit")
                .join("labels.json")
        } else {
            PathBuf::from("./.gfp-audit-cache.json")
        }
    }
}

impl LabelCache for FileCache {
    fn get(&self, key: &str) -> Option<&CachedResult> {
        self.data.get(key)
    }

    fn put(&mut self, key: String, value: CachedResult) {
        self.data.insert(key, value);
        self.dirty = true;
    }

    fn save(&self) -> std::io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.data).map_err(std::io::Error::other)?;
        std::fs::write(&self.path, json)
    }

    fn len(&self) -> usize {
        self.data.len()
    }
}

/// キー生成ヘルパー
pub fn label_key(prefix: &str, input: &str) -> String {
    format!("{}:{}", prefix, input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn roundtrip_file_cache() {
        let tmp = std::env::temp_dir().join("gfp-audit-test-cache.json");
        let _ = fs::remove_file(&tmp);

        let mut cache = FileCache::load(&tmp);
        assert_eq!(cache.len(), 0);
        cache.put(
            "classify:Cm売場".into(),
            CachedResult::from_llm(serde_json::json!({"use_type": "SalesFloor"}), 0.9),
        );
        cache.save().unwrap();

        let reloaded = FileCache::load(&tmp);
        assert_eq!(reloaded.len(), 1);
        let r = reloaded.get("classify:Cm売場").unwrap();
        assert_eq!(r.confidence, 0.9);
        assert_eq!(r.source, "llm");

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn missing_file_returns_empty_cache() {
        let tmp = std::env::temp_dir().join("gfp-audit-nonexistent.json");
        let _ = fs::remove_file(&tmp);
        let cache = FileCache::load(&tmp);
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn label_key_format() {
        assert_eq!(label_key("classify", "Cm売場"), "classify:Cm売場");
    }

    #[test]
    fn save_skips_if_not_dirty() {
        let tmp = std::env::temp_dir().join("gfp-audit-clean.json");
        let _ = fs::remove_file(&tmp);
        let cache = FileCache::load(&tmp);
        // 何も入れていないので dirty でない
        cache.save().unwrap();
        // ファイルが作られていない
        assert!(!tmp.exists());
    }
}
