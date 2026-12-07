//! PageIndex 型の階層ツリー構築・条番号正規化・条文抽出・未施行改正差分（すべて純関数）。
//!
//! ベクトル DB やチャンク分割を行わず、法令 Markdown の見出し階層（章・節・条・附則）を
//! 4 桁連番 `node_id` 付きのツリーに変換し、Agent が目次ツリーから対象条文へ直接到達できるようにする。

use serde::{Deserialize, Serialize};

use crate::frontmatter::{AmendmentMeta, parse_frontmatter};

/// PageIndex 階層ツリーの 1 ノード（章・節・款・条・附則）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LawNode {
    /// 4 桁連番（`"0000"`, `"0001"`, ...）。PageIndex の `node_id` と同型。
    pub node_id: String,
    /// Markdown の見出し深さ（`#` の個数、1〜6）。
    pub level: usize,
    /// 見出し文字列（例: `"第一章　総則"`, `"第二条（用語の定義）"`）。
    pub title: String,
    /// 条見出しの場合の正規化条番号キー（本則: `"1"`, `"2"`, `"7-2"`、附則配下: `"附則:1"` 等）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub article: Option<String>,
    /// 1 始まりの開始行番号（見出し行）。
    pub start_line: usize,
    /// 1 始まりの終了行番号（子ノードも含めた範囲の末尾行）。
    pub end_line: usize,
    /// 下位ノード。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<LawNode>,
}

/// 抽出した 1 ノード分の条文本文と位置情報。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedNode {
    pub node_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub article: Option<String>,
    pub start_line: usize,
    pub end_line: usize,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upcoming_diff: Option<UpcomingArticleDiff>,
}

/// 未施行改正（`upcoming`）との条単位比較結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpcomingArticleDiff {
    pub upcoming_revision_id: String,
    pub amendment: Option<AmendmentMeta>,
    /// true = この条文自体が未施行改正で変更される。false = 法令に未施行改正はあるがこの条は不変。
    pub changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upcoming_content: Option<String>,
}

#[derive(Debug, Clone)]
struct FlatHeading {
    node_id: String,
    level: usize,
    title: String,
    article: Option<String>,
    start_line: usize,
    tree_end_line: usize,
}

/// Markdown 本文から PageIndex 階層ツリーを決定論的に構築する（純関数）。
pub fn build_tree(markdown: &str) -> Vec<LawNode> {
    let lines: Vec<&str> = markdown.lines().collect();
    let total_lines = lines.len().max(1);
    let body_start = parse_frontmatter(markdown)
        .map(|m| m.body_start_line)
        .unwrap_or(1);

    let mut headings: Vec<FlatHeading> = Vec::new();
    let mut suppl_tag: Option<String> = None;
    let mut suppl_level = usize::MAX;

    for (idx, raw_line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        if line_no < body_start {
            continue;
        }
        let Some((level, title)) = parse_atx_heading(raw_line) else {
            continue;
        };
        if let Some(tag) = supplementary_heading_tag(&title) {
            suppl_tag = Some(tag);
            suppl_level = level;
        } else if suppl_tag.is_some() && level <= suppl_level {
            suppl_tag = None;
        }
        let raw_article = parse_article_key(&title);
        let article = raw_article.map(|k| match &suppl_tag {
            Some(tag) => format!("{tag}:{k}"),
            None => k,
        });
        let node_id = format!("{:04}", headings.len());
        headings.push(FlatHeading {
            node_id,
            level,
            title,
            article,
            start_line: line_no,
            tree_end_line: total_lines,
        });
    }

    // 各見出しのサブツリー終了行（同レベル以上の次の見出しの直前行）を計算
    for i in 0..headings.len() {
        let lvl = headings[i].level;
        for j in (i + 1)..headings.len() {
            if headings[j].level <= lvl {
                headings[i].tree_end_line =
                    (headings[j].start_line - 1).max(headings[i].start_line);
                break;
            }
        }
    }

    build_nested(&headings)
}

fn build_nested(headings: &[FlatHeading]) -> Vec<LawNode> {
    let mut roots: Vec<LawNode> = Vec::new();
    let mut stack: Vec<LawNode> = Vec::new();

    for h in headings {
        let node = LawNode {
            node_id: h.node_id.clone(),
            level: h.level,
            title: h.title.clone(),
            article: h.article.clone(),
            start_line: h.start_line,
            end_line: h.tree_end_line,
            children: Vec::new(),
        };
        while stack.last().is_some_and(|top| top.level >= node.level) {
            let finished = stack.pop().unwrap();
            if let Some(parent) = stack.last_mut() {
                parent.children.push(finished);
            } else {
                roots.push(finished);
            }
        }
        stack.push(node);
    }
    while let Some(finished) = stack.pop() {
        if let Some(parent) = stack.last_mut() {
            parent.children.push(finished);
        } else {
            roots.push(finished);
        }
    }
    roots
}

