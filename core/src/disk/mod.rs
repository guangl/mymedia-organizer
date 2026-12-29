//! Local execution of confirmed file operations. The caller supplies the
//! authorized roots and any live usage restrictions. No remote path API.
use crate::naming;
pub use planning::{Batch, Destination};
use rustix::fs::{
    AtFlags, Mode, OFlags, RenameFlags, linkat, mkdirat, openat, renameat_with, statat, unlinkat,
};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use validation::{check, regular};

pub mod delivery;
mod planning;
#[cfg(test)]
#[path = "../../../tests/core/disk/tests.rs"]
mod tests;
mod validation;

pub type Result<T> = std::result::Result<T, String>;

fn invalid(message: &str) -> String {
    message.to_owned()
}
fn failed<E>(_: E) -> String {
    invalid("文件不可用或权限不足，操作已中止")
}
fn changed() -> String {
    invalid("文件或目录已变化，请重新预览")
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Extract,
    Delete,
    Move,
    Link,
    Copy,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct File<T = ()> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<T>,
    pub item: Option<String>,
    pub path: PathBuf,
    pub target: Option<PathBuf>,
    pub stamp: String,
    pub bytes: u64,
    #[serde(default)]
    pub allocated: Option<u64>,
    pub links: u64,
    // Include the closest existing destination directory in the confirmation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_dir: Option<(PathBuf, u64, u64)>,
}
pub fn version(m: &std::fs::Metadata) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    )
}

/// A file preview captures the source and the nearest destination directory.
/// The receipt of a move describes the reverse operation, including the new stamp.
impl<T> File<T> {
    pub fn preview(path: PathBuf, target: Option<PathBuf>, item: Option<String>) -> Result<Self> {
        let m = regular(&path)?;
        Ok(Self {
            track: None,
            item,
            path,
            destination_dir: target.as_deref().map(destination_dir).transpose()?,
            target,
            bytes: m.len(),
            allocated: Some(m.blocks().saturating_mul(512)),
            links: m.nlink(),
            stamp: version(&m),
        })
    }
}

/// Recheck availability at execution time, including after a long copy.
pub struct Scope<'a> {
    pub roots: &'a [String],
    pub protected: &'a [PathBuf],
    pub available: fn(&str) -> bool,
    pub in_use: fn(&Path) -> bool,
}

impl<'a> Scope<'a> {
    pub fn local(roots: &'a [String]) -> Self {
        Self {
            roots,
            protected: &[],
            available: |raw| {
                let root = Path::new(raw);
                root.is_absolute() && root.is_dir() && root.canonicalize().is_ok_and(|p| p == root)
            },
            in_use: |_| false,
        }
    }
}

/// Rename a regular file in its current directory. Supply the full new filename.
pub fn rename(path: &Path, name: &str) -> Result<File> {
    let target = path.with_file_name(naming::component(name)?);
    let root = path.parent().and_then(Path::to_str).ok_or_else(changed)?;
    let file = File::preview(path.to_owned(), Some(target), None)?;
    Scope::local(&[root.to_owned()]).apply(Action::Move, &file, "", None)
}

