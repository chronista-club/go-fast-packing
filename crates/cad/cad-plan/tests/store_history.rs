use cad_plan::store::{self, Actor, Change, StoreError, UpdateError};
use std::{fs, path::Path};

fn change(label: &str) -> Change {
    Change {
        actor: Actor::Gui,
        label: label.into(),
    }
}
fn save(doc: &Path, text: &str) -> store::Saved {
    store::update(doc, None, change(text), |_| {
        Ok::<_, String>(text.to_owned())
    })
    .unwrap()
}
fn doc() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("plan.gfp");
    (dir, doc)
}

#[test]
fn sha256_new_document_and_read_only_history() {
    let (_dir, doc) = doc();
    assert_eq!(
        store::version_of("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert!(store::history(&doc).unwrap().entries.is_empty());
    assert!(!doc.with_extension("history").exists());
    let saved = save(&doc, "// 日本語\r\nfirst\r\n");
    assert_eq!(saved.version, store::version_of(&saved.text));
    assert_eq!(saved.history.entries.len(), 1);
    assert_eq!(saved.history.head, 0);
    assert_eq!(saved.history.entries[0].actor, Actor::Gui);
    assert_eq!(
        uuid::Uuid::parse_str(&saved.history.entries[0].id)
            .unwrap()
            .get_version_num(),
        7
    );
    assert!(saved.history.entries[0].at_ms > 0);
    let index = doc.with_extension("history").join("index.kdl");
    let before = fs::read(&index).unwrap();
    store::history(&doc).unwrap();
    assert_eq!(fs::read(index).unwrap(), before);
}

#[test]
fn baseline_undo_redo_and_branch_are_byte_exact() {
    let (_dir, doc) = doc();
    let baseline = "// 元\r\n \t古い文書\r\n";
    fs::write(&doc, baseline).unwrap();
    let first = save(&doc, "new\n");
    assert_eq!(first.history.entries.len(), 2);
    assert_eq!(first.history.entries[0].actor, Actor::External);
    assert_eq!(first.history.entries[0].label, "履歴を取り始める前の文書");
    let index = doc.with_extension("history").join("index.kdl");
    assert_eq!(
        store::history(&doc).unwrap().entries[0].label,
        "履歴を取り始める前の文書"
    );
    let legacy = fs::read_to_string(&index)
        .unwrap()
        .replace("履歴を取り始める前の文書", "baseline");
    fs::write(&index, &legacy).unwrap();
    assert_eq!(store::history(&doc).unwrap().entries[0].label, "baseline");
    assert_eq!(fs::read_to_string(&index).unwrap(), legacy);
    assert_eq!(
        store::undo(&doc, Some(&first.version)).unwrap().text,
        baseline
    );
    assert_eq!(store::redo(&doc, None).unwrap().text, "new\n");
    save(&doc, "third");
    assert_eq!(store::undo(&doc, None).unwrap().text, "new\n");
    assert_eq!(store::undo(&doc, None).unwrap().text, baseline);
    let branch = save(&doc, "branch\r\n");
    assert_eq!(branch.history.entries.len(), 2);
    assert_eq!(branch.history.entries[0].label, "baseline");
    assert!(matches!(store::redo(&doc, None), Err(StoreError::NoRedo)));
    assert_eq!(store::undo(&doc, None).unwrap().text, baseline);
    assert!(matches!(store::undo(&doc, None), Err(StoreError::NoUndo)));
    assert!(
        doc.with_extension("history")
            .join("snapshots")
            .join(format!("{}.gfp", store::version_of("third")))
            .is_file()
    );
}

#[test]
fn conflict_and_callback_error_do_not_publish_any_version() {
    let (_dir, doc) = doc();
    let saved = save(&doc, "first");
    let index = doc.with_extension("history").join("index.kdl");
    let before = fs::read(&index).unwrap();
    let result = store::update(
        &doc,
        Some("stale"),
        change("bad"),
        |_| -> Result<String, String> { panic!("conflict must not call editor") },
    );
    assert!(
        matches!(result, Err(UpdateError::Store(StoreError::Conflict { current })) if current == saved.version)
    );
    let result = store::update(&doc, None, change("bad"), |_| Err::<String, _>("invalid"));
    assert!(matches!(result, Err(UpdateError::Edit("invalid"))));
    for result in [
        store::undo(&doc, Some("stale")),
        store::redo(&doc, Some("stale")),
    ] {
        assert!(matches!(result, Err(StoreError::Conflict { .. })));
    }
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read_to_string(&doc).unwrap(), "first");
    assert_eq!(
        fs::read_dir(doc.with_extension("history").join("snapshots"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn external_edits_are_read_only_until_write_and_undo_preserves_them() {
    let (_dir, doc) = doc();
    save(&doc, "first");
    save(&doc, "second");
    fs::write(&doc, "手編集\r\n").unwrap();
    let index = doc.with_extension("history").join("index.kdl");
    let before = fs::read(&index).unwrap();
    let h = store::history(&doc).unwrap();
    assert!(h.external_change);
    assert_eq!(h.entries.len(), 2);
    assert_eq!(fs::read(&index).unwrap(), before);
    let undone = store::undo(&doc, None).unwrap();
    assert_eq!(undone.text, "second");
    assert_eq!(undone.history.entries.len(), 3);
    assert_eq!(undone.history.entries[2].actor, Actor::External);
    assert_eq!(undone.history.entries[2].label, "外部で変更された文書");
    assert_eq!(store::redo(&doc, None).unwrap().text, "手編集\r\n");
    fs::write(&doc, "別の編集").unwrap();
    let new = save(&doc, "gui");
    assert_eq!(
        new.history.entries[new.history.head - 1].version,
        store::version_of("別の編集")
    );
}

#[test]
fn interrupted_snapshot_or_document_publish_recovers_from_current_text_only() {
    let (_dir, doc) = doc();
    save(&doc, "first");
    let snapshots = doc.with_extension("history").join("snapshots");
    fs::write(
        snapshots.join(format!("{}.gfp", store::version_of("orphan"))),
        "orphan",
    )
    .unwrap();
    assert!(!store::history(&doc).unwrap().external_change);
    let next = save(&doc, "next");
    assert_eq!(next.history.entries.len(), 2);
    fs::write(
        snapshots.join(format!("{}.gfp", store::version_of("interrupted"))),
        "interrupted",
    )
    .unwrap();
    fs::write(&doc, "interrupted").unwrap();
    assert!(store::history(&doc).unwrap().external_change);
    assert_eq!(store::undo(&doc, None).unwrap().text, "next");
    assert_eq!(store::redo(&doc, None).unwrap().text, "interrupted");
}

#[test]
fn corrupt_index_or_snapshot_never_reinitializes_or_overwrites() {
    let (_dir, doc) = doc();
    let first = save(&doc, "first");
    let index = doc.with_extension("history").join("index.kdl");
    let original = fs::read(&index).unwrap();
    fs::write(&index, "broken {").unwrap();
    assert!(store::history(&doc).is_err());
    assert!(store::update(&doc, None, change("new"), |_| Ok::<_, String>("new".into())).is_err());
    assert!(store::undo(&doc, None).is_err());
    assert_eq!(fs::read_to_string(&index).unwrap(), "broken {");
    assert_eq!(fs::read_to_string(&doc).unwrap(), "first");
    fs::write(&index, original).unwrap();
    let snapshot = doc
        .with_extension("history")
        .join("snapshots")
        .join(format!("{}.gfp", first.version));
    fs::write(&snapshot, "corrupt").unwrap();
    assert_eq!(
        store::history(&doc).unwrap().entries[0].version,
        first.version
    );
    assert!(store::update(&doc, None, change("new"), |_| Ok::<_, String>("new".into())).is_err());
    assert_eq!(fs::read_to_string(snapshot).unwrap(), "corrupt");
}

#[test]
fn independent_writers_lock_before_reading_and_one_stale_writer_conflicts() {
    let (_dir, doc) = doc();
    let first = save(&doc, "first");
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let writers: Vec<_> = (0..2)
        .map(|i| {
            let path = doc.clone();
            let version = first.version.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                store::update(&path, Some(&version), change("write"), |current| {
                    assert_eq!(current, "first");
                    let independent = fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(path.with_extension("history").join("lock"))
                        .unwrap();
                    assert!(independent.try_lock().is_err());
                    Ok::<_, String>(format!("writer {i}"))
                })
            })
        })
        .collect();
    let results: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(UpdateError::Store(StoreError::Conflict { .. }))))
            .count(),
        1
    );
    assert_eq!(store::history(&doc).unwrap().entries.len(), 2);
}

