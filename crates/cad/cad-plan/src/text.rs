//! Agent のテキスト編集。`before` を `after` に置き換える (ちょうど 1 箇所に当たる時だけ)。
//!
//! 型から文書を書き直さないので、コメントも整形もそのまま残る。

use std::borrow::Cow;

use rmcp::schemars;
use serde::Deserialize;

/// 1 箇所の置換。
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct Edit {
    /// 置き換える前の文字列 (文書の中でちょうど 1 箇所に当たること)
    pub before: String,
    /// 置き換えた後の文字列
    pub after: String,
}

#[derive(Debug, thiserror::Error)]
pub enum PatchError {
    #[error("編集 {index}: before が文書に見つからない: {before:?}")]
    NotFound { index: usize, before: String },
    #[error(
        "編集 {index}: before が {count} 箇所に当たる (ちょうど 1 箇所になるよう前後を含めてください): {before:?}"
    )]
    Ambiguous {
        index: usize,
        before: String,
        count: usize,
    },
    #[error("編集 {index}: before が空")]
    Empty { index: usize },
}

/// 編集を順に当てた新しいテキストを返す。どれか 1 つでも当たらなければ何も変えない。
pub fn patch(text: &str, edits: &[Edit]) -> Result<String, PatchError> {
    let mut out = text.to_string();
    for (index, e) in edits.iter().enumerate() {
        if e.before.is_empty() {
            return Err(PatchError::Empty { index });
        }
        let count = out.matches(e.before.as_str()).count();
        match count {
            0 => {
                return Err(PatchError::NotFound {
                    index,
                    before: e.before.clone(),
                });
            }
            1 => out = out.replacen(e.before.as_str(), e.after.as_str(), 1),
            _ => {
                return Err(PatchError::Ambiguous {
                    index,
                    before: e.before.clone(),
                    count,
                });
            }
        }
    }
    Ok(out)
}

#[derive(Debug, thiserror::Error)]
pub enum TraceTextError {
    #[error(
        "階 {0:?} の floor ノードが文書に無い (`floor \"{0}\" … {{` の行を探した)。ある階に入れるか、plan_patch で floor を足す"
    )]
    NoSuchFloor(String),
    #[error("階 {0:?} の floor ノードの {{ }} が閉じていない")]
    Unbalanced(String),
}

/// floor ブロックの直下に `block` (`underlay` / `sketch` のテキスト、字下げ無し) を入れる。
/// その階にある既存の `underlay` / `sketch` ノードは外す (下図の取り直し)。他の子とコメントはそのまま。
///
/// 字下げは既存の子に合わせる (子が無ければ floor の字下げ + 4)。
pub fn insert_trace(text: &str, floor: &str, block: &str) -> Result<String, TraceTextError> {
    let fb = floor_block(text, floor)?;
    let text = fb.text.as_ref();
    let body = strip_nodes(&text[fb.head_end..fb.close], &["underlay", "sketch"]);
    let child_indent = child_indent(&body, &fb.indent);

    let mut out = String::with_capacity(text.len() + block.len() + 16);
    out.push_str(&text[..fb.head_end]);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&indent(block, &child_indent));
    out.push('\n');
    if body.trim().is_empty() {
        out.push_str(&fb.indent);
    } else {
        // 既存の子は 1 行空けて続ける (先頭の空行は 1 つにまとめる)
        out.push('\n');
        out.push_str(body.trim_start_matches('\n'));
    }
    out.push_str(&text[fb.close..]);
    Ok(out)
}

#[derive(Debug, thiserror::Error)]
pub enum ElevationTextError {
    #[error(transparent)]
    Floor(#[from] TraceTextError),
    #[error(
        "階 {floor:?} に展開図 {name:?} が既にある。置き換えるなら replace=true (書き足した finish・keep も消えるので書き直す)"
    )]
    Exists { floor: String, name: String },
}

/// floor ブロックの最後に展開図 `block` (`elevation` のテキスト、字下げ無し) を入れる。
/// 同じ名前の展開図があれば、`replace` なら外して入れ直し、でなければ止める。他の子とコメントはそのまま。
pub fn insert_elevation(
    text: &str,
    floor: &str,
    name: &str,
    block: &str,
    replace: bool,
) -> Result<String, ElevationTextError> {
    let fb = floor_block(text, floor)?;
    let text = fb.text.as_ref();
    let body = &text[fb.head_end..fb.close];
    let quoted = format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""));
    let is_it = |trimmed: &str| {
        trimmed.strip_prefix("elevation").is_some_and(|rest| {
            rest.starts_with(char::is_whitespace) && rest.trim_start().starts_with(&quoted)
        })
    };
    let stripped = strip_matching(body, is_it);
    if stripped.len() != body.len() && !replace {
        return Err(ElevationTextError::Exists {
            floor: floor.into(),
            name: name.into(),
        });
    }

    let child_indent = child_indent(&stripped, &fb.indent);
    let mut out = String::with_capacity(text.len() + block.len() + 16);
    out.push_str(&text[..fb.head_end]);
    let kept = stripped.trim_end().trim_start_matches('\n');
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if !kept.trim().is_empty() {
        // 既存の子の後ろに 1 行空けて
        out.push_str(kept);
        out.push_str("\n\n");
    }
    out.push_str(&indent(block, &child_indent));
    out.push('\n');
    out.push_str(&fb.indent);
    out.push_str(&text[fb.close..]);
    Ok(out)
}

/// 既存の子の字下げ (子が無ければ floor の字下げ + 4)
fn child_indent(body: &str, floor_indent: &str) -> String {
    body.lines()
        .find(|l| !l.trim().is_empty())
        .map(|l| {
            l.chars()
                .take_while(|c| c.is_whitespace())
                .collect::<String>()
        })
        .unwrap_or_else(|| format!("{floor_indent}    "))
}

