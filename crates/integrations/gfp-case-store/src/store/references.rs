//! GFP管理の案別参照。汎用composeではなく、索引直下の内容アドレスだけを解決する。
use super::*;
use club_kdl::{Document, Entry, Node, Value as KdlValue};

impl CaseFile {
    fn parts_name(&self) -> Result<String> {
        Ok(format!(
            "{}.parts",
            self.path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(|| anyhow::anyhow!("正本のファイル名を読めません"))?
        ))
    }

    /// v2索引を、既存の純粋decoderが扱うv1の一文書へ展開する。
    pub(super) fn resolve_references(&self, raw: String) -> Result<String> {
        if self.kind != Kind::Sessions {
            return Ok(raw);
        }
        let mut nodes = Document::parse(&raw)?.into_owned().into_nodes();
        if nodes.len() != 1 || nodes[0].prop("version").and_then(KdlValue::as_integer) != Some(2) {
            return Ok(raw);
        }
        let root = &mut nodes[0];
        ensure!(
            root.name() == self.kind.root_name()
                && root.ty().is_none()
                && root.entries().len() == 1
                && root.entries()[0].ty().is_none(),
            "積算索引の形が不正です"
        );
        root.entries_mut()[0] = Entry::prop("version", KdlValue::Integer(1));
        let sessions: Vec<_> = root
            .children_mut()
            .iter_mut()
            .filter(|n| n.name() == "sessions")
            .collect();
        ensure!(sessions.len() == 1, "積算索引にsessionsが一つ必要です");
        let sessions = sessions.into_iter().next().unwrap();
        ensure!(
            sessions.ty().is_none()
                && sessions.entries().len() == 1
                && sessions.entries()[0].name() == Some("type")
                && sessions.entries()[0].ty().is_none()
                && sessions.prop("type").and_then(KdlValue::as_string) == Some("object"),
            "積算索引のsessionsはobjectが必要です"
        );
        let prefix = format!("{}/", self.parts_name()?);
        let mut expanded = Vec::new();
        let mut total = raw.len();
        for node in sessions.children() {
            ensure!(
                node.name() == ">"
                    && node.ty().is_none()
                    && node.children().is_empty()
                    && node.entries().len() == 1
                    && node.entries()[0].name().is_none()
                    && node.entries()[0].ty().is_none(),
                "積算索引は単一ファイルの短縮参照だけを使えます"
            );
            let path = node
                .arg(0)
                .and_then(KdlValue::as_string)
                .ok_or_else(|| anyhow::anyhow!("積算参照のパスは文字列が必要です"))?;
            let digest = path
                .strip_prefix(&prefix)
                .map(|s| s.strip_suffix(".kdl").unwrap_or(s))
                .filter(|s| {
                    s.len() == 64
                        && s.bytes()
                            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                })
                .ok_or_else(|| {
                    anyhow::anyhow!("積算参照は専用parts内の内容ハッシュを指定してください: {path}")
                })?;
            let part = self
                .kdl_path()
                .parent()
                .unwrap()
                .join(format!("{prefix}{digest}.kdl"));
            let mut content = String::new();
            // 上限は索引と全参照先の合計に適用し、構文解析前に止める。
            let remaining = self
                .max_bytes
                .unwrap_or(u64::MAX)
                .saturating_sub(total as u64);
            boundary::open_read(&self.root, self.relative(&part)?)
                .with_context(|| format!("積算参照を読めません: {path}"))?
                .take(remaining.saturating_add(1))
                .read_to_string(&mut content)?;
            total = total
                .checked_add(content.len())
                .ok_or_else(|| anyhow::anyhow!("積算参照のサイズが大きすぎます"))?;
            self.check_size(total)?;
            ensure!(
                hash(&content) == digest,
                "積算参照の内容ハッシュが一致しません: {path}"
            );
            let part_doc = Document::parse(&content)
                .with_context(|| format!("積算参照のKDLが不正です: {path}"))?;
            ensure!(
                part_doc.nodes().len() == 1,
                "積算参照は一案だけを持ちます: {path}"
            );
            expanded.push(part_doc.nodes()[0].clone().into_owned());
        }
        *sessions.children_mut() = expanded;
        let expanded = Document::from_nodes(nodes).to_string();
        // 展開したデータの重複案IDと不正な型は通常codecによって拒否する。
        codec::decode(self.kind, &expanded)?;
        self.check_size(expanded.len())?;
        Ok(expanded)
    }

