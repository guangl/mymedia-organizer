//! Local publication of verified media. The host supplies the authorized
//! paths, immutable file identities and upgrade decision, never a database.
use rustix::fs::{
    Access, AtFlags, CWD, Mode, OFlags, XattrFlags, accessat, fsetxattr, openat, unlinkat,
};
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
fn verify_identity(path: &Path, expected: &Value) -> Result<()> {
    if &identity(path)? != expected {
        return Err(CONFLICT);
    }
    Ok(())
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
/// A partially prepared delivery can be dropped before it reaches publication.
/// Keep the open file for the ownership check on every early return.
pub struct StagedFile(Option<NamedTempFile>);

impl StagedFile {
    fn temp(&self) -> &NamedTempFile {
        self.0.as_ref().expect("staging file already published")
    }

    pub fn path(&self) -> &Path {
        self.temp().path()
    }

    pub fn as_file(&self) -> &File {
        self.temp().as_file()
    }

    fn verify(&self, destination: &Path) -> Result<()> {
        if self.path().parent() != destination.parent()
            || linked_size(self.temp()).unwrap_or(0) == 0
        {
            return Err(CONFLICT);
        }
        Ok(())
    }

    fn install(mut self, destination: &Path, replace: bool) -> Result<File> {
        self.verify(destination)?;
        let file = self.0.take().unwrap();
        let (result, reason) = if replace {
            (file.persist(destination), IO)
        } else {
            (file.persist_noclobber(destination), CONFLICT)
        };
        result.map_err(|error| {
            // Restore the guard even when the atomic rename fails.
            self.0 = Some(error.file);
            reason
        })
    }
}

fn linked_size(file: &NamedTempFile) -> Option<u64> {
    let held = file.as_file().metadata().ok()?;
    let entry = super::validation::regular(file.path()).ok()?;
    ((held.dev(), held.ino()) == (entry.dev(), entry.ino())).then_some(held.len())
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(file) = &mut self.0 {
            // The path may have been reused while the descriptor was open.
            // Our own empty, interrupted copies still need cleanup.
            file.disable_cleanup(linked_size(file).is_none());
        }
    }
}

pub fn stage(src: &Path, dest: &Path) -> Result<StagedFile> {
    let file = copy_stage(src, dest)?;
    sync_stage(&file)?;
    Ok(file)
}

fn copy_stage(src: &Path, dest: &Path) -> Result<StagedFile> {
    let before = identity(src)?;
    let parent = dest.parent().ok_or(IO)?;
    checked(parent)?;
    fs::create_dir_all(parent).map_err(io_error)?;
    let file = temporary(dest)?;
    let mut input = File::options().read(true).open(src).map_err(io_error)?;
    let size = io::copy(&mut input, &mut file.as_file()).map_err(io_error)?;
    verify_copy(src, before, size)?;
    Ok(file)
}
pub fn sync_stage(file: &StagedFile) -> Result<()> {
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o644))
        .map_err(io_error)?;
    file.as_file().sync_all().map_err(io_error)
}
pub fn replace(src: &Path, target: &Path, before: &Value, backup: &Path) -> Result<Value> {
    replace_staged(stage(src, target)?, target, before, backup)
}
/// Prepare the potentially expensive copy before taking the publication lock.
/// Linux protected_hardlinks can prohibit linking a readable foreign file.
pub struct UpgradeBackup {
    original: Value,
    copy: Option<StagedFile>,
}

impl UpgradeBackup {
    pub fn prepare(target: &Path, before: &Value) -> Result<Self> {
        let writable = accessat(CWD, target, Access::WRITE_OK, AtFlags::empty()).is_ok();
        Self::prepare_with(target, before, writable)
    }

    fn prepare_with(target: &Path, before: &Value, writable: bool) -> Result<Self> {
        verify_identity(target, before)?;
        let copy = if writable {
            None
        } else {
            let file = copy_stage(target, target)?;
            // A copy must not expose a private original through broader permissions.
            let permissions = regular(target)?.permissions().mode() & 0o600;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(permissions | 0o400))
                .map_err(io_error)?;
            file.as_file().sync_all().map_err(io_error)?;
            verify_identity(target, before)?;
            Some(file)
        };
        Ok(Self {
            original: before.clone(),
            copy,
        })
    }

    /// Return both identities. A copied rollback file has its own inode.
    pub fn install(self, tmp: StagedFile, target: &Path, backup: &Path) -> Result<(Value, Value)> {
        let before = self.original;
        let Some(copy) = self.copy else {
            return replace_staged(tmp, target, &before, backup).map(|new| (new, before));
        };
        tmp.verify(target)?;
        if target.parent() != backup.parent() || identity(target)? != before {
            return Err(CONFLICT);
        }
        let saved = identity(copy.path())?;
        if saved[2] != before[2] {
            return Err(CONFLICT);
        }
        copy.install(backup, false)?;
        verify_identity(backup, &saved)?;
        verify_identity(target, &before)?;
        tmp.install(target, true)?;
        Ok((identity(target)?, saved))
    }
}

pub fn replace_staged(
    tmp: StagedFile,
    target: &Path,
    before: &Value,
    backup: &Path,
) -> Result<Value> {
    tmp.verify(target)?;
    if target.parent() != backup.parent() || &identity(target)? != before {
        return Err(CONFLICT);
    }
    fs::hard_link(target, backup).map_err(|_| CONFLICT)?;
    persist_replacement(tmp, target, before, backup)
}
fn persist_replacement(
    tmp: StagedFile,
    target: &Path,
    before: &Value,
    backup: &Path,
) -> Result<Value> {
    if &identity(backup)? != before || &identity(target)? != before {
        return Err(CONFLICT);
    }
    tmp.install(target, true)?;
    identity(target)
}

pub fn temporary(dest: &Path) -> Result<StagedFile> {
    let parent = dest.parent().ok_or(IO)?;
    checked(parent)?;
    Ok(StagedFile(Some(
        NamedTempFile::new_in(parent).map_err(io_error)?,
    )))
}

/// The host can also recover the receipt from its own journal on volumes
/// without extended attributes.
pub fn mark(file: &File, key: &str, stamp: &str) {
    let _ = fsetxattr(file, key, stamp.as_bytes(), XattrFlags::CREATE);
}

/// Publish companions first. The watcher must never see the new video
/// before its subtitles. A failed publish only removes our own new copies.
pub fn publish(
    tmp: StagedFile,
    dest: &Path,
    companions: Vec<(StagedFile, PathBuf)>,
    upgrade: Option<(&Path, &Value)>,
) -> Result<Value> {
    checked(dest.parent().ok_or(IO)?)?;
    let mut installed = Vec::new();
    let result = (|| {
        for (file, path) in companions {
            let file = file.install(&path, false)?;
            installed.push((path, file.metadata().map_err(io_error)?));
        }
        if let Some((backup, prior)) = upgrade {
            replace_staged(tmp, dest, prior, backup)
        } else {
            tmp.install(dest, false)?;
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
