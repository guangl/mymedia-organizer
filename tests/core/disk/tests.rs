use super::{
    Action, Batch, Destination, File, Scope, directory, relocate, rename, retire_caption,
    retire_delivery, validation::check_alias, verify_deleted,
};
use super::{
    check_device, check_stamp, destination_dir, published, staged, target_directory,
    verify_relocation,
};
use crate::naming::Release;
use std::path::{Path, PathBuf};
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    io::Write,
    os::unix::fs::{MetadataExt, symlink},
};
use tempfile::{NamedTempFile, tempdir};

#[test]
fn rejects_aliases_before_changing_a_shared_inode() {
    let dir = tempdir().unwrap();
    let first = dir.path().join("first.mp4");
    let alias = dir.path().join("second.mp4");
    let copy = dir.path().join("copy.mp4");
    fs::write(&first, b"movie").unwrap();
    fs::hard_link(&first, &alias).unwrap();
    fs::copy(&first, &copy).unwrap();
    let first = first.metadata().unwrap();
    let alias = alias.metadata().unwrap();
    let copy = copy.metadata().unwrap();

    for action in [Action::Delete, Action::Link, Action::Move] {
        let mut seen = HashSet::new();
        check_alias(action, &mut seen, &first).unwrap();
        check_alias(action, &mut seen, &copy).unwrap();
        assert!(check_alias(action, &mut seen, &alias).is_err());
    }
    let mut seen = HashSet::new();
    check_alias(Action::Copy, &mut seen, &first).unwrap();
    check_alias(Action::Copy, &mut seen, &alias).unwrap();
}

#[test]
fn restores_a_replacement_instead_of_unlinking_it() {
    let root = tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let parent = directory(&path).unwrap();
    let src = path.join("film");
    fs::write(&src, b"original").unwrap();
    let before = src.metadata().unwrap();
    fs::rename(&src, path.join("moved")).unwrap();
    fs::write(&src, b"new file").unwrap();
    let rename = || {
        relocate(
            &parent,
            OsStr::new("film"),
            &parent,
            OsStr::new("stage"),
            &before,
        )
    };
    assert!(rename().is_err());
    assert_eq!(fs::read(&src).unwrap(), b"new file");
    assert!(!path.join("stage").exists());
    fs::write(path.join("stage"), b"occupied").unwrap();
    assert!(rename().is_err());
    assert_eq!(fs::read(path.join("stage")).unwrap(), b"occupied");
    assert_eq!(fs::read(&src).unwrap(), b"new file");
}

#[test]
fn keeps_the_open_parent_when_an_ancestor_becomes_a_symlink() {
    let root = tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let src = path.join("folder/child");
    let outside = path.join("other/child");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(src.join("film"), b"original").unwrap();
    fs::write(outside.join("film"), b"unrelated").unwrap();
    let before = src.join("film").metadata().unwrap();
    let parent = directory(&src).unwrap();
    fs::rename(path.join("folder"), path.join("previous")).unwrap();
    symlink(path.join("other"), path.join("folder")).unwrap();
    assert!(directory(&src).is_err());
    relocate(
        &parent,
        OsStr::new("film"),
        &parent,
        OsStr::new("stage"),
        &before,
    )
    .unwrap();
    assert_eq!(
        fs::read(path.join("previous/child/stage")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read(outside.join("film")).unwrap(), b"unrelated");
    assert!(!outside.join("stage").exists());
}

#[test]
fn restores_a_directory_that_replaced_the_planned_file() {
    let base = tempdir().unwrap();
    let root = base.path().canonicalize().unwrap();
    assert!(directory(&root.join("..")).is_err());
    let parent = directory(&root).unwrap();
    let src = root.join("movie.mp4");
    fs::write(&src, b"film").unwrap();
    let original = src.metadata().unwrap();
    fs::rename(&src, root.join("saved")).unwrap();
    fs::create_dir(&src).unwrap();
    fs::write(src.join("child"), b"preserve").unwrap();
    assert!(
        relocate(
            &parent,
            OsStr::new("movie.mp4"),
            &parent,
            OsStr::new("stage"),
            &original
        )
        .is_err()
    );
    assert_eq!(fs::read(src.join("child")).unwrap(), b"preserve");
    assert!(!root.join("stage").exists());
    assert_eq!(fs::read(root.join("saved")).unwrap(), b"film");
}

#[test]
fn renames_a_real_file_without_a_host_and_undo_uses_the_new_identity() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let source = root.join("original.mkv");
    let dest = root.join("new.mkv");
    fs::write(&source, b"video").unwrap();
    assert!(rename(&source, "../escape").is_err());
    fs::write(&dest, b"occupied").unwrap();
    assert!(rename(&source, "new.mkv").is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"occupied");
    fs::remove_file(&dest).unwrap();
    let receipt = rename(&source, "new.mkv").unwrap();
    assert!(!source.exists());
    assert_eq!(fs::read(&dest).unwrap(), b"video");
    assert_eq!(receipt.target.as_ref(), Some(&source));
    let roots = [root.to_str().unwrap().to_owned()];
    let scope = Scope::local(&roots);
    scope.apply(Action::Move, &receipt, "", None).unwrap();
    assert!(!dest.exists());
    assert_eq!(fs::read(&source).unwrap(), b"video");
}

