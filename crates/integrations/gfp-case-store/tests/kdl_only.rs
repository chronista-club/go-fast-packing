use gfp_case_store::{
    codec::{self, Kind},
    store::CaseFile,
};
use serde_json::json;
use std::fs;

#[test]
fn new_store_only_creates_kdl_and_no_json_migration_directory() {
    let temp = tempfile::tempdir().unwrap();
    let file = CaseFile::new(temp.path().join("sources.kdl"), Kind::Sources);
    let value = json!({"version":1,"snapshots":[]});
    file.save(&value).unwrap();
    assert_eq!(file.read_value().unwrap(), Some(value));
    assert!(!temp.path().join("sources.json").exists());
    assert!(!temp.path().join("sources.kdl-migration").exists());
}

#[test]
fn old_backups_do_not_control_kdl_reads_or_writes_and_remain_untouched() {
    for directory in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let file = CaseFile::new(temp.path().join("sources.kdl"), Kind::Sources);
        let old = json!({"version":1,"snapshots":[]});
        fs::write(file.kdl_path(), codec::encode(Kind::Sources, &old).unwrap()).unwrap();
        let backup = temp.path().join("sources.json");
        let preserved = if directory {
            fs::create_dir(&backup).unwrap();
            backup.join("legacy.json")
        } else {
            backup
        };
        fs::write(&preserved, "old backup (not a current document)").unwrap();
        assert_eq!(file.read_value().unwrap(), Some(old));
        let next = json!({"version":1,"snapshots":[],"note":"KDLのみ"});
        file.save(&next).unwrap();
        assert_eq!(file.read_value().unwrap(), Some(next));
        assert_eq!(
            fs::read_to_string(preserved).unwrap(),
            "old backup (not a current document)"
        );
    }
}

#[test]
fn missing_or_broken_kdl_does_not_restore_from_json_or_initialize_over_old_data() {
    for broken in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let file = CaseFile::new(temp.path().join("sources.kdl"), Kind::Sources);
        let legacy = temp.path().join("sources.json");
        fs::write(&legacy, r#"{"version":1,"snapshots":[]}"#).unwrap();
        if broken {
            fs::write(file.kdl_path(), "broken {").unwrap();
        }
        assert!(file.read_value().is_err());
        assert!(file.save(&json!({"version":1,"snapshots":[]})).is_err());
        assert_eq!(file.kdl_path().exists(), broken);
        assert_eq!(
            fs::read_to_string(legacy).unwrap(),
            r#"{"version":1,"snapshots":[]}"#
        );
    }
}
