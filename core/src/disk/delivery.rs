//! Local publication of verified media. The host supplies the authorized
//! paths, immutable file identities and upgrade decision, never a database.
use rustix::fs::{AtFlags, CWD, Mode, OFlags, XattrFlags, fsetxattr, openat, unlinkat};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[cfg(test)]
#[path = "../../../tests/core/disk/delivery.rs"]
mod tests;

type Result<T> = std::result::Result<T, &'static str>;
const UNSAFE: &str = "无法确认下载暂存文件归属";
const IO: &str = "媒体暂时无法读写";
pub const CONFLICT: &str = "保留已有文件，交付目标冲突";
fn io_error(_: io::Error) -> &'static str {
    IO
}
pub fn checked(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err("拒绝异常交付路径");
    }
    for p in path.ancestors() {
        match p.symlink_metadata() {
            Ok(m) if m.is_dir() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            _ => return Err("拒绝异常交付路径"),
        }
    }
    Ok(())
}

pub fn regular(p: &Path) -> Result<fs::Metadata> {
    let m = super::validation::regular(p).map_err(|_| "文件已变动或路径无效")?;
    if m.len() == 0 {
        return Err("文件已变动或路径无效");
    }
    Ok(m)
}
pub fn identity(p: &Path) -> Result<Value> {
    regular(p).map(|m| metadata_identity(&m))
}
pub fn metadata_identity(m: &fs::Metadata) -> Value {
    json!([
        m.dev(),
        m.ino(),
        m.size(),
        m.mtime() * 1_000_000_000 + m.mtime_nsec()
    ])
}
pub fn verify_copy(src: &Path, before: Value, size: u64) -> Result<()> {
    if before != identity(src)? || before[2] != size {
        return Err("交付期间文件已变化");
    }
    Ok(())
}
pub fn stage(src: &Path, dest: &Path) -> Result<NamedTempFile> {
    let before = identity(src)?;
    let parent = dest.parent().ok_or(IO)?;
    checked(parent)?;
    fs::create_dir_all(parent).map_err(io_error)?;
    let mut file = temporary(dest)?;
    let mut input = File::options().read(true).open(src).map_err(io_error)?;
    let size = io::copy(&mut input, &mut file).map_err(io_error)?;
    verify_copy(src, before, size)?;
    sync_stage(&file)?;
    Ok(file)
}
pub fn sync_stage(file: &NamedTempFile) -> Result<()> {
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))
        .map_err(io_error)?;
    file.as_file().sync_all().map_err(io_error)
}
pub fn replace(src: &Path, target: &Path, before: &Value, backup: &Path) -> Result<Value> {
    replace_staged(stage(src, target)?, target, before, backup)
}
pub fn replace_staged(
    mut tmp: NamedTempFile,
    target: &Path,
    before: &Value,
    backup: &Path,
) -> Result<Value> {
    verify_stage(&mut tmp, target)?;
    if target.parent() != backup.parent() || &identity(target)? != before {
        return Err(CONFLICT);
    }
    fs::hard_link(target, backup).map_err(|_| CONFLICT)?;
    persist_replacement(tmp, target, before, backup)
}
fn persist_replacement(
    tmp: NamedTempFile,
    target: &Path,
    before: &Value,
    backup: &Path,
) -> Result<Value> {
    if &identity(backup)? != before || &identity(target)? != before {
        return Err(CONFLICT);
    }
    tmp.persist(target).map_err(|_| IO)?;
    identity(target)
}

pub fn temporary(dest: &Path) -> Result<NamedTempFile> {
    let parent = dest.parent().ok_or(IO)?;
    checked(parent)?;
    NamedTempFile::new_in(parent).map_err(io_error)
}

/// The host can also recover the receipt from its own journal on volumes
/// without extended attributes.
pub fn mark(file: &File, key: &str, stamp: &str) {
    let _ = fsetxattr(file, key, stamp.as_bytes(), XattrFlags::CREATE);
}

// Only publish the file we hold open and only in its staging directory.
// If another process reused the name, even automatic temp cleanup is unsafe.
fn verify_stage(file: &mut NamedTempFile, destination: &Path) -> Result<()> {
    let stat = file.as_file().metadata().map_err(io_error)?;
    if identity(file.path()) != Ok(metadata_identity(&stat)) {
        file.disable_cleanup(true);
        return Err(CONFLICT);
    }
    if file.path().parent() != destination.parent() {
        return Err(CONFLICT);
    }
    Ok(())
}

/// Publish companions first. The watcher must never see the new video
/// before its subtitles. A failed publish only removes our own new copies.
pub fn publish(
    mut tmp: NamedTempFile,
    dest: &Path,
    companions: Vec<(NamedTempFile, PathBuf)>,
    upgrade: Option<(&Path, &Value)>,
) -> Result<Value> {
    checked(dest.parent().ok_or(IO)?)?;
    let mut installed = Vec::new();
    let result = (|| {
        for (mut file, path) in companions {
            verify_stage(&mut file, &path)?;
            let file = file.persist_noclobber(&path).map_err(|_| CONFLICT)?;
            installed.push((path, file.metadata().map_err(io_error)?));
        }
        if let Some((backup, prior)) = upgrade {
            replace_staged(tmp, dest, prior, backup)
        } else {
            verify_stage(&mut tmp, dest)?;
            tmp.persist_noclobber(dest).map_err(|_| CONFLICT)?;
            identity(dest)
        }
    })();
    if result.is_err() {
        for (path, stat) in installed {
            let _ = super::retire_caption(&path, &stat);
        }
    }
    result
}

pub fn restore(backup: &Path, target: &Path, previous: &Value, current: &Value) -> Result<()> {
    if backup == target
        || backup.parent() != target.parent()
        || identity(backup)? != *previous
        || identity(target)? != *current
    {
        return Err(CONFLICT);
    }
    fs::rename(backup, target).map_err(io_error)
}

pub fn valid_relative(name: &str) -> bool {
    !name.contains('\\') && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

pub fn purge(base: &Path, files: &Value) -> Result<()> {
    // Pin each parent without following symlinks. Never recurse through a
    // directory or delete a file that was added after recording the manifest.
    checked(base)?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    for (name, expected) in files.as_object().ok_or(UNSAFE)? {
        if !valid_relative(name) {
            return Err(UNSAFE);
        }
        let path = base.join(name);
        if !path.try_exists().map_err(|_| IO)? {
            continue;
        }
        let mut dir = openat(CWD, base, flags, Mode::empty()).map_err(|_| IO)?;
        let mut parents = vec![];
        let mut parts = name.split('/');
        let leaf = parts.next_back().unwrap();
        for part in parts {
            let next = openat(&dir, part, flags, Mode::empty()).map_err(|_| IO)?;
            parents.push((dir, part));
            dir = next;
        }
        let file = fs::File::from(
            openat(
                &dir,
                leaf,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|_| IO)?,
        );
        let m = file.metadata().map_err(|_| IO)?;
        if !m.is_file() || m.nlink() != 1 || metadata_identity(&m) != *expected {
            return Err(UNSAFE);
        }
        unlinkat(&dir, leaf, AtFlags::empty()).map_err(|_| IO)?;
        for (parent, name) in parents.into_iter().rev() {
            let _ = unlinkat(&parent, name, AtFlags::REMOVEDIR);
        }
    }
    let _ = fs::remove_dir(base);
    Ok(())
}