#[test]
fn changed_destination_and_staging_traversal_leave_the_source_intact() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let roots = [root.to_str().unwrap().to_owned()];
    let scope = Scope::local(&roots);
    let source = root.join("source.mkv");
    let dest = root.join("folder/dest.mkv");
    fs::write(&source, b"video").unwrap();
    let plan: File = File::preview(source.clone(), Some(dest.clone()), None).unwrap();
    scope
        .check_plan(Action::Move, std::slice::from_ref(&plan))
        .unwrap();
    fs::create_dir(root.join("folder")).unwrap();
    fs::write(&dest, b"other").unwrap();
    assert!(scope.apply(Action::Move, &plan, "", None).is_err());
    let delete: File = File::preview(source.clone(), None, None).unwrap();
    assert!(
        scope
            .apply(Action::Delete, &delete, ".mymedia-test/../other", None)
            .is_err()
    );
    assert_eq!(fs::read(&dest).unwrap(), b"other");
    assert_eq!(fs::read(&source).unwrap(), b"video");
}

#[test]
fn template_renames_the_main_file_and_nested_subtitles_and_can_reverse_each_receipt() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let roots = [root.to_str().unwrap().to_owned()];
    let scope = Scope::local(&roots);
    let source = root.join("old.mkv");
    let sub = root.join("Subs/old.zh.srt");
    fs::create_dir(root.join("Subs")).unwrap();
    fs::write(&source, b"video").unwrap();
    fs::write(&sub, b"captions").unwrap();
    let preview = || {
        let batch: Batch = Batch::default();
        batch
            .add(
                &source,
                Some("id".into()),
                vec![sub.clone(), source.clone()],
                Destination::Rename(Release {
                    original: "old",
                    parent: None,
                    title: "新片",
                    year: "2026",
                    season: "",
                    episode: "",
                    quality: "",
                    tmdb_id: None,
                    naming: "{title}/{title} ({year})",
                }),
            )?
            .finish()
    };
    let renamed = root.join("新片 (2026).mkv");
    let captions = root.join("Subs/新片 (2026).zh.srt");
    fs::write(&renamed, b"existing").unwrap();
    assert!(preview().is_err());
    assert_eq!(fs::read(&sub).unwrap(), b"captions");
    fs::remove_file(&renamed).unwrap();
    let files = preview().unwrap();
    scope.check_plan(Action::Move, &files).unwrap();
    let receipts = files
        .iter()
        .map(|file| scope.apply(Action::Move, file, "", None).unwrap())
        .collect::<Vec<_>>();
    assert!(!source.exists() && !sub.exists());
    assert_eq!(fs::read(&renamed).unwrap(), b"video");
    assert_eq!(fs::read(&captions).unwrap(), b"captions");
    assert_eq!(receipts[1].item.as_deref(), Some("id"));
    assert!(receipts[0].item.is_none());
    scope.check_plan(Action::Move, &receipts).unwrap();
    for receipt in receipts.iter().rev() {
        scope.apply(Action::Move, receipt, "", None).unwrap();
    }
    assert_eq!(fs::read(&source).unwrap(), b"video");
    assert_eq!(fs::read(&sub).unwrap(), b"captions");
}

