use gfp_estimate_core::update::{
    CurrentVersion, Decision, ExclusiveLockGuard, ExclusiveLockWitness, HistoryEntry, Intent,
    LockedBefore, LockedCurrentVersion, Target, UpdateError, UpdateRequest, Version, plan_update,
    verify_history_chain,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;

struct TestExclusiveLock(Option<Value>);
// SAFETY: 純粋な単体テスト用のインメモリ排他スナップショット治具。
unsafe impl ExclusiveLockGuard for TestExclusiveLock {
    fn locked_case_root(&self) -> &Path {
        Path::new("/tmp/test-case")
    }
    fn locked_snapshot(&self) -> Option<&Value> {
        self.0.as_ref()
    }
}

fn guard_for(current: &CurrentVersion) -> TestExclusiveLock {
    let head = match current.version.head {
        None => Value::Null,
        Some(id) => json!({ "id": id }),
    };
    TestExclusiveLock(Some(json!({
        "version": 13,
        "sessions": {
            current.target.session_id.clone(): {
                "id": current.target.session_id,
                "revision": current.version.revision,
            }
        },
        "history": {
            current.target.session_id.clone(): {
                "head": head,
            }
        }
    })))
}

fn run_plan_update(
    current: &CurrentVersion,
    history: &HashMap<Uuid, HistoryEntry>,
    req: &UpdateRequest,
    change_id: Uuid,
) -> Result<Decision, UpdateError> {
    let guard = guard_for(current);
    let witness = ExclusiveLockWitness::from_guard(&guard);
    let locked = LockedCurrentVersion::from_locked_snapshot(witness, current.target.clone())?
        .expect("session exists in guard snapshot");
    plan_update(&locked, history, req, change_id)
}

fn current() -> CurrentVersion {
    CurrentVersion {
        target: Target {
            project_id: "case-a".into(),
            session_id: "plan-a".into(),
        },
        version: Version {
            revision: 7,
            head: None,
        },
    }
}

fn request(current: &CurrentVersion) -> UpdateRequest {
    UpdateRequest {
        target: current.target.clone(),
        expected: current.version.clone(),
        operation_id: Uuid::now_v7(),
        intent: Intent {
            kind: "adopt_assumption".into(),
            reason: "仮条件を明示して拾う".into(),
            data: json!({"target_id":"slab-a","thickness_mm":120,"status":"provisional"}),
        },
    }
}

fn prepare(
    current: &CurrentVersion,
    history: &HashMap<Uuid, HistoryEntry>,
    req: &UpdateRequest,
) -> HistoryEntry {
    match run_plan_update(current, history, req, Uuid::now_v7()).unwrap() {
        Decision::Prepare(entry) => entry,
        other => panic!("未適用の更新であるべき: {other:?}"),
    }
}

fn publish(
    current: &mut CurrentVersion,
    history: &mut HashMap<Uuid, HistoryEntry>,
    entry: HistoryEntry,
) {
    current.version = entry.result.clone();
    history.insert(entry.id, entry);
}

#[test]
fn new_update_is_a_plan_and_does_not_change_the_observed_current() {
    let current = current();
    let before = current.clone();
    let req = request(&current);
    let entry = prepare(&current, &HashMap::new(), &req);
    assert_eq!(entry.request, req);
    assert_eq!(entry.result.revision, 8);
    assert_eq!(entry.result.head, Some(entry.id));
    assert_eq!(current, before);
}

#[test]
fn rejects_stale_revision_and_same_revision_with_different_head() {
    let mut current = current();
    let req = request(&current);
    let mut history = HashMap::new();
    let entry = prepare(&current, &history, &req);
    publish(&mut current, &mut history, entry);
    let mut stale = request(&current);
    stale.expected.revision -= 1;
    assert_eq!(
        run_plan_update(&current, &history, &stale, Uuid::now_v7()),
        Err(UpdateError::Conflict {
            expected: stale.expected.clone(),
            actual: current.version.clone()
        })
    );
    stale.expected.revision = current.version.revision;
    stale.expected.head = Some(Uuid::now_v7());
    assert!(matches!(
        run_plan_update(&current, &history, &stale, Uuid::now_v7()),
        Err(UpdateError::Conflict { .. })
    ));
}

#[test]
fn rejects_a_different_project_or_estimate_session() {
    let current = current();
    for project in [true, false] {
        let mut req = request(&current);
        if project {
            req.target.project_id = "case-b".into();
        } else {
            req.target.session_id = "plan-b".into();
        }
        assert_eq!(
            run_plan_update(&current, &HashMap::new(), &req, Uuid::now_v7()),
            Err(UpdateError::WrongTarget)
        );
    }
}

#[test]
fn an_unpublished_history_file_is_not_a_success_receipt() {
    let mut current = current();
    let req = request(&current);
    let mut history = HashMap::new();
    let entry = prepare(&current, &history, &req);
    history.insert(entry.id, entry.clone());
    assert_eq!(
        run_plan_update(&current, &history, &req, entry.id),
        Ok(Decision::Prepare(entry.clone()))
    );
    current.version = entry.result.clone();
    assert_eq!(
        run_plan_update(&current, &history, &req, Uuid::now_v7()),
        Ok(Decision::AlreadyApplied {
            applied: entry.result.clone(),
            current: current.version.clone()
        })
    );
}

#[test]
fn an_old_operation_is_acknowledged_after_later_updates_without_rewinding() {
    let mut current = current();
    let first = request(&current);
    let mut history = HashMap::new();
    let entry = prepare(&current, &history, &first);
    let applied = entry.result.clone();
    publish(&mut current, &mut history, entry);
    let second = request(&current);
    let entry = prepare(&current, &history, &second);
    publish(&mut current, &mut history, entry);
    assert_eq!(
        run_plan_update(&current, &history, &first, Uuid::now_v7()),
        Ok(Decision::AlreadyApplied {
            applied,
            current: current.version.clone()
        })
    );
    assert_eq!(current.version.revision, 9);
}

#[test]
fn reusing_an_operation_id_with_changed_input_or_reason_is_an_error() {
    let mut current = current();
    let first = request(&current);
    let mut history = HashMap::new();
    let entry = prepare(&current, &history, &first);
    publish(&mut current, &mut history, entry);
    for variant in 0..4 {
        let mut changed = first.clone();
        match variant {
            0 => changed.intent.data["thickness_mm"] = json!(150),
            1 => changed.intent.reason = "設計確認済み".into(),
            2 => changed.intent.kind = "confirm_assumption".into(),
            _ => changed.expected = current.version.clone(),
        }
        assert_eq!(
            run_plan_update(&current, &history, &changed, Uuid::now_v7()),
            Err(UpdateError::OperationReused(first.operation_id))
        );
    }
}

#[test]
fn a_missing_ancestor_blocks_even_a_receipt_at_the_current_head() {
    let mut current = current();
    let mut history = HashMap::new();
    let first = prepare(&current, &history, &request(&current));
    let missing = first.id;
    publish(&mut current, &mut history, first);
    let second = request(&current);
    let entry = prepare(&current, &history, &second);
    publish(&mut current, &mut history, entry);
    history.remove(&missing);
    assert_eq!(
        run_plan_update(&current, &history, &second, Uuid::now_v7()),
        Err(UpdateError::MissingHistory(missing))
    );
}

#[test]
fn rejects_broken_history_links_and_foreign_targets() {
    for variant in 0..6 {
        let mut current = current();
        let mut history = HashMap::new();
        let req = request(&current);
        let mut entry = prepare(&current, &history, &req);
        current.version = entry.result.clone();
        let id = entry.id;
        match variant {
            0 => entry.id = Uuid::now_v7(),
            1 => entry.result.revision += 1,
            2 => entry.request.target.session_id = "other".into(),
            3 => entry.request.expected.head = Some(id),
            4 => entry.format_version += 1,
            _ => entry.result.head = None,
        }
        history.insert(id, entry);
        assert!(
            matches!(
                run_plan_update(&current, &history, &req, Uuid::now_v7()),
                Err(UpdateError::InvalidHistory(_))
            ),
            "variant {variant}"
        );
    }
}

#[test]
fn orphan_and_other_plan_history_do_not_affect_the_selected_plan() {
    let current = current();
    let req = request(&current);
    let mut orphan = prepare(&current, &HashMap::new(), &req);
    orphan.format_version = 999;
    orphan.request.target.session_id = "another-plan".into();
    let history = HashMap::from([(orphan.id, orphan)]);
    assert!(matches!(
        run_plan_update(&current, &history, &req, Uuid::now_v7()),
        Ok(Decision::Prepare(_))
    ));
}

#[test]
fn history_id_collision_does_not_overwrite_an_immutable_record() {
    let current = current();
    let req = request(&current);
    let entry = prepare(&current, &HashMap::new(), &request(&current));
    let id = entry.id;
    let history = HashMap::from([(id, entry)]);
    assert_eq!(
        run_plan_update(&current, &history, &req, id),
        Err(UpdateError::HistoryIdReused(id))
    );
}

#[test]
fn rejects_invalid_identity_empty_intent_and_revision_overflow() {
    let current = current();
    for variant in 0..5 {
        let mut req = request(&current);
        match variant {
            0 => req.operation_id = Uuid::nil(),
            1 => req.intent.kind.clear(),
            2 => req.intent.reason = "  ".into(),
            3 => req.intent.data = json!(null),
            _ => req.expected.head = Some(Uuid::nil()),
        }
        assert!(
            matches!(
                run_plan_update(&current, &HashMap::new(), &req, Uuid::now_v7()),
                Err(UpdateError::InvalidRequest(_))
            ),
            "variant {variant}"
        );
    }
    let mut current = current;
    current.version.revision = u64::MAX;
    assert_eq!(
        verify_history_chain(&current, &HashMap::new()),
        Ok(()),
        "読取専用の履歴鎖検証は u64::MAX の最終版でも overflow エラーにしない"
    );
    assert_eq!(
        run_plan_update(
            &current,
            &HashMap::new(),
            &request(&current),
            Uuid::now_v7()
        ),
        Err(UpdateError::RevisionOverflow)
    );
}

#[test]
fn a_duplicate_operation_in_the_committed_chain_is_corruption() {
    let mut current = current();
    let mut history = HashMap::new();
    let first_req = request(&current);
    let first = prepare(&current, &history, &first_req);
    publish(&mut current, &mut history, first);
    let req = request(&current);
    let mut second = prepare(&current, &history, &req);
    second.request.operation_id = first_req.operation_id;
    publish(&mut current, &mut history, second);
    assert!(matches!(
        run_plan_update(&current, &history, &first_req, Uuid::now_v7()),
        Err(UpdateError::InvalidHistory(_))
    ));
}

#[test]
fn a_missing_head_field_must_not_silently_become_an_unversioned_legacy_state() {
    assert!(serde_json::from_value::<Version>(json!({"revision":8})).is_err());
    assert_eq!(
        serde_json::from_value::<Version>(json!({"revision":7,"head":null})).unwrap(),
        current().version
    );
}

#[test]
fn reloading_contract_data_preserves_receipt_identity_and_rejects_unknown_fields() {
    let mut current = current();
    let req = request(&current);
    let entry = prepare(&current, &HashMap::new(), &req);
    let reloaded: HistoryEntry =
        serde_json::from_value(serde_json::to_value(&entry).unwrap()).unwrap();
    let mut history = HashMap::new();
    publish(&mut current, &mut history, reloaded);
    let retried: UpdateRequest =
        serde_json::from_str(&serde_json::to_string(&req).unwrap()).unwrap();
    assert!(matches!(
        run_plan_update(&current, &history, &retried, Uuid::now_v7()),
        Ok(Decision::AlreadyApplied { .. })
    ));
    let mut unknown = serde_json::to_value(&req).unwrap();
    unknown["ignore_conflicts"] = json!(true);
    assert!(serde_json::from_value::<UpdateRequest>(unknown).is_err());
}

#[test]
fn rejects_invalid_current_metadata_and_new_history_identity() {
    let base = current();
    let req = request(&base);
    for variant in 0..3 {
        let mut current = base.clone();
        match variant {
            0 => current.target.project_id.clear(),
            1 => current.version.revision = 0,
            _ => current.version.head = Some(Uuid::nil()),
        }
        assert!(matches!(
            run_plan_update(&current, &HashMap::new(), &req, Uuid::now_v7()),
            Err(UpdateError::InvalidCurrent(_))
        ));
    }
    assert!(matches!(
        run_plan_update(&base, &HashMap::new(), &req, Uuid::nil()),
        Err(UpdateError::InvalidRequest(_))
    ));
}

#[test]
fn locked_before_witness_preserves_observed_snapshot_under_guard_lifetime() {
    let snap = json!({"version": 13, "sessions": {}});
    let guard = TestExclusiveLock(Some(snap.clone()));
    let before = LockedBefore::from_guard(&guard);
    assert_eq!(before.value(), Some(&snap));

    let missing_head = TestExclusiveLock(Some(json!({
        "version": 13,
        "sessions": { "plan-a": { "id": "plan-a", "revision": 2 } },
        "history": { "plan-a": { "deleted": false } }
    })));
    let target = Target {
        project_id: "case-a".into(),
        session_id: "plan-a".into(),
    };
    assert!(matches!(
        LockedCurrentVersion::from_locked_snapshot(
            ExclusiveLockWitness::from_guard(&missing_head),
            target.clone(),
        ),
        Err(UpdateError::InvalidCurrent(_))
    ));

    let absent_session = TestExclusiveLock(Some(json!({"version": 13, "sessions": {}})));
    assert!(
        LockedCurrentVersion::from_locked_snapshot(
            ExclusiveLockWitness::from_guard(&absent_session),
            target,
        )
        .unwrap()
        .is_none()
    );
}
