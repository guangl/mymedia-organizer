//! Derive all target names before changing the first file.
use super::{File, Result, changed, failed, invalid};
use crate::naming::{self, Release};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub enum Destination<'a> {
    Delete,
    /// The new base path without any of the original file suffixes.
    Organize(PathBuf),
    /// Keep the original directory of every member, including nested subtitles.
    Rename(Release<'a>),
}

pub struct Batch<T = ()> {
    files: Vec<File<T>>,
    sources: HashSet<PathBuf>,
    targets: HashSet<PathBuf>,
}

impl<T> Default for Batch<T> {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            sources: HashSet::new(),
            targets: HashSet::new(),
        }
    }
}

impl<T> Batch<T> {
    pub fn contains_target(&self, path: &Path) -> bool {
        self.targets.contains(path)
    }

    /// Consume the batch so callers cannot execute a partial preview after an error.
    pub fn add(
        mut self,
        source: &Path,
        item: Option<String>,
        members: Vec<PathBuf>,
        destination: Destination<'_>,
    ) -> Result<Self> {
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(changed)?;
        let (base, in_place) = match destination {
            Destination::Delete => (None, false),
            Destination::Organize(path) => (Some(path), false),
            Destination::Rename(release) => (Some(naming::rename(release)?), true),
        };
        for path in members {
            if !self.sources.insert(path.clone()) {
                return Err(invalid("多个条目共享关联文件，无法安全批处理"));
            }
            let target = if let Some(base) = &base {
                let suffix = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(|name| name.strip_prefix(stem))
                    .ok_or_else(changed)?;
                let mut text = if in_place {
                    path.with_file_name(base).into_os_string()
                } else {
                    base.as_os_str().to_owned()
                };
                text.push(suffix);
                let target = PathBuf::from(text);
                if target == path {
                    continue;
                }
                if target.try_exists().map_err(failed)? || !self.targets.insert(target.clone()) {
                    return Err(invalid("目标重名或已存在，未修改文件"));
                }
                Some(target)
            } else {
                None
            };
            let id = if path == source { item.clone() } else { None };
            self.files.push(File::preview(path, target, id)?);
            if self.files.len() > 5000 {
                return Err(invalid("文件过多，请分批预览"));
            }
        }
        Ok(self)
    }

    pub fn finish(self) -> Result<Vec<File<T>>> {
        if self.files.is_empty() {
            return Err(invalid("没有需要变更的文件"));
        }
        Ok(self.files)
    }
}
