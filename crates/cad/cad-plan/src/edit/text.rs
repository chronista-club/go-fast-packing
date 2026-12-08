use kdl::{KdlDocument, KdlNode};

fn newline_matching(matches: impl Fn(&str) -> bool) -> Option<&'static str> {
    // CRLF を CR 単体で切り詰めないよう長い改行コードから順に照合する。
    ["\r\n", "\r", "\n"]
        .into_iter()
        .find(|newline| matches(newline))
}

pub(super) fn newline_prefix(text: &str) -> Option<&'static str> {
    newline_matching(|newline| text.starts_with(newline))
}

pub(super) fn newline_suffix(text: &str) -> &'static str {
    newline_matching(|newline| text.ends_with(newline)).expect("改行で終わる終端")
}

pub(super) fn following_line_end(text: &str, offset: usize) -> Option<(usize, &'static str)> {
    let suffix = &text[offset..];
    let newline_at = suffix.find(['\n', '\r'])?;
    if !KdlDocument::parse_v2(&suffix[..newline_at]).is_ok_and(|doc| doc.nodes().is_empty()) {
        return None;
    }
    let newline = newline_prefix(&suffix[newline_at..])?;
    Some((offset + newline_at + newline.len(), newline))
}

pub(super) fn line_indent(text: &str, offset: usize) -> Option<&str> {
    let prefix = &text[..offset];
    let start = prefix.rfind(['\n', '\r']).map_or(0, |i| i + 1);
    let indent = &prefix[start..];
    indent
        .chars()
        .all(|c| matches!(c, ' ' | '\t'))
        .then_some(indent)
}

pub(super) fn insert_after(text: &str, anchor: &KdlNode, node: &KdlNode) -> String {
    let format = anchor.format().expect("原文から構文解析済み");
    let end = anchor.span().offset() + anchor.span().len();
    let after_terminator = end + format.terminator.len();
    let line_end = if format.terminator.ends_with(['\n', '\r']) {
        Some((after_terminator, newline_suffix(&format.terminator)))
    } else if format.terminator == ";" {
        following_line_end(text, after_terminator)
    } else {
        None
    };
    let (offset, insertion) = if let Some((offset, newline)) = line_end {
        let indent = line_indent(text, anchor.span().offset()).unwrap_or("    ");
        let semicolon = if format.terminator == ";" { ";" } else { "" };
        (offset, format!("{indent}{node}{semicolon}{newline}"))
    } else {
        let whitespace = format.before_terminator.len()
            - format.before_terminator.trim_end_matches([' ', '\t']).len();
        (end - whitespace, format!("; {node}"))
    };
    let mut next = text.to_owned();
    next.insert_str(offset, &insertion);
    next
}

pub(super) fn remove_node(text: &str, nodes: &KdlDocument, index: usize) -> String {
    let target = &nodes.nodes()[index];
    let format = target.format().expect("原文から構文解析済み");
    let start = target.span().offset();
    let end = start + target.span().len();
    let mut range = start..end;
    let mut replacement = String::new();
    let tail = if KdlDocument::parse_v2(&format.before_terminator)
        .is_ok_and(|doc| doc.nodes().is_empty())
    {
        format.before_terminator.trim_start_matches([' ', '\t'])
    } else {
        ""
    };
    let tail_has_comment = !tail.trim().is_empty() || format.terminator.starts_with("//");
    let paired_start = index.checked_sub(1).and_then(|index| {
        let previous = &nodes.nodes()[index];
        let previous_end = previous.span().offset() + previous.span().len();
        let previous_format = previous.format()?;
        (previous_format.terminator == ";"
            && matches!(format.terminator.as_str(), "" | ";")
            && format.before_terminator.trim().is_empty()
            && text.get(previous_end + 1..start) == Some(" "))
        .then_some(previous_end)
    });
    if let Some(paired_start) = paired_start {
        range = paired_start..end - format.before_terminator.len();
    } else if tail_has_comment {
        range.end += format.terminator.len();
        replacement.push_str(tail);
        if format.terminator != ";" {
            replacement.push_str(&format.terminator);
        }
    } else {
        if line_indent(text, start).is_some() || !format.terminator.ends_with(['\n', '\r']) {
            range.end += format.terminator.len();
        }
        if let Some(indent) = line_indent(text, start) {
            let after = &text[range.end..];
            if format.terminator == ";" {
                let whitespace = after.len() - after.trim_start_matches([' ', '\t']).len();
                let remaining = &after[whitespace..];
                let newline = newline_prefix(remaining).map_or(0, str::len);
                if newline > 0 {
                    range.start -= indent.len();
                    range.end += whitespace + newline;
                }
            } else if format.terminator.ends_with(['\n', '\r']) {
                range.start -= indent.len();
            }
        }
    }
    let mut next = text.to_owned();
    next.replace_range(range, &replacement);
    next
}

pub(super) fn insert_into_empty(text: &str, nodes: &KdlDocument, node: &KdlNode) -> String {
    let offset = nodes.span().offset();
    let leading = &nodes.format().expect("原文から構文解析済み").leading;
    let (offset, insertion) = if let Some(indent) = line_indent(text, offset)
        && let Some(newline_at) = leading.find(['\n', '\r'])
    {
        let newline = newline_prefix(&leading[newline_at..]).expect("改行を選択済み");
        (
            offset - indent.len(),
            format!("{indent}    {node}{newline}"),
        )
    } else {
        (offset, format!("{node};"))
    };
    let mut next = text.to_owned();
    next.insert_str(offset, &insertion);
    next
}