#[test]
fn copy_link_delete_and_extract_use_checked_directories_and_real_receipts() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let roots = [root.to_str().unwrap().to_owned()];
    let scope = Scope::local(&roots);
    let source = root.join("source.mkv");
    fs::write(&source, b"video").unwrap();
    let plan = |name: &str| -> File {
        File::preview(source.clone(), Some(root.join(name)), None).unwrap()
    };
    let file = plan("Library/season/video.mkv");
    let mut incomplete = file.clone();
    incomplete.bytes += 1;
    assert!(
        scope
            .apply(Action::Copy, &incomplete, ".mymedia-short", None)
            .is_err()
    );
    assert!(!root.join("Library/season/.mymedia-short").exists());
    assert!(!file.target.as_ref().unwrap().exists());
    let copied = scope
        .apply(Action::Copy, &file, ".mymedia-test", None)
        .unwrap();
    assert_eq!(fs::read(&copied.path).unwrap(), b"video");
    assert_ne!(
        source.metadata().unwrap().ino(),
        copied.path.metadata().unwrap().ino()
    );
    let linked = scope
        .apply(Action::Link, &plan("alias.mkv"), "", None)
        .unwrap();
    assert_eq!(linked.links, 2);
    assert_eq!(
        source.metadata().unwrap().ino(),
        linked.path.metadata().unwrap().ino()
    );
    assert!(verify_deleted(std::slice::from_ref(&linked)).is_err());
    scope
        .apply(Action::Delete, &linked, ".mymedia-delete", None)
        .unwrap();
    verify_deleted(&[linked]).unwrap();
    assert_eq!(fs::read(&source).unwrap(), b"video");
    let track = plan("captions.srt");
    assert!(scope.apply(Action::Extract, &track, "", None).is_err());
    let outside = NamedTempFile::new_in(root.join("Library")).unwrap();
    assert!(
        scope
            .apply(Action::Extract, &track, "", Some(outside))
            .is_err()
    );
    let mut output = NamedTempFile::new_in(&root).unwrap();
    output.write_all(b"text").unwrap();
    let published = scope
        .apply(Action::Extract, &track, "", Some(output))
        .unwrap();
    assert_eq!(fs::read(&published.path).unwrap(), b"text");
    assert!(retire_caption(&published.path, &source.metadata().unwrap()).is_err());
    retire_caption(&published.path, &published.path.metadata().unwrap()).unwrap();
    assert!(!published.path.exists());
}

#[test]
fn protected_files_stale_mounts_and_changed_sources_are_rejected_before_moving() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let roots = [root.to_str().unwrap().to_owned()];
    let mut scope = Scope::local(&roots);
    let source = root.join("film.mkv");
    let dest = root.join("incoming/film.mkv");
    fs::write(&source, b"initial").unwrap();
    let file: File = File::preview(source.clone(), Some(dest.clone()), None).unwrap();
    for path in [&source, &dest] {
        let protected = [path.clone()];
        let locked = Scope {
            protected: &protected,
            ..Scope::local(&roots)
        };
        assert!(locked.apply(Action::Move, &file, "", None).is_err());
    }
    scope.in_use = |_| true;
    assert!(scope.apply(Action::Move, &file, "", None).is_err());
    let scope = Scope::local(&roots);
    let mut stale = file.clone();
    stale.destination_dir.as_mut().unwrap().2 += 1;
    assert!(scope.apply(Action::Move, &stale, "", None).is_err());
    symlink(&root, root.join("incoming")).unwrap();
    assert!(scope.apply(Action::Move, &file, "", None).is_err());
    fs::remove_file(root.join("incoming")).unwrap();
    fs::write(&source, b"replacement").unwrap();
    assert!(scope.apply(Action::Move, &file, "", None).is_err());
    assert_eq!(fs::read(&source).unwrap(), b"replacement");
    assert!(!dest.exists());
}

