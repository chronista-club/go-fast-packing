// 設計記録: 案別KDLの保存・参照と原本保全。
use gfp_case_store::{
    codec::{self, Kind},
    store::CaseFile,
};
use serde_json::json;
use std::fs;

#[test]
fn saves_each_session_separately_and_keeps_unchanged_parts() {
    let temp = tempfile::tempdir().unwrap();
    let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
    let mut value = json!({"version":6,"sessions":{"a":{"id":"a","revision":1},"b":{"id":"b","revision":2}},"extra":"残す"});
    file.save(&value).unwrap();
    let index = fs::read_to_string(file.kdl_path()).unwrap();
    assert!(
        index.contains("version=2"),
        "索引を新しい文書版で保存: {index}"
    );
    assert!(index.contains("> "), "短縮参照で案を辿れる");
    assert!(
        codec::decode(Kind::Sessions, &index).is_err(),
        "旧readerは新形式を拒否"
    );
    assert_eq!(file.read_value().unwrap(), Some(value.clone()));
    let parts = temp.path().join("sessions.parts");
    let before: Vec<_> = fs::read_dir(&parts)
        .unwrap()
        .map(|p| p.unwrap().path())
        .collect();
    assert_eq!(before.len(), 2);
    value["sessions"]["a"]["revision"] = json!(2);
    file.save(&value).unwrap();
    assert_eq!(file.read_value().unwrap(), Some(value));
    assert_eq!(
        fs::read_dir(&parts).unwrap().count(),
        3,
        "変更案だけを追加する"
    );
    for path in before {
        assert!(path.exists(), "以前の参照先は保全する");
    }
}

#[test]
fn missing_or_changed_part_blocks_read_and_save_without_repairing_it() {
    for missing in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
        let value = json!({"version":6,"sessions":{"a":{"id":"a"}}});
        file.save(&value).unwrap();
        let part = fs::read_dir(temp.path().join("sessions.parts"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let index = fs::read(file.kdl_path()).unwrap();
        if missing {
            fs::remove_file(&part).unwrap();
        } else {
            fs::write(&part, "a type=object { id \"other\"; }\n").unwrap();
        }
        assert!(file.read_value().is_err());
        assert!(file.save(&value).is_err());
        assert_eq!(fs::read(file.kdl_path()).unwrap(), index);
        assert_eq!(part.exists(), !missing);
    }
}

#[test]
fn reads_single_file_without_modifying_it_then_splits_on_save() {
    let temp = tempfile::tempdir().unwrap();
    let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
    let value = json!({"version":6,"sessions":{"../日本語":{"id":"../日本語"}}});
    let original = codec::encode(Kind::Sessions, &value).unwrap();
    fs::write(file.kdl_path(), &original).unwrap();
    assert_eq!(file.read_value().unwrap(), Some(value.clone()));
    assert_eq!(fs::read_to_string(file.kdl_path()).unwrap(), original);
    file.save(&value).unwrap();
    assert!(
        fs::read_to_string(file.kdl_path())
            .unwrap()
            .contains("version=2")
    );
    assert_eq!(file.read_value().unwrap(), Some(value));
    assert!(
        fs::read_dir(temp.path().join("sessions.parts"))
            .unwrap()
            .next()
            .is_some()
    );
}

fn one_reference(index: &str) -> String {
    let doc = club_kdl::Document::parse(index).unwrap();
    let sessions = doc.nodes()[0]
        .children()
        .iter()
        .find(|n| n.name() == "sessions")
        .unwrap();
    sessions.children()[0]
        .arg(0)
        .unwrap()
        .as_string()
        .unwrap()
        .to_owned()
}

#[test]
fn references_are_explicit_bounded_and_do_not_select_another_file() {
    for invalid in [
        "../outside.kdl",
        "/tmp/outside.kdl",
        "sessions.kdl",
        "sessions.parts/*.kdl",
        "sessions.parts/other.kdl",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
        let value = json!({"version":6,"sessions":{"a":{"id":"a"}}});
        file.save(&value).unwrap();
        let index = fs::read_to_string(file.kdl_path()).unwrap();
        let changed = index.replace(&one_reference(&index), invalid);
        fs::write(file.kdl_path(), &changed).unwrap();
        assert!(file.read_value().is_err(), "{invalid}");
        assert!(file.save(&value).is_err(), "{invalid}");
        assert_eq!(fs::read_to_string(file.kdl_path()).unwrap(), changed);
    }
}

#[test]
fn short_references_complete_only_the_kdl_extension() {
    let temp = tempfile::tempdir().unwrap();
    let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
    let value = json!({"version":6,"sessions":{"a":{"id":"a"}}});
    file.save(&value).unwrap();
    let index = fs::read_to_string(file.kdl_path()).unwrap();
    let reference = one_reference(&index);
    fs::write(
        file.kdl_path(),
        index.replace(&reference, reference.strip_suffix(".kdl").unwrap()),
    )
    .unwrap();
    assert_eq!(file.read_value().unwrap(), Some(value));
}

#[test]
fn duplicate_references_and_total_byte_limit_are_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
    let value = json!({"version":6,"sessions":{"a":{"id":"a","note":"長いメモ".repeat(500)}}});
    file.save(&value).unwrap();
    let index = fs::read_to_string(file.kdl_path()).unwrap();
    let limited = file.clone().with_max_bytes(index.len() as u64 + 100);
    assert!(limited.read_value().is_err());
    assert!(limited.save(&value).is_err());
    assert_eq!(fs::read_to_string(file.kdl_path()).unwrap(), index);
    let reference_line = index
        .lines()
        .find(|s| s.trim_start().starts_with("> "))
        .unwrap();
    let duplicate = index.replace(
        reference_line,
        &format!("{reference_line}\n{reference_line}"),
    );
    fs::write(file.kdl_path(), &duplicate).unwrap();
    assert!(file.read_value().is_err());
    assert!(file.save(&value).is_err());
    assert_eq!(fs::read_to_string(file.kdl_path()).unwrap(), duplicate);
}