    pub(super) fn save_references(
        &self,
        write: ValidatedCaseWrite<'_>,
        mut hook: impl FnMut(u8) -> Result<()>,
    ) -> Result<()> {
        let data = write.data.as_str();
        let mut nodes = Document::parse(data)?.into_owned().into_nodes();
        let root = &mut nodes[0];
        // 旧裸mapは通常のschema更新が行われるまで単体KDLを維持する。
        if self.kind != Kind::Sessions || !root.children().iter().any(|n| n.name() == "version") {
            self.read_unlocked()?;
            return self.atomic(&self.kdl_path(), data);
        }
        let sessions = root
            .children_mut()
            .iter_mut()
            .find(|n| n.name() == "sessions")
            .ok_or_else(|| anyhow::anyhow!("sessionsがありません"))?;
        let prefix = self.parts_name()?;
        let mut parts = Vec::new();
        let mut references = Vec::new();
        for node in sessions.children() {
            let content = Document::from_nodes(vec![node.clone()]).to_string();
            let path = format!("{prefix}/{}.kdl", hash(&content));
            let mut reference = Node::new(">");
            reference
                .entries_mut()
                .push(Entry::arg(KdlValue::String(path.clone().into())));
            references.push(reference);
            parts.push((self.kdl_path().parent().unwrap().join(path), content));
        }
        *sessions.children_mut() = references;
        root.entries_mut()[0] = Entry::prop("version", KdlValue::Integer(2));
        let index = Document::from_nodes(nodes).to_string();
        let total = parts
            .iter()
            .try_fold(index.len(), |size, (_, raw)| size.checked_add(raw.len()))
            .ok_or_else(|| anyhow::anyhow!("積算参照のサイズが大きすぎます"))?;
        self.check_size(total)?;
        for (path, content) in parts {
            match self.kind_at(&path)? {
                EntryKind::Missing => self.publish_new(&path, &content)?,
                EntryKind::File => ensure!(
                    self.raw(&path)? == content,
                    "既存の積算参照が異なる内容です: {}",
                    path.display()
                ),
                EntryKind::Directory => {
                    bail!("積算参照が通常ファイルではありません: {}", path.display())
                }
            }
            hook(1)?;
        }
        ensure!(
            codec::decode(self.kind, &self.resolve_references(index.clone())?)?
                == codec::decode(self.kind, data)?,
            "分割保存の再読取が元の値と一致しません"
        );
        hook(2)?;
        self.read_unlocked()?;
        self.atomic(&self.kdl_path(), &index)?;
        hook(3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_writer_during_part_preparation_prevents_current_publication() {
        for directory in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
            let value = json!({"version":6,"sessions":{"a":{"id":"a"}}});
            let mut inserted = false;
            let result = file.save_with_hook(&value, |stage| {
                if stage == 1 && !inserted {
                    if directory {
                        std::fs::create_dir(file.path.with_extension("json"))?;
                    } else {
                        std::fs::write(file.path.with_extension("json"), "legacy writer")?;
                    }
                    inserted = true;
                }
                Ok(())
            });
            assert!(
                result.is_err(),
                "競合を保存成功にしない: directory={directory}"
            );
            assert!(!file.kdl_path().exists());
            if directory {
                assert_eq!(
                    std::fs::read_dir(file.path.with_extension("json"))
                        .unwrap()
                        .count(),
                    0
                );
            } else {
                assert_eq!(
                    std::fs::read_to_string(file.path.with_extension("json")).unwrap(),
                    "legacy writer"
                );
            }
        }
    }

    #[test]
    fn interrupted_publication_keeps_previous_or_complete_current_snapshot() {
        for stop in 1..=3 {
            let temp = tempfile::tempdir().unwrap();
            let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
            let old = json!({"version":6,"sessions":{"a":{"id":"a","revision":1},"b":{"id":"b","revision":1}}});
            let new = json!({"version":6,"sessions":{"a":{"id":"a","revision":2},"b":{"id":"b","revision":2}}});
            file.save(&old).unwrap();
            let index = std::fs::read(file.kdl_path()).unwrap();
            assert!(
                file.save_with_hook(&new, |stage| {
                    if stage == stop {
                        bail!("故障注入");
                    }
                    Ok(())
                })
                .is_err()
            );
            assert_eq!(
                file.read_value().unwrap(),
                Some(if stop == 3 { new.clone() } else { old })
            );
            if stop < 3 {
                assert_eq!(std::fs::read(file.kdl_path()).unwrap(), index);
            }
            // 未参照の完成ファイルが残っても自動採用せず、明示保存で再利用する。
            file.save(&new).unwrap();
            assert_eq!(file.read_value().unwrap(), Some(new));
        }
    }
}