#[test]
fn only_vacated_delivery_directories_in_marked_roots_are_retired() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let roots = [root.to_str().unwrap().to_owned()];
    let folder = root.join("Show/Season 01");
    fs::create_dir_all(&folder).unwrap();
    let source = folder.join("ep.mkv");
    fs::write(&source, b"video").unwrap();
    let batch: Batch = Batch::default();
    let batch = batch
        .add(
            &source,
            Some("episode".into()),
            vec![source.clone()],
            Destination::Organize(root.join("episode")),
        )
        .unwrap();
    assert!(batch.contains_target(&root.join("episode.mkv")));
    let files = batch.finish().unwrap();
    retire_delivery(&files, &roots, |_| true);
    assert!(folder.exists());
    Scope::local(&roots)
        .apply(Action::Move, &files[0], "", None)
        .unwrap();
    retire_delivery(&files, &roots, |_| false);
    assert!(folder.exists());
    retire_delivery(&files, &roots, |_| true);
    assert!(!root.join("Show").exists());
    assert_eq!(fs::read(root.join("episode.mkv")).unwrap(), b"video");
}

#[test]
fn rejects_changed_handles_and_preserves_failed_restore_evidence() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let dir = directory(&root).unwrap();
    let path = root.join("movie");
    fs::write(&path, "new arrival").unwrap();
    let original = path.metadata().unwrap();
    let stage = root.join("stage");
    fs::write(&stage, "unrelated").unwrap();
    assert!(check_stamp(&fs::File::open(&path).unwrap(), "old").is_err());
    assert!(check_device(&dir, !original.dev()).is_err());
    assert!(published(&stage, &original).is_err());
    assert!(
        verify_relocation(
            &dir,
            OsStr::new("movie"),
            &dir,
            OsStr::new("stage"),
            &original
        )
        .unwrap_err()
        .contains("恢复失败")
    );
    assert_eq!(fs::read(&path).unwrap(), b"new arrival");
    assert_eq!(fs::read(&stage).unwrap(), b"unrelated");
    let stage_file = |stage: &str, keep: bool| {
        staged(&dir, stage, |_| {
            if keep {
                fs::write(root.join(stage).join("data"), "original").unwrap();
            }
            Ok(())
        })
    };
    assert!(stage_file("invalid", false).is_err());
    assert!(stage_file(".mymedia-../bad", false).is_err());
    stage_file(".mymedia-ok", false).unwrap();
    let error = stage_file(".mymedia-keep", true).unwrap_err();
    assert!(error.contains(".mymedia-keep"));
    assert!(root.join(".mymedia-keep/data").is_file());
    let mut file: File = File::preview(path.clone(), None, None).unwrap();
    file.path = root.join("x".repeat(270));
    assert!(verify_deleted(&[file]).unwrap_err().contains("无法核实"));
}

#[test]
fn checks_destination_identity_and_every_component_before_publication() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let roots = [root.to_str().unwrap().to_owned()];
    let scope = Scope::local(&roots);
    let path = root.join("film");
    fs::write(&path, "movie").unwrap();
    assert!(!(scope.available)("relative"));
    assert!(!(scope.available)(root.join("missing").to_str().unwrap()));
    assert!(destination_dir(Path::new("/")).is_err());
    assert!(destination_dir(&path.join("not-a-folder/file")).is_err());
    assert!(super::validation::valid_mount(&root, &path, 1, 2));
    assert!(!super::validation::valid_mount(&path, &root, 1, 2));
    assert!(destination_dir(&path.join("other")).is_err());
    let alias = root.join("alias");
    symlink(&root, &alias).unwrap();
    for bad in [&root, &alias.join("film")] {
        assert!(File::<()>::preview(bad.clone(), None, None).is_err());
    }
    let dest = root.join("target");
    let mut file: File = File::preview(path.clone(), Some(dest.clone()), None).unwrap();
    assert!(
        Scope::local(&["/absent".to_owned()])
            .check_plan(Action::Move, std::slice::from_ref(&file))
            .is_err()
    );
    // Simulate a mount appearing below the preview anchor. Only read metadata.
    let mut mounted = file.clone();
    mounted.target = Some(PathBuf::from("/dev/target"));
    mounted.destination_dir = Some(destination_dir(Path::new("/target")).unwrap());
    assert!(
        Scope::local(&["/".to_owned()])
            .check_plan(Action::Move, &[mounted])
            .is_err()
    );
    let unavailable = Scope {
        available: |_| false,
        ..Scope::local(&roots)
    };
    assert!(
        unavailable
            .check_plan(Action::Move, std::slice::from_ref(&file))
            .is_err()
    );
    let check = |file: &File| scope.check_plan(Action::Move, std::slice::from_ref(file));
    assert!(
        Scope::local(&[])
            .check_plan(Action::Move, std::slice::from_ref(&file))
            .is_err()
    );
    assert!(scope.apply(Action::Delete, &file, "", None).is_err());
    assert!(target_directory(&file, &root.join("../x")).is_err());
    assert!(target_directory(&file, &root.join("a".repeat(270)).join("x")).is_err());
    file.destination_dir.as_mut().unwrap().2 += 1;
    assert!(target_directory(&file, &dest).is_err());
    file.destination_dir.as_mut().unwrap().0 = path.clone();
    file.target = Some(path.join("other"));
    assert!(check(&file).is_err());
    file.destination_dir = Some(destination_dir(&dest).unwrap());
    let foreign = tempdir().unwrap();
    let elsewhere = foreign.path().canonicalize().unwrap().join("new");
    let outside: File = File::preview(path.clone(), Some(elsewhere), None).unwrap();
    assert!(check(&outside).is_err());
    file.target = Some(PathBuf::from("/outside"));
    assert!(check(&file).is_err());
    file.target = Some(root.join("../outside"));
    assert!(check(&file).is_err());
    fs::create_dir(&dest).unwrap();
    file.target = Some(dest.clone());
    assert!(check(&file).is_err());
    file.target = Some(dest.join("sub"));
    check(&file).unwrap();
    file.target = Some(root.join("a".repeat(270)));
    assert!(check(&file).is_err());
    file.target = None;
    assert!(scope.apply(Action::Link, &file, "", None).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"movie");
}

