//! `houritsu` の YAML frontmatter 解析（純関数）。
//!
//! 各法令 Markdown 先頭の `---\n...\n---` から法令メタデータと `revision_id` を決定論的に読み取る。

use serde::{Deserialize, Serialize};

/// 改正法令の情報（frontmatter の `amendment:` ブロック）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AmendmentMeta {
    pub law_id: Option<String>,
    pub law_num: Option<String>,
    pub title: Option<String>,
    pub promulgated: Option<String>,
    pub enforced: Option<String>,
}

/// 法令 1 本のメタデータ（frontmatter）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LawMeta {
    pub law_id: String,
    pub law_num: String,
    pub title: String,
    pub title_kana: Option<String>,
    pub abbrev: Option<String>,
    pub law_type: Option<String>,
    pub category: Option<String>,
    /// `<法令ID>_<施行日>_<改正法令ID>` — 保存・引用に使う安定キー（commit SHA は使わない）。
    pub revision_id: String,
    pub enforcement_comment: Option<String>,
    pub amendment: Option<AmendmentMeta>,
    pub source: Option<String>,
    /// 本文が始まる 1 始まりの行番号。
    pub body_start_line: usize,
}

/// Markdown 先頭の YAML frontmatter を解析する（純関数）。
pub fn parse_frontmatter(markdown: &str) -> Result<LawMeta, String> {
    let mut lines = markdown.lines().enumerate();
    let Some((_, first)) = lines.next() else {
        return Err("空のファイルです".into());
    };
    if first.trim() != "---" {
        return Err("先頭に YAML frontmatter (---) がありません".into());
    }

    let mut law_id = None;
    let mut law_num = None;
    let mut title = None;
    let mut title_kana = None;
    let mut abbrev = None;
    let mut law_type = None;
    let mut category = None;
    let mut revision_id = None;
    let mut enforcement_comment = None;
    let mut source = None;
    let mut in_amendment = false;
    let mut amendment = AmendmentMeta::default();
    let mut has_amendment = false;
    let mut end_idx = None;

    for (idx, line) in lines {
        let trimmed = line.trim_end();
        if trimmed == "---" {
            end_idx = Some(idx);
            break;
        }
        if trimmed.is_empty() || trimmed.trim_start().starts_with('#') {
            continue;
        }
        let is_indented = trimmed.starts_with("  ") || trimmed.starts_with('\t');
        if is_indented && in_amendment {
            if let Some((k, v)) = split_kv(trimmed.trim()) {
                match k {
                    "law_id" => amendment.law_id = parse_scalar(v),
                    "law_num" => amendment.law_num = parse_scalar(v),
                    "title" => amendment.title = parse_scalar(v),
                    "promulgated" => amendment.promulgated = parse_scalar(v),
                    "enforced" => amendment.enforced = parse_scalar(v),
                    _ => {}
                }
            }
            continue;
        }
        in_amendment = false;
        let Some((k, v)) = split_kv(trimmed) else {
            continue;
        };
        match k {
            "law_id" => law_id = parse_scalar(v),
            "law_num" => law_num = parse_scalar(v),
            "title" => title = parse_scalar(v),
            "title_kana" => title_kana = parse_scalar(v),
            "abbrev" => abbrev = parse_scalar(v),
            "law_type" => law_type = parse_scalar(v),
            "category" => category = parse_scalar(v),
            "revision_id" => revision_id = parse_scalar(v),
            "enforcement_comment" => enforcement_comment = parse_scalar(v),
            "source" => source = parse_scalar(v),
            "amendment" => {
                in_amendment = true;
                has_amendment = true;
            }
            _ => {}
        }
    }

    let Some(end) = end_idx else {
        return Err("YAML frontmatter の終端 (---) が閉じていません".into());
    };
    let law_id = law_id.ok_or_else(|| "frontmatter に law_id がありません".to_string())?;
    let title = title.ok_or_else(|| "frontmatter に title がありません".to_string())?;
    let law_num = law_num.unwrap_or_default();
    let revision_id = revision_id.unwrap_or_else(|| law_id.clone());

    Ok(LawMeta {
        law_id,
        law_num,
        title,
        title_kana,
        abbrev,
        law_type,
        category,
        revision_id,
        enforcement_comment,
        amendment: has_amendment.then_some(amendment),
        source,
        body_start_line: end + 2,
    })
}

fn split_kv(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.split_once(':')?;
    Some((k.trim(), v.trim()))
}

fn parse_scalar(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s == "null" || s == "~" {
        return None;
    }
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        let inner = &s[1..s.len() - 1];
        return Some(inner.replace("\\\"", "\"").replace("\\\\", "\\"));
    }
    Some(s.to_string())
}