/// 各行に字下げを付ける (空行は空のまま)
fn indent(block: &str, by: &str) -> String {
    block
        .lines()
        .map(|l| {
            if l.trim().is_empty() {
                String::new()
            } else {
                format!("{by}{l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 階の floor ブロック (子を入れる場所)
struct FloorBlock<'a> {
    /// 文書 (`{ }` の無い floor には足したもの)
    text: Cow<'a, str>,
    /// 子の始まり: `{` の行の終わり (`{` の後ろが空白か行末コメントだけなら改行の次、でなければ `{` の次)
    head_end: usize,
    /// 対応する `}` の位置
    close: usize,
    /// floor の行の字下げ
    indent: String,
}

/// `floor "<name>" …` の行を探して、子を入れる場所を返す。子の無い floor (`floor "1F" level=0 height=2900`、
/// KDL では `{ }` を省ける) には、行末 (コメントの手前) に ` {` を、次の行に閉じの `}` を足す
fn floor_block<'a>(text: &'a str, floor: &str) -> Result<FloorBlock<'a>, TraceTextError> {
    let no_floor = || TraceTextError::NoSuchFloor(floor.into());
    let quoted = format!("\"{}\"", floor.replace('\\', "\\\\").replace('"', "\\\""));
    let mut offset = 0;
    let mut found = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("floor")
            && rest.starts_with(char::is_whitespace)
            && rest.trim_start().starts_with(&quoted)
        {
            found = Some((offset, line));
            break;
        }
        offset += line.len();
    }
    let (line_start, line) = found.ok_or_else(no_floor)?;
    let indent: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let (brace, end) = scan_line(line);
    let (text, open) = match brace {
        Some(b) => (Cow::Borrowed(text), line_start + b),
        None => {
            // 行の続き (`\`) で次の行へ続く floor は扱わない
            if line[..end].ends_with('\\') {
                return Err(no_floor());
            }
            let (content, rest_of_line) = line.split_at(end);
            let (tail, newline) = match rest_of_line.strip_suffix('\n') {
                Some(t) => (t.strip_suffix('\r').unwrap_or(t), true),
                None => (rest_of_line, false),
            };
            let mut t = String::with_capacity(text.len() + indent.len() + 8);
            t.push_str(&text[..line_start]);
            t.push_str(content);
            t.push_str(" {");
            t.push_str(tail);
            t.push('\n');
            t.push_str(&indent);
            t.push('}');
            if newline {
                t.push('\n');
            }
            t.push_str(&text[line_start + line.len()..]);
            (Cow::Owned(t), line_start + end + 1)
        }
    };
    let close =
        matching_brace(&text, open).ok_or_else(|| TraceTextError::Unbalanced(floor.into()))?;
    // `{` の後ろが空白か行末コメントだけなら、子はその行の次から (行末コメントを floor の行に残す)
    let after = &text[open + 1..close];
    let line_rest = after.split_inclusive('\n').next().unwrap_or("");
    let rest_trim = line_rest.trim();
    let head_end =
        if line_rest.ends_with('\n') && (rest_trim.is_empty() || rest_trim.starts_with("//")) {
            open + 1 + line_rest.len()
        } else {
            open + 1
        };
    Ok(FloorBlock {
        text,
        head_end,
        close,
        indent,
    })
}

/// 行の中の、文字列とコメントの外にある最初の `{` の位置と、ノードの中身の終わり
/// (行末コメント・`;`・改行の手前。末尾の空白は含めない)
fn scan_line(line: &str) -> (Option<usize>, usize) {
    let b = line.as_bytes();
    let mut i = 0;
    let mut end = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                // 文字列 (\" はエスケープ)
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(b.len());
                end = i;
                continue;
            }
            b'/' if matches!(b.get(i + 1), Some(b'/' | b'*')) => break,
            b';' | b'\n' | b'\r' => break,
            b'{' => return (Some(i), end),
            c if c.is_ascii_whitespace() => {}
            _ => end = i + 1,
        }
        i += 1;
    }
    (None, end)
}

/// `open` (`{` の位置) に対応する `}` の位置。文字列とコメントの中の括弧は数えない
fn matching_brace(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    debug_assert_eq!(bytes.get(open), Some(&b'{'));
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                // 文字列 (\" はエスケープ)
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 1;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// `names` のノード (行頭がその名前で始まる行。`{` があれば対応する `}` の行まで) を body から外す
fn strip_nodes(body: &str, names: &[&str]) -> String {
    strip_matching(body, |trimmed| {
        names.iter().any(|n| {
            trimmed.strip_prefix(n).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with(['{', ' ', '\t', '\n', '\r'])
            })
        })
    })
}

/// 字下げを除いた行が `is_node` に当たるノード (`{` があれば対応する `}` の行まで) を body から外す
fn strip_matching(body: &str, is_node: impl Fn(&str) -> bool) -> String {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let is_node = is_node(trimmed);
        if is_node && !spans.iter().any(|(s, e)| offset >= *s && offset < *e) {
            let end = match line.find('{') {
                Some(b) => match matching_brace(body, offset + b) {
                    Some(close) => body[close..]
                        .find('\n')
                        .map(|i| close + i + 1)
                        .unwrap_or(body.len()),
                    None => offset + line.len(),
                },
                None => offset + line.len(),
            };
            spans.push((offset, end));
        }
        offset += line.len();
    }
    let mut out = body.to_string();
    for (s, e) in spans.into_iter().rev() {
        out.replace_range(s..e, "");
    }
    out
}