#[test]
fn planning_rejects_collisions_empty_previews_and_excessive_batches() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let source = root.join("film.mkv");
    fs::write(&source, "movie").unwrap();
    let single = || vec![source.clone()];
    let batch = || Batch::<()>::default();
    assert!(
        batch()
            .add(
                &source,
                None,
                vec![source.clone(), source.clone()],
                Destination::Delete
            )
            .is_err()
    );
    assert!(
        batch()
            .add(
                &source,
                None,
                single(),
                Destination::Organize(root.join("film"))
            )
            .unwrap()
            .finish()
            .is_err()
    );
    let other = root.join("other.mkv");
    fs::write(&other, "movie").unwrap();
    let plan = Destination::Organize(root.join("same"));
    assert!(
        batch()
            .add(&source, None, single(), plan)
            .unwrap()
            .add(
                &other,
                None,
                vec![other.clone()],
                Destination::Organize(root.join("same"))
            )
            .is_err()
    );
    let files = batch()
        .add(&source, None, single(), Destination::Delete)
        .unwrap()
        .finish()
        .unwrap();
    assert!(files[0].target.is_none());
    let members = (0..=5000)
        .map(|i| {
            let member = root.join(format!("film.{i}"));
            fs::hard_link(&source, &member).unwrap();
            member
        })
        .collect();
    assert!(
        batch()
            .add(&source, None, members, Destination::Delete)
            .err()
            .unwrap()
            .contains("过多")
    );
}

#[test]
fn retires_only_ordinary_vacated_work_folders() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let roots = [root.to_str().unwrap().to_owned()];
    let source = root.join("film");
    fs::write(&source, "movie").unwrap();
    let mut file: File = File::preview(source, None, None).unwrap();
    let retire = |file: &File| retire_delivery(std::slice::from_ref(file), &roots, |_| true);
    retire(&file);
    file.item = Some("film".into());
    file.path = PathBuf::from("/other");
    retire(&file);
    file.path = root.clone();
    retire(&file);
    for name in [
        "Show/Other/film",
        "Show/Season /film",
        "Show/Season 02/film",
        "Work/film",
        ".hidden/film",
    ] {
        file.path = root.join(name);
        retire(&file);
    }
    file.target = Some(root.join("new"));
    retire(&file);
    fs::create_dir(root.join("Work")).unwrap();
    file.path = root.join("Work/film");
    retire(&file);
    assert!(!root.join("Work").exists());
    file.path = root.join("missing/Work/film");
    file.target = Some(root.join("missing/film"));
    retire_delivery(
        &[file],
        &[root.join("missing").to_str().unwrap().to_owned()],
        |_| true,
    );
}