// If a destination mount vanishes, its path may still be writable on
// the underlying volume. Never silently redirect a confirmed operation.
pub fn destination_dir(dest: &Path) -> Result<(PathBuf, u64, u64)> {
    for dir in dest.ancestors().skip(1) {
        match dir.symlink_metadata() {
            Ok(m) if m.is_dir() => return Ok((dir.to_owned(), m.dev(), m.ino())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => return Err(changed()),
        }
    }
    Err(changed())
}

const DIR: OFlags = OFlags::DIRECTORY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

// Walk from / without following even intermediate symlinks. Keep the parent
// descriptors alive through publication, including long copies.
fn directory(path: &Path) -> Result<fs::File> {
    let mut dir = fs::File::open("/").map_err(failed)?;
    for part in path.strip_prefix("/").map_err(failed)?.components() {
        let std::path::Component::Normal(name) = part else {
            return Err(changed());
        };
        dir = openat(&dir, name, DIR, Mode::empty())
            .map_err(failed)?
            .into();
    }
    Ok(dir)
}

fn check_device(dir: &fs::File, device: u64) -> Result<()> {
    if dir.metadata().map_err(failed)?.dev() != device {
        return Err(changed());
    }
    Ok(())
}

fn check_stamp(source: &fs::File, stamp: &str) -> Result<()> {
    if version(&source.metadata().map_err(failed)?) != stamp {
        return Err(changed());
    }
    Ok(())
}

fn published(dest: &Path, expected: &fs::Metadata) -> Result<fs::Metadata> {
    let meta = regular(dest)?;
    if !matches_original(expected, &meta) {
        return Err(changed());
    }
    Ok(meta)
}

fn target_directory<T>(file: &File<T>, dest: &Path) -> Result<fs::File> {
    let (anchor, dev, ino) = file.destination_dir.as_ref().ok_or_else(changed)?;
    let mut dir = directory(anchor)?;
    let meta = dir.metadata().map_err(failed)?;
    if (meta.dev(), meta.ino()) != (*dev, *ino) {
        return Err(changed());
    }
    for part in dest
        .parent()
        .ok_or_else(changed)?
        .strip_prefix(anchor)
        .map_err(failed)?
        .components()
    {
        let std::path::Component::Normal(name) = part else {
            return Err(changed());
        };
        match mkdirat(&dir, name, Mode::from_raw_mode(0o777)) {
            Ok(()) | Err(Errno::EXIST) => (),
            Err(e) => return Err(failed(e)),
        }
        dir = openat(&dir, name, DIR, Mode::empty())
            .map_err(failed)?
            .into();
        check_device(&dir, *dev)?;
    }
    Ok(dir)
}

fn read_at(dir: &fs::File, name: &OsStr) -> Result<fs::File> {
    let fd: fs::File = openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(failed)?
    .into();
    if !fd.metadata().map_err(failed)?.is_file() {
        return Err(changed());
    }
    Ok(fd)
}

// A rename or link changes ctime. Compare the still-open original's inode,
// length and mtime with the new entry before allowing any unlink.
fn matches_original(before: &fs::Metadata, after: &fs::Metadata) -> bool {
    (
        before.dev(),
        before.ino(),
        before.len(),
        before.mtime(),
        before.mtime_nsec(),
    ) == (
        after.dev(),
        after.ino(),
        after.len(),
        after.mtime(),
        after.mtime_nsec(),
    )
}

fn relocate(
    dir: &fs::File,
    name: &OsStr,
    out: &fs::File,
    target: &OsStr,
    before: &fs::Metadata,
) -> Result<()> {
    renameat_with(dir, name, out, target, RenameFlags::NOREPLACE).map_err(failed)?;
    verify_relocation(dir, name, out, target, before)
}

fn verify_relocation(
    dir: &fs::File,
    name: &OsStr,
    out: &fs::File,
    target: &OsStr,
    before: &fs::Metadata,
) -> Result<()> {
    if !read_at(out, target)
        .and_then(|f| f.metadata().map_err(failed))
        .is_ok_and(|m| matches_original(before, &m))
    {
        // Never overwrite another arrival at the original path.
        renameat_with(out, target, dir, name, RenameFlags::NOREPLACE)
            .map_err(|_| invalid("源文件已变化，恢复失败，请核对目标和 .mymedia- 操作目录"))?;
        return Err(changed());
    }
    Ok(())
}

fn staged<T>(dir: &fs::File, stage: &str, work: impl FnOnce(&fs::File) -> Result<T>) -> Result<T> {
    if !stage.starts_with(".mymedia-") || stage.contains(['/', '\0']) {
        return Err(changed());
    }
    mkdirat(dir, stage, Mode::RWXU).map_err(failed)?;
    let tmp = openat(dir, stage, DIR, Mode::empty())
        .map_err(failed)?
        .into();
    let result = work(&tmp);
    // Never recursively clean up. An interrupted delete may still contain
    // the only copy of a file. The journal identifies its staging directory.
    unlinkat(dir, stage, AtFlags::REMOVEDIR)
        .map_err(|_| invalid(&format!("请人工核对隐藏目录 {stage} 中的文件")))?;
    result
}

// Re-open the parent from the configured path after journal writes. A
// successful unlink says nothing about a new entry published under that name.
pub fn verify_deleted<T>(files: &[File<T>]) -> Result<()> {
    for file in files {
        let parent = directory(file.path.parent().ok_or_else(changed)?)?;
        let name = file.path.file_name().ok_or_else(changed)?;
        match statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => {}
            Err(_) => return Err(invalid("无法核实原路径是否已删除，请检查目录权限")),
            Ok(_) => {
                return Err(invalid(
                    "原路径仍有文件，可能已被重新写入。请核对磁盘，勿直接重试",
                ));
            }
        }
    }
    Ok(())
}

