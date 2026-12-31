use super::{
    CONFLICT, UNSAFE, UpgradeBackup, checked, identity, mark, persist_replacement, publish, purge,
    replace, restore, stage, verify_copy,
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::symlink, path::Path};
use tempfile::tempdir;

#[test]
fn an_earlier_conflict_never_unlinks_an_unrelated_replacement() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let dest = root.join("film.mkv");
    let sub = root.join("film.srt");
    fs::write(&sub, b"existing").unwrap();
    let video = stage(&sub, &dest).unwrap();
    let name = video.path().to_owned();
    fs::remove_file(&name).unwrap();
    fs::write(&name, b"someone else's file").unwrap();
    let caption = stage(&sub, &sub).unwrap();
    let caption_name = caption.path().to_owned();
    assert_eq!(
        publish(video, &dest, vec![(caption, sub.clone())], None),
        Err(CONFLICT)
    );
    assert_eq!(fs::read(&name).unwrap(), b"someone else's file");
    assert_eq!(fs::read(&sub).unwrap(), b"existing");
    assert!(!dest.exists());
    assert!(!caption_name.exists());

    let empty = super::temporary(&dest).unwrap();
    let empty_name = empty.path().to_owned();
    assert_eq!(publish(empty, &dest, vec![], None), Err(CONFLICT));
    assert!(!empty_name.exists());
}

#[test]
fn installs_companions_before_video_and_reverts_only_our_own_files() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let src = root.join("stage");
    fs::write(&src, b"").unwrap();
    assert!(identity(&src).is_err());
    fs::write(&src, b"sample").unwrap();
    let dest = root.join("season/test.mkv");
    let sub = root.join("season/Subs/test.srt");
    let stamp = identity(&src).unwrap();
    assert!(verify_copy(&src, stamp, 1).is_err());
    assert!(verify_copy(&src, Value::Null, 6).is_err());
    let install = || {
        let tmp = stage(&src, &dest).unwrap();
        mark(tmp.as_file(), "user.test", "receipt");
        let subtitle = stage(&src, &sub).unwrap();
        publish(tmp, &dest, vec![(subtitle, sub.clone())], None)
    };
    let version = install().unwrap();
    assert_eq!(version, identity(&dest).unwrap());
    assert_eq!(fs::read(&sub).unwrap(), b"sample");
    assert_eq!(install(), Err(CONFLICT));
    fs::remove_file(&sub).unwrap();
    assert_eq!(install(), Err(CONFLICT));
    assert!(!sub.exists());
    assert_eq!(version, identity(&dest).unwrap());
    let wrong_dir = stage(&src, &sub).unwrap();
    assert_eq!(publish(wrong_dir, &dest, vec![], None), Err(CONFLICT));
    let replaced = stage(&src, &dest).unwrap();
    let name = replaced.path().to_owned();
    fs::remove_file(&name).unwrap();
    fs::write(&name, b"unrelated").unwrap();
    assert_eq!(publish(replaced, &dest, vec![], None), Err(CONFLICT));
    assert_eq!(fs::read(&name).unwrap(), b"unrelated");
    assert!(super::temporary(&root.join("absent/file")).is_err());
    assert!(checked(&root.join("x".repeat(1024))).is_err());
    assert!(checked(Path::new("relative")).is_err());
    assert!(checked(&root.join("../escape")).is_err());
    assert!(stage(&src, &dest.join("file")).is_err());
    symlink(&root, root.join("link")).unwrap();
    assert!(stage(&src, &root.join("link/test.mkv")).is_err());
}

#[test]
fn replacement_and_restore_recheck_both_identities() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let src = root.join("download");
    let target = root.join("movie");
    let backup = root.join(".backup");
    let other = root.join("other/backup");
    fs::write(&src, "new").unwrap();
    fs::write(&target, "old").unwrap();
    let old = identity(&target).unwrap();
    assert_eq!(replace(&src, &target, &old, &other), Err(CONFLICT));
    assert_eq!(replace(&src, &target, &Value::Null, &backup), Err(CONFLICT));
    fs::write(&backup, "occupied").unwrap();
    assert_eq!(replace(&src, &target, &old, &backup), Err(CONFLICT));
    let persist = || persist_replacement(stage(&src, &target).unwrap(), &target, &old, &backup);
    assert_eq!(persist(), Err(CONFLICT));
    fs::rename(&target, &backup).unwrap();
    fs::write(&target, "someone else").unwrap();
    assert_eq!(persist(), Err(CONFLICT));
    fs::rename(&backup, &target).unwrap();
    let new = publish(
        stage(&src, &target).unwrap(),
        &target,
        vec![],
        Some((&backup, &old)),
    )
    .unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(restore(&target, &target, &old, &new), Err(CONFLICT));
    assert_eq!(restore(&other, &target, &old, &new), Err(CONFLICT));
    assert_eq!(restore(&backup, &target, &new, &new), Err(CONFLICT));
    assert_eq!(restore(&backup, &target, &old, &old), Err(CONFLICT));
    restore(&backup, &target, &old, &new).unwrap();
    assert_eq!(identity(&target).unwrap(), old);
    assert!(!backup.exists());
    let tmp = stage(&src, &target).unwrap();
    fs::remove_file(tmp.path()).unwrap();
    assert!(super::replace_staged(tmp, &target, &old, &backup).is_err());
}