/// ツリーを親 `parent_node_id` および深さ `max_depth`（1 = 直下のみ）で絞り込む（純関数）。
pub fn filter_tree(
    roots: &[LawNode],
    parent_node_id: Option<&str>,
    max_depth: Option<usize>,
) -> Vec<LawNode> {
    let base: Vec<LawNode> =
        if let Some(pid) = parent_node_id.map(str::trim).filter(|s| !s.is_empty()) {
            find_node(roots, pid).into_iter().cloned().collect()
        } else {
            roots.to_vec()
        };
    match max_depth {
        Some(depth) => base
            .into_iter()
            .map(|n| prune_depth(n, depth.max(1)))
            .collect(),
        None => base,
    }
}

fn find_node<'a>(nodes: &'a [LawNode], target_id: &str) -> Option<&'a LawNode> {
    for n in nodes {
        if n.node_id == target_id {
            return Some(n);
        }
        if let Some(found) = find_node(&n.children, target_id) {
            return Some(found);
        }
    }
    None
}

fn prune_depth(mut node: LawNode, remaining: usize) -> LawNode {
    if remaining <= 1 {
        node.children.clear();
    } else {
        node.children = node
            .children
            .into_iter()
            .map(|c| prune_depth(c, remaining - 1))
            .collect();
    }
    node
}

/// `node_ids` または `articles`（`"第2条"`, `"2"`, `"第七条の二"`, `"7-2"` 等）で条文ノードを抽出する（純関数）。
pub fn extract_nodes(
    markdown: &str,
    node_ids: &[String],
    articles: &[String],
    upcoming_markdown: Option<&str>,
) -> Vec<ExtractedNode> {
    let tree = build_tree(markdown);
    let mut flat = Vec::new();
    flatten_nodes(&tree, &mut flat);

    let wanted_ids: Vec<&str> = node_ids
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let wanted_articles: Vec<String> = articles
        .iter()
        .filter_map(|a| normalize_article_query(a))
        .collect();

    let lines: Vec<&str> = markdown.lines().collect();
    let mut out = Vec::new();

    for node in flat {
        let id_match = wanted_ids.contains(&node.node_id.as_str());
        let art_match = node
            .article
            .as_ref()
            .is_some_and(|art| wanted_articles.contains(art));
        if !id_match && !art_match {
            continue;
        }
        let content = slice_lines(&lines, node.start_line, node.end_line);
        let upcoming_diff = upcoming_markdown
            .and_then(|up_md| compute_upcoming_diff(markdown, &content, node, up_md));
        out.push(ExtractedNode {
            node_id: node.node_id.clone(),
            title: node.title.clone(),
            article: node.article.clone(),
            start_line: node.start_line,
            end_line: node.end_line,
            content,
            upcoming_diff,
        });
    }
    out
}

fn compute_upcoming_diff(
    main_md: &str,
    main_node_content: &str,
    node: &LawNode,
    upcoming_md: &str,
) -> Option<UpcomingArticleDiff> {
    let main_meta = parse_frontmatter(main_md).ok()?;
    let up_meta = parse_frontmatter(upcoming_md).ok()?;
    if main_meta.revision_id == up_meta.revision_id {
        return None;
    }
    let up_tree = build_tree(upcoming_md);
    let mut up_flat = Vec::new();
    flatten_nodes(&up_tree, &mut up_flat);
    let up_lines: Vec<&str> = upcoming_md.lines().collect();

    // 同じ article キー、または同じ title のノードを探す
    let matched = up_flat
        .iter()
        .find(|n| node.article.is_some() && n.article == node.article)
        .or_else(|| up_flat.iter().find(|n| n.title == node.title));

    let up_content = matched.map(|n| slice_lines(&up_lines, n.start_line, n.end_line));
    let changed = up_content.as_deref() != Some(main_node_content);

    Some(UpcomingArticleDiff {
        upcoming_revision_id: up_meta.revision_id,
        amendment: up_meta.amendment,
        changed,
        upcoming_content: if changed { up_content } else { None },
    })
}

fn flatten_nodes<'a>(nodes: &'a [LawNode], out: &mut Vec<&'a LawNode>) {
    for n in nodes {
        out.push(n);
        flatten_nodes(&n.children, out);
    }
}

fn slice_lines(lines: &[&str], start_line: usize, end_line: usize) -> String {
    if lines.is_empty() || start_line == 0 || start_line > lines.len() {
        return String::new();
    }
    let s = start_line - 1;
    let e = end_line.min(lines.len());
    lines[s..e].join("\n").trim_end().to_string()
}

/// 法令内のキーワード検索ヒット。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub node_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub article: Option<String>,
    pub line: usize,
    pub snippet: String,
}