impl Scope<'_> {
    pub fn apply<T: Clone>(
        &self,
        action: Action,
        file: &File<T>,
        stage: &str,
        output: Option<tempfile::NamedTempFile>,
    ) -> Result<File<T>> {
        let before = check(file, self)?;
        let parent = directory(file.path.parent().ok_or_else(changed)?)?;
        let name = file.path.file_name().ok_or_else(changed)?;
        let mut source = read_at(&parent, name)?;
        check_stamp(&source, &file.stamp)?;
        let mut result = file.clone();
        if let Some(dest) = &file.target {
            let dir = target_directory(file, dest)?;
            let target = dest.file_name().ok_or_else(changed)?;
            let expected = match action {
                Action::Extract => {
                    // FFmpeg created the temporary file in the destination directory.
                    // Publish relative to the verified descriptor, without replacing a new arrival.
                    let mut output = output.ok_or_else(changed)?;
                    if output.path().parent() != dest.parent() {
                        return Err(changed());
                    }
                    let meta = output.as_file().metadata().map_err(failed)?;
                    let temporary = output.path().file_name().ok_or_else(changed)?;
                    relocate(&dir, temporary, &dir, target, &meta)?;
                    output.disable_cleanup(true);
                    result.track = None;
                    meta
                }
                Action::Copy => staged(&dir, stage, |tmp| {
                    let mut stream: fs::File = openat(
                        tmp,
                        "copy",
                        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
                        Mode::RUSR | Mode::WUSR,
                    )
                    .map_err(failed)?
                    .into();
                    let copied = (|| {
                        if std::io::copy(&mut source, &mut stream).map_err(failed)? != file.bytes {
                            return Err(changed());
                        }
                        check_stamp(&source, &file.stamp)?;
                        stream.sync_all().map_err(failed)?;
                        check(file, self)?;
                        renameat_with(tmp, "copy", &dir, target, RenameFlags::NOREPLACE)
                            .map_err(failed)
                    })();
                    if copied.is_err() {
                        unlinkat(tmp, "copy", AtFlags::empty()).map_err(failed)?;
                    }
                    copied?;
                    stream.metadata().map_err(failed)
                })?,
                Action::Link => {
                    linkat(&parent, name, &dir, target, AtFlags::empty()).map_err(failed)?;
                    before
                }
                Action::Move => {
                    relocate(&parent, name, &dir, target, &before)?;
                    before
                }
                _ => return Err(changed()),
            };
            let meta = published(dest, &expected)?;
            result.bytes = meta.len();
            result.allocated = Some(meta.blocks().saturating_mul(512));
            result.path = dest.clone();
            result.stamp = version(&meta);
            result.links = meta.nlink();
            result.target = (action == Action::Move).then(|| file.path.clone());
            result.destination_dir = result.target.as_deref().map(destination_dir).transpose()?;
        } else if action == Action::Delete {
            staged(&parent, stage, |tmp| {
                relocate(&parent, name, tmp, OsStr::new("original"), &before)?;
                unlinkat(tmp, "original", AtFlags::empty()).map_err(failed)
            })?;
        } else {
            return Err(changed());
        }
        Ok(result)
    }
}

// The media has already verified a durable copy outside the media tree.
pub fn retire_caption(path: &Path, before: &fs::Metadata) -> Result<()> {
    let parent = directory(path.parent().ok_or_else(changed)?)?;
    let name = path.file_name().ok_or_else(changed)?;
    if version(&regular(path)?) != version(before) {
        return Err(changed());
    }
    staged(&parent, &format!(".mymedia-sub-{}", before.ino()), |tmp| {
        relocate(&parent, name, tmp, OsStr::new("original"), before)?;
        unlinkat(tmp, "original", AtFlags::empty()).map_err(failed)
    })
}

// A subscription delivers either Work/Movie or Work/Season N/Episode.
// Remove only empty wrappers in a marked library after the whole move succeeds.
// Never recurse, follow a link, or remove a season containing another release.
pub fn retire_delivery<T>(files: &[File<T>], roots: &[String], marked: fn(&Path) -> bool) {
    let Some(file) = files.iter().find(|f| f.item.is_some()) else {
        return;
    };
    let Some(root) = roots
        .iter()
        .map(Path::new)
        .find(|root| file.path.starts_with(root))
    else {
        return;
    };
    let Some(parent) = file
        .path
        .parent()
        .and_then(|dir| dir.strip_prefix(root).ok())
    else {
        return;
    };
    let parts = parent.iter().collect::<Vec<_>>();
    let work = match parts.as_slice() {
        [work] if file.target.as_deref().and_then(Path::parent) == Some(root) => *work,
        [work, season]
            if season
                .to_str()
                .and_then(|s| s.strip_prefix("Season "))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) =>
        {
            *work
        }
        _ => return,
    };
    if work.as_encoded_bytes().starts_with(b".") || !marked(root) {
        return;
    }
    let Ok(base) = directory(root) else { return };
    if let [_, season] = parts.as_slice() {
        let Ok(dir) = openat(&base, work, DIR, Mode::empty()) else {
            return;
        };
        if unlinkat(&dir, *season, AtFlags::REMOVEDIR).is_err() {
            return;
        }
    }
    let _ = unlinkat(&base, work, AtFlags::REMOVEDIR);
}