#[test]
fn cleanup_is_limited_to_regular_files_in_the_verified_manifest() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let base = root.join("job");
    fs::create_dir_all(base.join("season")).unwrap();
    let src = base.join("season/film");
    fs::write(&src, "movie").unwrap();
    let id = identity(&src).unwrap();
    let known = json!({"season/film":id, "missing":null});
    for name in [
        "../other",
        "a\\b",
        "a//b",
        "./bad",
        "/outside",
        "season",
        "season/film",
    ] {
        assert_eq!(purge(&base, &json!({(name):null})), Err(UNSAFE));
    }
    let link = root.join("link");
    fs::hard_link(&src, &link).unwrap();
    assert_eq!(purge(&base, &known), Err(UNSAFE));
    fs::remove_file(link).unwrap();
    symlink(&src, base.join("link")).unwrap();
    assert!(purge(&base, &json!({"link":id})).is_err());
    fs::remove_file(base.join("link")).unwrap();
    fs::write(base.join("extra"), "untouched").unwrap();
    purge(&base, &known).unwrap();
    assert!(!src.exists());
    assert!(base.join("extra").exists());
    purge(
        &base,
        &json!({"extra":identity(&base.join("extra")).unwrap()}),
    )
    .unwrap();
    assert!(!base.exists());
}

#[test]
fn writable_upgrade_links_the_original_and_rejects_stale_input() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let target = root.join("film");
    let backup = root.join("backup");
    let src = root.join("new");
    fs::write(&target, "original").unwrap();
    fs::write(&src, "replacement").unwrap();
    let prior = identity(&target).unwrap();
    assert!(matches!(
        UpgradeBackup::prepare(&target, &Value::Null),
        Err(CONFLICT)
    ));
    let prepared = UpgradeBackup::prepare(&target, &prior).unwrap();
    let (new, saved) = prepared
        .install(stage(&src, &target).unwrap(), &target, &backup)
        .unwrap();
    assert_eq!(saved, prior);
    assert_eq!(identity(&backup).unwrap(), prior);
    assert_eq!(fs::read(&target).unwrap(), b"replacement");
    restore(&backup, &target, &saved, &new).unwrap();
    assert_eq!(identity(&target).unwrap(), prior);
}

#[test]
fn read_only_backup_keeps_its_own_identity_and_never_overwrites() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let target = root.join("film");
    let backup = root.join("backup");
    let src = root.join("new");
    fs::write(&target, "original").unwrap();
    fs::write(&src, "replacement").unwrap();
    let prior = identity(&target).unwrap();
    let prepare = || UpgradeBackup::prepare_with(&target, &prior, false).unwrap();
    let install = |b: UpgradeBackup| b.install(stage(&src, &target).unwrap(), &target, &backup);
    let other = root.join("other/backup");
    assert_eq!(
        prepare().install(stage(&src, &target).unwrap(), &target, &other),
        Err(CONFLICT)
    );
    let damaged = prepare();
    let path = damaged.copy.as_ref().unwrap().path().to_owned();
    fs::write(&path, "short").unwrap();
    assert_eq!(install(damaged), Err(CONFLICT));
    assert!(!path.exists() && !backup.exists());
    assert_eq!(identity(&target).unwrap(), prior);
    fs::write(&backup, "foreign").unwrap();
    assert_eq!(install(prepare()), Err(CONFLICT));
    assert_eq!(fs::read(&backup).unwrap(), b"foreign");
    fs::remove_file(&backup).unwrap();
    let (new, saved) = install(prepare()).unwrap();
    assert_ne!(saved, prior);
    assert_eq!(identity(&backup).unwrap(), saved);
    assert_eq!(fs::read(&target).unwrap(), b"replacement");
    restore(&backup, &target, &saved, &new).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"original");
    let b = UpgradeBackup::prepare_with(&target, &saved, false).unwrap();
    fs::write(&target, "changed").unwrap();
    assert_eq!(install(b), Err(CONFLICT));
    assert!(!backup.exists());
}