/// 1 法令内でキーワードを検索し、最も具体的な（最深の）PageIndex ノードに紐づけて返す（純関数）。
pub fn search_in_markdown(markdown: &str, query: &str, max_hits: usize) -> Vec<SearchHit> {
    let q = query.trim();
    if q.is_empty() || max_hits == 0 {
        return Vec::new();
    }
    let q_lower = q.to_lowercase();
    let tree = build_tree(markdown);
    let mut flat = Vec::new();
    flatten_nodes(&tree, &mut flat);

    let body_start = parse_frontmatter(markdown)
        .map(|m| m.body_start_line)
        .unwrap_or(1);

    let mut hits = Vec::new();
    for (idx, line) in markdown.lines().enumerate() {
        let line_no = idx + 1;
        if line_no < body_start {
            continue;
        }
        if !line.to_lowercase().contains(&q_lower) {
            continue;
        }
        // line_no を含む最も深い（最後に開始した）ノードを特定
        let owner = flat
            .iter()
            .rfind(|n| n.start_line <= line_no && line_no <= n.end_line)
            .copied();
        if let Some(node) = owner {
            hits.push(SearchHit {
                node_id: node.node_id.clone(),
                title: node.title.clone(),
                article: node.article.clone(),
                line: line_no,
                snippet: truncate_chars(line.trim(), 160),
            });
            if hits.len() >= max_hits {
                break;
            }
        }
    }
    hits
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn parse_atx_heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().to_string();
    (!title.is_empty()).then_some((hashes, title))
}

/// 附則見出しであれば識別タグ（制定附則は `"附則"`、改正附則 `附　則（令和二年…）` は `"附則(令和二年…)"`）を返す（純関数）。
fn supplementary_heading_tag(title: &str) -> Option<String> {
    let compact: String = title
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '　')
        .collect();
    let rest = compact.strip_prefix("附則")?;
    if rest.is_empty() {
        return Some("附則".into());
    }
    let normalized = rest.replace('（', "(").replace('）', ")");
    if normalized.starts_with('(') {
        return Some(format!("附則{normalized}"));
    }
    None
}

/// 見出し（例: `"第二条（用語の定義）"`, `"第七条の二"`, `"第一条"`）から正規化条番号キー（`"2"`, `"7-2"`, `"1"`）を抽出する（純関数）。
pub fn parse_article_key(title: &str) -> Option<String> {
    let head = title.split([' ', '　', '（', '(']).next()?.trim();
    let rest = head.strip_prefix('第')?;
    let (main_part, branch_part) = rest.split_once('条')?;
    let main_num = parse_kanji_or_ascii_num(main_part)?;
    let mut key = main_num.to_string();
    let mut rem = branch_part;
    while let Some(after_no) = rem.strip_prefix('の') {
        let next_chunk: String = after_no.chars().take_while(|&c| c != 'の').collect();
        let branch_num = parse_kanji_or_ascii_num(&next_chunk)?;
        key.push('-');
        key.push_str(&branch_num.to_string());
        rem = &after_no[next_chunk.len()..];
    }
    if !rem.is_empty() {
        return None;
    }
    Some(key)
}

/// 利用者や Agent が指定した条番号（`"第2条"`, `"第二条"`, `"2"`, `"7-2"`, `"第7条の2"`, `"附則第1条"` 等）を正規化キーへ変換する（純関数）。
pub fn normalize_article_query(raw: &str) -> Option<String> {
    let mut s: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '　')
        .collect();
    if s.is_empty() {
        return None;
    }
    let mut prefix = "";
    if let Some(after_suppl) = s.strip_prefix("附則:").or_else(|| s.strip_prefix("附則")) {
        prefix = "附則:";
        s = after_suppl.to_string();
    }
    // すでに "2" や "7-2" の形ならそのまま
    if s.split('-')
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        return Some(format!("{prefix}{s}"));
    }
    // "第" が無ければ補って parse_article_key に通す
    let candidate = if s.starts_with('第') {
        s
    } else if s.contains('条') {
        format!("第{s}")
    } else {
        format!("第{s}条")
    };
    parse_article_key(&candidate).map(|k| format!("{prefix}{k}"))
}

/// 漢数字またはアラビア数字（1〜9999）を整数に変換する（純関数）。
pub fn parse_kanji_or_ascii_num(s: &str) -> Option<u32> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(n) = trimmed.parse::<u32>() {
        return Some(n);
    }
    let mut total = 0u32;
    let mut current = 0u32;
    for ch in trimmed.chars() {
        match ch {
            '〇' | '零' | '０' => current *= 10,
            '一' | '１' => current = if current == 0 { 1 } else { current * 10 + 1 },
            '二' | '２' => current = if current == 0 { 2 } else { current * 10 + 2 },
            '三' | '３' => current = if current == 0 { 3 } else { current * 10 + 3 },
            '四' | '４' => current = if current == 0 { 4 } else { current * 10 + 4 },
            '五' | '５' => current = if current == 0 { 5 } else { current * 10 + 5 },
            '六' | '６' => current = if current == 0 { 6 } else { current * 10 + 6 },
            '七' | '７' => current = if current == 0 { 7 } else { current * 10 + 7 },
            '八' | '８' => current = if current == 0 { 8 } else { current * 10 + 8 },
            '九' | '９' => current = if current == 0 { 9 } else { current * 10 + 9 },
            '十' => {
                total += (if current == 0 { 1 } else { current }) * 10;
                current = 0;
            }
            '百' => {
                total += (if current == 0 { 1 } else { current }) * 100;
                current = 0;
            }
            '千' => {
                total += (if current == 0 { 1 } else { current }) * 1000;
                current = 0;
            }
            _ => return None,
        }
    }
    let result = total + current;
    (result > 0).then_some(result)
}