#[test]
fn lock_probe_process() {
    if let Some(path) = std::env::var_os("GFP_TEST_HISTORY_LOCK") {
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        assert!(lock.try_lock().is_err(), "別プロセスも排他中は取得できない");
    }
}

#[test]
fn subprocess_cannot_lock_during_editor_and_failed_first_edit_has_no_history() {
    let (_dir, doc) = doc();
    let result = store::update(&doc, None, change("fail"), |_| {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lock_probe_process", "--nocapture"])
            .env(
                "GFP_TEST_HISTORY_LOCK",
                doc.with_extension("history").join("lock"),
            )
            .status()
            .unwrap();
        assert!(status.success());
        Err::<String, _>("validation")
    });
    assert!(matches!(result, Err(UpdateError::Edit("validation"))));
    assert!(!doc.exists());
    assert!(!doc.with_extension("history").join("index.kdl").exists());
    assert!(!doc.with_extension("history").join("snapshots").exists());
}

#[test]
fn external_change_after_undo_drops_redo_but_keeps_undoable_external_text() {
    let (_dir, doc) = doc();
    save(&doc, "one");
    save(&doc, "two");
    store::undo(&doc, None).unwrap();
    fs::write(&doc, "external").unwrap();
    assert!(matches!(store::redo(&doc, None), Err(StoreError::NoRedo)));
    let h = store::history(&doc).unwrap();
    assert_eq!(h.entries.len(), 2);
    assert_eq!(h.entries[1].actor, Actor::External);
    assert!(!h.external_change);
    assert_eq!(store::undo(&doc, None).unwrap().text, "one");
    assert_eq!(store::redo(&doc, None).unwrap().text, "external");
}