#[cfg(unix)]
#[test]
fn parts_symlinks_are_rejected_even_when_content_hash_matches() {
    for directory in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let file =
            CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions).scoped(temp.path());
        let value = json!({"version":6,"sessions":{"a":{"id":"a"}}});
        file.save(&value).unwrap();
        let index = fs::read_to_string(file.kdl_path()).unwrap();
        let part = temp.path().join(one_reference(&index));
        let external = outside.path().join(part.file_name().unwrap());
        fs::rename(&part, &external).unwrap();
        let original = fs::read(&external).unwrap();
        if directory {
            fs::remove_dir(temp.path().join("sessions.parts")).unwrap();
            std::os::unix::fs::symlink(outside.path(), temp.path().join("sessions.parts")).unwrap();
        } else {
            std::os::unix::fs::symlink(&external, &part).unwrap();
        }
        assert!(file.read_value().is_err());
        assert!(file.save(&value).is_err());
        assert_eq!(fs::read(&external).unwrap(), original);
        assert_eq!(fs::read_to_string(file.kdl_path()).unwrap(), index);
    }
}

#[test]
fn rejected_new_split_save_does_not_publish_an_initial_current_state() {
    let temp = tempfile::tempdir().unwrap();
    let value = json!({"version":6,"sessions": (0..10).map(|i| (format!("s{i}"),json!({"id":format!("s{i}")}))).collect::<serde_json::Map<_,_>>()});
    let single_size = codec::encode(Kind::Sessions, &value).unwrap().len() as u64;
    let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions)
        .with_max_bytes(single_size + 50);
    assert_eq!(file.read_value().unwrap(), None);
    assert!(file.save(&value).unwrap_err().to_string().contains("上限"));
    assert_eq!(
        file.read_value().unwrap(),
        None,
        "入力拒否の前に新規正本を公開しない"
    );
    assert!(!file.kdl_path().exists());
    assert!(!temp.path().join("sessions.json").exists());
}

#[test]
fn corrupt_orphan_is_rejected_before_new_current_state_is_initialized() {
    let temp = tempfile::tempdir().unwrap();
    let file = CaseFile::new(temp.path().join("sessions.kdl"), Kind::Sessions);
    let value = json!({"version":6,"sessions":{"a":{"id":"a"}}});
    file.save(&value).unwrap();
    let index = fs::read_to_string(file.kdl_path()).unwrap();
    let part = temp.path().join(one_reference(&index));
    fs::remove_file(file.kdl_path()).unwrap();
    fs::write(&part, "broken orphan").unwrap();
    assert_eq!(file.read_value().unwrap(), None);
    assert!(file.save(&value).is_err());
    assert_eq!(
        file.read_value().unwrap(),
        None,
        "壊れた未採用候補を修復して初期公開しない"
    );
    assert_eq!(fs::read_to_string(&part).unwrap(), "broken orphan");
}
