//! Plan a verified download in one pass. The host owns publication and rollback.
use crate::naming::{Release, Season, component, destination, directory, intake_template};
use regex::Regex;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

type Result<T> = std::result::Result<T, &'static str>;

/// Older imported subscriptions include the source year and ID in the display title.
pub fn title<'a>(kind: &str, raw: &'a str) -> Result<&'a str> {
    static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:\s*[（(]\d{4}[）)]|\s*[［\[]tmdbid[=＝]\d+[］\]])+$").unwrap()
    });
    let raw = raw.trim();
    let clean = if kind == "anime" {
        SUFFIX.find(raw).map_or(raw, |m| &raw[..m.start()])
    } else {
        raw
    };
    component(if clean.is_empty() { raw } else { clean })
}

impl Season<'_> {
    /// The work directory must be an exact match. Never follow a symlink to discover seasons.
    pub fn folder(&self, root: &Path) -> Result<PathBuf> {
        let work = root.join(component(self.title)?);
        let found = self.matches(&work).map_err(|_| "作品目录不可用")?;
        Ok(work.join(directory(&self.default_name(), &found)?))
    }

    fn matches(&self, work: &Path) -> io::Result<Vec<(String, bool)>> {
        let mut found = Vec::new();
        match work.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(found),
            Ok(m) if m.is_dir() => {}
            _ => return Err(io::ErrorKind::NotADirectory.into()),
        }
        for entry in fs::read_dir(work)? {
            let entry = entry?;
            let name = entry.file_name();
            if let Some(s) = name.to_str().filter(|s| self.matches_season(s)) {
                found.push((s.to_owned(), entry.file_type()?.is_dir()));
            }
        }
        Ok(found)
    }

    pub fn episode_path(&self, root: &Path, episode: &str) -> Result<PathBuf> {
        Ok(self.folder(root)?.join(self.episode_stem(episode)?))
    }
}

pub struct Work<'a> {
    pub kind: &'a str,
    pub title: &'a str,
    pub season: u32,
}

pub struct Plan<'a> {
    pub video: PathBuf,
    pub subtitles: Vec<(&'a Path, PathBuf)>,
}

impl Work<'_> {
    fn season(&self) -> Result<Option<Season<'_>>> {
        let title = title(self.kind, self.title)?;
        match self.kind {
            "series" | "anime" => Ok(Some(Season {
                title,
                year: "",
                number: self.season,
            })),
            "movie" | "av" => Ok(None),
            _ => Err("无效媒体类型"),
        }
    }

    pub fn folder(&self, root: &Path) -> Result<PathBuf> {
        match self.season()? {
            Some(season) => season.folder(root),
            None => Ok(root.to_owned()),
        }
    }

    pub fn organize<'a>(
        &self,
        root: &Path,
        episode: i64,
        source: &Path,
        subtitles: impl IntoIterator<Item = &'a Path>,
    ) -> Result<Plan<'a>> {
        let original = source
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("无效文件名")?;
        let ext = source
            .extension()
            .and_then(|s| s.to_str())
            .ok_or("缺少扩展名")?;
        let stem = match self.season()? {
            Some(season) => season.episode_path(root, &episode.to_string())?,
            None => {
                let path = destination(Release {
                    original,
                    parent: None,
                    title: self.title,
                    season: "",
                    episode: "",
                    quality: "",
                    year: "",
                    naming: intake_template(""),
                    tmdb_id: None,
                })?;
                root.join(path)
            }
        };
        let folder = stem.parent().ok_or("无效目标目录")?;
        let base = stem
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("无效目标文件名")?;
        let video = folder.join(component(&format!("{base}.{ext}"))?);
        let captions = if self.kind == "av" {
            folder.to_owned()
        } else {
            folder.join("Subs")
        };
        let mut targets = Vec::new();
        for file in subtitles {
            let name = file
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or("无效字幕名")?;
            let tail = name
                .strip_prefix(original)
                .and_then(|s| s.strip_prefix('.'))
                .unwrap_or(name);
            targets.push((file, captions.join(component(&format!("{base}.{tail}"))?)));
        }
        Ok(Plan {
            video,
            subtitles: targets,
        })
    }
}