#[test]
fn orphan_snapshot_is_no_replace_and_bad_index_shapes_fail_closed() {
    let (_dir, doc) = doc();
    save(&doc, "first");
    let index = doc.with_extension("history").join("index.kdl");
    let original = fs::read_to_string(&index).unwrap();
    for broken in [
        original.replace("head=0", "head=99"),
        original.replacen("version=1", "version=999", 1),
        original.replace("head=0", "head=0 head=0"),
        original
            .replace("actor=gui", "actor=unknown")
            .replace("actor=\"gui\"", "actor=\"unknown\""),
    ] {
        assert_ne!(broken, original);
        fs::write(&index, &broken).unwrap();
        assert!(matches!(store::history(&doc), Err(StoreError::Corrupt(_))));
        assert!(
            store::update(&doc, None, change("bad"), |_| Ok::<_, String>(
                "next".into()
            ))
            .is_err()
        );
        assert_eq!(fs::read_to_string(&index).unwrap(), broken);
    }
    fs::write(&index, &original).unwrap();
    let path = doc
        .with_extension("history")
        .join("snapshots")
        .join(format!("{}.gfp", store::version_of("next")));
    fs::write(&path, "bad orphan").unwrap();
    assert!(
        store::update(&doc, None, change("bad"), |_| Ok::<_, String>(
            "next".into()
        ))
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "bad orphan");
    assert_eq!(fs::read_to_string(&doc).unwrap(), "first");
    assert_eq!(fs::read_to_string(&index).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn sidecar_and_snapshot_symlinks_are_rejected() {
    let (_dir, doc) = doc();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), doc.with_extension("history")).unwrap();
    assert!(
        store::update(&doc, None, change("bad"), |_| Ok::<_, String>(
            "next".into()
        ))
        .is_err()
    );
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    fs::remove_file(doc.with_extension("history")).unwrap();
    let saved = save(&doc, "first");
    let snapshot = doc
        .with_extension("history")
        .join("snapshots")
        .join(format!("{}.gfp", saved.version));
    fs::remove_file(&snapshot).unwrap();
    fs::write(outside.path().join("outside.gfp"), "first").unwrap();
    std::os::unix::fs::symlink(outside.path().join("outside.gfp"), &snapshot).unwrap();
    assert_eq!(store::history(&doc).unwrap().entries.len(), 1);
    assert!(store::undo(&doc, None).is_err());
}

#[test]
fn reserved_history_path_is_case_insensitive() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("plan.HISTORY/snapshots");
    fs::create_dir_all(&parent).unwrap();
    let doc = parent.join("snapshot.gfp");
    fs::write(&doc, "original").unwrap();
    let result = store::update(&doc, None, change("bad"), |_| {
        Ok::<_, String>("replacement".into())
    });
    assert!(
        result.is_err(),
        "macOS/Windowsの別表記でも履歴の本文を上書きしない"
    );
    assert_eq!(fs::read_to_string(doc).unwrap(), "original");
}

#[test]
fn history_lists_metadata_without_opening_snapshots_but_writers_verify_contents() {
    let (_dir, doc) = doc();
    save(&doc, "first");
    let last = save(&doc, "second");
    let dir = doc.with_extension("history");
    let before = fs::read(dir.join("index.kdl")).unwrap();
    fs::rename(dir.join("snapshots"), dir.join("parked-snapshots")).unwrap();
    let h = store::history(&doc).expect("閲覧は索引だけで履歴を返す");
    assert_eq!(h.head, 1);
    assert_eq!(h.entries.len(), 2);
    assert_eq!(h.entries[1].version, last.version);
    assert!(!h.external_change);
    assert!(
        store::update(&doc, None, change("third"), |_| Ok::<_, String>(
            "third".into()
        ))
        .is_err()
    );
    assert!(store::undo(&doc, None).is_err());
    assert!(store::redo(&doc, None).is_err());
    assert_eq!(fs::read_to_string(&doc).unwrap(), "second");
    fs::write(&doc, "external").unwrap();
    assert!(store::history(&doc).unwrap().external_change);
    assert_eq!(fs::read(dir.join("index.kdl")).unwrap(), before);
    assert!(!dir.join("snapshots").exists());
}

#[test]
fn failed_edit_on_existing_untracked_document_leaves_zero_orphan_baseline_snapshots() {
    let (_dir, doc) = doc();
    fs::write(&doc, "// 既存文書\n").unwrap();
    let result = store::update(&doc, None, change("fail"), |current| {
        assert_eq!(current, "// 既存文書\n");
        Err::<String, _>("validation")
    });
    assert!(matches!(result, Err(UpdateError::Edit("validation"))));
    assert_eq!(fs::read_to_string(&doc).unwrap(), "// 既存文書\n");
    let history_dir = doc.with_extension("history");
    assert!(!history_dir.join("index.kdl").exists());
    assert!(
        !history_dir.join("snapshots").exists(),
        "履歴未作成の既存文書で編集失敗しても孤立 baseline snapshot を残さない"
    );
}
